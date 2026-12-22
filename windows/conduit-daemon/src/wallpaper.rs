//! Wallpaper preview cache for paired phones and desktop computers.
//!
//! Wire payloads are intentionally tiny and content-addressed. Peers send a new preview only
//! after an authenticated connection (when the peer's cached hash differs) or when the local
//! wallpaper file changes. The native desktop watches both `data_dir` and `data_dir/wallpapers`.

use anyhow::{anyhow, Context as _, Result};
use sha2::Digest as _;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const FILE_NAME: &str = "wallpaper.jpg";
const PEER_DIR: &str = "wallpapers";
const MAX_PREVIEW_BYTES: usize = 56 * 1024;
const MAX_SOURCE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_THUMB_EDGE: u32 = 512;
const SHA256_BYTES: usize = 32;
const SPI_GETDESKWALLPAPER: u32 = 0x0073;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalStamp {
    pub path: PathBuf,
    pub size: u64,
    pub modified_secs: u64,
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

pub fn peer_file_name(peer_id: &str) -> String {
    let digest = sha2::Sha256::digest(peer_id.as_bytes());
    let mut name = String::with_capacity(20);
    for byte in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(&mut name, "{byte:02x}");
    }
    name.push_str(".jpg");
    name
}

pub fn peer_path(data_dir: &Path, peer_id: &str) -> PathBuf {
    data_dir.join(PEER_DIR).join(peer_file_name(peer_id))
}

fn cached_hash_at(file: &Path) -> Vec<u8> {
    let Ok(bytes) = std::fs::read(file) else {
        return Vec::new();
    };
    if !valid_jpeg(&bytes) || bytes.len() > MAX_PREVIEW_BYTES {
        return Vec::new();
    }
    sha2::Sha256::digest(&bytes).to_vec()
}

pub fn cached_hash(data_dir: &Path) -> Vec<u8> {
    cached_hash_at(&path(data_dir))
}

pub fn cached_hash_for_peer_or_legacy(data_dir: &Path, peer_id: &str) -> Vec<u8> {
    let per_peer = cached_hash_at(&peer_path(data_dir, peer_id));
    if !per_peer.is_empty() {
        per_peer
    } else {
        cached_hash(data_dir)
    }
}

fn store_at(target: &Path, preview: &crate::wire::pb::WallpaperPreview) -> Result<bool> {
    if preview.jpeg.is_empty() || preview.jpeg.len() > MAX_PREVIEW_BYTES {
        return Err(anyhow!(
            "wallpaper preview is {} B, expected 1..={MAX_PREVIEW_BYTES}",
            preview.jpeg.len()
        ));
    }
    if !valid_jpeg(&preview.jpeg) {
        return Err(anyhow!("wallpaper preview is not a JPEG"));
    }
    if preview.sha256.len() != SHA256_BYTES {
        return Err(anyhow!("wallpaper preview hash is not SHA-256"));
    }
    let actual = sha2::Sha256::digest(&preview.jpeg);
    if actual.as_slice() != preview.sha256.as_slice() {
        return Err(anyhow!("wallpaper preview hash mismatch"));
    }
    if cached_hash_at(target).as_slice() == actual.as_slice() {
        return Ok(false);
    }

    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    let temporary = target.with_extension("jpg.tmp");
    std::fs::write(&temporary, &preview.jpeg)
        .with_context(|| format!("writing {}", temporary.display()))?;
    if target.exists() {
        std::fs::remove_file(target).with_context(|| format!("replacing {}", target.display()))?;
    }
    std::fs::rename(&temporary, target)
        .with_context(|| format!("publishing {}", target.display()))?;
    Ok(true)
}

pub fn store(data_dir: &Path, preview: &crate::wire::pb::WallpaperPreview) -> Result<bool> {
    store_at(&path(data_dir), preview)
}

pub fn store_for_peer(
    data_dir: &Path,
    peer_id: &str,
    preview: &crate::wire::pb::WallpaperPreview,
) -> Result<bool> {
    if peer_id.is_empty() {
        return Err(anyhow!("empty peer id"));
    }
    store_at(&peer_path(data_dir, peer_id), preview)
}

fn local_wallpaper_path() -> Option<PathBuf> {
    let mut buf = vec![0u16; 1024];
    let ok = unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            buf.as_mut_ptr().cast(),
            0,
        )
    };
    if ok != 0 {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        if end > 0 {
            let candidate = PathBuf::from(String::from_utf16_lossy(&buf[..end]));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let appdata = std::env::var_os("APPDATA")?;
    let transcoded = PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Themes")
        .join("TranscodedWallpaper");
    transcoded.is_file().then_some(transcoded)
}

pub fn local_stamp() -> Option<LocalStamp> {
    let file = local_wallpaper_path()?;
    let meta = std::fs::metadata(&file).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_SOURCE_BYTES {
        return None;
    }
    let modified_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some(LocalStamp {
        path: file,
        size: meta.len(),
        modified_secs,
    })
}

pub fn build_local_preview() -> Option<(crate::wire::pb::WallpaperPreview, LocalStamp)> {
    let stamp = local_stamp()?;
    let bytes = std::fs::read(&stamp.path).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_SOURCE_BYTES {
        return None;
    }
    let jpeg = crate::image::wallpaper_thumbnail_jpeg(&bytes, MAX_THUMB_EDGE, MAX_PREVIEW_BYTES)
        .inspect_err(|e| {
            tracing::debug!(error = %e, path = %stamp.path.display(), "local wallpaper encode skipped");
        })
        .ok()?;
    if !valid_jpeg(&jpeg) || jpeg.len() > MAX_PREVIEW_BYTES {
        return None;
    }
    let sha256 = sha2::Sha256::digest(&jpeg).to_vec();
    Some((crate::wire::pb::WallpaperPreview { jpeg, sha256 }, stamp))
}

fn valid_jpeg(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes.starts_with(&[0xff, 0xd8, 0xff]) && bytes.ends_with(&[0xff, 0xd9])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_jpeg_preview() {
        let preview = crate::wire::pb::WallpaperPreview {
            jpeg: b"not-a-jpeg".to_vec(),
            sha256: sha2::Sha256::digest(b"not-a-jpeg").to_vec(),
        };
        let dir = std::env::temp_dir().join(format!("conduit-wallpaper-{}", std::process::id()));
        let result = store(&dir, &preview);
        assert!(result.is_err());
    }

    #[test]
    fn peer_file_name_is_fixed_safe_hex() {
        let a = peer_file_name("peer-a");
        let b = peer_file_name("../../escape");
        assert_eq!(a.len(), 20);
        assert_eq!(b.len(), 20);
        assert!(a.ends_with(".jpg"));
        assert!(b.ends_with(".jpg"));
        assert_ne!(a, b);
        assert!(!b.contains('/') && !b.contains(std::path::MAIN_SEPARATOR));
    }
}
