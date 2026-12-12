package com.conduit.sync

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.os.Handler
import android.os.Looper
import android.util.Log

private const val TAG = "conduit.audio_out"

/**
 * Native, zero-window low-latency PCM audio sink for streaming PC audio to this phone's
 * speaker or headphones over the existing Noise XX link.
 *
 * Allocates zero threads or AudioTrack instances while inactive, and automatically releases
 * the AudioTrack if streaming stops or goes silent for [IDLE_RELEASE_MS].
 */
internal object AudioOutputPlayer {
    private const val IDLE_RELEASE_MS = 2_500L
    private val lock = Any()
    private val mainHandler by lazy { Handler(Looper.getMainLooper()) }

    private var track: AudioTrack? = null
    private var currentSampleRate = 0
    private var currentChannels = 0
    @Volatile
    var active: Boolean = false
        private set

    private val idleRelease = Runnable { stop() }

    fun write(sampleRate: Int, channels: Int, pcm16: ByteArray) {
        if (pcm16.isEmpty()) return
        val rate = sampleRate.coerceIn(8_000, 96_000)
        val ch = if (channels == 1) 1 else 2
        synchronized(lock) {
            val t = ensureTrackLocked(rate, ch) ?: return
            runCatching {
                t.write(pcm16, 0, pcm16.size, AudioTrack.WRITE_NON_BLOCKING)
            }.onFailure {
                Log.w(TAG, "AudioTrack write failed; resetting", it)
                releaseLocked()
            }
        }
        mainHandler.removeCallbacks(idleRelease)
        mainHandler.postDelayed(idleRelease, IDLE_RELEASE_MS)
    }

    fun stop() {
        mainHandler.removeCallbacks(idleRelease)
        synchronized(lock) {
            releaseLocked()
        }
    }

    private fun ensureTrackLocked(sampleRate: Int, channels: Int): AudioTrack? {
        val existing = track
        if (existing != null && currentSampleRate == sampleRate && currentChannels == channels && existing.state == AudioTrack.STATE_INITIALIZED) {
            if (existing.playState != AudioTrack.PLAYSTATE_PLAYING) {
                runCatching { existing.play() }
            }
            active = true
            return existing
        }
        releaseLocked()
        val channelMask = if (channels == 1) AudioFormat.CHANNEL_OUT_MONO else AudioFormat.CHANNEL_OUT_STEREO
        val minBuf = AudioTrack.getMinBufferSize(sampleRate, channelMask, AudioFormat.ENCODING_PCM_16BIT)
        if (minBuf <= 0) {
            Log.w(TAG, "invalid AudioTrack minBuf=$minBuf for rate=$sampleRate ch=$channels")
            return null
        }
        val bufferBytes = maxOf(minBuf * 2, sampleRate * channels * 2 / 25) // ~40ms minimum jitter cushion
        return runCatching {
            val built =
                AudioTrack.Builder()
                    .setAudioAttributes(
                        AudioAttributes.Builder()
                            .setUsage(AudioAttributes.USAGE_MEDIA)
                            .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                            .build(),
                    )
                    .setAudioFormat(
                        AudioFormat.Builder()
                            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                            .setSampleRate(sampleRate)
                            .setChannelMask(channelMask)
                            .build(),
                    )
                    .setBufferSizeInBytes(bufferBytes)
                    .setTransferMode(AudioTrack.MODE_STREAM)
                    .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
                    .build()
            built.play()
            track = built
            currentSampleRate = sampleRate
            currentChannels = channels
            active = true
            Log.i(TAG, "started native PC audio output at ${sampleRate}Hz ${channels}ch (buf=$bufferBytes)")
            built
        }.onFailure {
            Log.w(TAG, "failed to initialize AudioTrack", it)
        }.getOrNull()
    }

    private fun releaseLocked() {
        track?.let { t ->
            runCatching { t.pause() }
            runCatching { t.flush() }
            runCatching { t.release() }
        }
        track = null
        currentSampleRate = 0
        currentChannels = 0
        active = false
    }
}
