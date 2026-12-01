//! Richer Handoff URL validation & enrichment for `geo:` maps and video playback timestamps.
//!
//! Pure, stateless parsing helpers with zero network calls or background work.

#![allow(dead_code)]

use anyhow::{bail, Result};

pub const MAX_URL_LEN: usize = 4096;

/// Validates an explicit Handoff URL (`http://`, `https://`, or `geo:`).
pub fn validate_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_URL_LEN || trimmed.chars().any(char::is_control) {
        bail!("refusing empty, control-containing, or unbounded handoff URL");
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        if trimmed.chars().any(char::is_whitespace) {
            bail!("refusing web URL containing whitespace");
        }
        return Ok(trimmed.to_owned());
    }
    if lower.starts_with("geo:") {
        parse_geo_uri(trimmed)?;
        return Ok(trimmed.to_owned());
    }
    bail!("unsupported handoff scheme (only http://, https://, and geo: are allowed)");
}

#[derive(Clone, Debug, PartialEq)]
pub struct GeoLocation {
    pub lat: f64,
    pub lon: f64,
    pub query: Option<String>,
}

pub fn parse_geo_uri(url: &str) -> Result<GeoLocation> {
    let rest = url
        .get(4..)
        .filter(|_| url.len() >= 4 && url[..4].eq_ignore_ascii_case("geo:"))
        .ok_or_else(|| anyhow::anyhow!("not a geo: URI"))?;
    let (coords_part, query_part) = match rest.split_once('?') {
        Some((c, q)) => (c, Some(q)),
        None => (rest, None),
    };
    let coords_clean = coords_part.split(';').next().unwrap_or("").trim();
    let mut parts = coords_clean.split(',');
    let lat_s = parts
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing latitude in geo: URI"))?;
    let lon_s = parts
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing longitude in geo: URI"))?;
    if parts.next().is_some() {
        bail!("unexpected extra coordinate in geo: URI");
    }
    let lat: f64 = lat_s
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid latitude in geo: URI"))?;
    let lon: f64 = lon_s
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid longitude in geo: URI"))?;
    if !lat.is_finite()
        || !lon.is_finite()
        || !(-90.0..=90.0).contains(&lat)
        || !(-180.0..=180.0).contains(&lon)
    {
        bail!("geo: coordinates out of range");
    }
    let query = query_part.and_then(|q| {
        q.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            if k.eq_ignore_ascii_case("q") {
                let decoded = percent_decode(v).trim().to_owned();
                if decoded.is_empty() {
                    None
                } else {
                    Some(decoded)
                }
            } else {
                None
            }
        })
    });
    if lat == 0.0 && lon == 0.0 && query.is_none() {
        bail!("geo:0,0 requires a non-empty q= query");
    }
    Ok(GeoLocation { lat, lon, query })
}

/// Converts a `geo:` URI into a safe web Maps URL for Windows ShellExecute / Toast activation.
/// Web URLs (`http://` / `https://`) are returned unchanged.
pub fn desktop_open_url(url: &str) -> Result<String> {
    let valid = validate_url(url)?;
    if let Ok(geo) = parse_geo_uri(&valid) {
        let q = match geo.query {
            Some(ref text) => percent_encode(text),
            None => format!("{:.6},{:.6}", geo.lat, geo.lon),
        };
        return Ok(format!(
            "https://www.google.com/maps/search/?api=1&query={q}"
        ));
    }
    Ok(valid)
}

/// Parses a playback timestamp string (`90`, `1:30`, `1:02:03`, `1m30s`, `2h3m4s`) into seconds.
pub fn parse_timestamp_spec(spec: &str) -> Option<u32> {
    let s = spec.trim().trim_end_matches('s').trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(secs) = s.parse::<u32>() {
        return (secs <= 86_400 * 7).then_some(secs);
    }
    if s.contains(':') {
        let parts: Vec<&str> = s.split(':').collect();
        if parts.len() == 2 {
            let m = parts[0].parse::<u32>().ok()?;
            let sec = parts[1].parse::<u32>().ok()?;
            return (sec < 60).then(|| m.saturating_mul(60).saturating_add(sec));
        }
        if parts.len() == 3 {
            let h = parts[0].parse::<u32>().ok()?;
            let m = parts[1].parse::<u32>().ok()?;
            let sec = parts[2].parse::<u32>().ok()?;
            return (m < 60 && sec < 60).then(|| {
                h.saturating_mul(3600)
                    .saturating_add(m.saturating_mul(60))
                    .saturating_add(sec)
            });
        }
        return None;
    }
    // Parse h/m/s units like "1h2m30s" or "4m15s".
    let raw = spec.trim().to_ascii_lowercase();
    let mut total: u32 = 0;
    let mut num: u32 = 0;
    let mut has_digit = false;
    let mut has_unit = false;
    for ch in raw.chars() {
        if let Some(d) = ch.to_digit(10) {
            num = num.checked_mul(10)?.checked_add(d)?;
            has_digit = true;
        } else if has_digit {
            match ch {
                'h' => total = total.checked_add(num.checked_mul(3600)?)?,
                'm' => total = total.checked_add(num.checked_mul(60)?)?,
                's' => total = total.checked_add(num)?,
                _ => return None,
            }
            num = 0;
            has_digit = false;
            has_unit = true;
        } else {
            return None;
        }
    }
    if has_digit {
        total = total.checked_add(num)?;
    }
    (has_unit && total <= 86_400 * 7).then_some(total)
}

pub fn format_timestamp(secs: u32) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// Detects supported video platforms from a URL host.
pub fn video_platform(url: &str) -> Option<&'static str> {
    let host = extract_host(url)?.to_ascii_lowercase();
    if host == "youtu.be" || host == "youtube.com" || host.ends_with(".youtube.com") {
        Some("YouTube")
    } else if host == "bilibili.com" || host.ends_with(".bilibili.com") || host == "b23.tv" {
        Some("Bilibili")
    } else if host == "twitch.tv" || host.ends_with(".twitch.tv") {
        Some("Twitch")
    } else if host == "vimeo.com" || host.ends_with(".vimeo.com") {
        Some("Vimeo")
    } else {
        None
    }
}

/// Extracts a playback timestamp (`t=`, `start=`, `#t=`) in seconds from a video URL.
pub fn extract_video_timestamp(url: &str) -> Option<u32> {
    video_platform(url)?;
    let (before_frag, frag) = match url.split_once('#') {
        Some((a, b)) => (a, Some(b)),
        None => (url, None),
    };
    if let Some((_, query)) = before_frag.split_once('?') {
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if k.eq_ignore_ascii_case("t") || k.eq_ignore_ascii_case("start") {
                    if let Some(secs) = parse_timestamp_spec(v) {
                        return Some(secs);
                    }
                }
            }
        }
    }
    if let Some(frag) = frag {
        if let Some(v) = frag.strip_prefix("t=").or_else(|| frag.strip_prefix("T=")) {
            if let Some(secs) = parse_timestamp_spec(v) {
                return Some(secs);
            }
        }
    }
    None
}

/// Attaches or replaces `t=<secs>` on an http/https URL.
pub fn attach_timestamp(url: &str, at: &str) -> Result<String> {
    let valid = validate_url(url)?;
    let lower = valid.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        bail!("playback timestamps only apply to http/https URLs");
    }
    let secs = parse_timestamp_spec(at).ok_or_else(|| {
        anyhow::anyhow!("invalid timestamp '{at}' (use seconds, mm:ss, or 1m30s)")
    })?;
    let (base_and_query, frag) = match valid.split_once('#') {
        Some((a, b)) => (a, Some(b)),
        None => (valid.as_str(), None),
    };
    let updated = if let Some((base, query)) = base_and_query.split_once('?') {
        let mut kept: Vec<&str> = query
            .split('&')
            .filter(|p| {
                let key = p.split_once('=').map(|(k, _)| k).unwrap_or(p);
                !key.is_empty()
                    && !key.eq_ignore_ascii_case("t")
                    && !key.eq_ignore_ascii_case("start")
            })
            .collect();
        let t_param = format!("t={secs}");
        kept.push(&t_param);
        format!("{base}?{}", kept.join("&"))
    } else {
        format!("{base_and_query}?t={secs}")
    };
    Ok(match frag {
        Some(f) if !f.is_empty() => format!("{updated}#{f}"),
        _ => updated,
    })
}

/// Enriches a handoff title with `Map:` label for `geo:` URIs or `@ MM:SS` for timestamped videos.
pub fn enrich_title(url: &str, title: &str) -> String {
    let clean = title.trim();
    if let Ok(geo) = parse_geo_uri(url) {
        let label = geo
            .query
            .unwrap_or_else(|| format!("{:.5}, {:.5}", geo.lat, geo.lon));
        return if clean.is_empty() {
            format!("Map: {label}")
        } else if clean.to_ascii_lowercase().starts_with("map:") {
            clean.to_owned()
        } else {
            format!("Map: {clean}")
        };
    }
    if let (Some(platform), Some(secs)) = (video_platform(url), extract_video_timestamp(url)) {
        let stamp = format_timestamp(secs);
        if clean.is_empty() {
            return format!("{platform} @ {stamp}");
        }
        if !clean.contains(&stamp) {
            return format!("{clean} @ {stamp}");
        }
    }
    clean.to_owned()
}

fn extract_host(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    Some(host_port.split(':').next()?)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(h), Some(l)) = (hi, lo) {
                    out.push(((h << 4) | l) as u8);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push_str("%20"),
            _ => {
                use std::fmt::Write;
                let _ = write!(&mut out, "%{b:02X}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_geo_and_maps_to_desktop_url() {
        let valid = validate_url("geo:35.6812,139.7671?q=Tokyo%20Station").unwrap();
        assert_eq!(valid, "geo:35.6812,139.7671?q=Tokyo%20Station");
        let web = desktop_open_url(&valid).unwrap();
        assert_eq!(
            web,
            "https://www.google.com/maps/search/?api=1&query=Tokyo%20Station"
        );
        assert_eq!(enrich_title(&valid, ""), "Map: Tokyo Station");

        let coords = desktop_open_url("geo:37.4220,-122.0841").unwrap();
        assert_eq!(
            coords,
            "https://www.google.com/maps/search/?api=1&query=37.422000,-122.084100"
        );
        assert!(validate_url("geo:99.0,0.0").is_err());
        assert!(validate_url("geo:0,0").is_err());
        assert!(validate_url("javascript:alert(1)").is_err());
    }

    #[test]
    fn parses_and_attaches_video_timestamps() {
        assert_eq!(parse_timestamp_spec("90"), Some(90));
        assert_eq!(parse_timestamp_spec("1:30"), Some(90));
        assert_eq!(parse_timestamp_spec("1m30s"), Some(90));
        assert_eq!(parse_timestamp_spec("1:02:03"), Some(3723));
        assert_eq!(format_timestamp(90), "01:30");
        assert_eq!(format_timestamp(3723), "1:02:03");

        let yt = "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=1m35s";
        assert_eq!(extract_video_timestamp(yt), Some(95));
        assert_eq!(enrich_title(yt, "Demo clip"), "Demo clip @ 01:35");

        let bili =
            attach_timestamp("https://www.bilibili.com/video/BV1xx411c7mD?p=1", "2:05").unwrap();
        assert_eq!(
            bili,
            "https://www.bilibili.com/video/BV1xx411c7mD?p=1&t=125"
        );
        assert_eq!(enrich_title(&bili, ""), "Bilibili @ 02:05");
    }
}
