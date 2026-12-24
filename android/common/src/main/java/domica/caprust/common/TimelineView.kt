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
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    // A tap on a phone has a few pixels of jitter. Only treat a movement as
    // a clip drag once it clearly exceeds that, so a tap reliably opens the
    // clip sheet instead of being misread as a drag.
    private val dragSlop = (touchSlop * 2.5f).toInt().coerceAtLeast(12)

    private val rowHeight = 34f * resources.displayMetrics.density
    private val gap = 3f * resources.displayMetrics.density
    private val labelWidth = 34f * resources.displayMetrics.density

    private var clips: JSONArray = JSONArray()
    private var totalMs: Long = 1
    /** Track count reported by the engine; at least as many rows as clips need. */
    private var engineTrackCount: Int = 0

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

    private fun rowAt(y: Float): Int {
        val row = (y / (rowHeight + gap)).toInt()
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

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        blocks.clear()
        blockIds.clear()

        val rows = trackCount()
        val usable = (width.toFloat() - labelWidth).coerceAtLeast(1f)
        // Seconds per pixel, so a 30s project and a 10-minute one both
        // fit the screen. Reading the shape never requires zooming.
        val msPerPx = totalMs.toFloat() / usable

        // Horizontal grid every second, labelled every ten.
        val stepMs = if (msPerPx * 1000f < 40f) 10_000L else 1_000L
        var t = 0L
        while (t <= totalMs) {
            val x = labelWidth + t.toFloat() / msPerPx
            canvas.drawLine(x, 0f, x, rows.toFloat() * (rowHeight + gap), gridPaint)
            t += stepMs
        }

        for (row in 0 until rows) {
            val top = row.toFloat() * (rowHeight + gap)
            canvas.drawRect(labelWidth, top, width.toFloat(), top + rowHeight, trackPaint)
            canvas.drawText("V$row", 4f, top + rowHeight * 0.7f, textPaint)

            for (i in 0 until clips.length()) {
                val c = clips.getJSONObject(i)
                if (c.optInt("track_index", 0) != row) continue
                val start = c.optLong("start_time_ms")
                val dur = c.optLong("duration_ms", 1L)
                val left = labelWidth + start.toFloat() / msPerPx
                val right = labelWidth + (start + dur).toFloat() / msPerPx
                // Never narrower than a few pixels: a one-frame clip at
                // a ten-minute zoom would vanish, and "I cannot see it"
                // reads as "it is not there".
                val w = max(right - left, 4f * resources.displayMetrics.density)
                val r = RectF(left, top + 2f, left + w, top + rowHeight - 2f)
                blocks.add(r)
                blockIds.add(c.optString("id"))

                blockPaint.color = palette[row % palette.size]
                if (c.optString("id") == selectedId) blockPaint.color = selectedColor
                // Fade the original block while its ghost follows the finger.
                blockPaint.alpha = if (c.optString("id") == clipDrag?.id && clipDrag?.moved == true) 90 else 255
                canvas.drawRoundRect(r, 4f, 4f, blockPaint)

                // Only label when the block is wide enough to read.
                if (w > 48f) {
                    canvas.drawText(c.optString("kind"), r.left + 5f, r.centerY() + 4f, textPaint)
                }
            }
        }

        // Ghost for an in-flight clip drag.
        clipDrag?.takeIf { it.moved }?.let { d ->
            val newStart = snap(msAt(d.x) - d.grabOffsetMs)
            val top = rowAt(d.y) * (rowHeight + gap) + 2f
            val left = labelWidth + newStart.toFloat() / msPerPx
            canvas.drawRoundRect(
                RectF(left, top, left + d.widthPx, top + rowHeight - 4f),
                4f, 4f, ghostPaint,
            )
        }

        // Ghost for a media-bin drag hovering over a row.
        dropPoint?.let { p ->
            val start = snap(msAt(p.x))
            val top = rowAt(p.y) * (rowHeight + gap) + 2f
            val left = labelWidth + start.toFloat() / msPerPx
            val previewW = 3_000f / msPerPx
            canvas.drawRoundRect(
                RectF(left, top, left + max(previewW, 8f * resources.displayMetrics.density), top + rowHeight - 4f),
                4f, 4f, ghostPaint,
            )
        }

        if (clips.length() == 0 && clipDrag == null && dropPoint == null) {
            canvas.drawText(
                context.getString(R.string.tl_empty),
                labelWidth + 8f,
                rowHeight,
                emptyPaint
            )
        }
    }

    private var selectedId: String? = null

    fun setSelected(id: String?) {
        selectedId = id
        invalidate()
    }

    /** Height the view needs, so the layout can reserve it. */
    fun desiredHeight(px: Int): Int {
        return (trackCount().toFloat() * (rowHeight + gap)).toInt() + 8
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.action) {
            MotionEvent.ACTION_DOWN -> {
                val i = findBlock(event.x, event.y)
                // Empty space belongs to the enclosing ScrollView so a
                // tall timeline can still be scrolled vertically.
                if (i < 0) return false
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
                val d = clipDrag ?: return true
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
                val d = clipDrag ?: return true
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
                invalidate()
            }
        }
        return true
    }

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
