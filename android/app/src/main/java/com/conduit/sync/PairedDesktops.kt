package com.conduit.sync

import java.io.File
import java.nio.file.AtomicMoveNotSupportedException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.Base64

/** One trusted Windows identity. The id is the Noise static-public-key hash, never a hostname. */
data class PairedDesktop(
    val id: String,
    val name: String = "",
    val enabled: Boolean = true,
    val notificationsEnabled: Boolean = true,
    val clipboardEnabled: Boolean = true,
    val capturesEnabled: Boolean = true,
)

/**
 * Bounded, durable trust registry for multiple independent computers.
 *
 * The original peer.txt and peer-name.txt are deliberately retained as a compatibility pointer
 * to the last paired computer. Upgrading an existing phone imports those files without rotating
 * its Noise key or replacing the previous trust decision. A newly paired computer is appended,
 * never substituted for an existing one. Selection is a separate pointer: choosing a file target
 * does not need to tear down any transport.
 */
object PairedDesktops {
    const val MAX_PEERS = 8
    private const val REGISTRY = "paired-desktops.tsv"
    private const val IROH_REGISTRY = "iroh-peers.tsv"
    private const val LAN_HINT_REGISTRY = "lan-hints.tsv"
    private const val ALIAS_REGISTRY = "peer-aliases.tsv"
    private const val LEGACY_ID = "peer.txt"
    private const val LEGACY_NAME = "peer-name.txt"
    private const val SELECTED = "selected-peer.txt"

    private fun validId(id: String): Boolean =
        id.length == ID_LEN && id.all { it in 'A'..'Z' || it in 'a'..'z' || it in '0'..'9' || it == '-' || it == '_' }

    private fun safeName(value: String): String =
        value.replace('\t', ' ').replace('\r', ' ').replace('\n', ' ').trim().take(64)

    private fun readOne(path: File): String? =
        runCatching { path.readText().trim() }.getOrNull()?.takeIf { it.isNotEmpty() }

    /** Android Direct Share supplies the published shortcut id, not the full Noise id.
     * A stale or ambiguous shortcut is never allowed to silently use another computer. */
    fun targetFromShortcut(peers: List<PairedDesktop>, shortcutId: String?): String? {
        val prefix = shortcutId?.takeIf { it.startsWith("desktop-") }
            ?.removePrefix("desktop-") ?: return null
        if (prefix.length != 20 || !prefix.all { it.isLetterOrDigit() || it == '-' || it == '_' }) return null
        return peers.singleOrNull { it.id.startsWith(prefix) }?.id
    }

    @Synchronized
    fun list(dir: File): List<PairedDesktop> {
        val registry = File(dir, REGISTRY)
        val rows = runCatching { registry.readLines() }.getOrDefault(emptyList())
        val peers = LinkedHashMap<String, PairedDesktop>()
        for (line in rows.take(MAX_PEERS * 3)) {
            // Two columns is the pre-switch v0.1.21 form, which means "connected".
            val cols = line.split('\t')
            if (cols.size < 2 || !validId(cols[0])) continue
            val name = runCatching {
                String(Base64.getUrlDecoder().decode(cols[1]), Charsets.UTF_8)
            }.getOrNull() ?: continue
            val enabled = cols.size < 3 || cols[2].trim() != "0"
            val notificationsEnabled = cols.size < 4 || cols[3].trim() != "0"
            val clipboardEnabled = cols.size < 5 || cols[4].trim() != "0"
            val capturesEnabled = cols.size < 6 || cols[5].trim() != "0"
            peers.putIfAbsent(
                cols[0],
                PairedDesktop(
                    id = cols[0],
                    name = safeName(name),
                    enabled = enabled,
                    notificationsEnabled = notificationsEnabled,
                    clipboardEnabled = clipboardEnabled,
                    capturesEnabled = capturesEnabled,
                ),
            )
            if (peers.size == MAX_PEERS) break
        }
        // A pre-registry phone (or a separate old component) may have saved the
        // previous paired computer only in peer.txt. Preserve it during migration.
        val id = readOne(File(dir, LEGACY_ID))
        if (!registry.exists() && id != null && validId(id) && !peers.containsKey(id) && peers.size < MAX_PEERS) {
            peers[id] = PairedDesktop(id, safeName(readOne(File(dir, LEGACY_NAME)).orEmpty()))
        }
        return peers.values.toList()
    }

    @Synchronized
    fun selected(dir: File): String? {
        val peers = list(dir)
        val preference = readOne(File(dir, SELECTED))
        return preference?.takeIf { wanted -> peers.any { it.id == wanted } }
            ?: readOne(File(dir, LEGACY_ID))?.takeIf { wanted -> peers.any { it.id == wanted } }
            ?: peers.firstOrNull()?.id
    }

    @Synchronized
    fun remember(dir: File, id: String) {
        require(validId(id)) { "invalid Noise device id" }
        val peers = list(dir).toMutableList()
        val existing = peers.indexOfFirst { it.id == id }
        if (existing < 0) {
            require(peers.size < MAX_PEERS) { "maximum paired desktops reached" }
            peers.add(PairedDesktop(id))
        } else {
            // A fresh pairing handshake is an explicit "use this computer" signal.
            peers[existing] = peers[existing].copy(enabled = true)
        }
        save(dir, peers)
        // Legacy pointer is the main Link's next reconnection target, not the whole
        // trust store. Save the corresponding label so existing UI remains correct.
        val name = peers.first { it.id == id }.name
        writeAtomic(File(dir, LEGACY_ID), id + "\n")
        writeAtomic(File(dir, LEGACY_NAME), name + "\n")
        choose(dir, id)
    }

    private fun aliases(dir: File): MutableMap<String, String> {
        val out = LinkedHashMap<String, String>()
        val f = File(dir, ALIAS_REGISTRY)
        if (!f.isFile) return out
        runCatching {
            f.readLines(Charsets.UTF_8).forEach { line ->
                val tab = line.indexOf(9.toChar())
                if (tab > 0) {
                    val k = line.substring(0, tab).trim()
                    val v = safeName(line.substring(tab + 1))
                    if (validId(k) && v.isNotEmpty()) out[k] = v
                }
            }
        }
        return out
    }

    private fun saveAliases(dir: File, map: Map<String, String>) {
        val body = map.entries.joinToString("\n") { (k, v) -> k + 9.toChar() + v }
        writeAtomic(File(dir, ALIAS_REGISTRY), if (body.isEmpty()) "" else body + "\n")
    }

    @Synchronized
    fun setAlias(dir: File, id: String, rawName: String) {
        val name = safeName(rawName)
        if (name.isEmpty()) return
        val map = aliases(dir)
        map[id] = name
        saveAliases(dir, map)
        applyName(dir, id, name)
    }

    @Synchronized
    fun rename(dir: File, id: String, rawName: String) {
        val name = safeName(rawName)
        if (name.isEmpty()) return
        if (aliases(dir).containsKey(id)) return
        applyName(dir, id, name)
    }

    private fun applyName(dir: File, id: String, name: String) {
        val peers = list(dir).toMutableList()
        val i = peers.indexOfFirst { it.id == id }
        if (i < 0) return
        if (peers[i].name != name) {
            peers[i] = peers[i].copy(name = name)
            save(dir, peers)
        }
        if (readOne(File(dir, LEGACY_ID)) == id) writeAtomic(File(dir, LEGACY_NAME), name + "\n")
    }

    /** Per-computer Connect/Disconnect. Unlike [remove] it keeps the trust decision. */
    @Synchronized
    fun setEnabled(dir: File, id: String, enabled: Boolean) {
        val peers = list(dir).toMutableList()
        val i = peers.indexOfFirst { it.id == id }
        if (i < 0 || peers[i].enabled == enabled) return
        peers[i] = peers[i].copy(enabled = enabled)
        save(dir, peers)
    }

    /** Independent per-computer feature toggles (notifications, clipboard, captures). */
    @Synchronized
    fun setFeatures(
        dir: File,
        id: String,
        notifications: Boolean? = null,
        clipboard: Boolean? = null,
        captures: Boolean? = null,
    ) {
        val peers = list(dir).toMutableList()
        val i = peers.indexOfFirst { it.id == id }
        if (i < 0) return
        val current = peers[i]
        val updated = current.copy(
            notificationsEnabled = notifications ?: current.notificationsEnabled,
            clipboardEnabled = clipboard ?: current.clipboardEnabled,
            capturesEnabled = captures ?: current.capturesEnabled,
        )
        if (updated == current) return
        peers[i] = updated
        save(dir, peers)
    }

    /** A master Connect tap resumes every trusted computer the user paused one by one. */
    @Synchronized
    fun enableAll(dir: File) {
        val peers = list(dir)
        if (peers.all { it.enabled }) return
        save(dir, peers.map { it.copy(enabled = true) })
    }

    @Synchronized
    fun choose(dir: File, id: String) {
        require(list(dir).any { it.id == id }) { "cannot select an unpaired desktop" }
        writeAtomic(File(dir, SELECTED), id + "\n")
    }

    @Synchronized
    fun remove(dir: File, id: String) {
        val remaining = list(dir).filterNot { it.id == id }
        val aliasMap = aliases(dir)
        if (aliasMap.remove(id) != null) saveAliases(dir, aliasMap)
        save(dir, remaining)
        val wasPrimary = readOne(File(dir, LEGACY_ID)) == id
        if (wasPrimary) {
            val replacement = remaining.firstOrNull()
            if (replacement == null) {
                File(dir, LEGACY_ID).delete()
                File(dir, LEGACY_NAME).delete()
            } else {
                writeAtomic(File(dir, LEGACY_ID), replacement.id + "\n")
                writeAtomic(File(dir, LEGACY_NAME), replacement.name + "\n")
            }
        }
        if (readOne(File(dir, SELECTED)) == id) {
            val next = remaining.firstOrNull()
            if (next == null) File(dir, SELECTED).delete()
            else choose(dir, next.id)
        }
        forgetIrohId(dir, id)
        forgetLanHint(dir, id)
    }

    private fun validIrohId(value: String): Boolean =
        value.length == 64 && value.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }

    @Synchronized
    fun irohId(dir: File, id: String): String? {
        val file = File(dir, IROH_REGISTRY)
        return runCatching { file.readLines() }.getOrDefault(emptyList())
            .firstNotNullOfOrNull { line ->
                val parts = line.split('\t')
                if (parts.size == 2 && parts[0] == id && validIrohId(parts[1])) parts[1].lowercase() else null
            }
    }

    @Synchronized
    fun rememberIrohId(dir: File, id: String, rawIrohId: String) {
        val normalized = rawIrohId.trim().lowercase()
        if (!validId(id) || !validIrohId(normalized)) return
        val file = File(dir, IROH_REGISTRY)
        val entries = LinkedHashMap<String, String>()
        runCatching { file.readLines() }.getOrDefault(emptyList()).forEach { line ->
            val parts = line.split('\t')
            if (parts.size == 2 && validId(parts[0]) && validIrohId(parts[1])) {
                entries[parts[0]] = parts[1].lowercase()
            }
        }
        if (entries[id] == normalized) return
        entries[id] = normalized
        val text = entries.entries.joinToString("\n", postfix = "\n") { "${it.key}\t${it.value}" }
        writeAtomic(file, text)
    }

    @Synchronized
    private fun forgetIrohId(dir: File, id: String) {
        val file = File(dir, IROH_REGISTRY)
        if (!file.exists()) return
        val remaining = LinkedHashMap<String, String>()
        runCatching { file.readLines() }.getOrDefault(emptyList()).forEach { line ->
            val parts = line.split('\t')
            if (parts.size == 2 && parts[0] != id && validId(parts[0]) && validIrohId(parts[1])) {
                remaining[parts[0]] = parts[1].lowercase()
            }
        }
        if (remaining.isEmpty()) {
            file.delete()
        } else {
            val text = remaining.entries.joinToString("\n", postfix = "\n") { "${it.key}\t${it.value}" }
            writeAtomic(file, text)
        }
    }

    private fun cleanLanHint(rawHint: String): String =
        rawHint.replace('\t', ' ').replace('\r', ' ').replace('\n', ' ').trim().take(256)

    @Synchronized
    fun lanHint(dir: File, id: String): String? {
        val file = File(dir, LAN_HINT_REGISTRY)
        return runCatching { file.readLines() }.getOrDefault(emptyList())
            .firstNotNullOfOrNull { line ->
                val parts = line.split('\t')
                if (parts.size == 2 && parts[0] == id) cleanLanHint(parts[1]).takeIf { it.isNotEmpty() } else null
            }
    }

    @Synchronized
    fun rememberLanHint(dir: File, id: String, rawHint: String) {
        val normalized = cleanLanHint(rawHint)
        if (!validId(id) || normalized.isEmpty()) return
        val file = File(dir, LAN_HINT_REGISTRY)
        val entries = LinkedHashMap<String, String>()
        runCatching { file.readLines() }.getOrDefault(emptyList()).forEach { line ->
            val parts = line.split('\t')
            if (parts.size == 2 && validId(parts[0])) {
                cleanLanHint(parts[1]).takeIf { it.isNotEmpty() }?.let { entries[parts[0]] = it }
            }
        }
        if (entries[id] == normalized) return
        entries[id] = normalized
        val text = entries.entries.joinToString("\n", postfix = "\n") { "${it.key}\t${it.value}" }
        writeAtomic(file, text)
    }

    @Synchronized
    private fun forgetLanHint(dir: File, id: String) {
        val file = File(dir, LAN_HINT_REGISTRY)
        if (!file.exists()) return
        val remaining = LinkedHashMap<String, String>()
        runCatching { file.readLines() }.getOrDefault(emptyList()).forEach { line ->
            val parts = line.split('\t')
            if (parts.size == 2 && parts[0] != id && validId(parts[0])) {
                cleanLanHint(parts[1]).takeIf { it.isNotEmpty() }?.let { remaining[parts[0]] = it }
            }
        }
        if (remaining.isEmpty()) {
            file.delete()
        } else {
            val text = remaining.entries.joinToString("\n", postfix = "\n") { "${it.key}\t${it.value}" }
            writeAtomic(file, text)
        }
    }

    private fun save(dir: File, peers: List<PairedDesktop>) {
        require(peers.size <= MAX_PEERS)
        val text = peers.joinToString("\n", postfix = if (peers.isEmpty()) "" else "\n") {
            val base = it.id + "\t" + Base64.getUrlEncoder().withoutPadding()
                .encodeToString(it.name.toByteArray(Charsets.UTF_8)) +
                "\t" + (if (it.enabled) "1" else "0")
            if (it.notificationsEnabled && it.clipboardEnabled && it.capturesEnabled) {
                base
            } else {
                base +
                    "\t" + (if (it.notificationsEnabled) "1" else "0") +
                    "\t" + (if (it.clipboardEnabled) "1" else "0") +
                    "\t" + (if (it.capturesEnabled) "1" else "0")
            }
        }
        writeAtomic(File(dir, REGISTRY), text)
    }

    private fun writeAtomic(destination: File, text: String) {
        destination.parentFile?.mkdirs()
        val temp = File(destination.parentFile, destination.name + "." + Thread.currentThread().id + ".tmp")
        temp.writeText(text)
        try {
            Files.move(temp.toPath(), destination.toPath(),
                StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
        } catch (_: AtomicMoveNotSupportedException) {
            Files.move(temp.toPath(), destination.toPath(), StandardCopyOption.REPLACE_EXISTING)
        } finally {
            temp.delete()
        }
    }
}
