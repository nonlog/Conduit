# protobuf-javalite reaches generated classes reflectively.
-keep class com.conduit.sync.proto.** { *; }

# LSPosed loads this entry point by its literal name from assets/xposed_init.
# It is not referenced by the Android manifest or normal app call graph.
-keep class com.conduit.sync.ClipboardHook** { *; }
# LSPosed reflects on ClipboardAccess.isLsposedActive() inside Conduit's own process
# so Settings and ClipboardAccessibilityService detect that the root hook is active.
-keep class com.conduit.sync.ClipboardAccess { *; }
# The framework supplies this compileOnly API inside system_server.
-dontwarn de.robv.android.xposed.**

# Shizuku / Zygisk-Sui UserService instantiated reflectively in the privileged server process.
-keep class com.conduit.sync.ElevatedGrantUserService { *; }
-keep class com.conduit.sync.SuiShellClipboardMain { *; }
-keep class com.conduit.sync.ClipWireCodec { *; }
-keep class rikka.shizuku.** { *; }
-keep class rikka.sui.** { *; }
-dontwarn rikka.shizuku.**
-dontwarn rikka.sui.**

# Only the three primitives are used; let R8 drop the rest of BouncyCastle.
-dontwarn org.bouncycastle.**

# HiddenApiBypass for Sui/Shizuku framework binder reflection (IClipboard, IOplusHansFreezeManager).
-keep class org.lsposed.hiddenapibypass.** { *; }
-dontwarn org.lsposed.hiddenapibypass.**
