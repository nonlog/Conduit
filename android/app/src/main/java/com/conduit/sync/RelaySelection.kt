package com.conduit.sync

import android.util.Log
import java.io.File

private const val RELAY_TAG = "conduit.relay"
private const val RELAYS_FILE = "relays.txt"
private const val QUALITY_FILE = "relay-quality.txt"
private const val COOLDOWN_MS = 30L * 60L * 1000L

data class RelayEndpoint(
    val id: String,
    val host: String,
    val port: Int,
    val fallbackIpv4: String? = null,
)

/**
 * User/runtime relay inventory. It is intentionally a tiny app-private text file rather than a
 * service or discovery protocol: reading it happens only when SyncService starts and costs no idle
 * work. The production default is the deployed US / WA / TYO / JP fleet under stable Conduit-
 * specific DNS aliases. Built-in defaults intentionally do not embed origin IP addresses;
 * Android chooses one candidate at a time and learns only from real connection/transfer events.
 */
object RelayCatalog {
    val defaults: List<RelayEndpoint> = emptyList()

    fun load(dir: File): List<RelayEndpoint> {
        val file = File(dir, RELAYS_FILE)
        val parsed = runCatching {
            file.takeIf(File::isFile)?.readLines().orEmpty()
                .mapNotNull(::parse)
                .distinctBy(RelayEndpoint::id)
        }.onFailure { Log.w(RELAY_TAG, "could not read relay inventory", it) }
            .getOrDefault(emptyList())
        return if (parsed.isEmpty()) defaults else parsed
    }

    internal fun isLegacyDefault(endpoints: List<RelayEndpoint>): Boolean = false

    fun save(dir: File, endpoints: List<RelayEndpoint>) {
        runCatching {
            val file = File(dir, RELAYS_FILE)
            if (endpoints.isEmpty()) {
                file.delete()
                return
            }
            val body = endpoints.joinToString("\n") { ep ->
                if (ep.fallbackIpv4.isNullOrBlank()) {
                    "${ep.id}|${ep.host}|${ep.port}"
                } else {
                    "${ep.id}|${ep.host}|${ep.port}|${ep.fallbackIpv4}"
                }
            } + "\n"
            val tmp = File(dir, "$RELAYS_FILE.tmp")
            tmp.writeText(body)
            if (!tmp.renameTo(file)) {
                file.writeText(body)
                tmp.delete()
            }
        }.onFailure { Log.w(RELAY_TAG, "could not persist relay inventory", it) }
    }

    fun formatForEdit(endpoints: List<RelayEndpoint>): String =
        endpoints.joinToString("\n") { ep ->
            if (':' in ep.host) "[${ep.host}]:${ep.port}" else "${ep.host}:${ep.port}"
        }

    fun parseEndpoints(
        rawList: List<String>,
        existing: List<RelayEndpoint> = emptyList(),
    ): List<RelayEndpoint> {
        val fallbackByKey = existing.associateBy(
            { it.host.lowercase() to it.port },
            { it.fallbackIpv4 },
        )
        val seenHostPort = LinkedHashSet<Pair<String, Int>>()
        val usedIds = HashSet<String>()
        val result = ArrayList<RelayEndpoint>()
        for (raw in rawList) {
            val parsed = parse(raw) ?: continue
            val key = parsed.host.lowercase() to parsed.port
            if (!seenHostPort.add(key)) continue
            var candidateId = parsed.id
            if (!usedIds.add(candidateId)) {
                var n = 2
                while (!usedIds.add("$candidateId-$n")) n++
                candidateId = "$candidateId-$n"
            }
            val fallback = parsed.fallbackIpv4 ?: fallbackByKey[key]
            result.add(parsed.copy(id = candidateId, fallbackIpv4 = fallback))
            if (result.size >= 16) break
        }
        return result
    }

    fun parseTextList(
        text: String,
        existing: List<RelayEndpoint> = emptyList(),
    ): List<RelayEndpoint> {
        val tokens = text.lineSequence()
            .map { it.substringBefore('#') }
            .flatMap { line -> line.split(';', ',').asSequence() }
            .map(String::trim)
            .filter(String::isNotEmpty)
            .toList()
        return parseEndpoints(tokens, existing)
    }

    fun parseHostPort(raw: String): RelayEndpoint? {
        var clean = raw.substringBefore('#').trim()
        if (clean.isEmpty()) return null
        if (clean.startsWith("tcp://", ignoreCase = true)) clean = clean.substring(6)
        else if (clean.startsWith("relay://", ignoreCase = true)) clean = clean.substring(8)
        val host: String
        val portStr: String
        if (clean.startsWith('[')) {
            val close = clean.indexOf(']')
            if (close <= 1 || close + 2 >= clean.length || clean[close + 1] != ':') return null
            host = clean.substring(1, close).trim()
            portStr = clean.substring(close + 2).trim()
        } else {
            val colon = clean.lastIndexOf(':')
            if (colon <= 0 || colon != clean.indexOf(':')) return null
            host = clean.substring(0, colon).trim()
            portStr = clean.substring(colon + 1).trim()
        }
        val port = portStr.toIntOrNull() ?: return null
        if (host.isEmpty() || host.length > 253 || port !in 1..65535) return null
        if (host.any { it.isWhitespace() || it == '|' || it == '#' || it == '/' || it.code < 32 }) return null
        return RelayEndpoint(deriveId(host), host, port, null)
    }

    private fun deriveId(host: String): String {
        val lower = host.lowercase()
        val isLiteralIp = ':' in lower || lower.all { it.isDigit() || it == '.' }
        val raw = if (isLiteralIp) {
            lower
        } else {
            val firstLabel = lower.substringBefore('.')
            when {
                firstLabel.startsWith("conduit-") && firstLabel.length > 8 -> firstLabel.removePrefix("conduit-")
                firstLabel.startsWith("relay-") && firstLabel.length > 6 -> firstLabel.removePrefix("relay-")
                else -> firstLabel
            }
        }
        val sanitized = buildString {
            for (ch in raw) {
                if (ch.isLetterOrDigit() || ch == '-') append(ch)
                else if (isNotEmpty() && last() != '-') append('-')
            }
        }.trim('-').take(24)
        return sanitized.ifEmpty { "relay" }
    }

    internal fun parse(line: String): RelayEndpoint? {
        val clean = line.substringBefore('#').trim()
        if (clean.isEmpty()) return null
        if ('|' !in clean) return parseHostPort(clean)
        val fields = clean.split('|').map(String::trim)
        if (fields.size !in 3..4) return null
        val id = fields[0]
        val host = fields[1]
        val port = fields[2].toIntOrNull() ?: return null
        if (id.isEmpty() || host.isEmpty() || port !in 1..65535) return null
        return RelayEndpoint(id, host, port, fields.getOrNull(3)?.takeIf(String::isNotEmpty))
    }
}

internal data class RelayQuality(
    var successes: Int = 0,
    var dialFailures: Int = 0,
    var unstableSessions: Int = 0,
    var failureStreak: Int = 0,
    var cooldownUntilMs: Long = 0,
    var lastSuccessMs: Long = 0,
    var goodputBps: Double = 0.0,
    var sessionUpMs: Double = 0.0,
)

/**
 * Passive relay quality memory. There is no timer and no probe method by design.
 *
 * The only writers are events Conduit already had to process: a real handshake succeeds/fails, a
 * live session dies unexpectedly, or real image/file bytes finish moving. That preserves the
 * product's idle-cost rule while still learning that a low-latency but lossy relay is bad.
 */
class RelayQualityStore(private val dir: File) {
    private val quality = mutableMapOf<String, RelayQuality>()

    init {
        load()
    }

    @Synchronized
    fun candidates(networkClass: String, endpoints: List<RelayEndpoint>, nowMs: Long): List<RelayEndpoint> {
        if (endpoints.size <= 1) return endpoints
        val indexed = endpoints.withIndex().toList()
        val available = indexed.filter { (_, endpoint) ->
            record(networkClass, endpoint.id).cooldownUntilMs <= nowMs
        }
        val pool = available.ifEmpty { indexed }
        return pool.sortedWith(
            compareBy<IndexedValue<RelayEndpoint>>(
                { record(networkClass, it.value.id).failureStreak },
                { -record(networkClass, it.value.id).lastSuccessMs },
                { -record(networkClass, it.value.id).goodputBps },
                { record(networkClass, it.value.id).unstableSessions },
                { record(networkClass, it.value.id).sessionUpMs.takeIf { ms -> ms > 0.0 } ?: Double.MAX_VALUE },
                { it.index },
            ),
        ).map { it.value }
    }

    @Synchronized
    fun connected(
        networkClass: String,
        endpoint: RelayEndpoint,
        nowMs: Long,
        observedSessionUpMs: Long = 0L,
    ) {
        record(networkClass, endpoint.id).apply {
            successes++
            failureStreak = 0
            cooldownUntilMs = 0
            lastSuccessMs = nowMs
            if (observedSessionUpMs > 0L) {
                val observed = observedSessionUpMs.toDouble()
                sessionUpMs = if (sessionUpMs <= 0.0) observed else sessionUpMs * 0.75 + observed * 0.25
            }
        }
        save()
    }

    @Synchronized
    fun dialFailed(networkClass: String, endpoint: RelayEndpoint, nowMs: Long) {
        record(networkClass, endpoint.id).apply {
            dialFailures++
            failureStreak++
            if (failureStreak >= 2) cooldownUntilMs = nowMs + COOLDOWN_MS
        }
        save()
    }

    @Synchronized
    fun unstable(networkClass: String, endpoint: RelayEndpoint) {
        record(networkClass, endpoint.id).apply {
            unstableSessions++
            failureStreak = failureStreak.coerceAtLeast(1)
        }
        save()
    }

    @Synchronized
    fun goodput(networkClass: String, endpoint: RelayEndpoint, bytes: Long, elapsedMs: Long) {
        if (bytes <= 0L || elapsedMs <= 0L) return
        val observed = bytes.toDouble() * 1000.0 / elapsedMs.toDouble()
        record(networkClass, endpoint.id).apply {
            // A deliberately slow EWMA. One fast screenshot must not erase hours of bad routing.
            goodputBps = if (goodputBps <= 0.0) observed else goodputBps * 0.75 + observed * 0.25
        }
        save()
    }

    @Synchronized
    internal fun snapshot(networkClass: String, endpoint: RelayEndpoint): RelayQuality =
        record(networkClass, endpoint.id).copy()

    private fun key(networkClass: String, id: String) = "$networkClass\t$id"

    private fun record(networkClass: String, id: String): RelayQuality =
        quality.getOrPut(key(networkClass, id)) { RelayQuality() }

    private fun load() {
        runCatching {
            File(dir, QUALITY_FILE).takeIf(File::isFile)?.forEachLine { line ->
                val f = line.split('\t')
                if (f.size !in 10..11) return@forEachLine
                quality[key(f[0], f[1])] = RelayQuality(
                    successes = f[2].toIntOrNull() ?: return@forEachLine,
                    dialFailures = f[3].toIntOrNull() ?: return@forEachLine,
                    unstableSessions = f[4].toIntOrNull() ?: return@forEachLine,
                    failureStreak = f[5].toIntOrNull() ?: return@forEachLine,
                    cooldownUntilMs = f[6].toLongOrNull() ?: return@forEachLine,
                    lastSuccessMs = f[7].toLongOrNull() ?: return@forEachLine,
                    goodputBps = f[8].toDoubleOrNull() ?: return@forEachLine,
                    sessionUpMs = if (f.size == 11) f[9].toDoubleOrNull() ?: return@forEachLine else 0.0,
                )
            }
        }.onFailure { Log.w(RELAY_TAG, "could not read relay quality", it) }
    }

    private fun save() {
        runCatching {
            val body = quality.entries.joinToString("\n") { (key, q) ->
                val (networkClass, id) = key.split('\t', limit = 2)
                listOf(
                    networkClass,
                    id,
                    q.successes,
                    q.dialFailures,
                    q.unstableSessions,
                    q.failureStreak,
                    q.cooldownUntilMs,
                    q.lastSuccessMs,
                    q.goodputBps,
                    q.sessionUpMs,
                    "v2",
                ).joinToString("\t")
            }
            File(dir, QUALITY_FILE).writeText(if (body.isEmpty()) "" else "$body\n")
        }.onFailure { Log.w(RELAY_TAG, "could not persist relay quality", it) }
    }
}
