//! On-demand GitHub Releases update check, SHA-256 verification, and peer `update.hint`.
//!
//! Strictly user-triggered or driven by an authenticated peer's `UPDATE_HINT` frame:
//! never runs a background polling loop, never auto-downloads installers, and never opens
//! unvalidated external URLs.

use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::io::Read as _;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::wire::pb;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const STATUS_FILE: &str = "update-status.txt";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const LATEST_API_URL: &str = "https://api.github.com/repos/nonlog/Conduit/releases/latest";
pub const RELEASES_PREFIX: &str = "https://github.com/nonlog/Conduit/releases/";
pub const DOWNLOAD_PREFIX: &str = "https://github.com/nonlog/Conduit/releases/download/";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub digest: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub html_url: String,
    pub body: String,
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateStatus {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub sha256: String,
    pub notes: String,
    pub source: String,
    pub error: String,
    pub checked_ms: u64,
}

pub fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next().unwrap_or_default();
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(curr), Some(cand)) => cand > curr,
        _ => false,
    }
}

pub fn is_valid_release_url(url: &str) -> bool {
    let url = url.trim();
    url.starts_with(RELEASES_PREFIX)
        && url.len() <= 512
        && !url.contains("..")
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub fn is_valid_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn one_line(value: &str, max_chars: usize) -> String {
    let cleaned: String = value
        .replace(['\t', '\r', '\n'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    cleaned.chars().take(max_chars).collect()
}

pub fn write_status(dir: &Path, status: &UpdateStatus) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let body = format!(
        "current_version={}\nlatest_version={}\nupdate_available={}\nrelease_url={}\nsha256={}\nnotes={}\nsource={}\nerror={}\nchecked_ms={}\n",
        one_line(&status.current_version, 64),
        one_line(&status.latest_version, 64),
        status.update_available,
        one_line(&status.release_url, 512),
        one_line(&status.sha256, 64),
        one_line(&status.notes, 240),
        one_line(&status.source, 32),
        one_line(&status.error, 240),
        status.checked_ms,
    );
    let path = dir.join(STATUS_FILE);
    let temp = dir.join("update-status.txt.tmp");
    std::fs::write(&temp, body).with_context(|| format!("writing {}", temp.display()))?;
    std::fs::rename(&temp, &path)
        .with_context(|| format!("moving {} to {}", temp.display(), path.display()))
}

fn curl_get(url: &str, proxy: Option<&str>, max_bytes: usize) -> Result<String> {
    let mut cmd = Command::new("curl.exe");
    cmd.creation_flags(CREATE_NO_WINDOW).args([
        "--silent",
        "--show-error",
        "--fail",
        "--location",
        "--max-time",
        "15",
        "-H",
        "Accept: application/vnd.github+json",
        "-H",
        &format!("User-Agent: Conduit-Windows/{CURRENT_VERSION}"),
    ]);
    if let Some(proxy) = proxy.map(str::trim).filter(|p| !p.is_empty()) {
        cmd.args(["--proxy", proxy]);
    }
    cmd.arg(url);
    let output = cmd
        .output()
        .context("running curl.exe for GitHub Releases")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        bail!(
            "update check failed: {}",
            if stderr.is_empty() {
                "HTTP request failed".to_owned()
            } else {
                stderr
            }
        );
    }
    if output.stdout.len() > max_bytes {
        bail!("update response exceeded bounded limit");
    }
    String::from_utf8(output.stdout).context("update response is not valid UTF-8")
}

pub fn check_github_latest(dir: &Path, proxy: Option<&str>) -> Result<UpdateStatus> {
    let checked_ms = now_ms();
    let raw = match curl_get(LATEST_API_URL, proxy, 512 * 1024) {
        Ok(body) => body,
        Err(err) => {
            let status = UpdateStatus {
                current_version: CURRENT_VERSION.to_owned(),
                source: "github".to_owned(),
                error: one_line(&format!("{err:#}"), 200),
                checked_ms,
                ..Default::default()
            };
            let _ = write_status(dir, &status);
            return Err(err);
        }
    };
    let release = parse_github_release_json(&raw)?;
    let latest_version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_owned();
    let release_url = if is_valid_release_url(&release.html_url) {
        release.html_url.clone()
    } else {
        format!("{RELEASES_PREFIX}tag/{}", release.tag_name.trim())
    };
    if !is_valid_release_url(&release_url) {
        bail!("release URL failed validation");
    }
    let mut sha256 = pick_windows_asset_digest(&release.assets).unwrap_or_default();
    if sha256.is_empty() {
        if let Some(sums_asset) = release.assets.iter().find(|a| {
            a.name.eq_ignore_ascii_case("SHA256SUMS")
                || a.name.eq_ignore_ascii_case("SHA256SUMS.txt")
        }) {
            if sums_asset.download_url.starts_with(DOWNLOAD_PREFIX) {
                if let Ok(sums_body) = curl_get(&sums_asset.download_url, proxy, 64 * 1024) {
                    if let Some((_, hash)) = pick_windows_sha256(&parse_sha256sums(&sums_body)) {
                        sha256 = hash;
                    }
                }
            }
        }
    }
    let update_available = is_newer(CURRENT_VERSION, &latest_version);
    let status = UpdateStatus {
        current_version: CURRENT_VERSION.to_owned(),
        latest_version,
        update_available,
        release_url,
        sha256,
        notes: one_line(release.body.lines().next().unwrap_or_default(), 200),
        source: "github".to_owned(),
        error: String::new(),
        checked_ms,
    };
    write_status(dir, &status)?;
    Ok(status)
}

pub fn record_peer_hint(dir: &Path, hint: &pb::UpdateHint) -> Result<Option<UpdateStatus>> {
    let version = hint.version.trim().trim_start_matches(['v', 'V']);
    if parse_semver(version).is_none() {
        bail!("ignoring peer update hint with invalid semver");
    }
    if !is_valid_release_url(&hint.release_url) {
        bail!("ignoring peer update hint with untrusted release URL");
    }
    let sha256 = hint.sha256.trim().to_ascii_lowercase();
    if !sha256.is_empty() && !is_valid_sha256_hex(&sha256) {
        bail!("ignoring peer update hint with malformed SHA-256");
    }
    if !is_newer(CURRENT_VERSION, version) {
        return Ok(None);
    }
    let platform = match hint.source_platform.trim().to_ascii_lowercase().as_str() {
        "android" => "peer-android",
        "windows" => "peer-windows",
        _ => "peer",
    };
    let status = UpdateStatus {
        current_version: CURRENT_VERSION.to_owned(),
        latest_version: version.to_owned(),
        update_available: true,
        release_url: hint.release_url.trim().to_owned(),
        sha256,
        notes: one_line(&hint.notes, 200),
        source: platform.to_owned(),
        error: String::new(),
        checked_ms: now_ms(),
    };
    write_status(dir, &status)?;
    Ok(Some(status))
}

pub fn parse_sha256sums(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let Some(hash) = parts.next() else { continue };
        let Some(rest) = parts.next() else { continue };
        let name = rest.trim().trim_start_matches('*');
        if is_valid_sha256_hex(hash) && !name.is_empty() {
            out.push((name.to_owned(), hash.to_ascii_lowercase()));
        }
    }
    out
}

fn pick_windows_sha256(entries: &[(String, String)]) -> Option<(String, String)> {
    entries
        .iter()
        .find(|(name, _)| {
            let lower = name.to_ascii_lowercase();
            lower.contains("windows") || lower.ends_with(".exe") || lower.ends_with(".zip")
        })
        .or_else(|| entries.first())
        .cloned()
}

fn pick_windows_asset_digest(assets: &[ReleaseAsset]) -> Option<String> {
    assets
        .iter()
        .filter(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.contains("windows") || lower.ends_with(".exe") || lower.ends_with(".zip")
        })
        .find_map(|a| {
            let hex = a
                .digest
                .trim()
                .strip_prefix("sha256:")
                .unwrap_or(a.digest.trim());
            is_valid_sha256_hex(hex).then(|| hex.to_ascii_lowercase())
        })
}

pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<String> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if !is_valid_sha256_hex(&expected) {
        bail!("expected SHA-256 must be 64 hex characters");
    }
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("opening {} for SHA-256 verification", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual != expected {
        bail!("SHA-256 mismatch: expected {expected}, got {actual}");
    }
    Ok(actual)
}

/// Minimal zero-dependency extractor for the GitHub Releases `/releases/latest` JSON payload.
pub fn parse_github_release_json(json: &str) -> Result<ReleaseInfo> {
    let tag_name = extract_top_level_string(json, "tag_name")
        .context("GitHub release JSON missing tag_name")?;
    let html_url = extract_top_level_string(json, "html_url").unwrap_or_default();
    let body = extract_top_level_string(json, "body").unwrap_or_default();
    let assets = extract_assets(json);
    Ok(ReleaseInfo {
        tag_name,
        html_url,
        body,
        assets,
    })
}

fn parse_json_string(bytes: &[u8], start_quote: usize) -> Option<(String, usize)> {
    if bytes.get(start_quote) != Some(&b'"') {\n        return None;\n    }\n    let mut i = start_quote + 1;\n    let mut out = String::new();\n    while i < bytes.len() {\n        match bytes[i] {\n            b'"' => return Some((out, i + 1)),
            b'\\' => {
                i += 1;
                if i >= bytes.len() {
                    return None;
                }
                match bytes[i] {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'b' => out.push(''),
                    b'f' => out.push(''),
                    b'u' if i + 4 < bytes.len() => {
                        if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 5]) {
                            if let Ok(code) = u32::from_str_radix(hex, 16) {
                                if let Some(ch) = char::from_u32(code) {
                                    out.push(ch);
                                }
                            }
                        }
                        i += 4;
                    }
                    other => out.push(other as char),
                }
                i += 1;
            }
            b if b < 0x80 => {
                out.push(b as char);
                i += 1;
            }
            _ => {
                let rest = std::str::from_utf8(&bytes[i..]).ok()?;
                let ch = rest.chars().next()?;
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    None
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn extract_top_level_string(json: &str, wanted_key: &str) -> Option<String> {
    let bytes = json.as_bytes();
    let mut depth_obj: i32 = 0;
    let mut depth_arr: i32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                depth_obj += 1;
                i += 1;
            }
            b'}' => {
                depth_obj -= 1;
                i += 1;
            }
            b'[' => {
                depth_arr += 1;
                i += 1;
            }
            b']' => {
                depth_arr -= 1;
                i += 1;
            }
            b'"' => {\n                let (text, next) = parse_json_string(bytes, i)?;\n                i = skip_ws(bytes, next);\n                if depth_obj == 1 && depth_arr == 0 && bytes.get(i) == Some(&b':') {\n                    let val_pos = skip_ws(bytes, i + 1);\n                    if text == wanted_key && bytes.get(val_pos) == Some(&b'"') {
                        let (val, _) = parse_json_string(bytes, val_pos)?;
                        return Some(val);
                    }
                }
            }
            _ => i += 1,
        }
    }
    None
}

fn extract_assets(json: &str) -> Vec<ReleaseAsset> {
    let bytes = json.as_bytes();
    let mut depth_obj: i32 = 0;
    let mut depth_arr: i32 = 0;
    let mut i = 0;
    let mut assets_start = None;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                depth_obj += 1;
                i += 1;
            }
            b'}' => {
                depth_obj -= 1;
                i += 1;
            }
            b'[' => {
                depth_arr += 1;
                i += 1;
            }
            b']' => {
                depth_arr -= 1;
                i += 1;
            }
            b'"' => {\n                let Some((text, next)) = parse_json_string(bytes, i) else {\n                    break;\n                };\n                i = skip_ws(bytes, next);\n                if depth_obj == 1\n                    && depth_arr == 0\n                    && text == "assets"\n                    && bytes.get(i) == Some(&b':')\n                {\n                    let arr_pos = skip_ws(bytes, i + 1);\n                    if bytes.get(arr_pos) == Some(&b'[') {\n                        assets_start = Some(arr_pos + 1);\n                        break;\n                    }\n                }\n            }\n            _ => i += 1,\n        }\n    }\n    let Some(mut pos) = assets_start else {\n        return Vec::new();\n    };\n    let mut assets = Vec::new();\n    let mut obj_depth: i32 = 0;\n    let mut current: Option<ReleaseAsset> = None;\n    while pos < bytes.len() {\n        match bytes[pos] {\n            b']' if obj_depth == 0 => break,\n            b'{' => {\n                obj_depth += 1;\n                if obj_depth == 1 {\n                    current = Some(ReleaseAsset::default());\n                }\n                pos += 1;\n            }\n            b'}' => {\n                if obj_depth == 1 {\n                    if let Some(asset) = current.take() {\n                        if !asset.name.is_empty() {\n                            assets.push(asset);\n                        }\n                    }\n                }\n                obj_depth -= 1;\n                pos += 1;\n            }\n            b'"' => {
                let Some((text, next)) = parse_json_string(bytes, pos) else {
                    break;
                };
                pos = skip_ws(bytes, next);
                if obj_depth == 1 && bytes.get(pos) == Some(&b':') {
                    let val_pos = skip_ws(bytes, pos + 1);
                    if bytes.get(val_pos) == Some(&b'"') {\n                        if let Some((val, after)) = parse_json_string(bytes, val_pos) {\n                            if let Some(asset) = current.as_mut() {\n                                match text.as_str() {\n                                    "name" => asset.name = val,\n                                    "browser_download_url" => asset.download_url = val,\n                                    "digest" => asset.digest = val,\n                                    _ => {}\n                                }\n                            }\n                            pos = after;\n                            continue;\n                        }\n                    }\n                }\n            }\n            _ => pos += 1,\n        }\n    }\n    assets\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn compares_semver_cleanly() {\n        assert_eq!(parse_semver("v0.1.33"), Some((0, 1, 33)));\n        assert_eq!(parse_semver("0.2.0-rc1"), Some((0, 2, 0)));\n        assert!(is_newer("0.1.32", "v0.1.33"));\n        assert!(is_newer("0.1.32", "0.2.0"));\n        assert!(!is_newer("0.1.32", "0.1.32"));\n        assert!(!is_newer("0.1.32", "0.1.31"));\n        assert!(!is_newer("0.1.32", "invalid"));\n    }\n\n    #[test]\n    fn validates_github_release_urls_strictly() {\n        assert!(is_valid_release_url(\n            "https://github.com/nonlog/Conduit/releases/tag/v0.1.33"\n        ));\n        assert!(!is_valid_release_url(\n            "https://evil.example/releases/v0.1.33"\n        ));\n        assert!(!is_valid_release_url(\n            "https://github.com/nonlog/Conduit/releases/../other"
        ));
        assert!(!is_valid_release_url("javascript:alert(1)"));\n    }\n\n    #[test]\n    fn parses_github_release_json_and_assets() {\n        let payload = r#"{
            "tag_name": "v0.1.33",
            "html_url": "https://github.com/nonlog/Conduit/releases/tag/v0.1.33",
            "author": { "name": "ignored" },
            "body": "Phase 3 diagnostics\nSecond line",
            "assets": [
                {
                    "name": "conduit-windows-x64.zip",
                    "digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                    "browser_download_url": "https://github.com/nonlog/Conduit/releases/download/v0.1.33/conduit-windows-x64.zip"
                },
                {
                    "name": "SHA256SUMS",
                    "browser_download_url": "https://github.com/nonlog/Conduit/releases/download/v0.1.33/SHA256SUMS"
                }
            ]
        }"#;\n        let info = parse_github_release_json(payload).unwrap();\n        assert_eq!(info.tag_name, "v0.1.33");\n        assert_eq!(info.assets.len(), 2);\n        assert_eq!(\n            pick_windows_asset_digest(&info.assets).as_deref(),\n            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")\n        );\n    }\n\n    #[test]\n    fn parses_sha256sums_and_verifies_file_hash() {\n        let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";\n        let sums = parse_sha256sums(&format!(\n            "{hash}  conduit-windows-x64.zip
"\n        ));\n        assert_eq!(sums.len(), 1);\n        assert_eq!(sums[0].0, "conduit-windows-x64.zip");\n        let path = std::env::temp_dir().join(format!("conduit-sha-{}.bin", std::process::id()));\n        std::fs::write(&path, b"abc").unwrap();\n        assert_eq!(verify_file_sha256(&path, hash).unwrap(), hash);\n        assert!(verify_file_sha256(&path, &"0".repeat(64)).is_err());\n        let _ = std::fs::remove_file(&path);\n    }\n\n    #[test]\n    fn peer_update_hint_rejects_untrusted_url_and_persists_newer_release() {\n        let dir =\n            std::env::temp_dir().join(format!("conduit-upd-{}-{}", std::process::id(), now_ms()));\n        let bad = pb::UpdateHint {\n            version: "9.9.9".into(),\n            release_url: "https://attacker.test/conduit".into(),\n            ..Default::default()\n        };\n        assert!(record_peer_hint(&dir, &bad).is_err());\n        let good = pb::UpdateHint {\n            version: "9.9.9".into(),\n            release_url: "https://github.com/nonlog/Conduit/releases/tag/v9.9.9".into(),\n            sha256: "a".repeat(64),\n            notes: "New release".into(),\n            source_platform: "android".into(),\n            timestamp_ms: 1,\n        };\n        let saved = record_peer_hint(&dir, &good).unwrap().unwrap();\n        assert!(saved.update_available);\n        assert_eq!(saved.source, "peer-android");\n        let raw = std::fs::read_to_string(dir.join(STATUS_FILE)).unwrap();\n        assert!(raw.contains(\n            "latest_version=9.9.9
"\n        ));\n        let _ = std::fs::remove_dir_all(&dir);\n    }\n}\n