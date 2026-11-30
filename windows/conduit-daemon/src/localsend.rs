//! Optional LocalSend v2.1 LAN interop (opt-in, default disabled).
//!
//! When `localsend_enabled` is false in `config.txt`, nothing here runs: zero sockets,
//! zero tasks, zero wakeups. When enabled on Windows, this provides event-driven UDP
//! multicast discovery (224.0.0.167:53317) and an HTTP/1.1 `/api/localsend/v2/*`
//! endpoint so non-Conduit devices on the same LAN can exchange files with Conduit.

use anyhow::{anyhow, bail, Context, Result};
use sha2::{Digest, Sha256};
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::watch;
use tracing::{debug, info, warn};

use crate::{file, toast};

pub const MULTICAST_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 167);
pub const DEFAULT_PORT: u16 = 53317;
pub const PEERS_FILE: &str = "localsend-peers.tsv";
const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_JSON_BODY: usize = 256 * 1024;
const MAX_PEERS: usize = 32;
const MAX_SESSIONS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalSendPeer {
    pub fingerprint: String,
    pub alias: String,
    pub ip: String,
    pub port: u16,
    pub protocol: String,
    pub device_model: String,
    pub last_seen_ms: u64,
}

#[derive(Clone, Debug)]
struct PendingFile {
    file_name: String,
    size: u64,
    token: String,
}

struct UploadSession {
    files: HashMap<String, PendingFile>,
}

struct SharedState {
    alias: String,
    fingerprint: String,
    port: u16,
    data_dir: PathBuf,
    downloads_dir: PathBuf,
    toasts: Option<Arc<toast::Notifier>>,
    peers: Mutex<HashMap<String, LocalSendPeer>>,
    sessions: Mutex<HashMap<String, UploadSession>>,
}

pub struct Handle {
    stop: watch::Sender<bool>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
    }
}

/// Starts the opt-in LocalSend v2.1 LAN listener and multicast responder.
pub fn start(
    alias: String,
    fingerprint: String,
    data_dir: PathBuf,
    downloads_dir: PathBuf,
    toasts: Option<Arc<toast::Notifier>>,
) -> Handle {
    let (stop_tx, stop_rx) = watch::channel(false);
    let state = Arc::new(SharedState {
        alias,
        fingerprint,
        port: DEFAULT_PORT,
        data_dir,
        downloads_dir,
        toasts,
        peers: Mutex::new(HashMap::new()),
        sessions: Mutex::new(HashMap::new()),
    });
    let http_state = state.clone();
    let mut http_stop = stop_rx.clone();
    tokio::spawn(async move {
        if let Err(error) = run_http_server(http_state, &mut http_stop).await {
            warn!(%error, "LocalSend v2.1 HTTP server stopped");
        }
    });
    let udp_state = state.clone();
    let mut udp_stop = stop_rx;
    tokio::spawn(async move {
        if let Err(error) = run_multicast(udp_state, &mut udp_stop).await {
            warn!(%error, "LocalSend v2.1 multicast discovery stopped");
        }
    });
    Handle { stop: stop_tx }
}

fn info_json(alias: &str, fingerprint: &str, port: u16, announce: bool) -> String {
    format!(
        r#"{{"alias":"{}","version":"2.1","deviceModel":"Windows","deviceType":"desktop","fingerprint":"{}","port":{},"protocol":"http","download":false,"announce":{}}}"#,
        escape_json(alias),
        escape_json(fingerprint),
        port,
        if announce { "true" } else { "false" }
    )
}

async fn run_multicast(state: Arc<SharedState>, stop: &mut watch::Receiver<bool>) -> Result<()> {
    let raw = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    raw.set_reuse_address(true)?;
    raw.set_nonblocking(true)?;
    raw.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, state.port).into())?;
    let _ = raw.join_multicast_v4(&MULTICAST_ADDR, &Ipv4Addr::UNSPECIFIED);
    let std_sock: std::net::UdpSocket = raw.into();
    let sock = UdpSocket::from_std(std_sock)?;

    // One-shot startup announcement (no periodic polling timer).
    let announce = info_json(&state.alias, &state.fingerprint, state.port, true);
    let _ = sock
        .send_to(
            announce.as_bytes(),
            SocketAddr::new(IpAddr::V4(MULTICAST_ADDR), state.port),
        )
        .await;
    info!(port = state.port, "LocalSend v2.1 discovery ready");

    let mut buf = vec![0u8; 8192];
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            res = sock.recv_from(&mut buf) => {
                let Ok((n, from)) = res else { continue; };
                let Ok(text) = std::str::from_utf8(&buf[..n]) else { continue; };
                if let Some((peer, wants_reply)) = parse_announcement(text, from.ip()) {
                    if peer.fingerprint == state.fingerprint {
                        continue;
                    }
                    record_peer(&state, peer);
                    if wants_reply {
                        let reply = info_json(&state.alias, &state.fingerprint, state.port, false);
                        let _ = sock.send_to(reply.as_bytes(), from).await;
                    }
                }
            }
        }
    }
    Ok(())
}

async fn run_http_server(state: Arc<SharedState>, stop: &mut watch::Receiver<bool>) -> Result<()> {
    let listener = TcpListener::bind(SocketAddr::new(
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        state.port,
    ))
    .await
    .context("binding LocalSend v2.1 HTTP listener")?;
    info!(port = state.port, "LocalSend v2.1 HTTP server listening");
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            accepted = listener.accept() => {
                let Ok((stream, addr)) = accepted else { continue; };
                let state = state.clone();
                tokio::spawn(async move {
                    if let Err(error) = handle_http(stream, addr, state).await {
                        debug!(%error, %addr, "LocalSend HTTP request ended");
                    }
                });
            }
        }
    }
    Ok(())
}

async fn handle_http(
    mut stream: TcpStream,
    addr: SocketAddr,
    state: Arc<SharedState>,
) -> Result<()> {
    let mut header_buf = Vec::with_capacity(2048);
    let mut byte = [0u8; 1024];
    let header_end;
    loop {
        let n = stream.read(&mut byte).await?;
        if n == 0 {
            return Ok(());
        }
        header_buf.extend_from_slice(&byte[..n]);
        if let Some(pos) = find_header_end(&header_buf) {
            header_end = pos;
            break;
        }
        if header_buf.len() > MAX_HEADER_BYTES {
            write_http(&mut stream, 431, "text/plain", b"headers too large").await?;
            return Ok(());
        }
    }
    let head = std::str::from_utf8(&header_buf[..header_end])?;
    let leftover = &header_buf[header_end + 4..];
    let mut lines = head.split("\r\n");
    let req_line = lines.next().unwrap_or_default();
    let mut req_parts = req_line.split_whitespace();
    let method = req_parts.next().unwrap_or_default();
    let target = req_parts.next().unwrap_or_default();
    let mut content_length: u64 = 0;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));

    match (method, path) {
        ("GET", "/api/localsend/v2/info") => {
            let body = info_json(&state.alias, &state.fingerprint, state.port, false);
            write_http(&mut stream, 200, "application/json", body.as_bytes()).await?;
        }
        ("POST", "/api/localsend/v2/register") => {
            let body =
                read_bounded_body(&mut stream, leftover, content_length, MAX_JSON_BODY).await?;
            if let Ok(text) = std::str::from_utf8(&body) {
                if let Some((peer, _)) = parse_announcement(text, addr.ip()) {
                    if peer.fingerprint != state.fingerprint {
                        record_peer(&state, peer);
                    }
                }
            }
            let reply = info_json(&state.alias, &state.fingerprint, state.port, false);
            write_http(&mut stream, 200, "application/json", reply.as_bytes()).await?;
        }
        ("POST", "/api/localsend/v2/prepare-upload") => {
            let body =
                read_bounded_body(&mut stream, leftover, content_length, MAX_JSON_BODY).await?;
            let text = std::str::from_utf8(&body).context("non-UTF8 prepare-upload body")?;
            let files = parse_prepare_files(text);
            if files.is_empty() {
                write_http(
                    &mut stream,
                    400,
                    "application/json",
                    br#"{"message":"no files"}"#,
                )
                .await?;
                return Ok(());
            }
            let session_id = random_hex(12);
            let mut tokens_json = String::from("{");
            let mut map = HashMap::new();
            for (idx, (fid, name, size)) in files.into_iter().enumerate() {
                let token = random_hex(12);
                if idx > 0 {
                    tokens_json.push(',');
                }
                tokens_json.push_str(&format!(
                    "\"{}\":\"{}\"",
                    escape_json(&fid),
                    escape_json(&token)
                ));
                map.insert(
                    fid,
                    PendingFile {
                        file_name: name,
                        size,
                        token,
                    },
                );
            }
            tokens_json.push('}');
            {
                let mut sessions = state.sessions.lock().unwrap();
                while sessions.len() >= MAX_SESSIONS {
                    if let Some(first) = sessions.keys().next().cloned() {
                        sessions.remove(&first);
                    } else {
                        break;
                    }
                }
                sessions.insert(session_id.clone(), UploadSession { files: map });
            }
            let reply = format!(
                r#"{{"sessionId":"{}","files":{}}}"#,
                escape_json(&session_id),
                tokens_json
            );
            write_http(&mut stream, 200, "application/json", reply.as_bytes()).await?;
        }
        ("POST", "/api/localsend/v2/upload") => {
            let params = parse_query(query);
            let session_id = params.get("sessionId").cloned().unwrap_or_default();
            let file_id = params.get("fileId").cloned().unwrap_or_default();
            let token = params.get("token").cloned().unwrap_or_default();
            let pending = {
                let mut sessions = state.sessions.lock().unwrap();
                sessions.get_mut(&session_id).and_then(|s| {
                    let ok = s.files.get(&file_id).is_some_and(|f| f.token == token);
                    if ok {
                        s.files.remove(&file_id)
                    } else {
                        None
                    }
                })
            };
            let Some(pending) = pending else {
                write_http(&mut stream, 403, "text/plain", b"invalid session or token").await?;
                return Ok(());
            };
            let expected = if content_length > 0 {
                content_length
            } else {
                pending.size
            };
            if expected == 0 || expected > 512 * 1024 * 1024 {
                write_http(&mut stream, 413, "text/plain", b"file size out of bounds").await?;
                return Ok(());
            }
            let saved = stream_upload_to_downloads(
                &mut stream,
                leftover,
                expected,
                &pending.file_name,
                &state.downloads_dir,
            )
            .await?;
            if let Some(toasts) = &state.toasts {
                toasts.post(toast::Cmd::File { path: saved });
            }
            write_http(&mut stream, 200, "text/plain", b"OK").await?;
        }
        ("POST", "/api/localsend/v2/cancel") => {
            let params = parse_query(query);
            if let Some(session_id) = params.get("sessionId") {
                state.sessions.lock().unwrap().remove(session_id);
            }
            write_http(&mut stream, 200, "text/plain", b"OK").await?;
        }
        _ => {
            write_http(&mut stream, 404, "text/plain", b"not found").await?;
        }
    }
    Ok(())
}

async fn stream_upload_to_downloads(
    stream: &mut TcpStream,
    leftover: &[u8],
    total: u64,
    raw_name: &str,
    downloads_dir: &Path,
) -> Result<PathBuf> {
    std::fs::create_dir_all(downloads_dir)?;
    let safe_name = file::sanitise_name(raw_name);
    let scratch = downloads_dir.join(format!("conduit-ls-{}.part", random_hex(8)));
    let mut out = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&scratch)
        .await?;
    let mut hasher = Sha256::new();
    let mut written: u64 = 0;
    let take_left = leftover.len().min(total as usize);
    if take_left > 0 {
        out.write_all(&leftover[..take_left]).await?;
        hasher.update(&leftover[..take_left]);
        written += take_left as u64;
    }
    let mut buf = vec![0u8; 32 * 1024];
    while written < total {
        let want = (total - written).min(buf.len() as u64) as usize;
        let n = stream.read(&mut buf[..want]).await?;
        if n == 0 {
            drop(out);
            let _ = tokio::fs::remove_file(&scratch).await;
            bail!("LocalSend upload ended early ({written}/{total} B)");
        }
        out.write_all(&buf[..n]).await?;
        hasher.update(&buf[..n]);
        written += n as u64;
    }
    out.flush().await?;
    drop(out);
    let _digest = hasher.finalize();
    let dest = file::unique_destination(downloads_dir, &safe_name)?;
    tokio::fs::rename(&scratch, &dest).await?;
    info!(path = %dest.display(), bytes = total, "LocalSend file received");
    Ok(dest)
}

/// Sends one local file to a LocalSend v2.1 HTTP peer (`host:port`).
pub async fn send_file_to_peer(
    target: &str,
    path: &Path,
    alias: &str,
    fingerprint: &str,
) -> Result<()> {
    let canonical = file::validate_outbound(path)?;
    let meta = std::fs::metadata(&canonical)?;
    let size = meta.len();
    let name = canonical
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let prep_body = format!(
        r#"{{"info":{},"files":{{"f1":{{"id":"f1","fileName":"{}","size":{},"fileType":"application/octet-stream"}}}}}}"#,
        info_json(alias, fingerprint, DEFAULT_PORT, false),
        escape_json(&name),
        size
    );
    let prep_resp = http_post(
        target,
        "/api/localsend/v2/prepare-upload",
        "application/json",
        prep_body.as_bytes(),
    )
    .await?;
    let session_id = extract_json_str(&prep_resp, "sessionId")
        .ok_or_else(|| anyhow!("LocalSend peer rejected prepare-upload: {prep_resp}"))?;
    let token = extract_json_str(&prep_resp, "f1")
        .ok_or_else(|| anyhow!("LocalSend peer returned no upload token"))?;

    let mut sock = TcpStream::connect(target)
        .await
        .with_context(|| format!("connecting to LocalSend peer {target}"))?;
    let req = format!(
        "POST /api/localsend/v2/upload?sessionId={session_id}&fileId=f1&token={token} HTTP/1.1\r\nHost: {target}\r\nContent-Type: application/octet-stream\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
    );
    sock.write_all(req.as_bytes()).await?;
    let mut f = tokio::fs::File::open(&canonical).await?;
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        let n = f.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        sock.write_all(&buf[..n]).await?;
    }
    sock.flush().await?;
    let mut resp = Vec::new();
    sock.read_to_end(&mut resp).await?;
    let resp_str = String::from_utf8_lossy(&resp);
    if !resp_str.starts_with("HTTP/1.1 200") && !resp_str.starts_with("HTTP/1.0 200") {
        bail!(
            "LocalSend upload failed: {}",
            resp_str.lines().next().unwrap_or_default()
        );
    }
    Ok(())
}

async fn http_post(target: &str, path: &str, content_type: &str, body: &[u8]) -> Result<String> {
    let mut sock = TcpStream::connect(target)
        .await
        .with_context(|| format!("connecting to LocalSend peer {target}"))?;
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {target}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    sock.write_all(req.as_bytes()).await?;
    sock.write_all(body).await?;
    sock.flush().await?;
    let mut resp = Vec::new();
    sock.read_to_end(&mut resp).await?;
    let text = String::from_utf8_lossy(&resp);
    let (_, body_part) = text.split_once("\r\n\r\n").unwrap_or(("", &text));
    Ok(body_part.to_owned())
}

fn record_peer(state: &SharedState, peer: LocalSendPeer) {
    let mut guard = state.peers.lock().unwrap();
    if guard.len() >= MAX_PEERS && !guard.contains_key(&peer.fingerprint) {
        if let Some(oldest) = guard
            .iter()
            .min_by_key(|(_, p)| p.last_seen_ms)
            .map(|(k, _)| k.clone())
        {
            guard.remove(&oldest);
        }
    }
    guard.insert(peer.fingerprint.clone(), peer);
    let mut body = String::new();
    let mut list: Vec<&LocalSendPeer> = guard.values().collect();
    list.sort_by(|a, b| a.alias.cmp(&b.alias));
    for p in list {
        let alias = p.alias.replace(['\t', '\r', '\n'], " ");
        let model = p.device_model.replace(['\t', '\r', '\n'], " ");
        body.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            p.fingerprint, alias, p.ip, p.port, p.protocol, model, p.last_seen_ms
        ));
    }
    let dest = state.data_dir.join(PEERS_FILE);
    let tmp = state.data_dir.join(format!("{PEERS_FILE}.tmp"));
    if std::fs::write(&tmp, body).is_ok() {
        let _ = std::fs::rename(&tmp, &dest);
    }
}

async fn read_bounded_body(
    stream: &mut TcpStream,
    leftover: &[u8],
    content_length: u64,
    max: usize,
) -> Result<Vec<u8>> {
    let want = (content_length as usize).min(max);
    let mut out = Vec::with_capacity(want);
    let take = leftover.len().min(want);
    out.extend_from_slice(&leftover[..take]);
    while out.len() < want {
        let mut buf = vec![0u8; (want - out.len()).min(4096)];
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

async fn write_http(stream: &mut TcpStream, status: u16, ct: &str, body: &[u8]) -> Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await?;
    Ok(())
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_query(q: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for part in q.split('&') {
        if let Some((k, v)) = part.split_once('=') {
            out.insert(k.to_owned(), percent_decode(v));
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Ok(s_hex), true) = (std::str::from_utf8(&bytes[i + 1..i + 3]), true) {
                if let Ok(v) = u8::from_str_radix(s_hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_announcement(json: &str, ip: IpAddr) -> Option<(LocalSendPeer, bool)> {
    let fingerprint = extract_json_str(json, "fingerprint")?;
    let alias = extract_json_str(json, "alias")?;
    if fingerprint.is_empty() || alias.is_empty() {
        return None;
    }
    let port = extract_json_u64(json, "port").unwrap_or(DEFAULT_PORT as u64) as u16;
    let protocol = extract_json_str(json, "protocol").unwrap_or_else(|| "http".into());
    let device_model = extract_json_str(json, "deviceModel").unwrap_or_default();
    let announce = json.contains(r#""announce":true"#) || json.contains(r#""announce": true"#);
    Some((
        LocalSendPeer {
            fingerprint,
            alias,
            ip: ip.to_string(),
            port,
            protocol,
            device_model,
            last_seen_ms: now_ms(),
        },
        announce,
    ))
}

fn parse_prepare_files(json: &str) -> Vec<(String, String, u64)> {
    let mut out = Vec::new();
    let Some(files_idx) = json.find(r#""files""#) else {
        return out;
    };
    let slice = &json[files_idx..];
    let mut cursor = 0usize;
    while let Some(rel) = slice[cursor..].find(r#""fileName""#) {
        let start = cursor + rel;
        let window_start = start.saturating_sub(128);
        let window_end = (start + 512).min(slice.len());
        let block = &slice[window_start..window_end];
        let id = extract_json_str(block, "id").unwrap_or_else(|| format!("f{}", out.len() + 1));
        let name = extract_json_str(&slice[start..window_end], "fileName").unwrap_or_default();
        let size = extract_json_u64(&slice[start..window_end], "size").unwrap_or(0);
        if !name.is_empty() {
            out.push((id, name, size));
        }
        cursor = start + 10;
        if out.len() >= 64 {
            break;
        }
    }
    out
}

fn extract_json_str(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let idx = json.find(&needle)?;
    let rest = &json[idx + needle.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    if !after.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut chars = after[1..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => {
                if let Some(esc) = chars.next() {
                    out.push(esc);
                }
            }
            _ => out.push(c),
        }
    }
    None
}

fn extract_json_u64(json: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\"");
    let idx = json.find(&needle)?;
    let rest = &json[idx + needle.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\""),
            '\\' => out.push_str("\\"),
            '\n' => out.push_str("\n"),
            '\r' => out.push_str("\r"),
            '\t' => out.push_str("\t"),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    out
}

fn random_hex(n: usize) -> String {
    let bytes = crate::transfer::new_id().unwrap_or_else(|_| vec![0x42; 16]);
    let mut out = String::with_capacity(n * 2);
    for b in bytes.iter().take(n) {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_announcement_and_prepare_upload_payloads() {
        let json = info_json("Log PC", "abc123", 53317, true);
        let (peer, announce) =
            parse_announcement(&json, IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))).unwrap();
        assert_eq!(peer.alias, "Log PC");
        assert_eq!(peer.fingerprint, "abc123");
        assert_eq!(peer.port, 53317);
        assert!(announce);

        let prep = r#"{"info":{},"files":{"id1":{"id":"id1","fileName":"notes.txt","size":42}}}"#;
        let files = parse_prepare_files(prep);
        assert_eq!(files, vec![("id1".into(), "notes.txt".into(), 42)]);
        assert_eq!(
            parse_query("sessionId=s1&fileId=id1&token=t%201")
                .get("token")
                .unwrap(),
            "t 1"
        );
    }
}
