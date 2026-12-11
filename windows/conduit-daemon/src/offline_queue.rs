//! Persistent offline "Waiting to send" queue.
//!
//! Event-driven only: items are appended when no live session exists for a peer and
//! drained once when that peer's Noise session authenticates. Zero timers or polling.

use anyhow::{Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const FILE_NAME: &str = "offline-queue.tsv";
pub const MAX_ITEMS: usize = 64;
const MAX_CLIP_BYTES: usize = 64_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueuedPayload {
    File {
        path: PathBuf,
        relative_path: Option<String>,
        resume_token: Option<Vec<u8>>,
    },
    Url {
        url: String,
        title: String,
    },
    ClipboardText {
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedItem {
    pub id: String,
    pub peer_id: String, // "*" means any authenticated peer
    pub created_ms: u64,
    pub payload: QueuedPayload,
}

impl QueuedItem {
    pub fn kind_label(&self) -> &'static str {
        match self.payload {
            QueuedPayload::File { .. } => "file",
            QueuedPayload::Url { .. } => "url",
            QueuedPayload::ClipboardText { .. } => "clipboard",
        }
    }

    pub fn display_label(&self) -> String {
        match &self.payload {
            QueuedPayload::File {
                path,
                relative_path,
                ..
            } => relative_path.clone().unwrap_or_else(|| {
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string())
            }),
            QueuedPayload::Url { url, title } => {
                if title.trim().is_empty() {
                    url.clone()
                } else {
                    format!("{title} ({url})")
                }
            }
            QueuedPayload::ClipboardText { text } => {
                let preview: String = text.chars().take(48).collect();
                format!("Clipboard: {}", preview.replace(['\r', '\n'], " "))
            }
        }
    }
}

pub struct OfflineQueue {
    dir: PathBuf,
    items: Mutex<VecDeque<QueuedItem>>,
}

impl OfflineQueue {
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE_NAME);
        let items = std::fs::read_to_string(&path)
            .map(|body| parse_tsv(&body))
            .unwrap_or_default();
        Self {
            dir: dir.to_path_buf(),
            items: Mutex::new(items),
        }
    }

    pub fn enqueue_file(
        &self,
        peer_id: Option<&str>,
        path: PathBuf,
        relative_path: Option<String>,
        resume_token: Option<Vec<u8>>,
    ) -> Result<QueuedItem> {
        let item = QueuedItem {
            id: next_id(),
            peer_id: peer_id.unwrap_or("*").to_owned(),
            created_ms: now_ms(),
            payload: QueuedPayload::File {
                path,
                relative_path,
                resume_token,
            },
        };
        self.push(item.clone(), false)?;
        Ok(item)
    }

    pub fn enqueue_url(
        &self,
        peer_id: Option<&str>,
        url: String,
        title: String,
    ) -> Result<QueuedItem> {
        let item = QueuedItem {
            id: next_id(),
            peer_id: peer_id.unwrap_or("*").to_owned(),
            created_ms: now_ms(),
            payload: QueuedPayload::Url { url, title },
        };
        self.push(item.clone(), false)?;
        Ok(item)
    }

    /// Replaces any previously queued clipboard text for the same target so reconnecting
    /// delivers only the latest offline copy rather than replaying stale clipboard history.
    pub fn enqueue_clipboard_text(
        &self,
        peer_id: Option<&str>,
        text: String,
    ) -> Result<Option<QueuedItem>> {
        if text.is_empty() || text.len() > MAX_CLIP_BYTES {
            return Ok(None);
        }
        let item = QueuedItem {
            id: next_id(),
            peer_id: peer_id.unwrap_or("*").to_owned(),
            created_ms: now_ms(),
            payload: QueuedPayload::ClipboardText { text },
        };
        self.push(item.clone(), true)?;
        Ok(Some(item))
    }

    fn push(&self, item: QueuedItem, replace_clipboard: bool) -> Result<()> {
        let mut guard = self.items.lock().unwrap();
        if replace_clipboard {
            guard.retain(|existing| {
                !(existing.peer_id == item.peer_id
                    && matches!(existing.payload, QueuedPayload::ClipboardText { .. }))
            });
        }
        while guard.len() >= MAX_ITEMS {
            guard.pop_front();
        }
        guard.push_back(item);
        persist_locked(&self.dir, &guard)
    }

    pub fn drain_for_peer(&self, peer_id: &str) -> Vec<QueuedItem> {
        let mut guard = self.items.lock().unwrap();
        let mut matched = Vec::new();
        let mut remaining = VecDeque::with_capacity(guard.len());
        while let Some(item) = guard.pop_front() {
            if item.peer_id == "*" || item.peer_id == peer_id {
                matched.push(item);
            } else {
                remaining.push_back(item);
            }
        }
        *guard = remaining;
        if !matched.is_empty() {
            let _ = persist_locked(&self.dir, &guard);
        }
        matched
    }

    pub fn list(&self) -> Vec<QueuedItem> {
        self.items.lock().unwrap().iter().cloned().collect()
    }

    pub fn remove(&self, id: &str) -> Result<bool> {
        let mut guard = self.items.lock().unwrap();
        let before = guard.len();
        guard.retain(|item| item.id != id);
        let removed = guard.len() != before;
        if removed {
            persist_locked(&self.dir, &guard)?;
        }
        Ok(removed)
    }

    pub fn clear(&self) -> Result<usize> {
        let mut guard = self.items.lock().unwrap();
        let count = guard.len();
        guard.clear();
        persist_locked(&self.dir, &guard)?;
        Ok(count)
    }

    pub fn len(&self) -> usize {
        self.items.lock().unwrap().len()
    }
}

fn persist_locked(dir: &Path, items: &VecDeque<QueuedItem>) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut body = String::new();
    for item in items {
        let (kind, a, b, c) = match &item.payload {
            QueuedPayload::File {
                path,
                relative_path,
                resume_token,
            } => (
                "file",
                URL_SAFE_NO_PAD.encode(path.to_string_lossy().as_bytes()),
                relative_path
                    .as_deref()
                    .map(|s| URL_SAFE_NO_PAD.encode(s.as_bytes()))
                    .unwrap_or_default(),
                resume_token.as_deref().map(encode_hex).unwrap_or_default(),
            ),
            QueuedPayload::Url { url, title } => (
                "url",
                URL_SAFE_NO_PAD.encode(url.as_bytes()),
                URL_SAFE_NO_PAD.encode(title.as_bytes()),
                String::new(),
            ),
            QueuedPayload::ClipboardText { text } => (
                "clipboard",
                URL_SAFE_NO_PAD.encode(text.as_bytes()),
                String::new(),
                String::new(),
            ),
        };
        let label = item.display_label().replace(['\t', '\r', '\n'], " ");
        body.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            item.id, kind, item.peer_id, item.created_ms, label, a, b, c
        ));
    }
    static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let dest = dir.join(FILE_NAME);
    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!("{FILE_NAME}.{}.{}.tmp", std::process::id(), seq));
    std::fs::write(&tmp, body).with_context(|| format!("writing {}", tmp.display()))?;
    if let Err(err) = std::fs::rename(&tmp, &dest) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err).with_context(|| format!("publishing {}", dest.display()));
    }
    Ok(())
}

fn parse_tsv(body: &str) -> VecDeque<QueuedItem> {
    let mut out = VecDeque::new();
    for line in body.lines() {
        if out.len() >= MAX_ITEMS {
            break;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 8 {
            continue;
        }
        let id = cols[0].trim();
        let kind = cols[1].trim();
        let peer_id = cols[2].trim();
        let Ok(created_ms) = cols[3].trim().parse::<u64>() else {
            continue;
        };
        if id.is_empty() || peer_id.is_empty() {
            continue;
        }
        let decode_str = |s: &str| -> Option<String> {
            let bytes = URL_SAFE_NO_PAD.decode(s).ok()?;
            String::from_utf8(bytes).ok()
        };
        let payload = match kind {
            "file" => {
                let Some(path) = decode_str(cols[5]) else {
                    continue;
                };
                let relative_path = if cols[6].is_empty() {
                    None
                } else {
                    decode_str(cols[6])
                };
                let resume_token = if cols[7].is_empty() {
                    None
                } else {
                    decode_hex(cols[7])
                };
                QueuedPayload::File {
                    path: PathBuf::from(path),
                    relative_path,
                    resume_token,
                }
            }
            "url" => {
                let Some(url) = decode_str(cols[5]) else {
                    continue;
                };
                let title = decode_str(cols[6]).unwrap_or_default();
                QueuedPayload::Url { url, title }
            }
            "clipboard" => {
                let Some(text) = decode_str(cols[5]) else {
                    continue;
                };
                QueuedPayload::ClipboardText { text }
            }
            _ => continue,
        };
        out.push_back(QueuedItem {
            id: id.to_owned(),
            peer_id: peer_id.to_owned(),
            created_ms,
            payload,
        });
    }
    out
}

fn next_id() -> String {
    match crate::transfer::new_id() {
        Ok(bytes) => encode_hex(&bytes[..8]),
        Err(_) => format!("{:x}", now_ms()),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "conduit-offline-queue-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn persists_dedupes_latest_clipboard_and_drains_by_peer() {
        let dir = scratch("roundtrip");
        let q = OfflineQueue::load(&dir);
        let f = q
            .enqueue_file(
                Some("peer-a"),
                PathBuf::from("C:\\tmp\\report.pdf"),
                Some("docs/report.pdf".into()),
                Some(vec![1, 2, 3, 4]),
            )
            .unwrap();
        q.enqueue_url(None, "https://example.com".into(), "Example".into())
            .unwrap();
        q.enqueue_clipboard_text(Some("peer-a"), "old clip".into())
            .unwrap();
        q.enqueue_clipboard_text(Some("peer-a"), "new clip".into())
            .unwrap();
        assert_eq!(q.len(), 3);

        // Reload from disk verifies atomic TSV persistence.
        let reloaded = OfflineQueue::load(&dir);
        assert_eq!(reloaded.len(), 3);
        let drained_b = reloaded.drain_for_peer("peer-b");
        assert_eq!(drained_b.len(), 1);
        assert!(matches!(drained_b[0].payload, QueuedPayload::Url { .. }));

        let drained_a = reloaded.drain_for_peer("peer-a");
        assert_eq!(drained_a.len(), 2);
        assert_eq!(drained_a[0].id, f.id);
        assert_eq!(
            drained_a[1].payload,
            QueuedPayload::ClipboardText {
                text: "new clip".into()
            }
        );
        assert_eq!(reloaded.len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
