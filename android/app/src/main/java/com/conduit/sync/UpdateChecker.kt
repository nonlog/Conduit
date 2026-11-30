package com.conduit.sync

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.conduit.sync.proto.UpdateHint
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileInputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

data class UpdateSnapshot(
    val checking: Boolean = false,
    val currentVersion: String = "",
    val latestVersion: String = "",
    val updateAvailable: Boolean = false,
    val releaseUrl: String = "",
    val sha256: String = "",
    val notes: String = "",
    val source: String = "",
    val error: String = "",
    val checkedAtMs: Long = 0L,
)

object UpdateState {
    var snapshot by mutableStateOf(UpdateSnapshot())
}

/** Strictly on-demand GitHub Releases update checker and peer UPDATE_HINT validator. */
object UpdateChecker {
    const val LATEST_API_URL = "https://api.github.com/repos/nonlog/Conduit/releases/latest"
    const val RELEASES_PREFIX = "https://github.com/nonlog/Conduit/releases/"
    const val DOWNLOAD_PREFIX = "https://github.com/nonlog/Conduit/releases/download/"
    private const val MAX_JSON_BYTES = 512 * 1024
    private const val MAX_SUMS_BYTES = 64 * 1024
    private const val HTTP_TIMEOUT_MS = 15_000

    fun parseSemver(raw: String): Triple<Int, Int, Int>? {
        val cleaned = raw.trim().removePrefix("v").removePrefix("V")
        val core = cleaned.substringBefore("-").substringBefore("+")
        val parts = core.split(".")
        if (parts.size !in 2..3) return null
        val major = parts[0].toIntOrNull() ?: return null
        val minor = parts[1].toIntOrNull() ?: return null
        val patch = parts.getOrNull(2)?.toIntOrNull() ?: 0
        if (major < 0 || minor < 0 || patch < 0) return null
        return Triple(major, minor, patch)
    }

    fun isNewer(current: String, candidate: String): Boolean {
        val curr = parseSemver(current) ?: return false
        val cand = parseSemver(candidate) ?: return false
        if (cand.first != curr.first) return cand.first > curr.first
        if (cand.second != curr.second) return cand.second > curr.second
        return cand.third > curr.third
    }

    fun isValidReleaseUrl(url: String): Boolean {
        val trimmed = url.trim()
        return trimmed.startsWith(RELEASES_PREFIX) && trimmed.length <= 512 && !trimmed.contains("..") && trimmed.none { it.isWhitespace() || it.isISOControl() }
    }

    fun isValidSha256(value: String): Boolean = value.length == 64 && value.all { it in "0123456789abcdefABCDEF" }

    fun parseSha256Sums(text: String): List<Pair<String, String>> {
        val out = mutableListOf<Pair<String, String>>()
        for (raw in text.lineSequence()) {
            val line = raw.trim()
            if (line.isEmpty() || line.startsWith("#")) continue
            val splitAt = line.indexOfFirst { it.isWhitespace() }
            if (splitAt <= 0) continue
            val hash = line.substring(0, splitAt)
            val name = line.substring(splitAt).trim().removePrefix("*")
            if (isValidSha256(hash) && name.isNotEmpty()) out += name to hash.lowercase()
        }
        return out
    }

    fun verifyFileSha256(file: File, expectedHex: String): Result<String> =
        runCatching {
            val expected = expectedHex.trim().lowercase()
            require(isValidSha256(expected)) { "Expected SHA-256 must be 64 hex characters" }
            val digest = MessageDigest.getInstance("SHA-256")
            val buf = ByteArray(64 * 1024)
            FileInputStream(file).use { input ->
                while (true) {
                    val n = input.read(buf)
                    if (n <= 0) break
                    digest.update(buf, 0, n)
                }
            }
            val actual = digest.digest().joinToString("") { "%02x".format(it) }
            require(actual == expected) { "SHA-256 mismatch: expected " + expected + ", got " + actual }
            actual
        }

    internal fun parseGitHubRelease(json: String, currentVersion: String): Result<Pair<UpdateSnapshot, String?>> =
        runCatching {
            val root = JSONObject(json)
            val tagName = root.optString("tag_name", "").trim()
            require(tagName.isNotEmpty()) { "GitHub release missing tag_name" }
            val latest = tagName.removePrefix("v").removePrefix("V")
            val rawUrl = root.optString("html_url", "").trim()
            val releaseUrl = if (isValidReleaseUrl(rawUrl)) rawUrl else RELEASES_PREFIX + "tag/" + tagName
            require(isValidReleaseUrl(releaseUrl)) { "Release URL failed validation" }
            val notes = root.optString("body", "").lineSequence().firstOrNull { it.isNotBlank() }?.trim()?.take(200).orEmpty()
            var apkSha256 = ""
            var sumsUrl: String? = null
            val assets = root.optJSONArray("assets")
            if (assets != null) {
                for (i in 0 until assets.length()) {
                    val asset = assets.optJSONObject(i) ?: continue
                    val name = asset.optString("name", "")
                    val download = asset.optString("browser_download_url", "").trim()
                    val digest = asset.optString("digest", "").trim().removePrefix("sha256:")
                    if (name.endsWith(".apk", ignoreCase = true) && isValidSha256(digest)) apkSha256 = digest.lowercase()
                    if ((name.equals("SHA256SUMS", ignoreCase = true) || name.equals("SHA256SUMS.txt", ignoreCase = true)) && download.startsWith(DOWNLOAD_PREFIX)) {
                        sumsUrl = download
                    }
                }
            }
            UpdateSnapshot(false, currentVersion, latest, isNewer(currentVersion, latest), releaseUrl, apkSha256, notes, "github", "", System.currentTimeMillis()) to sumsUrl
        }

    fun validatePeerHint(currentVersion: String, hint: UpdateHint): UpdateSnapshot? {
        val latest = hint.version.trim().removePrefix("v").removePrefix("V")
        if (parseSemver(latest) == null) return null
        if (!isValidReleaseUrl(hint.releaseUrl)) return null
        val sha = hint.sha256.trim().lowercase()
        if (sha.isNotEmpty() && !isValidSha256(sha)) return null
        if (!isNewer(currentVersion, latest)) return null
        val source = when (hint.sourcePlatform.trim().lowercase()) {
            "windows" -> "peer-windows"
            "android" -> "peer-android"
            else -> "peer"
        }
        return UpdateSnapshot(false, currentVersion, latest, true, hint.releaseUrl.trim(), sha, hint.notes.trim().take(200), source, "", System.currentTimeMillis())
    }

    fun recordPeerHint(currentVersion: String, hint: UpdateHint): UpdateSnapshot? {
        val snap = validatePeerHint(currentVersion, hint) ?: return null
        Handler(Looper.getMainLooper()).post { UpdateState.snapshot = snap }
        return snap
    }

    private fun httpGet(urlString: String, userAgent: String, maxBytes: Int): String {
        val conn = URL(urlString).openConnection() as HttpURLConnection
        conn.connectTimeout = HTTP_TIMEOUT_MS
        conn.readTimeout = HTTP_TIMEOUT_MS
        conn.instanceFollowRedirects = true
        conn.setRequestProperty("Accept", "application/vnd.github+json")
        conn.setRequestProperty("User-Agent", userAgent)
        try {
            val code = conn.responseCode
            if (code !in 200..299) throw IOException("HTTP " + code)
            conn.inputStream.use { stream ->
                val out = ByteArrayOutputStream()
                val buf = ByteArray(8192)
                var total = 0
                while (true) {
                    val n = stream.read(buf)
                    if (n <= 0) break
                    total += n
                    if (total > maxBytes) throw IOException("Response exceeded limit")
                    out.write(buf, 0, n)
                }
                return out.toString(Charsets.UTF_8.name())
            }
        } finally {
            conn.disconnect()
        }
    }

    fun checkGitHubLatest(currentVersion: String, onResult: (UpdateSnapshot) -> Unit = {}) {
        val main = Handler(Looper.getMainLooper())
        main.post { UpdateState.snapshot = UpdateState.snapshot.copy(checking = true, currentVersion = currentVersion, error = "") }
        Thread({
            val ua = "Conduit-Android/" + currentVersion
            val result = runCatching {
                val body = httpGet(LATEST_API_URL, ua, MAX_JSON_BYTES)
                val (parsed, sumsUrl) = parseGitHubRelease(body, currentVersion).getOrThrow()
                if (parsed.sha256.isEmpty() && sumsUrl != null) {
                    val sums = runCatching { httpGet(sumsUrl, ua, MAX_SUMS_BYTES) }.getOrNull()
                    val apkHash = sums?.let(::parseSha256Sums)?.let { list ->
                        list.firstOrNull { it.first.endsWith(".apk", ignoreCase = true) }?.second ?: list.firstOrNull()?.second
                    }.orEmpty()
                    parsed.copy(sha256 = apkHash)
                } else parsed
            }
            val finalSnap = result.getOrElse { err ->
                UpdateSnapshot(false, currentVersion, "", false, "", "", "", "github", err.message?.take(200) ?: "Update check failed", System.currentTimeMillis())
            }
            main.post {
                UpdateState.snapshot = finalSnap
                onResult(finalSnap)
            }
        }, "conduit-update-check").start()
    }
}
