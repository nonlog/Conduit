package com.conduit.sync

import android.os.Build
import android.util.Log
import org.lsposed.hiddenapibypass.HiddenApiBypass
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Lifts Android P+ hidden-API reflection restrictions once per process so Sui / Shizuku
 * binder bridges can reflect on framework AIDL stubs (`IClipboard`, `IOplusHansFreezeManager`)
 * without needing an LSPosed hook in `system_server`.
 */
internal object SuiHiddenApi {
    private const val TAG = "conduit.sui.hidden"
    private val exempted = AtomicBoolean(false)

    fun ensureExempted() {
        if (exempted.get()) return
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P) {
            exempted.set(true)
            return
        }
        val ok =
            runCatching {
                HiddenApiBypass.addHiddenApiExemptions("")
            }.onFailure { err ->
                Log.w(TAG, "HiddenApiBypass failed: ${err.message}")
            }.getOrDefault(false)
        if (ok) {
            exempted.set(true)
            Log.i(TAG, "Hidden API exemptions applied for Sui/Shizuku bridges")
        }
    }
}
