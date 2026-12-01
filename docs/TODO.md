# Conduit TODO

> **Updated:** 2026-08-26  
> This file is the compact execution list for unfinished implementation and verification work.
> `backlog.md` remains the priority/rationale record; `progress.md` remains the evidence record.

## Pending implementation

### P0 / near-term product work

- [x] **Throttle Android file-transfer progress refreshes.**
  - Do not update Compose/SystemUI on every 32 KiB chunk.
  - Intermediate updates are capped at one per 250 ms (4 Hz).
  - Preserve final 100% and failure/completion notifications immediately.
- [x] **Multi-relay selection and failover — client implementation complete.**
  - Support a configured set of Relay endpoints rather than one hard-coded TYO endpoint.
  - **Do not run periodic speed tests or periodic probes on Android.** Conduit exists to avoid the
    CPU/radio/battery cost of Link to Windows; idle routing logic must remain event-driven.
  - Windows may keep one cheap parked responder per configured Relay because the desktop is the
    powered side. Android must keep only one active Relay path/session at a time.
  - Make Android the Relay-selection owner. Learn quality passively from events Conduit already has:
    connect/Noise success or failure, abnormal disconnects/timeouts, heartbeat health, and real
    screenshot/photo/image/file transfer completion/throughput.
  - Prefer a sticky historical winner. Do not switch because another endpoint has slightly lower
    latency; only fail over on meaningful degradation/failure or a clearly better accumulated score.
  - On a natural reconnect/network-change event, try historical candidates sequentially with bounded
    handshake deadlines. Do not wake the radio later just to re-benchmark a healthy active session.
  - Put repeatedly failing endpoints into a cooldown, then merely allow them to be tried again on a
    future natural reconnect; do not actively probe them when the phone would otherwise be idle.
  - Treat ICMP ping/RTT as, at most, a final tie-breaker. Reliability and real end-to-end content
    performance dominate because low-latency Relays can still suffer severe loss/retransmission.
  - Keep quality history coarse to the current network class/VPN path and age it with EWMA; avoid
    requiring extra Android permissions solely to fingerprint networks for scoring.
  - Keep LAN discovery/direct TCP strictly preferred when a real same-LAN path exists.
  - Keep proxy policy per endpoint/path; Windows currently uses local Mihomo SOCKS5 for Relay only.
  - Additional public Relay nodes are **not deployed yet**; production still has only TYO active.
- [x] **Remote completion ACK for desktop -> phone file sends.**
  - `conduit-daemon send <file>` now returns success only after Android publishes the Downloads row.
  - One `FILE_RESULT` is sent per whole file; there is no per-chunk ACK or stop-and-wait penalty.

- [x] **Reconnect recovery hardening.**
  - Windows Relay heartbeat now requires the actual PONG for its 10-second challenge; unrelated inbound frames cannot mask a one-way failure.
  - Android treats loss of a >=60-second proven Relay session as a bounded recovery episode: normal 5-second floor, 60-second retry ceiling for 10 awake minutes, then the original 300-second ceiling.
  - No wake lock, AlarmManager, periodic probe, or timer-driven Android scoring was added.
### Windows operability / UX

- [x] **Windows daemon autostart at sign-in.**
  - Per-user HKCU Run entry starts the daemon hidden in the interactive login session.
  - Early 41112 bind is the zero-extra-resource single-instance gate; duplicate launches exit before
    clipboard/toast/Relay workers start.
- [x] **Thin Windows control surface — functional on-demand implementation complete.**
  - `conduit-control.exe` is a separate GUI-subsystem process from the daemon and exits completely
    when the window closes; there is no tray process, timer, watcher, or resident UI framework.
  - It surfaces live snapshot state/phone/path/Relay, Relay/proxy configuration, autostart and
    Explorer integration, plus manual Refresh/diagnostics actions.
  - Event-written `status.txt` and startup-read `config.txt` remain the only state seams.
- [x] **Fluent visual polish for the Windows control surface.**
  - Still pure/on-demand Win32: no WinUI, WebView, tray, watcher, or background refresh loop.
  - Uses Windows app-theme/accent settings, DWM dark/light title bar, rounded cards, Segoe UI
    Variable, themed common controls, and HWND-derived DPI sizing.
  - Target-machine visual check at 125% scaling showed the old black DPI gutter is gone and the full
    layout fits. Refresh remained responsive; normal close returned the process count to zero.
- [x] **Explorer / shell file-send integration.**
  - HKCU file context menu uses a tiny on-demand `conduit-send.exe` GUI helper.
  - The helper starts no transport; it invokes the existing hidden `send <path>` CLI, which reuses
    the resident daemon's named pipe and waits for Android's publication ACK.
- [x] **Relay/proxy settings UX foundation.**
  - `%LOCALAPPDATA%\Conduit\config.txt` is the normal persistent source; `conduit-daemon config`
    provides explicit show/set commands, while environment variables remain optional overrides.
  - LAN traffic is never proxied. The future thin control window should edit this same file rather
    than inventing a second settings store.

### Android / notification extensions

- [x] **Fix light-surface Android status-bar icon contrast — implementation complete.**
  - Day theme explicitly requests dark status/navigation glyphs; night theme explicitly requests
    light glyphs. This is app-window system-bar appearance, not notification small-icon artwork.

- [x] **Windows notification actions / inline reply.**
  - Android mirrors only bounded action descriptors; PendingIntents never leave the phone.
  - Windows uses the already-resident toast thread's `ToastNotification::Activated` callback; no
    COM local server, helper process, polling loop, or extra resident UI was added.
  - A click is sent only through the currently live Noise session. Android resolves the current
    `StatusBarNotification` on demand and refuses stale index/label/RemoteInput targets.
  - Real device E2E verified both a free-form reply (`REPLY=Conduit reply E2E`) and a normal
    `Mark read` PendingIntent (`MARK`). Action-list changes silently rebuild the same Windows tag.
- [x] **MessagingStyle conversation history.**
  - Android reuses the public `Notification.EXTRA_MESSAGES` records already present on a
    MessagingStyle notification; it performs no active-notification/shortcut/provider lookup.
  - Only the newest 3 non-empty messages cross the wire. Sender names are capped at 80 characters
    and message text at 320 characters, keeping notification payloads strictly inside one Noise frame.
  - `NotifUpdate` carries the same bounded history, so a conversation can update the existing
    Windows Toast silently instead of generating a second popup.
  - Real target-device E2E used Android's system MessagingStyle notification generator: the source
    notification contained Alice/Bob/Alice messages, Android logged `messages=3`, and the Windows
    daemon decoded `messages=3` over the live TYO/Mihomo Noise session.

## Platform-blocked / deliberately deferred

- **Automatic non-root clipboard fallback is not an actionable implementation item on current Android.**
  - **Do not implement the old AccessibilityService-only plan.** Android 10+ background clipboard
    access is restricted to an app with input focus or the default IME; accessibility alone does not
    provide the automatic clipboard contract Conduit needs.
  - Making Conduit the default IME merely to gain clipboard access would replace the user's normal
    keyboard; Android provides no supported way for a thin Conduit IME to delegate text entry to
    another installed IME. That UX/invasion is disproportionate to this project's lightweight goal.
  - Reopen this only if Android exposes an appropriate platform-authorised clipboard API, or if the
    user explicitly chooses a fundamentally different input-method product design.

## Pending verification

### Release / lifecycle gates

- [ ] **M0: 48-hour same-LAN endurance run.**
  - After quiescence: no net thread, handle/FD, socket, or session-lifecycle growth.
  - `created == closed` / `opened == closed`; one active session may create a +1 gap while live.
  - Requires a true same-LAN phone/Windows setup; the saved `www` Wi-Fi is currently a foreign LAN.
- [ ] **M2: extended network-flap campaign.**
  - Repeat Wi-Fi <-> cellular, hotspot, default-network changes, phone reboot, and Relay re-parking.
  - Exercise the repaired Windows parked-socket keepalive path.
  - Keep Android socket/anon-inode FD classification in the evidence.
- [ ] **Long-duration Relay + Mihomo stability.**
  - Controlled stable-session loss recovered through TYO/Mihomo in about 18.7 s after this hardening; keep this item open for long idle/proxy-restart/network-flap evidence.
  - Verify the Windows SOCKS5 Relay path survives proxy restarts, network changes, and long idle periods.
  - Verify fallback/recovery when the configured proxy is temporarily unavailable.
- [ ] **Deploy and validate the additional compatible Relay nodes.**
  - Current production fleet has only TYO listening on 41113; US/WA/JP are not yet running Conduit Relay.
  - Deploy only with explicit outward-facing approval, then configure Windows `CONDUIT_RELAYS` and
    Android `files/relays.txt`, and exercise real cross-node failover.

### Feature-specific verification

- [ ] **Visually confirm Android light/dark system-bar contrast while the phone is unlocked.**
  - **Dark/night side is now visually confirmed** on the unlocked Conduit Activity: dark surface,
    light status-bar glyphs and light navigation gesture bar render correctly.
  - The light/day side still needs a visual check. Compiled day resources already request dark
    status/navigation glyphs; do not substitute lockscreen SystemUI appearance for that final check.
- [ ] **Nagram XF contact-avatar end-to-end proof.**
  - A genuine target-device Nagram X notification was inspected structurally: it carried
    `Notification.EXTRA_MESSAGES` while `android.largeIcon=null`, so the former large-icon-only
    extractor could never have shown its contact face.
  - Android now falls back to the newest public `MessagingStyle.Message.senderPerson.icon` without
    AndroidX, hidden APIs, shortcut queries or polling. A sender-icon-only fixture produced an exact
    PNG match in the Windows `faces/` cache, proving Android extraction → Noise → Windows avatar.
  - Still pending only the opportunistic check on the **next naturally posted Nagram notification**.
    Do not replay an existing private notification merely to force this checkbox green.
- [ ] **Camera-photo -> Windows toast -> Snipping Tool regression.**
  - Re-run an interactive real-device capture after the recent shared capture/toast changes.
- [x] **Direct Share desktop-name refresh.**
  - `cmd shortcut get-shortcuts com.conduit.sync` initially reported `shortLabel=LOG`.
  - With the same desktop identity and only a temporary daemon `COMPUTERNAME` environment override,
    the next encrypted handshake changed the shortcut to `CONDUIT-RENAME-TEST`; restoring the normal
    daemon changed it back to `LOG`. The Windows machine name, pairing key and stored peer id were not
    modified.
  - The current APK had already been reinstalled earlier in this pass and the shortcut was present
    afterward, so republishing after app update/reinstall is also covered. Destructive unpair/re-pair
    is not needed just to prove the name-update mechanism.
- [x] **Restrictive `content://` provider sharing.**
  - A temporary Android fixture exposed a **non-exported** provider with `grantUriPermissions=true`.
    Direct shell access was rejected with `SecurityException: provider ... is not exported`.
  - The fixture then explicitly shared the same URI to Conduit's `ShareActivity` with a one-time read
    grant. `ShareActivity` forwarded the grant to `SyncService`; Windows received the 1 MiB private
    file and its SHA-256 exactly matched the provider source. The fixture and artifacts were removed.
- [x] **Large bidirectional file-transfer stress.**
  - 64 MiB PC→phone completed through TYO/Mihomo in 20.33 s with exact SHA-256 and remote
    publication ACK.
  - The same 64 MiB file phone→PC took about 4 min 46 s, crossed the Relay heartbeat boundary,
    published atomically, kept the session linked, and matched SHA-256 exactly.
  - Progress throttling is unit/device-covered separately; prior interrupted 64 MiB receive and
    Windows finalisation tests already prove pending/partial/placeholder cleanup. Stress artifacts
    were removed from the phone, workspace and Windows Downloads after verification.

## Protocol / migration cleanup

- [ ] **Retire legacy 47-byte Relay preamble inference.**
  - Only after old clients are no longer expected and M2 reconnection evidence is sufficient.
  - Keep the role-aware `CDT1 + role + rendezvous ID` contract.

## Deliberately out of scope

- General remote filesystem browsing/mounting unless product scope is explicitly changed.
- Telephony, SMS, screen mirroring, remote control/input, and media control. (Tracked as optional out-of-process plugins in Phase 5 rather than core resident daemon code.)

## NectarLink-inspired optimization roadmap (Phases 1–5)

Tracked here so nothing approved in the product roadmap is dropped. Every item must preserve Conduit's primary invariant: low Android idle CPU/radio wakeups, event-driven callbacks over polling, bounded memory/queues, and heavy work shifted to the plugged-in Windows side.

### Phase 1 — Notification overhaul & PC -> Phone agent alerts (CI verified on `codex/phase1-notifications-and-agent-alerts`)

- [x] **In-place progress notifications & Obtainium spam fix:** Detect progress / `FLAG_ONLY_ALERT_ONCE` updates on Android, route via `NOTIF_UPDATE` with event-driven timestamp throttling (no timers), render native Windows WinRT `<progress>` bar in-place with `SuppressPopup=true`, and update `notification_history.rs` in-place instead of appending duplicate rows.
- [x] **Android 16 Live Updates (`ProgressStyle`):** Allow promoted ongoing / `ProgressStyle` live updates through `worthMirroring` while keeping standard foreground-service/media ongoing notifications filtered, updating in-place on Windows.
- [x] **PC -> Phone reverse task notifications (`TASK_NOTIFY`):** Add `Kind.TASK_NOTIFY` and `conduit-daemon notify [--to <id>] [--source <name>] [--tag <tag>] [--url <url>] [--urgent] <title> [body]` over the existing Named Pipe for multi-agent workflows (Codex, Claude Code, Pi, OMP, Droid, OpenCode, Grok, Hermes, AgentDock).
- [x] **Per-PC feature toggles & notification management:** Independent Notifications/Clipboard/Captures toggles per paired desktop on Android; bidirectional dismissal (`NOTIF_REMOVE` Windows -> Android); per-app mute/hide sync (`NOTIF_MUTE_APP`) with Android unmute management; app grouping/collapse and finite Undo notice in `conduit-rune`.

### Phase 2 — File transfer reliability & usability (CI verified on `codex/phase2-file-transfer-reliability`)

- [x] **Persistent offline `Waiting to send` queue:** Queue files, links, and latest clipboard when offline and flush automatically on reconnect (event-driven, zero polling).
- [x] **Resumable & verified transfers:** Pause/resume (`Kind.FILE_PAUSE`), offset-based reconnect resume (`Kind.FILE_RESUME_QUERY` / `FILE_RESUME_REPLY` with chunk-boundary SHA-256 verification and bounded partial cache), and end-to-end SHA-256 verification before publication (`transfer_protocol = 2`).
- [x] **Recursive folder transfer & richer Windows file entrypoints:** Sanitized POSIX `relative_path` subfolder delivery, bounded symlink-skipping recursive walk, folder picker & drag-and-drop onto `conduit-rune`, opt-in Windows `Ctrl+C` (`CF_HDROP`) file clipboard bridge (`clipboard_files = false`), Explorer multi-select file (`MultiSelectModel=Player`) & folder (`Directory\shell`) context menu, and Share Target folder support.
- [x] **Optional LocalSend v2.1 LAN interop toggle:** Opt-in (`localsend_enabled = false`, zero sockets/tasks/wakeups when disabled) UDP multicast `224.0.0.167:53317` + HTTP/1.1 `/api/localsend/v2/*` receiver, peer list, and outbound client on Windows.

### Phase 3 - Connection diagnostics, fallback links & self-update (CI verified on `codex/phase3-diagnostics-usb-update`)

- [x] **On-demand Connection Doctor:** One-shot diagnostic check for Windows LAN listener (`0.0.0.0:41112`), Firewall inbound rules, Private/Public network profile, VPN/TUN/proxy interference, WAN Relay/iroh config, paired devices, and USB ADB tunnel (`doctor.rs` + CLI `conduit-daemon doctor` + `doctor.tsv` + Rune UI), plus Android one-shot check for desktop link/route, Wi-Fi/cellular/VPN transport, USB loopback `127.0.0.1:41112`, battery optimization, notification listener access, and clipboard mode (`ConnectionDoctor.kt` + Settings UI).
- [x] **USB ADB tunnel direct transport:** Zero-radio high-bandwidth USB fallback reusing Conduit's Noise XX TCP listener via `adb reverse tcp:41112 tcp:41112` (`usb_adb.rs`, `conduit-daemon usb <status|setup|clear>`, `usb > lan > relay` session precedence, Android fast 1200ms loopback connect, event-driven `ACTION_POWER_CONNECTED` one-shot probe, Settings action). *Bluetooth offline fallback evaluation:* rejected for resident core because BLE GATT throughput is unsuitable for file transfer and maintaining BLE scan/advertising adds Android radio wakeups plus `BLUETOOTH_SCAN`/`BLUETOOTH_CONNECT` permissions; USB ADB loopback covers offline direct sync with zero radio cost.
- [x] **In-app GitHub Releases update check:** Strictly on-demand GitHub Releases checker with strict URL allowlist (`https://github.com/nonlog/Conduit/releases/`), `SHA256SUMS` parsing & local SHA-256 file verification, and bidirectional `Kind.UPDATE_HINT = 42` peer signaling (`update.rs`, `UpdateChecker.kt`, Named Pipe `UPDATE_HINT_COMMAND`, Rune & Android Settings UI).

### Phase 4 - Zero-idle-cost utilities (CI verified on `codex/phase4-utilities-and-surfaces`)

- [x] **Passive battery reporting & low/full alerts:** Event-driven Android `ACTION_BATTERY_CHANGED` reporting (`Kind.DEVICE_BATTERY = 43`, `BatteryReporter.kt` threshold-gated >=5% / charging / <=20% / 100% / connect, zero polling), Windows `battery.rs` (atomic `battery.txt`, hysteresis low/full toasts, CLI `conduit-daemon battery`), and `conduit-rune` Overview battery pill.
- [x] **Find My Device (`device.ring`):** Bidirectional `Kind.DEVICE_RING = 44` audible ringer bypassing silent/vibrate mode on Android via `AudioAttributes.USAGE_ALARM` (5-60s bounded duration, lazy main `Handler` init for plain JVM unit tests, Stop ringing notification action, Settings Find My PC entry in `DeviceRinger.kt` / `MainActivity.kt`) and Windows audible alert (`ring.rs`, CLI `conduit-daemon ring`, Rune Ring phone button & Command Palette).
- [x] **Richer Handoff:** Bidirectional `SHARED_URL` support with `geo:` map coordinates (native Maps intent on Android, Google Maps web URL on Windows) and playback timestamp enrichment (`url --at <mm:ss|secs>`, YouTube/Bilibili/Twitch/Vimeo timestamp titles in `handoff.rs` & `HandoffLinks.kt`).
- [x] **On-demand desktop surfaces in `conduit-rune`:** Zero-polling Win32 `RegisterHotKey` surfaces (`window_chrome.rs` + `surfaces.rs`): searchable Command Palette (`Ctrl+Alt+Space`), drag-and-drop Slide-out Shelf with batch Send all (`Ctrl+Alt+S`), and unified searchable `Page::Timeline` (`Ctrl+8`) with category filter pills.

### Phase 5 — Non-root Elevated mode & out-of-process plugin architecture (CI verified on `codex/phase5-elevated-and-plugins`)

- [x] **Non-root Elevated mode (Wireless Debugging / Shizuku / USB ADB):** One-shot explicit ADB / Wireless Debugging unlock helper (`elevated.rs`, `conduit-daemon elevated <status|grant|wireless-pair|wireless-connect>`, atomic `elevated-status.txt`) granting Android 15+ `RECEIVE_SENSITIVE_NOTIFICATIONS`, `READ_CLIPBOARD_IN_BACKGROUND`, `POST_NOTIFICATIONS`, Doze whitelist, and idempotent `ClipboardAccessibilityService` merge without root; Android `ElevatedMode.kt`, `ClipboardAccess.kt` (`ClipboardSyncMode.Elevated`), `ConnectionDoctor.kt`, and `MainActivity.kt` unlock guide & status pills with zero background polling.
- [x] **Out-of-process plugin/add-on boundary & Capability Matrix:** Negotiated `Kind.CAPABILITY_MANIFEST = 45` & `Kind.PLUGIN_CONTROL = 46` over Noise XX; Windows `plugins.rs` (`PluginManager`, SHA-256 sidecar verification, Named Pipe `\\.\pipe\Conduit.Plugin.<id>.v1` + `iroh` QUIC ALPN `conduit/plugin/<id>/1` sidecar spawn/stop, `plugins.tsv` & `capabilities.tsv`) + `conduit-rune` `Page::Extensions` (`Ctrl+9`, Command Palette actions, Overview Elevated pill); Android `PluginBoundary.kt` (`com.conduit.sync.permission.PLUGIN_HOST` signature permission, `GET_SIGNING_CERTIFICATES` SHA-256 same-signer check, on-demand `BIND_AUTO_CREATE` AIDL `IConduitAddon` boundary) + `ConduitTheme.kt` dark surface contrast calibration (26/26 Android 16 Expressive UI tests passing).
