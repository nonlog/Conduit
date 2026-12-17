package com.conduit.sync

import org.junit.Assert.assertEquals
import org.junit.Test
import java.nio.file.Files
import java.util.Locale

class ConduitL10nTest {
    @Test
    fun resolvesSystemAndExplicitLanguages() {
        assertEquals(ConduitLang.En, resolveConduitLang("en", Locale.SIMPLIFIED_CHINESE))
        assertEquals(ConduitLang.Zh, resolveConduitLang("zh", Locale.US))
        assertEquals(ConduitLang.Zh, resolveConduitLang("system", Locale.SIMPLIFIED_CHINESE))
        assertEquals(ConduitLang.En, resolveConduitLang("system", Locale.US))
    }

    @Test
    fun translatesStaticAndDynamicStringsForChineseOnly() {
        assertEquals("Relay servers", tr(ConduitLang.En, "Relay servers"))
        assertEquals("中继服务器", tr(ConduitLang.Zh, "Relay servers"))
        assertEquals("通过 Conduit 发送", tr(ConduitLang.Zh, "Send with Conduit"))
        assertEquals("电脑 · 局域网", tr(ConduitLang.Zh, "Computer · LAN"))
        assertEquals("手机 · 经由 Studio-PC", tr(ConduitLang.Zh, "Phone · via Studio-PC"))
        assertEquals("正在发送文件到 Studio-PC", tr(ConduitLang.Zh, "Sending file to Studio-PC"))
        assertEquals("已发送链接到 Studio-PC", tr(ConduitLang.Zh, "Sent link to Studio-PC"))
        assertEquals("已发送文本到 Studio-PC", tr(ConduitLang.Zh, "Sent text to Studio-PC"))
        assertEquals("已加入离线队列（文本 → Studio-PC）", tr(ConduitLang.Zh, "Queued text for Studio-PC"))
        assertEquals("已加入离线队列（3 个文件 → Studio-PC）", tr(ConduitLang.Zh, "Queued 3 files for Studio-PC"))
        assertEquals("3 个文件", tr(ConduitLang.Zh, "3 files"))
    }

    @Test
    fun settingsPersistsLanguagePreference() {
        val dir = Files.createTempDirectory("conduit-lang-test").toFile()
        try {
            Settings.loadFromDirForTest(dir)
            assertEquals("system", Settings.language)
            Settings.language = "zh"
            Settings.loadFromDirForTest(dir)
            assertEquals("zh", Settings.language)
            Settings.language = "invalid-value"
            assertEquals("system", Settings.language)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun translatesPhoneDirectRouteAndPairingLabels() {
        assertEquals("手机 · 局域网", tr(ConduitLang.Zh, "Phone · LAN"))
        assertEquals("手机 · 直连", tr(ConduitLang.Zh, "Phone · Direct"))
        assertEquals("配对另一台手机", tr(ConduitLang.Zh, "Pair another phone"))
        assertEquals("直接配对手机", tr(ConduitLang.Zh, "Pair phone directly"))
    }
}
