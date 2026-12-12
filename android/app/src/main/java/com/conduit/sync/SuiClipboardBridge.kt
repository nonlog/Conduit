package com.conduit.sync

import android.content.ClipData
import android.content.Context
import android.content.pm.PackageManager
import android.os.Binder
import android.os.IBinder
import android.os.Parcel
import android.os.Process
import android.util.Log
import rikka.shizuku.Shizuku
import rikka.shizuku.ShizukuBinderWrapper
import rikka.shizuku.SystemServiceHelper
import java.lang.reflect.Method
import java.util.concurrent.Executors

/**
 * Background clipboard observer and reader backed by Zygisk-Sui / Shizuku.
 *
 * On Android 10-17, `READ_CLIPBOARD_IN_BACKGROUND` is a signature|privileged permission rather
 * than a user-grantable AppOp. When the user grants Conduit permission in Zygisk-Sui (uid 0)
 * or Shizuku (uid 2000), transactions sent through [ShizukuBinderWrapper] to the system
 * `clipboard` service execute with shell/root identity and can both observe and read
 * background clipboard changes directly without Accessibility or LSPosed.
 */
internal object SuiClipboardBridge {
    private const val TAG = "conduit.clip.sui"
    private const val LISTENER_DESCRIPTOR = "android.content.IOnPrimaryClipChangedListener"
    private const val DEFAULT_DEVICE_ID = 0

    private val lock = Any()
    private val io =
        Executors.newSingleThreadExecutor { r ->
            Thread(r, "conduit-sui-clip").apply { isDaemon = true }
        }

    private var activeClipboardProxy: Any? = null
    private var activeListenerProxy: Any? = null
    private var activeCallingPackage: String? = null

    private fun currentUserId(): Int = Process.myUid() / 100_000

    private fun candidatePackages(context: Context): List<String> {
        val ordered = mutableListOf<String>()
        activeCallingPackage?.let { ordered.add(it) }
        val suiUid = runCatching { Shizuku.getUid() }.getOrDefault(-1)
        if (suiUid == 0) {
            ordered.add("root")
            ordered.add("android")
        }
        ordered.add("com.android.shell")
        ordered.add("android")
        ordered.add("root")
        ordered.add(context.packageName)
        return ordered.distinct()
    }

    private fun obtainClipboardProxy(context: Context): Any? {
        if (!ElevatedMode.hasSuiOrShizukuPermission(context)) return null
        SuiHiddenApi.ensureExempted()
        val raw = runCatching { SystemServiceHelper.getSystemService("clipboard") }.getOrNull() ?: return null
        val wrapped = ShizukuBinderWrapper(raw)
        val stub = Class.forName("android.content.IClipboard\$Stub")
        val asInterface = stub.getMethod("asInterface", IBinder::class.java)
        return asInterface.invoke(null, wrapped)
    }

    private fun invokeGetPrimaryClip(proxy: Any, pkg: String, userId: Int): ClipData? {
        val sorted = proxy.javaClass.methods.filter { it.name == "getPrimaryClip" }.sortedByDescending { it.parameterTypes.size }
        var lastErr: Throwable? = null
        for (m in sorted) {
            val args = buildClipArgs(m, null, pkg, userId) ?: continue
            try {
                return m.invoke(proxy, *args) as? ClipData
            } catch (err: Throwable) {
                lastErr = err.cause ?: err
            }
        }
        if (lastErr != null) throw lastErr
        return null
    }

    private fun invokeListenerMethod(proxy: Any, methodName: String, listenerProxy: Any, pkg: String, userId: Int): Boolean {
        val sorted = proxy.javaClass.methods.filter { it.name == methodName }.sortedByDescending { it.parameterTypes.size }
        var lastErr: Throwable? = null
        for (m in sorted) {
            val args = buildClipArgs(m, listenerProxy, pkg, userId) ?: continue
            try {
                m.invoke(proxy, *args)
                return true
            } catch (err: Throwable) {
                lastErr = err.cause ?: err
            }
        }
        if (lastErr != null) throw lastErr
        return false
    }

    private fun buildClipArgs(method: Method, listenerProxy: Any?, pkg: String, userId: Int): Array<Any?>? {
        val params = method.parameterTypes
        val args = arrayOfNulls<Any>(params.size)
        var idx = 0
        if (listenerProxy != null) {
            if (params.isEmpty()) return null
            args[0] = listenerProxy
            idx = 1
        }
        var stringIndex = 0
        var intIndex = 0
        while (idx < params.size) {
            val t = params[idx]
            when {
                t == String::class.java -> {
                    args[idx] = if (stringIndex == 0) pkg else null
                    stringIndex++
                }
                t == Int::class.javaPrimitiveType || t == Int::class.java -> {
                    args[idx] = if (intIndex == 0) userId else DEFAULT_DEVICE_ID
                    intIndex++
                }
                else -> return null
            }
            idx++
        }
        return args
    }

    fun readPrimaryClip(context: Context): ClipData? {
        val appCtx = context.applicationContext
        ElevatedMode.ensureSuiInitialized(appCtx)
        val proxy = synchronized(lock) { activeClipboardProxy } ?: runCatching { obtainClipboardProxy(context) }.getOrNull() ?: return null
        val userId = currentUserId()
        for (pkg in candidatePackages(appCtx)) {
            val attempt = runCatching { invokeGetPrimaryClip(proxy, pkg, userId) }
            if (attempt.isSuccess) {
                activeCallingPackage = pkg
                return attempt.getOrNull()
            }
        }
        return null
    }

    fun startListening(context: Context, onChanged: (ClipData?) -> Unit): Boolean {
        val appCtx = context.applicationContext
        ElevatedMode.ensureSuiInitialized(appCtx)
        synchronized(lock) {
            if (activeListenerProxy != null) return true
            val proxy = runCatching { obtainClipboardProxy(context) }.getOrNull() ?: return false
            val localBinder =
                object : Binder() {
                    override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
                        return when (code) {
                            IBinder.INTERFACE_TRANSACTION -> {
                                reply?.writeString(LISTENER_DESCRIPTOR)
                                true
                            }
                            IBinder.FIRST_CALL_TRANSACTION -> {
                                runCatching { data.enforceInterface(LISTENER_DESCRIPTOR) }
                                io.execute {
                                    val clip = runCatching { readPrimaryClip(appCtx) }.getOrNull()
                                    onChanged(clip)
                                }
                                true
                            }
                            else -> super.onTransact(code, data, reply, flags)
                        }
                    }
                }
            val listenerStub = runCatching { Class.forName("android.content.IOnPrimaryClipChangedListener\$Stub") }.getOrNull() ?: return false
            val listenerProxy =
                runCatching { listenerStub.getMethod("asInterface", IBinder::class.java).invoke(null, localBinder) }
                    .getOrNull() ?: return false
            val userId = currentUserId()
            for (pkg in candidatePackages(appCtx)) {
                val ok =
                    runCatching {
                        invokeListenerMethod(proxy, "addPrimaryClipChangedListener", listenerProxy, pkg, userId)
                    }.onFailure { err ->
                        Log.w(TAG, "addPrimaryClipChangedListener failed for pkg=$pkg: ${(err.cause ?: err).message}")
                    }.getOrDefault(false)
                if (ok) {
                    activeClipboardProxy = proxy
                    activeListenerProxy = listenerProxy
                    activeCallingPackage = pkg
                    Log.i(TAG, "Sui/Shizuku background clipboard listener active (pkg=$pkg, userId=$userId)")
                    return true
                }
            }
            Log.w(TAG, "Could not register Sui/Shizuku clipboard listener")
            return false
        }
    }

    fun stopListening() {
        synchronized(lock) {
            val proxy = activeClipboardProxy
            val listener = activeListenerProxy
            val pkg = activeCallingPackage ?: "com.android.shell"
            activeClipboardProxy = null
            activeListenerProxy = null
            if (proxy != null && listener != null) {
                val userId = currentUserId()
                runCatching {
                    invokeListenerMethod(proxy, "removePrimaryClipChangedListener", listener, pkg, userId)
                }
                Log.i(TAG, "Sui/Shizuku background clipboard listener stopped")
            }
        }
    }
}
