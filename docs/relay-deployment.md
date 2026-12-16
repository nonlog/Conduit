# Self-Hosted Relay Deployment & Usage Guide

English | [简体中文](relay-deployment.zh-CN.md)

Conduit connects directly over LAN (or Tailscale / cross-subnet LAN) whenever possible. When your phone is on cellular or a restricted Wi-Fi network behind NAT, both devices dial outbound TCP to a **Conduit Relay** (`conduit-relay`) to establish a session without ICE, STUN, TURN, or port forwarding on your PC.

---

## Security & Architecture

- **Untrusted by construction:** `conduit-relay` is a stateless blind byte-pipe. Both peers send a 48-byte `CDT1` rendezvous preamble (role + public peer rendezvous ID) and immediately run the full Noise handshake (`Noise_XX_25519_ChaChaPoly_BLAKE2s`) end-to-end through the relay.
- **No keys, no plaintext, no database:** Session keys never leave your phone or Windows PC. The relay cannot inspect clipboard contents, notifications, or files, and stores nothing on disk.
- **Tiny footprint:** Single static Rust binary, 2 Tokio worker threads, no configuration file required.

---

## 1. Install `conduit-relay` on a Linux Server

### Option A: Download prebuilt release binary (recommended)

Download `Conduit-<version>-relay-linux-x64` and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/nonlog/Conduit/releases/latest):

```bash
# Replace <version> with the release version, e.g. 0.1.60
VER=0.1.60
curl -fLO https://github.com/nonlog/Conduit/releases/download/v${VER}/Conduit-${VER}-relay-linux-x64
curl -fLO https://github.com/nonlog/Conduit/releases/download/v${VER}/SHA256SUMS.txt

grep "Conduit-${VER}-relay-linux-x64" SHA256SUMS.txt | sha256sum -c -
sudo install -m 0755 Conduit-${VER}-relay-linux-x64 /usr/local/bin/conduit-relay
```

### Option B: Build from source

```bash
git clone https://github.com/nonlog/Conduit.git
cd Conduit
cargo build --release --locked -p conduit-relay
sudo install -m 0755 target/release/conduit-relay /usr/local/bin/conduit-relay
```

---

## 2. Run as a `systemd` Service

Create a dedicated unprivileged user:

```bash
sudo useradd --system --no-create-home --shell /usr/sbin/nologin conduit-relay
```

Create `/etc/systemd/system/conduit-relay.service` (default port is `41113`; pass any port as the first argument to change it):

```ini
[Unit]
Description=Conduit blind TCP rendezvous relay
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=conduit-relay
Group=conduit-relay
Environment=RUST_LOG=conduit_relay=info
ExecStart=/usr/local/bin/conduit-relay 41113
Restart=on-failure
RestartSec=3
NoNewPrivileges=yes
PrivateTmp=yes
ProtectSystem=strict
ProtectHome=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
LimitNOFILE=4096

[Install]
WantedBy=multi-user.target
```

Enable and start the service:

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now conduit-relay
sudo systemctl status conduit-relay
```

### Firewall

Allow inbound TCP on your chosen port (default `41113/tcp`):

```bash
# UFW (Ubuntu / Debian)
sudo ufw allow 41113/tcp

# firewalld (Fedora / RHEL / Rocky)
sudo firewall-cmd --permanent --add-port=41113/tcp
sudo firewall-cmd --reload
```

> **Note:** Point an A / AAAA DNS record (e.g. `relay.example.com`) directly to your server's IP — **do not** put Cloudflare HTTP proxy (orange cloud) in front of it, because `conduit-relay` speaks raw TCP, not HTTP.

---

## 3. Configure Conduit Clients

### Windows (auto-syncs to paired Android phones)

1. Open **Conduit** on Windows and go to **Settings → Connection & network**.
2. Under **Relay servers**, switch the mode to **Custom**.
3. Enter your relay endpoint(s) as `host:port`, separated by `;` or `,` (for example: `relay.example.com:41113`).
4. Click **Save**.

The Windows daemon reloads immediately and **automatically pushes your custom relay list to connected Android phones** over the encrypted session.

- Choose **Off** if you want strictly local LAN / Tailscale / iroh connections with no TCP relay parking.
- Choose **Auto** to return to the default relay mode.

### Android (manual configuration or verification)

1. Open **Conduit** on Android and go to **Settings → Sync & privacy → Relay servers**.
2. Confirm the relays synced from Windows, or add/edit custom `host:port` endpoints directly (useful before pairing on a non-LAN network).
3. Tap **Save**.

---

## 4. Verification & Logs

Watch live pairing/rendezvous events (no user data is ever logged):

```bash
journalctl -u conduit-relay -f
```

You can also run **Connection Doctor** on Windows or Android to confirm reachability and active transport route (`LAN`, `Tailscale`, `USB`, or `Relay`).

