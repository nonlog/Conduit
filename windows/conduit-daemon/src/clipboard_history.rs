//! Bounded, durable clipboard sync history for the Windows desktop UI.

use anyhow::{Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const HISTORY_FILE: &str = "clipboard-history.tsv";
const MAX_ENTRIES: usize = 200;
const MAX_TEXT_BYTES: usize = 32 * 1024;
const MAX_PREVIEW_CHARS: usize = 160;
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardRecord {
    pub id: String,
    pub timestamp_ms: u64,
    pub direction: String,
    pub peer_name: String,
    pub kind: String,
    pub preview: String,
    pub text: String,
    pub bytes: usize,
}

#[derive(Clone)]
pub struct ClipboardHistory {
    path: PathBuf,
    state: Arc<Mutex<Vec<ClipboardRecord>>>,
}

impl ClipboardHistory {
    pub fn open(dir: &Path) -> Self {
        let path = dir.join(HISTORY_FILE);
        let records = load_from_path(&path);
        Self {
            path,
            state: Arc::new(Mutex::new(records)),
        }
    }

    pub fn record_text(&self, direction: &str, peer_name: &str, text: &str) -> Result<()> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let stored = if text.len() > MAX_TEXT_BYTES {
            let mut end = MAX_TEXT_BYTES;
            while end > 0 && !text.is_char_boundary(end) {
                end -= 1;
            }
            text[..end].to_owned()
        } else {
            text.to_owned()
        };
        self.push_record(ClipboardRecord {
            id: next_id(),
            timestamp_ms: now_ms(),
            direction: clean_field(direction, "in"),
            peer_name: clean_field(peer_name, "Device"),
            kind: "text".to_owned(),
            preview: make_preview(trimmed),
            text: stored,
            bytes: text.len(),
        })
    }

    pub fn record_image(
        &self,
        direction: &str,
        peer_name: &str,
        bytes: usize,
        label: Option<&str>,
    ) -> Result<()> {
        let preview = label
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("Image ({})", human_bytes(bytes)));
        self.push_record(ClipboardRecord {
            id: next_id(),
            timestamp_ms: now_ms(),
            direction: clean_field(direction, "in"),
            peer_name: clean_field(peer_name, "Device"),
            kind: "image".to_owned(),
            preview,
            text: String::new(),
            bytes,
        })
    }

    fn push_record(&self, record: ClipboardRecord) -> Result<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(first) = guard.first() {
            if ((first.kind == "text" && record.kind == "text" && first.text == record.text)
                || (first.kind == "image"
                    && record.kind == "image"
                    && first.direction == record.direction
                    && first.bytes == record.bytes))
                && record.timestamp_ms.saturating_sub(first.timestamp_ms) < 3_000
            {
                return Ok(());
            }
        }
        guard.insert(0, record);
        if guard.len() > MAX_ENTRIES {
            guard.truncate(MAX_ENTRIES);
        }
        save_to_path(&self.path, &guard)
    }

    pub fn remove(&self, id: &str) -> Result<bool> {
        let id = id.trim();
        if id.is_empty() {
            return Ok(false);
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.len();
        guard.retain(|r| r.id != id);
        if guard.len() == before {
            return Ok(false);
        }
        save_to_path(&self.path, &guard)?;
        Ok(true)
    }

    pub fn clear(&self) -> Result<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.clear();
        save_to_path(&self.path, &guard)
    }
}

fn clean_field(raw: &str, fallback: &str) -> String {
    let clean: String = raw
        .replace([char::from(9), char::from(10), char::from(13)], " ")
        .trim()
        .chars()
        .take(64)
        .collect();
    if clean.is_empty() {
        fallback.to_owned()
    } else {
        clean
    }
}

fn make_preview(text: &str) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = collapsed.chars().take(MAX_PREVIEW_CHARS).collect();
    if collapsed.chars().count() > MAX_PREVIEW_CHARS {
        out.push_str("...");
    }
    out
}

fn human_bytes(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn next_id() -> String {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("clip-{}-{seq}", now_ms())
}

fn encode_b64(v: &str) -> String {
    URL_SAFE_NO_PAD.encode(v.as_bytes())
}
fn decode_b64(raw: &str) -> String {
    URL_SAFE_NO_PAD
        .decode(raw.as_bytes())
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_default()
}

fn load_from_path(path: &Path) -> Vec<ClipboardRecord> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let sep = char::from(9);
    raw.lines()
        .filter_map(|line| {
            let mut p = line.split(sep);
            let id = p.next()?.trim().to_owned();
            let timestamp_ms = p.next()?.trim().parse::<u64>().ok()?;
            let direction = p.next()?.trim().to_owned();
            let peer_name = p.next()?.trim().to_owned();
            let kind = p.next()?.trim().to_owned();
            let bytes = p.next()?.trim().parse::<usize>().ok().unwrap_or(0);
            let preview = decode_b64(p.next().unwrap_or_default());
            let text = decode_b64(p.next().unwrap_or_default());
            if id.is_empty() {
                return None;
            }
            Some(ClipboardRecord {
                id,
                timestamp_ms,
                direction,
                peer_name,
                kind,
                preview,
                text,
                bytes,
            })
        })
        .take(MAX_ENTRIES)
        .collect()
}

fn save_to_path(path: &Path, records: &[ClipboardRecord]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    let sep = char::from(9);
    let mut body = String::new();
    for r in records {
        body.push_str(&format!(
            "{}{sep}{}{sep}{}{sep}{}{sep}{}{sep}{}{sep}{}{sep}{}",
            r.id,
            r.timestamp_ms,
            r.direction,
            r.peer_name,
            r.kind,
            r.bytes,
            encode_b64(&r.preview),
            encode_b64(&r.text)
        ));
        body.push(char::from(10));
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("tsv.tmp.{}.{seq}", std::process::id()));
    let mut f =
        std::fs::File::create(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
    f.write_all(body.as_bytes())?;
    f.sync_all()?;
    drop(f);
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(path);
        std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn records_dedupes_and_reloads_clipboard_history() {
        let dir = std::env::temp_dir().join(format!(
            "conduit-clip-hist-test-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let hist = ClipboardHistory::open(&dir);
        hist.record_text("in", "OnePlus 12", "hello world").unwrap();
        hist.record_text("in", "OnePlus 12", "hello world").unwrap();
        hist.record_image("out", "marble", 20480, None).unwrap();
        let r = load_from_path(&dir.join(HISTORY_FILE));
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].kind, "image");
        assert_eq!(r[1].text, "hello world");
        hist.remove(&r[0].id).unwrap();
        assert_eq!(load_from_path(&dir.join(HISTORY_FILE)).len(), 1);
        hist.clear().unwrap();
        assert!(load_from_path(&dir.join(HISTORY_FILE)).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
