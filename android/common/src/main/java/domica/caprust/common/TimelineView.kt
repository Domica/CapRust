package domica.caprust.common

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.PointF
import android.graphics.RectF
import android.view.DragEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.max
import kotlin.math.round

/**
 * A drawn map of the timeline: one row per track, clips as blocks
 * placed by start time and sized by duration.
 *
 * Drawn rather than composed from views. Forty clips as forty
 * Buttons is forty layouts and a scroll list that reads as a list; a
 * Canvas gives proportional blocks, which is the thing that makes the
 * shape of an edit visible at a glance.
 *
 * Interactions:
 *  - Tap a clip to select it (onPick).
 *  - Tap the ruler or empty timeline to move the playhead (onSeek).
 *  - Drag a clip to move it in time and/or between tracks (onMove).
 *  - Drag a media item from the app's media bin onto a row (onDropMedia).
 *
 * The engine backs all three with undoable commands, so one finger
 * gesture is one undo step. Positions snap to [SNAP_MS] so a finger is
 * never forced to land on an exact frame.
 */
class TimelineView(context: Context) : View(context), View.OnDragListener {

    companion object {
        /** MIME type carried by a media-bin drag; anything else is ignored. */
        const val DRAG_MIME = "application/x-caprust-media"
        /** Drag positions snap to this grid, in milliseconds. */
        const val SNAP_MS = 100L
    }

    /** Colour per track, cycled. Distinct enough to tell rows apart. */
    private val palette = intArrayOf(
        0xFF4A90D9.toInt(), 0xFF7BC96F.toInt(), 0xFFE0A458.toInt(),
        0xFFB07CD6.toInt(), 0xFFDB6B8A.toInt(), 0xFF5FC9C9.toInt(),
    )

    private val density = resources.displayMetrics.density

    private val blockPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    // Colours come from resources so the drawn map stays legible in
    // both themes. Hardcoded whites were invisible on a light theme.
    private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = context.getColor(R.color.timeline_text)
        textSize = 11f * resources.displayMetrics.scaledDensity
    }
    private val trackPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = context.getColor(R.color.timeline_track)
    }
    private val gridPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = context.getColor(R.color.timeline_grid)
    }
    private val emptyPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = context.getColor(R.color.timeline_empty)
    }
    private val selectedColor = context.getColor(R.color.timeline_selected)
    private val ghostPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = selectedColor
        alpha = 140
    }
    private val rulerTextPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = context.getColor(R.color.timeline_empty)
        textSize = 10f * resources.displayMetrics.scaledDensity
    }
    private val playheadPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = 0xFFFFFFFF.toInt()
        strokeWidth = 1.5f * density
    }
    private val playheadKnobPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = 0xFFFFFFFF.toInt()
    }
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    // A tap on a phone has a few pixels of jitter. Only treat a movement as
    // a clip drag once it clearly exceeds that, so a tap reliably opens the
    // clip sheet instead of being misread as a drag.
    private val dragSlop = (touchSlop * 2.5f).toInt().coerceAtLeast(12)

    private val rowHeight = 34f * density
    private val gap = 3f * density
    private val labelWidth = 34f * density
    private val rulerHeight = 18f * density

    private var clips: JSONArray = JSONArray()
    private var totalMs: Long = 1
    /** Track count reported by the engine; at least as many rows as clips need. */
    private var engineTrackCount: Int = 0

    /** Where the playhead sits while the preview is paused; updated by the editor. */
    private var playheadMs: Long = 0

    /** Blocks laid out during draw, so a tap or drag can be hit-tested
     *  against exactly what was drawn rather than a second computation
     *  that could drift from it. */
    private val blocks = ArrayList<RectF>()
    private val blockIds = ArrayList<String>()

    /** Called when a block is tapped (no drag). */
    var onPick: ((String) -> Unit)? = null
    /** Called when a clip drag ends: (clipId, toMs, toTrack). */
    var onMove: ((String, Long, Int) -> Unit)? = null
    /** Called when a media-bin drag drops on a row: (mediaId, startMs, track). */
    var onDropMedia: ((String, Long, Int) -> Unit)? = null
    /** Called when the ruler or empty timeline is tapped: (atMs). */
    var onSeek: ((Long) -> Unit)? = null

    /** In-flight clip drag, or null. */
    private data class ClipDrag(
        val id: String,
        val downX: Float,
        val downY: Float,
        val grabOffsetMs: Long,
        val widthPx: Float,
        var moved: Boolean = false,
        var x: Float = 0f,
        var y: Float = 0f,
    )
    private var clipDrag: ClipDrag? = null

    /** Preview position while a media-bin drag hovers over the view. */
    private var dropPoint: PointF? = null

    init {
        setOnDragListener(this)
    }

    fun setClips(list: JSONArray, durationMs: Long) {
        clips = list
        totalMs = max(1L, durationMs)
        invalidate()
    }

    fun setTrackCount(count: Int) {
        engineTrackCount = count
        invalidate()
    }

    /** Move the playhead marker; the editor feeds it from preview_status. */
    fun setPlayhead(ms: Long) {
        val clamped = ms.coerceIn(0L, max(0L, totalMs))
        if (clamped == playheadMs) return
        playheadMs = clamped
        invalidate()
    }

    private fun trackCount(): Int {
        var maxTrack = 0
        for (i in 0 until clips.length()) {
            maxTrack = max(maxTrack, clips.getJSONObject(i).optInt("track_index", 0))
        }
        return maxOf(maxTrack + 1, engineTrackCount, 1)
    }

    private fun msPerPx(): Float = totalMs.toFloat() / (width.toFloat() - labelWidth).coerceAtLeast(1f)

    private fun snap(ms: Long): Long = max(0L, round(ms.toDouble() / SNAP_MS).toLong() * SNAP_MS)

    private fun msAt(x: Float): Long = ((x - labelWidth) * msPerPx()).coerceAtLeast(0f).toLong()

    private fun xAt(ms: Long): Float = labelWidth + ms.toFloat() / msPerPx()

    private fun rowAt(y: Float): Int {
        val row = ((y - rulerHeight) / (rowHeight + gap)).toInt()
        return row.coerceIn(0, trackCount() - 1)
    }

    private fun findBlock(x: Float, y: Float): Int {
        for (i in blocks.indices.reversed()) {
            if (blocks[i].contains(x, y)) return i
        }
        return -1
    }

    private fun clipById(id: String): JSONObject? {
        for (i in 0 until clips.length()) {
            val c = clips.optJSONObject(i) ?: continue
            if (c.optString("id") == id) return c
        }
        return null
    }

    private fun timeLabel(ms: Long): String {
        val totalSec = ms / 1000L
        return "${totalSec / 60}:${(totalSec % 60).toString().padStart(2, '0')}"
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        blocks.clear()
        blockIds.clear()

        val rows = trackCount()
        val usable = (width.toFloat() - labelWidth).coerceAtLeast(1f)
        // Seconds per pixel, so a 30s project and a 10-minute one both
        // fit the screen. Reading the shape never requires zooming.
        val msPerPx = totalMs.toFloat() / usable

        // Time ruler across the top: a tick and label every second,
        // thinning out when the project is long enough that labels
        // would collide.
        val stepMs = when {
            msPerPx * 1000f < 28f -> 5_000L
            msPerPx * 1000f < 70f -> 2_000L
            else -> 1_000L
        }
        var t = 0L
        while (t <= totalMs) {
            val x = xAt(t)
            canvas.drawLine(x, rulerHeight - 4f * density, x, rulerHeight, gridPaint)
            canvas.drawText(timeLabel(t), x + 2f * density, rulerHeight - 5f * density, rulerTextPaint)
            canvas.drawLine(x, rulerHeight, x, rulerHeight + rows.toFloat() * (rowHeight + gap), gridPaint)
            t += stepMs
        }

        for (row in 0 until rows) {
            val top = rulerHeight + row.toFloat() * (rowHeight + gap)
            canvas.drawRect(labelWidth, top, width.toFloat(), top + rowHeight, trackPaint)
            canvas.drawText("V$row", 4f, top + rowHeight * 0.7f, textPaint)

            for (i in 0 until clips.length()) {
                val c = clips.getJSONObject(i)
                if (c.optInt("track_index", 0) != row) continue
                val start = c.optLong("start_time_ms")
                val dur = c.optLong("duration_ms", 1L)
                val left = xAt(start)
                val right = xAt(start + dur)
                // Never narrower than a few pixels: a one-frame clip at
                // a ten-minute zoom would vanish, and "I cannot see it"
                // reads as "it is not there".
                val w = max(right - left, 4f * density)
                val r = RectF(left, top + 2f, left + w, top + rowHeight - 2f)
                blocks.add(r)
                blockIds.add(c.optString("id"))

                blockPaint.color = palette[row % palette.size]
                if (c.optString("id") == selectedId) blockPaint.color = selectedColor
                // Fade the original block while its ghost follows the finger.
                blockPaint.alpha = if (c.optString("id") == clipDrag?.id && clipDrag?.moved == true) 90 else 255
                canvas.drawRoundRect(r, 4f * density, 4f * density, blockPaint)

                // Label when the block is wide enough to read: the media
                // name if one came through, otherwise the kind.
                if (w > 44f * density) {
                    val name = c.optString("name")
                    val label = if (name.isNotEmpty()) name else c.optString("kind")
                    canvas.save()
                    canvas.clipRect(r)
                    canvas.drawText(label, r.left + 5f * density, r.centerY() + 4f * density, textPaint)
                    canvas.restore()
                }
            }
        }

        // Ghost for an in-flight clip drag.
        clipDrag?.takeIf { it.moved }?.let { d ->
            val newStart = snap(msAt(d.x) - d.grabOffsetMs)
            val top = rulerHeight + rowAt(d.y) * (rowHeight + gap) + 2f
            val left = xAt(newStart)
            canvas.drawRoundRect(
                RectF(left, top, left + d.widthPx, top + rowHeight - 4f),
                4f * density, 4f * density, ghostPaint,
            )
        }

        // Ghost for a media-bin drag hovering over a row.
        dropPoint?.let { p ->
            val start = snap(msAt(p.x))
            val top = rulerHeight + rowAt(p.y) * (rowHeight + gap) + 2f
            val left = xAt(start)
            val previewW = 3_000f / msPerPx
            canvas.drawRoundRect(
                RectF(left, top, left + max(previewW, 8f * density), top + rowHeight - 4f),
                4f * density, 4f * density, ghostPaint,
            )
        }

        if (clips.length() == 0 && clipDrag == null && dropPoint == null) {
            canvas.drawText(
                context.getString(R.string.tl_empty),
                labelWidth + 8f * density,
                rulerHeight + rowHeight,
                emptyPaint,
            )
        }

        // Playhead: a thin white line through the ruler and every track,
        // with a small knob above the ruler so it reads as a handle.
        val px = xAt(playheadMs).coerceIn(labelWidth, width.toFloat())
        canvas.drawLine(px, 2f * density, px, rulerHeight + rows.toFloat() * (rowHeight + gap), playheadPaint)
        canvas.drawCircle(px, 2f * density, 4f * density, playheadKnobPaint)
    }

    private var selectedId: String? = null

    fun setSelected(id: String?) {
        selectedId = id
        invalidate()
    }

    /** Height the view needs, so the layout can reserve it. */
    fun desiredHeight(px: Int): Int {
        return rulerHeight.toInt() + (trackCount().toFloat() * (rowHeight + gap)).toInt() + 8
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.action) {
            MotionEvent.ACTION_DOWN -> {
                val i = findBlock(event.x, event.y)
                if (i < 0) {
                    // A tap on the ruler or an empty track moves the
                    // playhead there. Still return true so the gesture
                    // is not stolen by the enclosing ScrollView; the
                    // seek is committed on ACTION_UP only if the finger
                    // did not travel (so a vertical scroll still works).
                    seekDownX = event.x
                    seekDownY = event.y
                    seeking = event.y <= rulerHeight
                    return true
                }
                // From here on the gesture is ours: tell the enclosing
                // ScrollView not to intercept it. Without this, the slightest
                // finger movement made ScrollView send ACTION_CANCEL and the
                // tap/drag never reached ACTION_UP, so clicking a clip did
                // nothing even though it was drawn correctly.
                parent?.requestDisallowInterceptTouchEvent(true)
                val id = blockIds[i]
                val rect = blocks[i]
                val clipStart = clipById(id)?.optLong("start_time_ms") ?: 0L
                val offset = (msAt(event.x) - clipStart).coerceAtLeast(0L)
                clipDrag = ClipDrag(
                    id = id,
                    downX = event.x,
                    downY = event.y,
                    grabOffsetMs = offset,
                    widthPx = rect.width(),
                    x = event.x,
                    y = event.y,
                )
            }
            MotionEvent.ACTION_MOVE -> {
                val d = clipDrag
                if (d == null) {
                    if (seeking) {
                        val dx = event.x - seekDownX
                        val dy = event.y - seekDownY
                        if (dx * dx + dy * dy >= dragSlop.toFloat() * dragSlop) {
                            // The finger is scrolling, not tapping.
                            seeking = false
                        }
                    }
                    return true
                }
                d.x = event.x
                d.y = event.y
                if (!d.moved) {
                    val dx = event.x - d.downX
                    val dy = event.y - d.downY
                    if (dx * dx + dy * dy >= dragSlop.toFloat() * dragSlop) {
                        d.moved = true
                    }
                }
                if (d.moved) invalidate()
            }
            MotionEvent.ACTION_UP -> {
                parent?.requestDisallowInterceptTouchEvent(false)
                val d = clipDrag
                if (d == null) {
                    if (seeking) {
                        val at = snap(msAt(event.x)).coerceIn(0L, max(0L, totalMs))
                        onSeek?.invoke(at)
                    }
                    seeking = false
                    return true
                }
                clipDrag = null
                if (!d.moved) {
                    performClick()
                    onPick?.invoke(d.id)
                } else {
                    val toMs = snap(msAt(event.x) - d.grabOffsetMs)
                    val toTrack = rowAt(event.y)
                    onMove?.invoke(d.id, toMs, toTrack)
                }
                invalidate()
            }
            MotionEvent.ACTION_CANCEL -> {
                parent?.requestDisallowInterceptTouchEvent(false)
                clipDrag = null
                seeking = false
                invalidate()
            }
        }
        return true
    }

    private var seeking = false
    private var seekDownX = 0f
    private var seekDownY = 0f

    override fun performClick(): Boolean {
        super.performClick()
        return true
    }

    /** Accept a drag from the media bin, ignoring any other dragged content. */
    override fun onDrag(v: View, event: DragEvent): Boolean {
        when (event.action) {
            DragEvent.ACTION_DRAG_STARTED ->
                return event.clipDescription?.hasMimeType(DRAG_MIME) == true
            DragEvent.ACTION_DRAG_ENTERED,
            DragEvent.ACTION_DRAG_LOCATION -> {
                dropPoint = PointF(event.x, event.y)
                invalidate()
                return true
            }
            DragEvent.ACTION_DRAG_EXITED -> {
                dropPoint = null
                invalidate()
                return true
            }
            DragEvent.ACTION_DROP -> {
                val mediaId = event.clipData?.getItemAt(0)?.text?.toString().orEmpty()
                if (mediaId.isNotEmpty()) {
                    val startMs = snap(msAt(event.x))
                    val track = rowAt(event.y)
                    onDropMedia?.invoke(mediaId, startMs, track)
                }
                dropPoint = null
                invalidate()
                return true
            }
            DragEvent.ACTION_DRAG_ENDED -> {
                dropPoint = null
                invalidate()
                return true
            }
        }
        return false
    }
}
