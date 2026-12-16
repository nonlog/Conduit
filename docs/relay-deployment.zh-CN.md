# 自建中继（Relay）部署与使用指南

[English](relay-deployment.md) | 简体中文

Conduit 在同局域网（或 Tailscale / 跨网段局域网）环境下优先直连。当手机处于蜂窝移动网络或受限 Wi-Fi 下无法直连电脑时，两端都会主动向外发起 TCP 连接到 **Conduit 中继服务器（`conduit-relay`）** 完成会合——无需在电脑端配置端口转发，也不依赖 ICE / STUN / TURN。

---

## 安全与架构设计

- **零信任盲转架构：** `conduit-relay` 是一个无状态的纯字节转发器。两端仅发送 48 字节的 `CDT1` 会合头（角色标识 + 公开的设备会合 ID），随后立刻通过中继在手机与电脑之间直接完成端到端 Noise 握手（`Noise_XX_25519_ChaChaPoly_BLAKE2s`）。
- **不存密钥、不看明文、无数据库：** 会话密钥永远只存在于你的手机和电脑上。中继服务器无法解密剪贴板、通知、文件等任何内容，也不写入任何本地磁盘数据。
- **极低资源占用：** 单个静态 Rust 二进制文件，仅使用 2 个 Tokio 工作线程，无需配置文件。

---

## 1. 在 Linux 服务器上安装 `conduit-relay`

### 方式 A：下载官方预编译二进制（推荐）

前往 [GitHub Releases](https://github.com/nonlog/Conduit/releases/latest) 下载 `Conduit-<版本号>-relay-linux-x64` 与 `SHA256SUMS.txt`：

```bash
# 将 VER 替换为实际版本号，例如 0.1.60
VER=0.1.60
curl -fLO https://github.com/nonlog/Conduit/releases/download/v${VER}/Conduit-${VER}-relay-linux-x64
curl -fLO https://github.com/nonlog/Conduit/releases/download/v${VER}/SHA256SUMS.txt

grep "Conduit-${VER}-relay-linux-x64" SHA256SUMS.txt | sha256sum -c -
sudo install -m 0755 Conduit-${VER}-relay-linux-x64 /usr/local/bin/conduit-relay
```

### 方式 B：从源码编译

```bash
git clone https://github.com/nonlog/Conduit.git
cd Conduit
cargo build --release --locked -p conduit-relay
sudo install -m 0755 target/release/conduit-relay /usr/local/bin/conduit-relay
```

---

## 2. 使用 `systemd` 后台常驻运行

创建专用的无登录权限系统用户：

```bash
sudo useradd --system --no-create-home --shell /usr/sbin/nologin conduit-relay
```

创建 `/etc/systemd/system/conduit-relay.service`（默认监听 `41113` 端口，可在启动参数中指定其他端口）：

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

启用并启动服务：

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now conduit-relay
sudo systemctl status conduit-relay
```

### 放行防火墙端口

放行中继监听的 TCP 端口（默认 `41113/tcp`），如果使用云服务器，请同时在云厂商安全组中放行：

```bash
# UFW (Ubuntu / Debian)
sudo ufw allow 41113/tcp

# firewalld (Fedora / RHEL / Rocky)
sudo firewall-cmd --permanent --add-port=41113/tcp
sudo firewall-cmd --reload
```

> **提示：** 若使用域名（如 `relay.example.com`），请直接配置 A / AAAA 解析指向服务器 IP，**不要**开启 Cloudflare 等 HTTP 代理（小黄云），因为 `conduit-relay` 使用的是纯 TCP 协议。

---

## 3. 在客户端配置自建中继

### Windows 端（配置后自动同步到已配对手机）

1. 打开 Windows 端 **Conduit**，进入 **设置 → 连接与网络**。
2. 在 **中继服务器** 一栏中将模式切换为 **自定义**。
3. 输入中继地址（`host:port` 格式，多个地址用分号 `;` 或逗号 `,` 分隔，例如：`relay.example.com:41113`）。
4. 点击 **保存**。

Windows 后台守护进程会立即重载配置，并**通过加密通道将新的自建中继列表自动同步到已配对的 Android 手机**。

- 若仅希望通过局域网 / Tailscale / iroh 连接而不驻留 TCP 中继，可选择 **关闭**。
- 选择 **自动** 可恢复默认中继策略。

### Android 端（手动查看或单独配置）

1. 打开 Android 端 **Conduit**，进入 **设置 → 同步与隐私 → 中继服务器**。
2. 可直接查看从电脑自动同步过来的中继列表，也可手动添加、编辑或恢复默认（例如尚未在局域网配对前预先填入自建中继）。
3. 点击 **保存** 即可生效。

---

## 4. 状态检查与日志

查看实时会合状态日志（日志仅记录连接事件，不会包含任何用户明文）：

```bash
journalctl -u conduit-relay -f
```

也可以在 Windows 或 Android 端打开 **连接诊断（Connection Doctor）**，确认中继节点连通性及当前生效链路（局域网 / Tailscale / USB / 中继）。

