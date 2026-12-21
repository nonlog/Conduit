# Conduit

[English](README.md) | 简体中文

**一款轻量、端到端加密的 Android ↔ Windows 互联工具**，专注于剪贴板同步、通知镜像、文件传输、多设备中转与截图/照片推送——在后台保持极低开销，长时间运行也不拖慢手机。

---

## 为什么做 Conduit？

Windows 自带的「手机连接（Phone Link）」功能齐全，但底层传输存在严重的线程与内存泄漏问题，用久了会让手机明显发热、卡顿、耗电。

Conduit 选择了一条克制的路线：把每天高频使用的互联能力做到稳定、可靠、无感，并把**后台轻量**作为第一优先级：

- **Android 端近乎零待机开销** — 不轮询、不定时扫描网络、不持有长时唤醒锁，网络切换时不反复重建会话。
- **Windows 端原生轻量常驻** — 常驻的 Rust 后台守护进程（`conduit-daemon`）+ 极轻量的原生 Win32 + Direct2D 桌面界面（`conduit-desktop`），支持可控透明度的亚克力（Acrylic）、云母（Mica）与纯色背景材质，瞬时冷启动且内存与线程数长期受控。
- **简洁可控的连接生命周期** — 同局域网（含 Tailscale 与跨网段局域网）或 USB 优先直连，离网自动切换端到端加密盲转中继，不引入 ICE / STUN / TURN 等复杂且易泄漏的组件。

---

## 核心功能

- **双向剪贴板同步与桌面历史记录** — 手机与手机、手机与电脑间自动同步文字、图片、截屏及资源管理器复制的文件（`Ctrl+C`），桌面端内置可搜索的剪贴板历史页面。
- **手机通知 → Windows 原生通知** — 将 Android 通知镜像为 Windows 原生 Toast，支持通知更新、消除同步、快捷操作按钮、直接回复、按应用屏蔽以及验证码自动复制。
- **双向文件传输与 M3E 分享菜单** — 手机端通过系统分享菜单发送（单目标零界面极速直发；多台电脑或多部手机时弹出 Material 3 Expressive 底部目标选择器），电脑端支持资源管理器右键按设备发送子菜单及 Windows 系统「共享」目标。
- **手机间直连 Mesh 与多电脑同步** — 两部 Android 手机可直接扫码或输入 6 位配对码直连，通过局域网、Tailscale 或中继直接同步剪贴板、截屏、文件与链接，无需电脑在线；同时完整保留多电脑支持与电脑中转回退。
- **照片与截图即时同步** — 手机新拍的照片和截屏会自动推送到 Windows 通知（可选一键调用系统「截图工具」继续标注或复制），截屏也可直接同步到另一部已配对手机的剪贴板。
- **网页链接互传** — 在手机与电脑之间一键推送并打开网页。
- **端到端加密传输与自建中继** — 优先走局域网 mDNS（`TCP 41112`）、Tailscale / 跨网段局域网或 USB 直连，离网自动切换无状态盲转中继（`TCP 41113`）。全程采用 Noise 协议（`Noise_XX_25519_ChaChaPoly_BLAKE2s`）端到端加密，中继无法读取任何明文。在 Windows 设置中填写自建中继后，会自动同步到已配对的 Android 手机（详见 [自建中继部署与使用指南](docs/relay-deployment.zh-CN.md)）。
- **中英双语界面（跟随系统 / 手动切换）** — Windows 与 Android 均默认跟随系统语言，并可在设置中随时在 English 与简体中文之间即时切换。
- **按需启用的扩展能力与自动化** — 核心同步默认保持极简，同时按需提供互联工作台扩展、APK 校验安装以及 Windows 端本地 stdio MCP 服务。

---

## 快速开始

### 系统要求

- **Android：** Android 10 及以上（API 29+）
- **Windows：** Windows 10 / 11（64 位）

### 1. 安装 Windows 端

前往 [GitHub Releases](https://github.com/nonlog/Conduit/releases/latest) 下载最新的 Windows 压缩包解压运行，或通过 [Scoop](https://scoop.sh) 从 [`nonlog/scoop-www`](https://github.com/nonlog/scoop-www) 仓库安装：

```powershell
scoop bucket add www https://github.com/nonlog/scoop-www
scoop install www/conduit
```

### 2. 安装 Android 端

前往 [GitHub Releases](https://github.com/nonlog/Conduit/releases/latest) 下载并安装签名版 APK。

### 3. 配对设备

1. 在 Windows 和 Android 上分别打开 **Conduit**。
2. 在 Windows 端点击配对，界面会显示 6 位配对码和二维码。
3. 在 Android 端扫码或输入 6 位配对码，核对双端显示的安全指纹一致后即可完成配对。

### 4. 开启 Android 后台剪贴板同步

Android 10+ 限制后台应用读取剪贴板，Conduit 为不同环境均提供事件驱动的零轮询方案：

- **未 Root 设备（强烈推荐 — Shizuku）：** 安装并通过「无线调试」或 ADB 启动 [Shizuku](https://shizuku.rikka.app/)（无需 Root、无需重启），随后在 Conduit **设置 → 同步与隐私 → 剪贴板同步模式** 中完成授权即可。Shizuku 可提供低开销的后台剪贴板同步，并有助于避免国产系统激进的后台冻结策略。
- **已 Root 设备（Zygisk-Sui 或 LSPosed）：** 可直接通过 **Zygisk-Sui**（Shizuku 兼容的 Root 后端）快速授权，无需挂载框架 Hook；也可在 **LSPosed** 中启用 Conduit 模块，作用域勾选 **系统框架（System Framework）** 与 **Conduit** 后重启。
- **原厂备选方案（无 Shizuku / 无 Root）：** 按应用内引导开启「Conduit 剪贴板同步」无障碍服务。该服务仅在已连接电脑时响应系统复制事件，断连后自动休眠，不进行任何后台轮询。

### 5. 自建中继服务器（可选）

如果你有自己的 Linux 服务器，可按 [自建中继部署与使用指南](docs/relay-deployment.zh-CN.md) 一分钟部署专属 `conduit-relay`。在 Windows 端 **设置 → 连接与网络 → 中继服务器** 填写自定义地址并保存后，已配对的 Android 手机会自动同步该中继配置。

---

## 项目结构

| 目录 | 技术栈 | 说明 |
|---|---|---|
| `android/` | Kotlin、Jetpack Compose（M3E） | Android 客户端、通知监听、Shizuku/Sui 与可选 LSPosed 剪贴板模块 |
| `windows/conduit-daemon/` | Rust | 轻量级 Windows 常驻后台守护进程与 stdio MCP 服务 |
| `windows/conduit-desktop/` | Rust（Win32 + Direct2D） | 原生 Windows 11 Fluent 2 桌面端界面（支持亚克力/云母/纯色背景） |
| `windows/conduit-share-target/` | Rust | 原生 Windows 系统「共享」目标宿主 |
| `relay/` | Rust | 无状态盲转 TCP 中继服务，用于非局域网环境连接 |
| `proto/` | Protocol Buffers | 跨端共享的通信协议定义（唯一事实来源） |

---

## 开发与文档

如需部署自建中继、深入了解架构细节或参与开发，请参阅以下文档：

- [自建中继部署与使用指南](docs/relay-deployment.zh-CN.md)（[English](docs/relay-deployment.md)）— 使用 `systemd` 部署 `conduit-relay` 并在双端同步配置
- [架构说明（英文）](docs/architecture.md) — 传输层、Noise XX 握手、帧格式与安全模型
- [开发指南（英文）](docs/development.md) — 构建流程、GitHub Actions CI 与开发版安装
- [设计决策记录（英文）](docs/decisions.md) — 协议与各平台关键取舍的背景说明
- [待办与验证清单（英文）](docs/TODO.md) — 当前进展与长稳测试清单

Android、Windows 与 Relay 的正式发布包均通过 GitHub Actions 在干净环境中可复现构建，并附带 `SHA256SUMS.txt` 发布于 [GitHub Releases](https://github.com/nonlog/Conduit/releases)。

---

## 说明与致谢

Conduit 为完全独立的净室实现。在协议与架构设计阶段参考了 [KDE Connect](https://kdeconnect.kde.org/) 与 [Sefirah](https://github.com/shrimqy/Sefirah) 的思路，未复制任何代码。

