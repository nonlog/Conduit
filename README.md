# Conduit

English | [简体中文](README.zh-CN.md)

**A lightweight, end-to-end encrypted Android ↔ Windows companion** for clipboard sync, notifications, file transfers, multi-device relay, and recent captures — designed to stay fast and quiet in the background.

---

## Why Conduit?

Microsoft Phone Link works, until it doesn't: over days of use, its native transport leaks threads and memory until the phone starts lagging, heating up, and draining battery.

Conduit takes the opposite approach. It stays strictly event-driven so the background stays just as light after weeks of uptime as it was on day one:

- **Near-zero idle overhead on Android** — No polling, no periodic network scans, no long wake locks, and no connection churn when switching networks.
- **Lightweight native Windows footprint** — A small Rust background daemon (`conduit-daemon`) paired with a lightweight Win32 + Direct2D native desktop UI (`conduit-desktop`) featuring controllable Acrylic, Mica, and Solid window backdrops.
- **Clean, predictable transport** — Direct LAN (including Tailscale and cross-subnet LAN) or USB when available, falling back seamlessly to an end-to-end encrypted blind TCP relay with no ICE/STUN/TURN overhead.

---

## Features

- **Two-way Clipboard Sync & Desktop History** — Automatically syncs text, images, screenshots, and copied Explorer files (`Ctrl+C`) across paired phones and PCs, with a searchable desktop Clipboard history page.
- **Notifications → Windows Toasts** — Mirror Android notifications as native Windows toasts, complete with live updates, dismissal sync, notification actions, inline replies, per-app muting, and optional auto-copy of verification codes.
- **Two-way File Transfer & Expressive Share Sheet** — Send files from Android via the system Share sheet (zero-UI instant send for a single target, or a Material 3 Expressive bottom sheet when choosing across multiple PCs and phones), or from Windows via the per-device File Explorer **Send to phone** submenu and native Windows Share Target.
- **Direct Phone-to-Phone Mesh & Multi-PC Sync** — Pair Android phones directly via QR or 6-digit code to sync clipboard text, screenshots, files, and links over LAN, Tailscale, or Relay without requiring a PC online, while still supporting multi-PC setups and desktop relay fallback.
- **Photo & Screenshot Capture Sync** — Newly taken photos and screenshots on your phone pop up as Windows notifications (with optional one-click handoff to Snipping Tool) and can sync screenshots directly into another paired phone's clipboard.
- **Webpage & Link Handoff** — Send links between phone and PC in one tap.
- **End-to-End Encrypted Transport & Self-Hosted Relay** — Prefers direct LAN via mDNS (`TCP 41112`), Tailscale / cross-subnet LAN, or USB, and falls back to a stateless blind TCP relay (`TCP 41113`) off-LAN. All traffic is encrypted end-to-end with Noise (`Noise_XX_25519_ChaChaPoly_BLAKE2s`). Configure your own self-hosted relay once in Windows Settings and paired Android phones sync it automatically ([Relay Deployment Guide](docs/relay-deployment.md)).
- **Bilingual UI (English / 简体中文)** — Follows your OS language automatically on both Windows and Android, with instant manual switching in Settings.
- **Optional Add-ons & Automation** — Keep core sync minimal by default, or opt into Companion Studio extensions, verified APK installs, and a local Windows stdio MCP server.

---

## Getting Started

### Requirements

- **Android:** Android 10 or newer (API 29+)
- **Windows:** Windows 10 / 11 (x64)

### 1. Install on Windows

Download the latest Windows package from [GitHub Releases](https://github.com/nonlog/Conduit/releases/latest) and extract it, or install via [Scoop](https://scoop.sh) using the [`nonlog/scoop-www`](https://github.com/nonlog/scoop-www) bucket:

```powershell
scoop bucket add www https://github.com/nonlog/scoop-www
scoop install www/conduit
```

### 2. Install on Android

Download and install the signed APK from [GitHub Releases](https://github.com/nonlog/Conduit/releases/latest).

### 3. Pair Your Devices

1. Launch **Conduit** on both Windows and Android.
2. On Windows, start pairing to display a 6-digit code and QR code.
3. On Android, scan the QR code or enter the 6-digit code, then verify the security fingerprint matches on both screens.

### 4. Enable Background Clipboard Sync on Android

Android 10+ restricts background apps from reading the clipboard. Conduit supports event-driven, zero-polling modes for every setup:

- **Non-root devices (recommended — Shizuku):** Install and start [Shizuku](https://shizuku.rikka.app/) via Android Wireless Debugging or ADB (no root and no reboot required), then authorize Conduit in **Settings → Sync & privacy → Clipboard sync mode**. Shizuku gives Conduit fast, low-overhead background clipboard sync and helps prevent aggressive OEM background freezing.
- **Rooted devices (Zygisk-Sui or LSPosed):** Authorize Conduit via **Zygisk-Sui** (Shizuku-compatible root backend) for instant setup without a framework hook, or enable the **LSPosed** module for **System Framework** and **Conduit** and reboot.
- **Stock fallback (no Shizuku / no root):** Enable **Conduit clipboard sync** in Android Accessibility settings when prompted. It activates only while a desktop is connected and never polls in the background.

### 5. Self-Hosted Relay (Optional)

Want to run your own off-LAN relay server on any Linux VPS? Follow the [Self-Hosted Relay Deployment & Usage Guide](docs/relay-deployment.md). Once configured in Windows **Settings → Connection & network → Relay servers**, your custom relay list is automatically synced to all paired Android phones.

---

## Project Structure

| Directory | Stack | Role |
|---|---|---|
| `android/` | Kotlin, Jetpack Compose (M3E) | Android app, notification listener, Shizuku/Sui & optional LSPosed clipboard hooks |
| `windows/conduit-daemon/` | Rust | Lightweight resident Windows background service & stdio MCP server |
| `windows/conduit-desktop/` | Rust (Win32 + Direct2D) | Native Windows 11 Fluent 2 desktop UI with Acrylic/Mica/Solid backdrops |
| `windows/conduit-share-target/` | Rust | Native Windows Share Target host |
| `relay/` | Rust | Stateless blind TCP rendezvous relay for off-LAN connections |
| `proto/` | Protocol Buffers | Shared wire contract (single source of truth for all platforms) |

---

## Documentation

For deployment, architecture, and contributor details:

- [Self-Hosted Relay Deployment & Usage Guide](docs/relay-deployment.md) ([简体中文](docs/relay-deployment.zh-CN.md)) — Deploy `conduit-relay` with `systemd` and sync custom relays across PC and Android
- [Architecture Overview](docs/architecture.md) — Transport, Noise XX handshake, framing, and security model
- [Development Guide](docs/development.md) — Building, testing, GitHub Actions CI, and installing dev builds
- [Design Decisions](docs/decisions.md) — Rationale behind key protocol and platform trade-offs
- [Roadmap & TODO](docs/TODO.md) — Open tasks and long-running validation checklist

Formal release binaries for Android, Windows, and the Relay are built reproducibly via GitHub Actions and published with `SHA256SUMS.txt` on [GitHub Releases](https://github.com/nonlog/Conduit/releases).

---

## Provenance

Conduit is a clean-room implementation. [KDE Connect](https://kdeconnect.kde.org/) and [Sefirah](https://github.com/shrimqy/Sefirah) were studied for protocol and architecture ideas, and no code was copied from either project.

