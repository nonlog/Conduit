//! Native, zero-window Windows WASAPI Loopback capture for "Phone as Audio Output".
//!
//! Streams the default render endpoint's audio directly to the connected Android phone over
//! the existing Noise XX link (`pb::Kind::AudioPcm`). Allocates zero threads and zero audio
//! clients while stopped.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use tokio::sync::broadcast;
use tracing::{info, warn};

use crate::wire::pb;

const MAX_CHUNK_BYTES: usize = 7680; // ~40ms at 48kHz stereo 16-bit PCM

#[derive(Default)]
pub struct AudioOutputStreamer {
    state: Mutex<Option<ActiveStream>>,
}

struct ActiveStream {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl AudioOutputStreamer {
    pub fn is_running(&self) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(active) = guard.as_ref() {
            if active.stop.load(Ordering::Acquire) {
                *guard = None;
                return false;
            }
            if let Some(handle) = &active.handle {
                if handle.is_finished() {
                    *guard = None;
                    return false;
                }
            }
            return true;
        }
        false
    }

    pub fn start(&self, tx: broadcast::Sender<pb::AudioPcm>) -> anyhow::Result<()> {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name("conduit-audio-out".into())
            .spawn(move || {
                #[cfg(windows)]
                if let Err(err) = run_wasapi_loopback(stop_thread.clone(), tx) {
                    warn!(error = %err, "WASAPI loopback audio output stopped with error");
                }
                #[cfg(not(windows))]
                {
                    let _ = tx;
                }
                stop_thread.store(true, Ordering::Release);
            })?;
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(ActiveStream {
            stop,
            handle: Some(handle),
        });
        Ok(())
    }

    pub fn stop(&self) {
        let prev = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.take()
        };
        if let Some(mut active) = prev {
            active.stop.store(true, Ordering::Release);
            if let Some(handle) = active.handle.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Convert raw WASAPI float32 samples (arbitrary channel count) to stereo/mono 16-bit LE PCM.
pub fn convert_f32_to_pcm16(raw: &[u8], channels: usize) -> (Vec<u8>, u32) {
    if channels == 0 || raw.len() < channels * 4 {
        return (Vec::new(), 2);
    }
    let out_ch = if channels == 1 { 1 } else { 2 };
    let frames = raw.len() / (channels * 4);
    let mut out = Vec::with_capacity(frames * out_ch * 2);
    for f in 0..frames {
        let base = f * channels * 4;
        for ch in 0..out_ch {
            let off = base + ch * 4;
            let sample = f32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]);
            let clamped = if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            let s16 = (clamped * 32767.0).round() as i16;
            out.extend_from_slice(&s16.to_le_bytes());
        }
    }
    (out, out_ch as u32)
}

/// Convert raw WASAPI int16 samples (arbitrary channel count) to stereo/mono 16-bit LE PCM.
pub fn convert_i16_to_pcm16(raw: &[u8], channels: usize) -> (Vec<u8>, u32) {
    if channels == 0 || raw.len() < channels * 2 {
        return (Vec::new(), 2);
    }
    let out_ch = if channels == 1 { 1 } else { 2 };
    let frames = raw.len() / (channels * 2);
    let mut out = Vec::with_capacity(frames * out_ch * 2);
    for f in 0..frames {
        let base = f * channels * 2;
        for ch in 0..out_ch {
            let off = base + ch * 2;
            out.push(raw[off]);
            out.push(raw[off + 1]);
        }
    }
    (out, out_ch as u32)
}

#[cfg(windows)]
fn run_wasapi_loopback(
    stop: Arc<AtomicBool>,
    tx: broadcast::Sender<pb::AudioPcm>,
) -> anyhow::Result<()> {
    use anyhow::Context;
    use std::time::Duration;
    use windows::core::GUID;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    };

    const WAVE_FORMAT_PCM: u16 = 1;
    const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
        GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
    const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);

    struct ComGuard;
    impl Drop for ComGuard {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        if hr.is_err() {
            anyhow::bail!("CoInitializeEx failed: {hr:?}");
        }
        let _com = ComGuard;

        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .context("creating MMDeviceEnumerator")?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .context("getting default Windows audio render device")?;
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .context("activating IAudioClient")?;
        let mix_ptr = client.GetMixFormat().context("reading WASAPI mix format")?;
        let wfx: WAVEFORMATEX = *mix_ptr;
        let format_tag = wfx.wFormatTag;
        let sample_rate = wfx.nSamplesPerSec;
        let channels = wfx.nChannels as usize;
        let bits_per_sample = wfx.wBitsPerSample;
        let is_float = if format_tag == WAVE_FORMAT_IEEE_FLOAT {
            true
        } else if format_tag == WAVE_FORMAT_PCM {
            false
        } else if format_tag == WAVE_FORMAT_EXTENSIBLE {
            let ext = &*(mix_ptr as *const WAVEFORMATEXTENSIBLE);
            let sub = ext.SubFormat;
            if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
                true
            } else if sub == KSDATAFORMAT_SUBTYPE_PCM {
                false
            } else {
                CoTaskMemFree(Some(mix_ptr as *const _));
                anyhow::bail!("unsupported WASAPI mix format subtype");
            }
        } else {
            CoTaskMemFree(Some(mix_ptr as *const _));
            anyhow::bail!("unsupported WASAPI format tag {format_tag}");
        };

        // 50 ms shared loopback buffer (100ns units)
        let init_res = client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            500_000,
            0,
            mix_ptr,
            None,
        );
        CoTaskMemFree(Some(mix_ptr as *const _));
        init_res.context("initializing WASAPI loopback client")?;

        let capture: IAudioCaptureClient =
            client.GetService().context("getting IAudioCaptureClient")?;
        client.Start().context("starting WASAPI loopback")?;
        info!(
            sample_rate,
            channels, bits_per_sample, is_float, "WASAPI loopback audio output started"
        );

        let bytes_per_frame = channels.saturating_mul((bits_per_sample / 8) as usize);
        let mut seq: u32 = 1;
        let mut pending = Vec::<u8>::with_capacity(MAX_CHUNK_BYTES * 2);
        let out_ch: u32 = if channels == 1 { 1 } else { 2 };

        while !stop.load(Ordering::Acquire) {
            let mut packet_frames = match capture.GetNextPacketSize() {
                Ok(n) => n,
                Err(e) => {
                    warn!(error = %e, "WASAPI GetNextPacketSize failed");
                    break;
                }
            };
            if packet_frames == 0 {
                std::thread::sleep(Duration::from_millis(8));
                continue;
            }
            while packet_frames > 0 && !stop.load(Ordering::Acquire) {
                let mut data_ptr = std::ptr::null_mut();
                let mut num_frames = 0u32;
                let mut flags = 0u32;
                if let Err(e) =
                    capture.GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                {
                    warn!(error = %e, "WASAPI GetBuffer failed");
                    break;
                }
                if num_frames > 0 {
                    let silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
                    if !silent && !data_ptr.is_null() && bytes_per_frame > 0 {
                        let raw_len = (num_frames as usize).saturating_mul(bytes_per_frame);
                        let raw = std::slice::from_raw_parts(data_ptr, raw_len);
                        let (pcm, _) = if is_float && bits_per_sample == 32 {
                            convert_f32_to_pcm16(raw, channels)
                        } else if !is_float && bits_per_sample == 16 {
                            convert_i16_to_pcm16(raw, channels)
                        } else {
                            (Vec::new(), out_ch)
                        };
                        pending.extend_from_slice(&pcm);
                        while pending.len() >= MAX_CHUNK_BYTES {
                            let chunk: Vec<u8> = pending.drain(..MAX_CHUNK_BYTES).collect();
                            let _ = tx.send(pb::AudioPcm {
                                sample_rate,
                                channels: out_ch,
                                pcm16: chunk,
                                seq,
                            });
                            seq = seq.wrapping_add(1);
                        }
                    }
                }
                let _ = capture.ReleaseBuffer(num_frames);
                packet_frames = capture.GetNextPacketSize().unwrap_or(0);
            }
            if !pending.is_empty() {
                let chunk = std::mem::take(&mut pending);
                let _ = tx.send(pb::AudioPcm {
                    sample_rate,
                    channels: out_ch,
                    pcm16: chunk,
                    seq,
                });
                seq = seq.wrapping_add(1);
            }
        }
        let _ = client.Stop();
        info!("WASAPI loopback audio output stopped");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_stereo_and_multichannel_f32_to_clamped_pcm16() {
        let mut raw = Vec::new();
        for s in [0.0f32, 1.0f32, -1.0f32, 2.5f32, f32::NAN, -2.5f32] {
            raw.extend_from_slice(&s.to_le_bytes());
        }
        let (pcm, ch) = convert_f32_to_pcm16(&raw, 2);
        assert_eq!(ch, 2);
        assert_eq!(pcm.len(), 12);
        let samples: Vec<i16> = pcm
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(samples, vec![0, 32767, -32767, 32767, 0, -32767]);
    }
}
