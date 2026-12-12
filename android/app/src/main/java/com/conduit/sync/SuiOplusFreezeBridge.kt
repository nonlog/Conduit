package com.conduit.sync

import android.content.Context
import android.os.Binder
import android.os.IBinder
import android.os.Parcel
import android.os.Process
import android.util.Log
import rikka.shizuku.ShizukuBinderWrapper
import rikka.shizuku.SystemServiceHelper

/**
 * Connection-scoped ColorOS / OPlus Hans freeze protection over Zygisk-Sui / Shizuku.
 *
 * Replaces the system_server LSPosed `OplusConnectionProtection` hook without requiring a reboot:
 * while an authenticated desktop is linked, holds a zero-wakelock `oplus_freeze` lease for
 * Conduit's UID via [ShizukuBinderWrapper] and cancels it cleanly on disconnect.
 *
 * Gracefully no-ops on non-OPlus / stock Android devices where `oplus_freeze` is absent.
 */
internal object SuiOplusFreezeBridge {
    private const val TAG = "conduit.freeze.sui"
    private const val LEASE_REASON = "conduit-authenticated-desktop"

    private val lock = Any()
    private var activeService: Any? = null
    private var activeUid: Int = -1
    private var unsupportedOnDevice: Boolean = false

    fun acquire(context: Context): Boolean {
        val appCtx = context.applicationContext
        synchronized(lock) {
            if (activeService != null) return true
            if (unsupportedOnDevice) return false
            if (!ElevatedMode.hasSuiOrShizukuPermission(appCtx)) return false

            SuiHiddenApi.ensureExempted()
            val raw = runCatching { SystemServiceHelper.getSystemService("oplus_freeze") }.getOrNull()
            if (raw == null) {
                unsupportedOnDevice = true
                return false
            }

            val uid = Process.myUid()
            return runCatching {
                val loader = appCtx.classLoader
                val serviceType = loader.loadClass("com.oplus.app.IOplusHansFreezeManager")
                val serviceStub = loader.loadClass("com.oplus.app.IOplusHansFreezeManager\$Stub")
                val callbackType = loader.loadClass("com.oplus.app.IOplusProtectConnection")
                val callbackStub = loader.loadClass("com.oplus.app.IOplusProtectConnection\$Stub")
                val descriptor = callbackType.getField("DESCRIPTOR").get(null) as String

                fun txCode(name: String): Int =
                    callbackStub.getDeclaredField("TRANSACTION_$name").apply { isAccessible = true }.getInt(null)

                val txSuccess = txCode("onSuccess")
                val txError = txCode("onError")
                val txTimeout = txCode("onTimeout")

                val callbackBinder =
                    object : Binder() {
                        override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
                            if (code == IBinder.INTERFACE_TRANSACTION) {
                                reply?.writeString(descriptor)
                                return true
                            }
                            if (code != txSuccess && code != txError && code != txTimeout) {
                                return super.onTransact(code, data, reply, flags)
                            }
                            data.enforceInterface(descriptor)
                            when (code) {
                                txError -> Log.w(TAG, "OPlus freeze protection rejected: ${data.readInt()}")
                                txTimeout -> Log.w(TAG, "OPlus freeze protection expired")
                            }
                            reply?.writeNoException()
                            return true
                        }
                    }

                val callbackProxy =
                    callbackStub.getMethod("asInterface", IBinder::class.java).invoke(null, callbackBinder)
                val wrapped = ShizukuBinderWrapper(raw)
                val service =
                    requireNotNull(serviceStub.getMethod("asInterface", IBinder::class.java).invoke(null, wrapped))

                val request =
                    serviceType.getMethod(
                        "requestFrozenDelay",
                        Int::class.javaPrimitiveType,
                        String::class.java,
                        Long::class.javaPrimitiveType,
                        String::class.java,
                        callbackType,
                    )
                val query = serviceType.getMethod("getFrozenDelayTime", Int::class.javaPrimitiveType)
                val cancel = serviceType.getMethod("cancelFrozenDelay", Int::class.javaPrimitiveType)

                try {
                    request.invoke(service, uid, appCtx.packageName, 0L, LEASE_REASON, callbackProxy)
                    val delay = (query.invoke(service, uid) as? Number)?.toLong() ?: 0L
                    if (delay <= 0L) {
                        runCatching { cancel.invoke(service, uid) }
                        Log.w(TAG, "OPlus freeze lease not granted via Sui/Shizuku (delay=$delay)")
                        return false
                    }
                    activeService = service
                    activeUid = uid
                    Log.i(TAG, "OPlus Hans freeze protection acquired via Sui/Shizuku (uid=$uid, delay=$delay)")
                    true
                } catch (err: Throwable) {
                    runCatching { cancel.invoke(service, uid) }
                    throw err
                }
            }.onFailure { err ->
                val cause = err.cause ?: err
                Log.w(TAG, "OPlus freeze protection via Sui/Shizuku unavailable: ${cause.javaClass.simpleName}: ${cause.message}")
            }.getOrDefault(false)
        }
    }

    fun release() {
        synchronized(lock) {
            val service = activeService ?: return
            val uid = activeUid
            activeService = null
            activeUid = -1
            if (uid >= 0) {
                runCatching {
                    val cancel = service.javaClass.getMethod("cancelFrozenDelay", Int::class.javaPrimitiveType)
                    cancel.invoke(service, uid)
                    Log.i(TAG, "OPlus Hans freeze protection released via Sui/Shizuku (uid=$uid)")
                }.onFailure { err ->
                    Log.w(TAG, "Failed to release OPlus freeze protection: ${(err.cause ?: err).message}")
                }
            }
        }
    }
}
