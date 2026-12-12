package com.conduit.sync

import android.os.Binder
import android.os.IBinder
import android.os.Parcel

/**
 * Minimal Shizuku / Zygisk-Sui UserService executed inside the privileged Sui/Shizuku process
 * only on explicit user tap. Grants Conduit's AppOps and battery whitelist without needing a PC.
 */
class ElevatedGrantUserService : Binder() {
    companion object {
        const val DESCRIPTOR = "com.conduit.sync.IElevatedGrantService"
        const val TX_GRANT = IBinder.FIRST_CALL_TRANSACTION
        const val TX_DESTROY = IBinder.FIRST_CALL_TRANSACTION + 1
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
        }
        return super.onTransact(code, data, reply, flags)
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
