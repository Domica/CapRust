package domica.caprust.editor

import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.os.Handler
import android.os.Looper
import android.widget.ImageView
import java.io.DataInputStream
import java.net.InetSocketAddress
import java.net.Socket

/**
 * The real preview: reads the engine's binary frame stream and plays the
 * video frames and PCM audio in real time.
 *
 * The old preview polled `preview_frame` on a 400 ms ticker, which spawned
 * a fresh ffmpeg and rendered one JPEG per tick — never a real playback.
 * Now `preview_transport("play")` also starts one long-lived ffmpeg in the
 * daemon, which pushes length-prefixed packets on a second loopback port:
 *
 * ```
 * [u8 type][u32 BE length][length bytes payload]
 *   type 1 = video JPEG frame
 *   type 2 = audio PCM chunk (s16le 48000 Hz stereo)
 *   type 3 = end of stream
 * ```
 *
 * One background thread reads those packets and feeds [ImageView] and
 * [AudioTrack]. Seeks while playing publish a new stream on the same socket,
 * so no reconnect is needed — the reader just keeps consuming frames.
 */
class StreamPreview(
    private val preview: ImageView,
    private val streamPort: Int,
    private val onEnded: () -> Unit,
    private val onError: (String) -> Unit,
) {
    private val main = Handler(Looper.getMainLooper())
    private var socket: Socket? = null
    private var audio: AudioTrack? = null
    private var thread: Thread? = null
    @Volatile
    private var running = false

    /** True while the streaming preview is active. */
    fun isRunning(): Boolean = running

    /** Connect and start reading frames. Safe to call when already running. */
    fun start() {
        if (running) return
        running = true
        thread = Thread({ pump() }, "caprust-preview-stream").apply {
            isDaemon = true
            start()
        }
    }

    /** Stop reading, release the audio track and close the socket. */
    fun stop() {
        running = false
        try { socket?.close() } catch (_: Exception) {}
        socket = null
        releaseAudio()
        thread = null
    }

    private fun releaseAudio() {
        try {
            audio?.pause()
            audio?.flush()
            audio?.release()
        } catch (_: Exception) {}
        audio = null
    }

    private fun pump() {
        try {
            val s = Socket()
            s.connect(InetSocketAddress("127.0.0.1", streamPort), 4000)
            s.soTimeout = 15000
            socket = s
            val input = DataInputStream(s.getInputStream())
            val buf = ByteArray(256 * 1024)
            while (running) {
                // readUnsignedByte / readInt throw on EOF, which ends the
                // loop when the daemon closes the stream or we close it.
                val kind = input.readUnsignedByte()
                val len = input.readInt()
                if (len < 0 || len > buf.size) {
                    throw java.io.IOException("bad preview packet length: $len")
                }
                var off = 0
                while (off < len) {
                    val n = input.read(buf, off, len - off)
                    if (n < 0) throw java.io.IOException("truncated preview packet")
                    off += n
                }
                when (kind) {
                    1 -> {
                        val bmp = BitmapFactory.decodeByteArray(buf, 0, len)
                        if (bmp != null) {
                            main.post {
                                // Skip frames if the view was replaced on
                                // rotation; stopStreaming() also closes us.
                                if (running && preview.isAttachedToWindow) {
                                    preview.setImageBitmap(bmp)
                                }
                            }
                        }
                    }
                    2 -> {
                        // Blocking write paces audio to real time. A write can
                        // return fewer bytes than requested, so loop until the
                        // whole frame-aligned chunk is queued; dropping the
                        // tail would click.
                        val track = ensureAudio()
                        var off = 0
                        while (off < len && running) {
                            val n = track.write(buf, off, len - off)
                            if (n <= 0) break
                            off += n
                        }
                    }
                    3 -> {
                        main.post {
                            if (running) onEnded()
                        }
                    }
                }
            }
        } catch (e: Exception) {
            if (running) {
                main.post { onError(e.message ?: "preview stream lost") }
            }
        } finally {
            // Do not call stop(): it would clear `running` before the
            // error callback and hide the honest status message.
            try { socket?.close() } catch (_: Exception) {}
            socket = null
            releaseAudio()
        }
    }

    private fun ensureAudio(): AudioTrack {
        audio?.let { return it }
        val rate = 48000
        val channels = AudioFormat.CHANNEL_OUT_STEREO
        val encoding = AudioFormat.ENCODING_PCM_16BIT
        val min = AudioTrack.getMinBufferSize(rate, channels, encoding)
        val size = maxOf(min, rate * 2 * 2 / 5) // 200 ms of stereo s16le
        val attrs = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
            .build()
        val format = AudioFormat.Builder()
            .setSampleRate(rate)
            .setChannelMask(channels)
            .setEncoding(encoding)
            .build()
        val track = AudioTrack(
            attrs, format, size, AudioTrack.MODE_STREAM,
            AudioManager.AUDIO_SESSION_ID_GENERATE,
        )
        track.play()
        audio = track
        return track
    }
}
