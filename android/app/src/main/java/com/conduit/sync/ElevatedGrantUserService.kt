package com.conduit.sync

import android.os.Binder
import android.os.IBinder
import android.os.Parcel
import android.os.ParcelFileDescriptor
import android.system.Os
import java.io.File
import java.util.concurrent.TimeUnit

/**
 * Minimal Shizuku / Zygisk-Sui UserService executed inside the privileged Sui/Shizuku process
 * strictly on demand (never kept resident). Grants Conduit's AppOps/battery whitelist or installs
 * a SHA-256-verified APK streamed over a Binder file descriptor.
 */
class ElevatedGrantUserService : Binder() {
    companion object {
        const val DESCRIPTOR = "com.conduit.sync.IElevatedGrantService"
        const val TX_GRANT = IBinder.FIRST_CALL_TRANSACTION
        const val TX_DESTROY = IBinder.FIRST_CALL_TRANSACTION + 1
        const val TX_INSTALL_APK = IBinder.FIRST_CALL_TRANSACTION + 2
        const val TX_START_SHELL_CLIPBOARD = IBinder.FIRST_CALL_TRANSACTION + 3
        private const val MAX_APK_BYTES = 512L * 1024L * 1024L
        private const val SHELL_UID = 2000
    }

    override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
        when (code) {
            IBinder.INTERFACE_TRANSACTION -> {
                reply?.writeString(DESCRIPTOR)
                return true
            }
            TX_GRANT -> {
                data.enforceInterface(DESCRIPTOR)
                val pkg = data.readString().orEmpty().trim()
                val (ok, detail) = runGrantCommands(pkg)
                reply?.writeNoException()
                reply?.writeInt(if (ok) 1 else 0)
                reply?.writeString(detail)
                return true
            }
            TX_DESTROY -> {
                data.enforceInterface(DESCRIPTOR)
                reply?.writeNoException()
                kotlin.system.exitProcess(0)
            }
            TX_INSTALL_APK -> {
                data.enforceInterface(DESCRIPTOR)
                val sizeBytes = data.readLong()
                val pfd = data.readFileDescriptor()
                val (ok, detail) = runInstallApk(sizeBytes, pfd)
                reply?.writeNoException()
                reply?.writeInt(if (ok) 1 else 0)
                reply?.writeString(detail)
                return true
            }
            TX_START_SHELL_CLIPBOARD -> {
                data.enforceInterface(DESCRIPTOR)
                val apkPath = data.readString().orEmpty().trim()
                val socketName = data.readString().orEmpty().trim()
                val authToken = data.readString().orEmpty().trim()
                val userId = data.readInt()
                val (ok, detail) = runStartShellClipboard(apkPath, socketName, authToken, userId)
                reply?.writeNoException()
                reply?.writeInt(if (ok) 1 else 0)
                reply?.writeString(detail)
                return true
            }
        }
        return super.onTransact(code, data, reply, flags)
    }

    private fun runInstallApk(sizeBytes: Long, pfd: ParcelFileDescriptor?): Pair<Boolean, String> {
        if (pfd == null) return false to "Missing APK file descriptor"
        if (sizeBytes !in 1L..MAX_APK_BYTES) {
            runCatching { pfd.close() }
            return false to "Invalid APK size: $sizeBytes"
        }
        return runCatching {
            val proc =
                ProcessBuilder("cmd", "package", "install", "-r", "-S", sizeBytes.toString())
                    .redirectErrorStream(true)
                    .start()
            ParcelFileDescriptor.AutoCloseInputStream(pfd).use { src ->
                proc.outputStream.use { dst ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = src.read(buf)
                        if (n <= 0) break
                        dst.write(buf, 0, n)
                    }
                    dst.flush()
                }
            }
            val out = proc.inputStream.bufferedReader().readText().trim()
            val finished = proc.waitFor(90L, TimeUnit.SECONDS)
            if (!finished) {
                proc.destroyForcibly()
                return false to "Package install timed out after 90s"
            }
            val exit = proc.exitValue()
            val ok = exit == 0 && out.contains("Success", ignoreCase = true)
            ok to out.ifBlank { if (ok) "Success" else "exit $exit" }
        }.getOrElse { err ->
            runCatching { pfd.close() }
            false to (err.message ?: "APK install failed")
        }
    }

    private fun runStartShellClipboard(
        apkPath: String,
        socketName: String,
        authToken: String,
        userId: Int,
    ): Pair<Boolean, String> {
        if (apkPath.isEmpty() || !apkPath.endsWith(".apk") || !File(apkPath).isFile) {
            return false to "Invalid Conduit APK path"
        }
        if (socketName.isEmpty() || !socketName.all { it.isLetterOrDigit() || it == '_' }) {
            return false to "Invalid socket name"
        }
        if (authToken.length < 16 || !authToken.all { it.isLetterOrDigit() }) {
            return false to "Invalid auth token"
        }
        if (userId < 0) return false to "Invalid userId"
        return runCatching {
            if (Os.getuid() == 0) {
                Os.setgid(SHELL_UID)
                Os.setuid(SHELL_UID)
            }
            val devNull = File("/dev/null")
            val pb =
                ProcessBuilder(
                    "/system/bin/app_process",
                    "/system/bin",
                    "--nice-name=conduit_clip_shell",
                    "com.conduit.sync.SuiShellClipboardMain",
                    socketName,
                    authToken,
                    userId.toString(),
                )
            pb.environment()["CLASSPATH"] = apkPath
            pb.redirectInput(devNull)
            pb.redirectOutput(devNull)
            pb.redirectError(devNull)
            pb.start()
            true to "Launched uid 2000 clipboard worker"
        }.getOrElse { err ->
            false to (err.message ?: "Failed to launch shell clipboard worker")
        }
    }

    private fun runGrantCommands(pkg: String): Pair<Boolean, String> {
        if (pkg.isEmpty() || !pkg.all { it.isLetterOrDigit() || it == '.' || it == '_' }) {
            return false to "Invalid package name"
        }
        val commands = listOf(
            arrayOf("cmd", "appops", "set", pkg, "RECEIVE_SENSITIVE_NOTIFICATIONS", "allow"),
            arrayOf("cmd", "appops", "set", pkg, "READ_CLIPBOARD", "allow"),
            arrayOf("cmd", "appops", "set", pkg, "WRITE_CLIPBOARD", "allow"),
            arrayOf("dumpsys", "deviceidle", "whitelist", "+$pkg"),
        )
        val optionalCommands = listOf(
            arrayOf("cmd", "appops", "set", pkg, "RUN_ANY_IN_BACKGROUND", "allow"),
            arrayOf("cmd", "appops", "set", pkg, "RUN_IN_BACKGROUND", "allow"),
        )
        for (cmd in optionalCommands) {
            runCatching {
                val p = ProcessBuilder(*cmd).redirectErrorStream(true).start()
                p.waitFor()
            }
        }
        val errors = mutableListOf<String>()
        var succeeded = 0
        for (cmd in commands) {
            val res = runCatching {
                val proc = ProcessBuilder(*cmd).redirectErrorStream(true).start()
                val out = proc.inputStream.bufferedReader().readText().trim()
                val exit = proc.waitFor()
                exit to out
            }.getOrElse { -1 to (it.message ?: "exec error") }
            if (res.first == 0) {
                succeeded++
            } else {
                errors.add("${cmd.joinToString(" ")}: ${res.second.ifBlank { "exit ${res.first}" }}")
            }
        }
        return (succeeded > 0) to if (errors.isEmpty()) "Granted all enhanced permissions" else errors.joinToString("; ")
    }
}
