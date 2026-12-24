package domica.caprust.editor

import android.app.Activity
import android.app.Dialog
import android.content.ClipData
import android.content.ClipDescription
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.graphics.Typeface
import android.net.Uri
import android.os.Bundle
import android.util.Base64
import android.util.Log
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import domica.caprust.common.Client
import domica.caprust.common.TimelineView
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * CapRust on the phone — standalone editor.
 *
 * The engine runs on the phone (see [Daemon]) and this activity drives it.
 * On first launch the user sees a Home screen with "New project" and
 * "Recent projects". Creating or opening a project switches to the Editor
 * screen: preview, timeline, add media, export.
 *
 * The wire format the engine speaks is the same JSON-RPC the desktop MCP
 * server uses, so the [Client] class is shared with the remote companion.
 */
class EditorActivity : Activity() {

    companion object {
        private const val TAG = "CapRustEditor"
        private const val REQUEST_PICK = 41
    }

    /** Which screen is showing. */
    private enum class Screen { Home, New, Editor }

    private var current = Screen.Home

    private lateinit var client: Client
    private lateinit var daemon: Daemon
    private var status: TextView? = null

    /** Where the picked file was copied to. The engine reads paths. */
    private var imported: File? = null

    /** New-project form fields. */
    private var newName: EditText? = null
    private var newLocation: EditText? = null
    private var newResolution: Int = 1080
    private var newFpsLabel: String = "30 fps"
    private var newAspect: String = "9:16"

    /** Preview + timeline views (built once, reused). */
    private lateinit var preview: ImageView
    private lateinit var timelineView: TimelineView
    private lateinit var exportProgress: TextView
    private var headerTitle: TextView? = null
    private var homeStatus: TextView? = null

    /** Last clip list from the engine; the clip sheet reads it. */
    private var clipsCache: JSONArray = JSONArray()
    /** Last media list from the engine; the media bin reads it. */
    private var mediaCache: JSONArray = JSONArray()
    /** Number of tracks the engine reports, so empty rows are droppable. */
    private var trackCount: Int = 1
    private var selectedClip: String? = null
    private var projectName: String = ""
    private var sheet: Dialog? = null
    /** Horizontal row of imported media chips that can be dragged. */
    private lateinit var mediaBinRow: LinearLayout
    /** Binary preview stream port handed over by the daemon at startup. */
    private var streamPort: Int = 0
    /** Live video + audio preview, active while playing. */
    private var streamPreview: StreamPreview? = null
    /** Whether the streaming preview is currently active. */
    private var isPlaying: Boolean = false
    /** Only re-render the paused still frame when the project changed.
     *  Polling preview_frame every 400 ms used to spawn a fresh ffmpeg on
     *  the same serial Client.io executor, so a clip tap had to wait behind
     *  seconds of frame rendering before its list_assets call could run. */
    private var previewDirty: Boolean = true
    /** Static preset ids from list_assets, cached once per editor session. */
    private var assetsCache: JSONObject? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // A rotation (or any config change) must not throw the user back
        // to the Home screen. Restore which screen they were on, and let
        // onConfigurationChanged rebuild it for the new orientation while
        // keeping the same daemon and socket alive.
        if (savedInstanceState != null) {
            current = try {
                Screen.valueOf(
                    savedInstanceState.getString("screen", Screen.Home.name),
                )
            } catch (e: IllegalArgumentException) {
                Screen.Home
            }
        }
        client = Client(this)
        daemon = Daemon(this)
        startEngine()
        show(current)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString("screen", current.name)
    }

    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        // The manifest declares orientation|screenSize so the activity is
        // not recreated on rotation: rebuild the current screen for the
        // new dimensions, keeping the engine, client and screen state.
        // The preview ImageView is rebuilt, so stop the stream bound to it.
        stopStreaming()
        previewTicker.removeCallbacks(previewRunnable)
        show(current)
    }

    override fun onDestroy() {
        sheet?.dismiss()
        stopStreaming()
        previewTicker.removeCallbacks(previewRunnable)
        daemon.stop()
        client.disconnect()
        super.onDestroy()
    }

    // ---- navigation -----------------------------------------------------

    /** Rebuild the content view for [screen]. */
    private fun show(screen: Screen) {
        // Leaving the editor rebuilds the preview ImageView, so the old
        // stream is bound to a view that is no longer on screen.
        if (current == Screen.Editor && screen != Screen.Editor) stopStreaming()
        current = screen
        setContentView(
            when (screen) {
                Screen.Home -> buildHome()
                Screen.New -> buildNewProject()
                Screen.Editor -> buildEditor()
            },
        )
        if (screen == Screen.Editor) {
            refresh()
            previewTicker.post(previewRunnable)
        }
        if (screen == Screen.Home) {
            // The daemon keeps one pinned project across app restarts;
            // show it here so "open the project" is one tap.
            client.call("get_project_summary") { ok, text ->
                runOnUiThread {
                    if (!ok) return@runOnUiThread
                    val s = try { JSONObject(text) } catch (e: Exception) { null }
                    val n = s?.optString("name")
                    if (!n.isNullOrEmpty()) {
                        projectName = n
                        homeStatus?.text = n
                    }
                }
            }
        }
    }

    private fun backToHome() {
        show(Screen.Home)
    }

    // ---- home screen ----------------------------------------------------

    /** Root menu: New project or Recent projects. */
    private fun buildHome(): View {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(24), dp(24), dp(24), dp(24))
            setBackgroundColor(0xFF101014.toInt())
            gravity = Gravity.CENTER
        }

        val title = TextView(this).apply {
            text = getString(R.string.editor_home_title)
            textSize = 32f
            setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD))
            setTextColor(0xFFE8EAED.toInt())
        }
        root.addView(title)

        homeStatus = TextView(this).apply {
            text = getString(R.string.editor_ready)
            textSize = 14f
            setTextColor(0xFF9AA0A6.toInt())
            setPadding(0, dp(8), 0, dp(24))
        }
        root.addView(homeStatus)

        val openBtn = Button(this).apply {
            text = getString(R.string.editor_open)
            textSize = 18f
            setAllCaps(false)
            setPadding(0, dp(16), 0, dp(16))
            setOnClickListener { show(Screen.Editor) }
        }
        root.addView(openBtn, LinearLayout.LayoutParams(dp(220), dp(52)))

        root.addView(
            TextView(this).apply {
                setPadding(0, dp(12), 0, dp(12))
            },
        )

        val newBtn = Button(this).apply {
            text = getString(R.string.editor_btn_new_project)
            textSize = 18f
            setAllCaps(false)
            setPadding(0, dp(16), 0, dp(16))
            setOnClickListener { show(Screen.New) }
        }
        root.addView(newBtn, LinearLayout.LayoutParams(dp(220), dp(52)))

        return root
    }

    // ---- new project screen ---------------------------------------------

    /** Create-project form: name, location, resolution, FPS. */
    private fun buildNewProject(): View {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(16), dp(20), dp(16))
            setBackgroundColor(0xFF101014.toInt())
        }

        root.addView(
            TextView(this).apply {
                text = getString(R.string.editor_new_title)
                textSize = 22f
                setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD))
                setTextColor(0xFFE8EAED.toInt())
                setPadding(0, dp(4), 0, dp(16))
            },
        )

        // Name
        root.addView(
            TextView(this).apply {
                text = getString(R.string.editor_field_name)
                textSize = 14f
                setTextColor(0xFF9AA0A6.toInt())
                setPadding(0, dp(6), 0, dp(2))
            },
        )
        newName = EditText(this).apply {
            hint = "My project"
            setTextColor(0xFFE8EAED.toInt())
            setHintTextColor(0xFF6A6F76.toInt())
        }
        root.addView(
            newName,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(48),
            ),
        )

        root.addView(
            TextView(this).apply {
                setPadding(0, dp(10), 0, dp(2))
            },
        )

        // Location
        root.addView(
            TextView(this).apply {
                text = getString(R.string.editor_field_location)
                textSize = 14f
                setTextColor(0xFF9AA0A6.toInt())
                setPadding(0, dp(6), 0, dp(2))
            },
        )
        val locRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        newLocation = EditText(this).apply {
            // A real path the engine (running as this app) can read:
            // the app-specific external dir needs no permission under
            // scoped storage.
            setText(defaultLocation())
            setTextColor(0xFFE8EAED.toInt())
            setHintTextColor(0xFF6A6F76.toInt())
        }
        locRow.addView(
            newLocation,
            LinearLayout.LayoutParams(0, dp(48), 1f),
        )
        locRow.addView(
            Button(this).apply {
                text = getString(R.string.editor_btn_browse)
                textSize = 14f
                setAllCaps(false)
                setPadding(0, dp(10), 0, dp(10))
                setOnClickListener {
                    // Scoped storage: a SAF picker hands out content://
                    // URIs (lastPathSegment like "primary:Documents/x"),
                    // which are not real paths and which the engine
                    // cannot open. Say so instead of silently doing
                    // nothing or storing a broken path.
                    Toast.makeText(this@EditorActivity, getString(R.string.editor_no_saf), Toast.LENGTH_LONG).show()
                }
            },
            LinearLayout.LayoutParams(dp(96), dp(48)),
        )
        root.addView(locRow)

        root.addView(
            TextView(this).apply {
                setPadding(0, dp(10), 0, dp(2))
            },
        )

        // Resolution
        root.addView(
            TextView(this).apply {
                text = getString(R.string.editor_field_resolution)
                textSize = 14f
                setTextColor(0xFF9AA0A6.toInt())
                setPadding(0, dp(6), 0, dp(2))
            },
        )
        val resRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        resRow.addView(
            TextView(this).apply {
                text = "$newResolution px"
                textSize = 14f
                setTextColor(0xFFE8EAED.toInt())
            },
            LinearLayout.LayoutParams(dp(80), dp(48)),
        )
        resRow.addView(
            Button(this).apply {
                text = "-"
                textSize = 20f
                setAllCaps(false)
                setPadding(0, dp(8), 0, dp(8))
                setOnClickListener {
                    if (newResolution > 480) {
                        newResolution -= 120
                        (resRow.getChildAt(0) as TextView).text = "$newResolution px"
                    }
                }
            },
            LinearLayout.LayoutParams(dp(44), dp(44)),
        )
        resRow.addView(
            Button(this).apply {
                text = "+"
                textSize = 20f
                setAllCaps(false)
                setPadding(0, dp(8), 0, dp(8))
                setOnClickListener {
                    if (newResolution < 2160) {
                        newResolution += 120
                        (resRow.getChildAt(0) as TextView).text = "$newResolution px"
                    }
                }
            },
            LinearLayout.LayoutParams(dp(44), dp(44)),
        )
        root.addView(resRow)

        root.addView(
            TextView(this).apply {
                setPadding(0, dp(10), 0, dp(2))
            },
        )

        // FPS
        root.addView(
            TextView(this).apply {
                text = getString(R.string.editor_field_fps)
                textSize = 14f
                setTextColor(0xFF9AA0A6.toInt())
                setPadding(0, dp(6), 0, dp(2))
            },
        )
        val fpsRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        fpsRow.addView(
            TextView(this).apply {
                text = newFpsLabel
                textSize = 14f
                setTextColor(0xFFE8EAED.toInt())
            },
            LinearLayout.LayoutParams(dp(80), dp(48)),
        )
        val fpsOptions = listOf("24 fps", "30 fps", "60 fps")
        var fpsIdx = fpsOptions.indexOf(newFpsLabel)
        fpsRow.addView(
            Button(this).apply {
                text = "<"
                textSize = 20f
                setAllCaps(false)
                setPadding(0, dp(8), 0, dp(8))
                setOnClickListener {
                    fpsIdx = (fpsIdx - 1 + fpsOptions.size) % fpsOptions.size
                    newFpsLabel = fpsOptions[fpsIdx]
                    (fpsRow.getChildAt(0) as TextView).text = newFpsLabel
                }
            },
            LinearLayout.LayoutParams(dp(44), dp(44)),
        )
        fpsRow.addView(
            Button(this).apply {
                text = ">"
                textSize = 20f
                setAllCaps(false)
                setPadding(0, dp(8), 0, dp(8))
                setOnClickListener {
                    fpsIdx = (fpsIdx + 1) % fpsOptions.size
                    newFpsLabel = fpsOptions[fpsIdx]
                    (fpsRow.getChildAt(0) as TextView).text = newFpsLabel
                }
            },
            LinearLayout.LayoutParams(dp(44), dp(44)),
        )
        root.addView(fpsRow)

        root.addView(
            TextView(this).apply {
                setPadding(0, dp(10), 0, dp(2))
            },
        )

        // Aspect ratio
        root.addView(
            TextView(this).apply {
                text = getString(R.string.editor_field_aspect)
                textSize = 14f
                setTextColor(0xFF9AA0A6.toInt())
                setPadding(0, dp(6), 0, dp(2))
            },
        )
        val aspectRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        aspectRow.addView(
            TextView(this).apply {
                text = newAspect
                textSize = 14f
                setTextColor(0xFFE8EAED.toInt())
            },
            LinearLayout.LayoutParams(dp(80), dp(48)),
        )
        val aspectOptions = listOf("9:16", "16:9", "1:1", "4:5")
        var aspectIdx = aspectOptions.indexOf(newAspect).coerceAtLeast(0)
        aspectRow.addView(
            Button(this).apply {
                text = "<"
                textSize = 20f
                setAllCaps(false)
                setPadding(0, dp(8), 0, dp(8))
                setOnClickListener {
                    aspectIdx = (aspectIdx - 1 + aspectOptions.size) % aspectOptions.size
                    newAspect = aspectOptions[aspectIdx]
                    (aspectRow.getChildAt(0) as TextView).text = newAspect
                }
            },
            LinearLayout.LayoutParams(dp(44), dp(44)),
        )
        aspectRow.addView(
            Button(this).apply {
                text = ">"
                textSize = 20f
                setAllCaps(false)
                setPadding(0, dp(8), 0, dp(8))
                setOnClickListener {
                    aspectIdx = (aspectIdx + 1) % aspectOptions.size
                    newAspect = aspectOptions[aspectIdx]
                    (aspectRow.getChildAt(0) as TextView).text = newAspect
                }
            },
            LinearLayout.LayoutParams(dp(44), dp(44)),
        )
        root.addView(aspectRow)

        root.addView(
            TextView(this).apply {
                setPadding(0, dp(16), 0, dp(16))
            },
        )

        // Buttons
        val btnRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        btnRow.addView(
            Button(this).apply {
                text = getString(R.string.editor_btn_create)
                textSize = 16f
                setAllCaps(false)
                setPadding(0, dp(16), 0, dp(16))
                setOnClickListener { doCreateProject() }
            },
            LinearLayout.LayoutParams(0, dp(52), 1f),
        )
        btnRow.addView(
            TextView(this).apply {
                setPadding(0, dp(8), 0, dp(8))
            },
        )
        btnRow.addView(
            Button(this).apply {
                text = getString(R.string.editor_btn_cancel)
                textSize = 16f
                setAllCaps(false)
                setPadding(0, dp(16), 0, dp(16))
                setOnClickListener { show(Screen.Home) }
            },
            LinearLayout.LayoutParams(0, dp(52), 1f),
        )
        root.addView(btnRow)

        return root
    }

    /** The default project location: a real path the engine can read. */
    private fun defaultLocation(): String =
        getExternalFilesDir(null)?.absolutePath ?: filesDir.absolutePath

    /** Validate and create the project in the engine, then switch to the editor. */
    private fun doCreateProject() {
        val name = newName?.text?.toString()?.trim() ?: ""
        if (name.isEmpty()) {
            Toast.makeText(this, getString(R.string.editor_btn_create_hint), Toast.LENGTH_LONG).show()
            return
        }
        val fps = newFpsLabel.removeSuffix(" fps").trim().toDoubleOrNull() ?: 30.0
        // The daemon is pinned to one project file; new_project resets
        // the engine state and writes that file, so the project survives
        // app restarts. The location field is informational on Android.
        val args = JSONObject()
            .put("name", name)
            .put("aspect", newAspect)
            .put("base_resolution", newResolution)
            .put("fps", fps)
        status?.text = getString(R.string.editor_creating)
        client.call("new_project", args) { ok, text ->
            runOnUiThread {
                if (!ok) {
                    status?.text = getString(R.string.editor_call_failed, text)
                    Toast.makeText(this, text, Toast.LENGTH_LONG).show()
                    return@runOnUiThread
                }
                projectName = name
                getSharedPreferences("caprust_editor", Activity.MODE_PRIVATE)
                    .edit().putString("project_name", name).apply()
                show(Screen.Editor)
            }
        }
    }

    // ---- editor screen --------------------------------------------------

    /** The main editor: preview, timeline, add media, export. */
    private fun buildEditor(): View {
        // The whole editor lives in one vertical ScrollView so that a
        // long engine error, a big font scale, or a short screen can
        // never push the timeline off the bottom: everything stays
        // reachable by scrolling. A single outer ScrollView (with the
        // timeline added directly, no nested scroll) also avoids the
        // nested-scroll conflict two vertical ScrollViews would cause.
        val root = ScrollView(this).apply {
            setBackgroundColor(0xFF101014.toInt())
            isFillViewport = true
            setPadding(dp(12), dp(12), dp(12), dp(12))
        }
        val inner = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
        }
        root.addView(
            inner,
            ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ),
        )

        val header = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, 0, 0, dp(8))
            gravity = Gravity.CENTER_VERTICAL
        }
        header.addView(
            Button(this).apply {
                text = getString(R.string.editor_back)
                textSize = 14f
                setAllCaps(false)
                setPadding(0, dp(10), 0, dp(10))
                setOnClickListener { backToHome() }
            },
        )
        headerTitle = TextView(this).apply {
            text = projectTitle()
            textSize = 17f
            setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD))
            setTextColor(0xFFE8EAED.toInt())
            setPadding(dp(8), 0, 0, 0)
        }
        header.addView(headerTitle)
        inner.addView(header)

        status = TextView(this).apply {
            text = getString(R.string.editor_ready)
            setTextColor(0xFF9AA0A6.toInt())
            textSize = 13f
            // A full "-32000 render the preview frame at ... frame file
            // missing: /data/user/0/.../frame-xxx.jpg" message is long
            // enough to wrap to many lines and push the timeline off
            // the screen. One ellipsized line keeps the layout stable.
            maxLines = 1
            ellipsize = android.text.TextUtils.TruncateAt.END
        }
        inner.addView(status)

        preview = ImageView(this).apply {
            // FIT_CENTER letterboxes the frame inside its box. With
            // adjustViewBounds the ImageView grew to the video's full
            // 9:16 aspect ratio and hid the timeline below it.
            scaleType = ImageView.ScaleType.FIT_CENTER
            setBackgroundColor(0xFF1A1A20.toInt())
            contentDescription = getString(R.string.editor_preview)
        }
        // A bounded height (about a third of the screen, clamped) keeps
        // the preview generous without ever starving the controls or
        // timeline below it, on any screen or font scale.
        val previewHeight = (resources.displayMetrics.heightPixels * 0.32)
            .toInt()
            .coerceIn(dp(160), dp(320))
        inner.addView(
            preview,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                previewHeight,
            ),
        )

        // Transport: play/pause and skip, driven through the engine.
        val transportRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        transportRow.addView(
            button(R.string.editor_play_pause) { transport("toggle") },
            LinearLayout.LayoutParams(0, dp(40), 1f),
        )
        transportRow.addView(
            button(R.string.editor_back5) { transport("seek_back", byMs = 5000L) },
            LinearLayout.LayoutParams(0, dp(40), 1f),
        )
        transportRow.addView(
            button(R.string.editor_fwd5) { transport("seek_fwd", byMs = 5000L) },
            LinearLayout.LayoutParams(0, dp(40), 1f),
        )
        inner.addView(transportRow)

        val buttons = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        buttons.addView(
            button(R.string.editor_add_media) { pickMedia() },
            LinearLayout.LayoutParams(0, dp(44), 1f),
        )
        buttons.addView(
            button(R.string.editor_undo) { engineCall("undo") { refresh() } },
            LinearLayout.LayoutParams(0, dp(44), 1f),
        )
        buttons.addView(
            button(R.string.editor_redo) { engineCall("redo") { refresh() } },
            LinearLayout.LayoutParams(0, dp(44), 1f),
        )
        buttons.addView(
            button(R.string.editor_save) { engineCall("save_project") {} },
            LinearLayout.LayoutParams(0, dp(44), 1f),
        )
        buttons.addView(
            button(R.string.editor_export) { startExport() },
            LinearLayout.LayoutParams(0, dp(44), 1f),
        )
        inner.addView(buttons)

        // Media bin: every imported file appears here. Hold one to drag
        // it onto a timeline row; tap to append it to the timeline.
        inner.addView(
            TextView(this).apply {
                text = getString(R.string.editor_media_bin)
                textSize = 12f
                setTextColor(0xFF9AA0A6.toInt())
                setPadding(0, dp(8), 0, dp(2))
            },
        )
        mediaBinRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        val binScroll = HorizontalScrollView(this)
        binScroll.addView(
            mediaBinRow,
            ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ),
        )
        inner.addView(
            binScroll,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ),
        )

        exportProgress = TextView(this).apply {
            setTextColor(0xFF8AB4F8.toInt())
            textSize = 13f
        }
        inner.addView(exportProgress)

        // The timeline: one drawn row per track, clips placed by start
        // and duration. Tap a clip for its action sheet, drag it to move
        // it in time and/or between tracks, or drop a media-bin item here.
        // Added directly to the editor's ScrollView (no nested scroll):
        // resizeTimeline() sizes it to exactly as many rows as the
        // project has tracks, and the outer ScrollView scrolls a tall
        // timeline or a short screen.
        timelineView = TimelineView(this).apply {
            onPick = { id ->
                selectedClip = id
                setSelected(id)
                showClipSheet(id)
            }
            onMove = { id, toMs, toTrack ->
                engineCall(
                    "move_clip",
                    JSONObject()
                        .put("clip_id", id)
                        .put("to_ms", toMs)
                        .put("to_track", toTrack.coerceIn(0, trackCount - 1)),
                ) { refresh() }
            }
            onDropMedia = { mediaId, startMs, track ->
                addMediaAt(mediaId, startMs, track)
            }
        }
        inner.addView(
            timelineView,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                dp(160),
            ),
        )

        return root
    }

    /** Project name for the header: the engine's, else the last saved pref. */
    private fun projectTitle(): String =
        projectName.ifEmpty {
            getSharedPreferences("caprust_editor", Activity.MODE_PRIVATE)
                .getString("project_name", getString(R.string.title_project))
                ?: getString(R.string.title_project)
        }

    // ---- buttons --------------------------------------------------------

    private fun button(label: Int, onClick: () -> Unit): Button =
        Button(this).apply {
            setText(label)
            setOnClickListener { onClick() }
        }

    private fun dp(v: Int): Int = (v.toFloat() * resources.displayMetrics.density).toInt()

    // ---- engine ---------------------------------------------------------

    private fun startEngine() {
        daemon.start { ok, why, port, token, sPort ->
            runOnUiThread {
                if (!ok) {
                    status?.text = getString(R.string.editor_engine_failed, why)
                    return@runOnUiThread
                }
                streamPort = sPort
                status?.text = getString(R.string.editor_listening, port)
                client.setToken(token)
                // The daemon listens on loopback; the app and the engine
                // are the same process owner on one device.
                client.connect("127.0.0.1", port) { connected, err ->
                    runOnUiThread {
                        if (!connected) {
                            status?.text = getString(R.string.editor_engine_failed, err)
                            return@runOnUiThread
                        }
                        status?.text = getString(R.string.editor_ready)
                    }
                }
            }
        }
    }

    private val previewTicker = android.os.Handler(android.os.Looper.getMainLooper())
    private val previewRunnable = object : Runnable {
        override fun run() {
            // While playing, the binary stream drives the preview; polling
            // preview_frame here would spawn a competing ffmpeg and advance
            // the playhead a second time. While paused, only re-render when
            // the project actually changed so Client.io stays free for taps.
            if (!isPlaying && previewDirty) {
                previewDirty = false
                renderPreview()
            }
            previewTicker.postDelayed(this, 400)
        }
    }

    /** Start the live video + audio preview over the daemon's binary port. */
    private fun startStreaming() {
        if (isPlaying || streamPort <= 0) return
        isPlaying = true
        streamPreview = StreamPreview(
            preview,
            streamPort,
            onEnded = {
                // The timeline finished: pause the transport so the play
                // button and the paused still frame stay in sync.
                transport("pause")
            },
            onError = { msg ->
                stopStreaming()
                if (msg.isNotEmpty()) status?.text = getString(R.string.editor_call_failed, msg)
                renderPreview()
            },
        ).also { it.start() }
    }

    /** Stop the live preview and free its audio track and ffmpeg process. */
    private fun stopStreaming() {
        streamPreview?.stop()
        streamPreview = null
        isPlaying = false
    }

    /** Ask the engine what is on the timeline and redraw the map. */
    private fun refresh() {
        previewDirty = true
        client.call("list_tracks") { ok, text ->
            runOnUiThread {
                if (!ok) return@runOnUiThread
                val tracks = try { JSONArray(text) } catch (e: Exception) { JSONArray() }
                trackCount = maxOf(1, tracks.length())
                timelineView.setTrackCount(trackCount)
                resizeTimeline()
            }
        }
        client.call("list_clips") { ok, text ->
            runOnUiThread {
                if (!ok) {
                    status?.text = getString(R.string.editor_call_failed, text)
                    return@runOnUiThread
                }
                val clips = try {
                    JSONArray(text)
                } catch (e: Exception) {
                    JSONArray()
                }
                clipsCache = clips
                var total = 1L
                for (i in 0 until clips.length()) {
                    val c = clips.optJSONObject(i) ?: continue
                    total = maxOf(total, c.optLong("start_time_ms") + c.optLong("duration_ms", 1L))
                }
                timelineView.setClips(clips, total)
                timelineView.setSelected(selectedClip)
                resizeTimeline()
            }
        }
        client.call("list_media") { ok, text ->
            runOnUiThread {
                if (!ok) return@runOnUiThread
                mediaCache = try { JSONArray(text) } catch (e: Exception) { JSONArray() }
                renderMediaBin()
            }
        }
        client.call("get_project_summary") { ok, text ->
            runOnUiThread {
                if (!ok) return@runOnUiThread
                val s = try { JSONObject(text) } catch (e: Exception) { null }
                val n = s?.optString("name")
                if (!n.isNullOrEmpty()) {
                    projectName = n
                    headerTitle?.text = n
                    homeStatus?.text = n
                }
            }
        }
    }

    /** Reserve exactly as many rows as the tracks need. */
    private fun resizeTimeline() {
        timelineView.post {
            val lp = timelineView.layoutParams
            if (lp != null) {
                lp.height = maxOf(timelineView.desiredHeight(timelineView.width), dp(80))
                timelineView.layoutParams = lp
            }
        }
    }

    /** Insert a clip from a media bin item at [startMs] on [track]. */
    private fun addMediaAt(mediaId: String, startMs: Long, track: Int) {
        engineCall(
            "add_clip_to_timeline",
            JSONObject()
                .put("media_id", mediaId)
                .put("start_ms", startMs)
                .put("track_index", track.coerceIn(0, trackCount - 1)),
        ) { refresh() }
    }

    /** Tap on a media bin chip: append it after the last clip. */
    private fun appendMedia(mediaId: String) {
        var endMs = 0L
        for (i in 0 until clipsCache.length()) {
            val c = clipsCache.optJSONObject(i) ?: continue
            endMs = maxOf(endMs, c.optLong("start_time_ms") + c.optLong("duration_ms", 1L))
        }
        addMediaAt(mediaId, endMs, 0)
    }

    /** Populate the media bin with one draggable chip per imported item. */
    private fun renderMediaBin() {
        mediaBinRow.removeAllViews()
        if (mediaCache.length() == 0) {
            mediaBinRow.addView(
                TextView(this).apply {
                    text = getString(R.string.editor_media_bin_empty)
                    textSize = 12f
                    setTextColor(0xFF6A6F76.toInt())
                },
                LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                ),
            )
            return
        }
        for (i in 0 until mediaCache.length()) {
            val m = mediaCache.optJSONObject(i) ?: continue
            val id = m.optString("id")
            if (id.isEmpty()) continue
            val label = m.optString("name").ifEmpty { m.optString("kind", "?") }
            val chip = TextView(this).apply {
                text = label
                textSize = 12f
                setAllCaps(false)
                setTextColor(0xFFE8EAED.toInt())
                setBackgroundColor(0xFF2A2A32.toInt())
                setPadding(dp(10), dp(8), dp(10), dp(8))
                // Tap appends; long-press starts a drag carrying the media
                // id, which TimelineView accepts on any track row.
                setOnClickListener { appendMedia(id) }
                setOnLongClickListener { v ->
                    val data = ClipData(
                        ClipDescription("caprust-media", arrayOf(TimelineView.DRAG_MIME)),
                        ClipData.Item(id),
                    )
                    v.startDrag(data, View.DragShadowBuilder(v), null, 0)
                }
            }
            mediaBinRow.addView(
                chip,
                LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                ).apply { setMargins(0, 0, dp(6), 0) },
            )
        }
    }

    /** Call a tool; toast on error, then run [after] either way. */
    private fun engineCall(name: String, args: JSONObject = JSONObject(), after: () -> Unit = {}) {
        client.call(name, args) { ok, text ->
            runOnUiThread {
                if (!ok) Toast.makeText(this, text, Toast.LENGTH_LONG).show()
                after()
            }
        }
    }

    /** Drive the preview transport, then sync the live stream or still frame. */
    private fun transport(action: String, byMs: Long? = null, atMs: Long? = null) {
        val args = JSONObject().put("action", action)
        byMs?.let { args.put("by_ms", it) }
        atMs?.let { args.put("at_ms", it) }
        engineCall("preview_transport", args) {
            // The engine owns the play state: ask it whether we are playing
            // now rather than guessing from the button we pressed.
            client.call("preview_status") { ok, text ->
                runOnUiThread {
                    val playing = if (ok) {
                        try { JSONObject(text).optBoolean("playing") } catch (e: Exception) { false }
                    } else false
                    if (playing) {
                        if (isPlaying) {
                            // A seek while playing: the daemon published a
                            // new stream on the same socket, so keep reading.
                        } else {
                            startStreaming()
                        }
                    } else {
                        stopStreaming()
                        renderPreview()
                    }
                }
            }
        }
    }

    // ---- clip actions ---------------------------------------------------

    private fun findClip(id: String): JSONObject? {
        for (i in 0 until clipsCache.length()) {
            val c = clipsCache.optJSONObject(i) ?: continue
            if (c.optString("id") == id) return c
        }
        return null
    }

    /** Open the action sheet for a clip: split, transitions, effects, volume, speed, fade. */
    private fun showClipSheet(clipId: String) {
        val clip = findClip(clipId) ?: return
        // Preset ids never change during a session: fetch them once and show
        // the sheet straight away on every later tap, with no round-trip.
        val cached = assetsCache
        if (cached != null) {
            buildSheet(clipId, clip, cached)
            return
        }
        client.call("list_assets") { ok, text ->
            runOnUiThread {
                if (!ok) {
                    Toast.makeText(this, text, Toast.LENGTH_LONG).show()
                    return@runOnUiThread
                }
                val assets = try { JSONObject(text) } catch (e: Exception) { JSONObject() }
                assetsCache = assets
                buildSheet(clipId, clip, assets)
            }
        }
    }

    private fun buildSheet(clipId: String, clip: JSONObject, assets: JSONObject) {
        sheet?.dismiss()
        val name = clip.optString("name").ifEmpty { clip.optString("media_id", "?") }
        val durMs = clip.optLong("duration_ms", 0L)
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(16), dp(20), dp(16))
            setBackgroundColor(0xFF1A1A20.toInt())
        }
        root.addView(
            TextView(this).apply {
                text = "$name  (${durMs / 1000L}s)"
                textSize = 18f
                setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD))
                setTextColor(0xFFE8EAED.toInt())
                setPadding(0, 0, 0, dp(8))
            },
        )

        fun info(line: String) {
            root.addView(
                TextView(this).apply {
                    text = line
                    textSize = 13f
                    setTextColor(0xFF9AA0A6.toInt())
                    setPadding(0, dp(2), 0, dp(2))
                },
            )
        }
        val tIn = clip.optString("transition_in")
        val tOut = clip.optString("transition_out")
        val tDur = clip.optLong("transition_duration_ms", 0L)
        info(getString(R.string.editor_trans_in) + ": " + tIn.ifEmpty { "—" } + (if (tDur > 0) " (${tDur} ms)" else ""))
        info(getString(R.string.editor_trans_out) + ": " + tOut.ifEmpty { "—" })
        val effects = clip.optJSONArray("effects")
        val effectIds = StringBuilder()
        if (effects != null) {
            for (i in 0 until effects.length()) {
                if (i > 0) effectIds.append(", ")
                effectIds.append(effects.optJSONObject(i)?.optString("effect_id") ?: "?")
            }
        }
        info(getString(R.string.editor_effects) + ": " + effectIds.toString().ifEmpty { "—" })
        info(
            getString(R.string.editor_volume) + ": ${clip.optDouble("volume_db", 0.0)} dB   " +
                getString(R.string.editor_speed) + ": ${clip.optDouble("speed", 1.0)}x",
        )

        fun actionRow(label: Int, onClick: () -> Unit) {
            root.addView(
                button(label, onClick),
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(44)).apply {
                    setMargins(0, dp(4), 0, dp(4))
                },
            )
        }

        // Extend or shorten the clip (undoable). Useful when a file's
        // duration could not be probed and the clip landed at the default.
        fun changeDuration(deltaMs: Long) {
            val next = (durMs + deltaMs).coerceAtLeast(1000L)
            engineCall("set_clip_duration", JSONObject().put("clip_id", clipId).put("duration_ms", next)) {
                refresh()
            }
            sheet?.dismiss()
        }
        val durationRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        durationRow.addView(
            button(R.string.editor_duration_minus) { changeDuration(-1000L) },
            LinearLayout.LayoutParams(0, dp(44), 1f),
        )
        durationRow.addView(
            button(R.string.editor_duration_plus) { changeDuration(1000L) },
            LinearLayout.LayoutParams(0, dp(44), 1f).apply { setMargins(dp(4), 0, 0, 0) },
        )
        root.addView(durationRow)

        // Split at the midpoint.
        actionRow(R.string.editor_split) {
            engineCall("split_clip", JSONObject().put("clip_id", clipId).put("at_ms", durMs / 2L)) { refresh() }
            sheet?.dismiss()
        }

        // One scrollable row of presets per category; "Clear" sends "none".
        // These four rows contain ~180 Buttons in total; inflating them all
        // before showing the dialog made the popup take seconds to appear.
        // Defer each row to a later frame so the sheet opens immediately.
        val deferredRows = ArrayList<() -> Unit>()
        fun presetRow(label: Int, ids: JSONArray?, onPick: (String) -> Unit) {
            deferredRows.add {
                root.addView(
                    TextView(this).apply {
                        text = getString(label)
                        textSize = 13f
                        setTextColor(0xFF9AA0A6.toInt())
                        setPadding(0, dp(10), 0, dp(4))
                    },
                )
                val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
                if (ids != null) {
                    for (i in 0 until ids.length()) {
                        val id = ids.optString(i)
                        row.addView(
                            Button(this).apply {
                                text = id
                                textSize = 12f
                                setAllCaps(false)
                                setPadding(dp(10), 0, dp(10), 0)
                                setOnClickListener { onPick(id) }
                            },
                            LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(40)).apply {
                                setMargins(0, 0, dp(6), 0)
                            },
                        )
                    }
                }
                row.addView(
                    Button(this).apply {
                        text = getString(R.string.editor_clear)
                        textSize = 12f
                        setAllCaps(false)
                        setOnClickListener { onPick("none") }
                    },
                    LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(40)),
                )
                val hs = HorizontalScrollView(this)
                hs.addView(row)
                root.addView(hs, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(48)))
            }
        }
        presetRow(R.string.editor_trans_in, assets.optJSONArray("transitions")) { id ->
            engineCall("set_transition", JSONObject().put("clip_id", clipId).put("edge", "in").put("transition_id", id)) { refresh() }
            sheet?.dismiss()
        }
        presetRow(R.string.editor_trans_out, assets.optJSONArray("transitions")) { id ->
            engineCall("set_transition", JSONObject().put("clip_id", clipId).put("edge", "out").put("transition_id", id)) { refresh() }
            sheet?.dismiss()
        }
        presetRow(R.string.editor_effects, assets.optJSONArray("effects")) { id ->
            engineCall("apply_preset", JSONObject().put("clip_id", clipId).put("kind", "effect").put("preset_id", id)) { refresh() }
            sheet?.dismiss()
        }
        presetRow(R.string.editor_filters, assets.optJSONArray("filters")) { id ->
            engineCall("apply_preset", JSONObject().put("clip_id", clipId).put("kind", "filter").put("preset_id", id)) { refresh() }
            sheet?.dismiss()
        }

        // Volume / speed / fade in one row.
        val volDb = clip.optDouble("volume_db", 0.0)
        val speed = clip.optDouble("speed", 1.0)
        val vsRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        fun vsButton(label: String, onClick: () -> Unit) {
            vsRow.addView(
                Button(this).apply {
                    text = label
                    textSize = 12f
                    setAllCaps(false)
                    setPadding(dp(8), 0, dp(8), 0)
                    setOnClickListener { onClick() }
                },
                LinearLayout.LayoutParams(0, dp(40), 1f).apply { setMargins(0, 0, dp(4), 0) },
            )
        }
        vsButton(getString(R.string.editor_vol_down)) {
            engineCall("set_clip_volume", JSONObject().put("clip_id", clipId).put("db", volDb - 6.0)) { refresh() }
            sheet?.dismiss()
        }
        vsButton(getString(R.string.editor_vol_up)) {
            engineCall("set_clip_volume", JSONObject().put("clip_id", clipId).put("db", volDb + 6.0)) { refresh() }
            sheet?.dismiss()
        }
        vsButton("0.5x") {
            engineCall("set_clip_speed", JSONObject().put("clip_id", clipId).put("speed", 0.5)) { refresh() }
            sheet?.dismiss()
        }
        vsButton("${speed}x") {
            engineCall("set_clip_speed", JSONObject().put("clip_id", clipId).put("speed", if (speed >= 2.0) 1.0 else speed * 2.0)) { refresh() }
            sheet?.dismiss()
        }
        vsButton(getString(R.string.editor_fade)) {
            engineCall("set_clip_fade", JSONObject().put("clip_id", clipId).put("fade_in_ms", 1000L).put("fade_out_ms", 1000L)) { refresh() }
            sheet?.dismiss()
        }
        root.addView(vsRow, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(48)).apply { setMargins(0, dp(6), 0, dp(6)) })

        // Remove one effect at a time.
        if (effects != null) {
            for (i in 0 until effects.length()) {
                val eid = effects.optJSONObject(i)?.optString("effect_id") ?: continue
                actionRow(R.string.editor_remove_effect) {
                    engineCall("remove_effect", JSONObject().put("clip_id", clipId).put("effect_id", eid)) { refresh() }
                    sheet?.dismiss()
                }
                // Label per effect: the shared button shows the generic text,
                // so set it on the row just added.
                val last = root.getChildAt(root.childCount - 1)
                if (last is Button) last.text = getString(R.string.editor_remove_effect_named, eid)
            }
        }

        actionRow(R.string.editor_close) { sheet?.dismiss() }

        val d = Dialog(this)
        val scroll = ScrollView(this)
        scroll.addView(root)
        d.setContentView(scroll)
        d.window?.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        sheet = d
        d.show()
        // Populate the preset rows one per frame after the dialog is on
        // screen, so the tap feels instant and the main thread never stalls.
        fun addNext(i: Int) {
            if (i >= deferredRows.size || d !== sheet) return
            deferredRows[i]()
            root.post { addNext(i + 1) }
        }
        root.post { addNext(0) }
    }

    /** Pick a file, copy it where the engine can read it, and import it. */
    private fun pickMedia() {
        val i = Intent(Intent.ACTION_GET_CONTENT).apply { type = "*/*" }
        if (packageManager.resolveActivity(i, PackageManager.MATCH_DEFAULT_ONLY) != null) {
            startActivityForResult(i, REQUEST_PICK)
        } else {
            // Some devices have no app that handles ACTION_GET_CONTENT;
            // say so instead of the button appearing dead.
            Toast.makeText(this, getString(R.string.editor_no_picker), Toast.LENGTH_LONG).show()
        }
    }

    @Deprecated("the platform asks for it this way")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)

        if (requestCode != REQUEST_PICK || resultCode != RESULT_OK) return
        val uri: Uri = data?.data ?: return

        val mediaDir = File(filesDir, "media").apply { mkdirs() }
        val target = File(mediaDir, nameFor(uri))
        try {
            contentResolver.openInputStream(uri)?.use { input ->
                target.outputStream().use { output -> input.copyTo(output) }
            } ?: return
        } catch (e: Exception) {
            Log.e(TAG, "could not read the picked file", e)
            Toast.makeText(this, getString(R.string.editor_import_failed), Toast.LENGTH_LONG).show()
            return
        }
        imported = target

        val args = JSONObject().put("path", target.absolutePath)
        val kind = kindFor(uri) ?: sniffKind(target)
        kind?.let { args.put("kind", it) }
        client.call("add_media", args) { ok, text ->
            runOnUiThread {
                if (!ok) {
                    Toast.makeText(this, text, Toast.LENGTH_LONG).show()
                    return@runOnUiThread
                }
                val mediaId = try { org.json.JSONObject(text).optString("media_id") } catch (e: Exception) { "" }
                if (mediaId.isNotEmpty()) {
                    val clipArgs = org.json.JSONObject()
                        .put("media_id", mediaId)
                        .put("track_index", 0)
                        .put("start_ms", 0)
                    client.call("add_clip_to_timeline", clipArgs) { ok2, text2 ->
                        runOnUiThread {
                            if (!ok2) {
                                Toast.makeText(this, text2, Toast.LENGTH_LONG).show()
                            }
                            Toast.makeText(this, getString(R.string.editor_imported), Toast.LENGTH_SHORT).show()
                            refresh()
                        }
                    }
                } else {
                    Toast.makeText(this, getString(R.string.editor_imported), Toast.LENGTH_SHORT).show()
                    refresh()
                }
            }
        }
    }

    private fun kindFor(uri: Uri): String? {
        val type = try {
            contentResolver.getType(uri)
        } catch (e: Exception) {
            null
        } ?: return null
        return when {
            type.startsWith("video/") -> "video"
            type.startsWith("audio/") -> "audio"
            type.startsWith("image/") -> "image"
            else -> null
        }
    }

    private fun nameFor(uri: Uri): String {
        val name = try {
            contentResolver
                .query(uri, null, null, null, null)
                ?.use { c ->
                    val i = c.getColumnIndex(android.provider.OpenableColumns.DISPLAY_NAME)
                    if (i >= 0 && c.moveToFirst()) c.getString(i) else null
                }
        } catch (e: Exception) {
            null
        }
        val clean = name
            ?.replace(Regex("[^A-Za-z0-9._-]"), "_")
            ?.takeIf { it.isNotBlank() }
        val dot = clean?.lastIndexOf('.') ?: -1
        val stem: String
        val ext: String
        if (clean != null && dot > 0) {
            stem = clean.take(dot)
            ext = clean.substring(dot)
        } else {
            stem = clean ?: "import-${System.currentTimeMillis()}"
            ext = extensionFor(uri)
        }
        return "${System.currentTimeMillis()}-$stem$ext"
    }

    private fun sniffKind(file: File): String? {
        val head = try {
            file.inputStream().use { input ->
                val buf = ByteArray(16)
                val read = input.read(buf)
                if (read <= 0) return null
                buf.copyOf(read)
            }
        } catch (e: Exception) {
            return null
        }
        fun starts(vararg magic: Int): Boolean {
            if (head.size < magic.size) return false
            return magic.withIndex().all { (i, b) -> (head[i].toInt() and 0xff) == b }
        }
        fun startsAt(offset: Int, vararg magic: Int): Boolean {
            if (head.size < offset + magic.size) return false
            return magic.withIndex().all { (i, b) -> (head[offset + i].toInt() and 0xff) == b }
        }
        return when {
            startsAt(4, 0x66, 0x74, 0x79, 0x70) -> "video"
            starts(0x1a, 0x45, 0xdf, 0xa3) -> "video"
            starts(0x52, 0x49, 0x46, 0x46) -> "video"
            starts(0x4f, 0x67, 0x67, 0x53) -> "audio"
            starts(0x49, 0x44, 0x33) -> "audio"
            starts(0xff, 0xfb) || starts(0xff, 0xf3) -> "audio"
            starts(0x66, 0x4c, 0x61, 0x43) -> "audio"
            starts(0x89, 0x50, 0x4e, 0x47) -> "image"
            starts(0xff, 0xd8) -> "image"
            starts(0x47, 0x49, 0x46, 0x38) -> "image"
            starts(0x42, 0x4d) -> "image"
            else -> null
        }
    }

    private fun extensionFor(uri: Uri): String {
        val type = try {
            contentResolver.getType(uri)
        } catch (e: Exception) {
            null
        } ?: return ".bin"
        val sub = type.substringAfter('/')
        return if (sub.isNotBlank()) ".${sub.take(8)}" else ".bin"
    }

    /** Render one frame and show it. */
    private var previewError = false

    private fun renderPreview() {
        // The ticker calls this every 400 ms. Writing "Rendering a frame…"
        // on each poll made the status line flip constantly between that
        // and "Ready"; only touch status when there is an error or a
        // recovery from one.
        client.call("preview_frame", JSONObject().put("width", 540)) { ok, text ->
            runOnUiThread {
                if (!ok) {
                    previewError = true
                    status?.text = getString(R.string.editor_call_failed, text)
                    return@runOnUiThread
                }
                if (text.isNullOrEmpty()) {
                    // Nothing decoded yet is normal before the first clip.
                    return@runOnUiThread
                }
                try {
                    val bytes = Base64.decode(text, Base64.DEFAULT)
                    val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
                    if (bitmap == null) {
                        previewError = true
                        status?.text = getString(R.string.editor_no_frame)
                        return@runOnUiThread
                    }
                    preview.setImageBitmap(bitmap)
                    if (previewError) {
                        previewError = false
                        status?.text = getString(R.string.editor_ready)
                    }
                } catch (e: Exception) {
                    previewError = true
                    status?.text = getString(R.string.editor_call_failed, e.message ?: "")
                }
            }
        }
    }

    /** Render the whole thing, and say how far it has got. */
    private fun startExport() {
        val out = File(filesDir, "export").apply { mkdirs() }
            .let { File(it, "story-${System.currentTimeMillis()}.mp4") }
        client.call("start_export", JSONObject().put("destination", out.absolutePath)) { ok, text ->
            runOnUiThread {
                if (!ok) {
                    exportProgress.text = getString(R.string.editor_call_failed, text)
                    return@runOnUiThread
                }
                exportProgress.text = getString(R.string.editor_exporting)
                pollExport(out)
            }
        }
    }

    /** Ask the engine how far the export has got, until it is done. */
    private fun pollExport(out: File) {
        client.call("export_status") { ok, text ->
            runOnUiThread {
                if (!ok) {
                    exportProgress.text = getString(R.string.editor_call_failed, text)
                    return@runOnUiThread
                }
                val progress = try {
                    JSONObject(text).optDouble("progress", -1.0)
                } catch (e: Exception) {
                    -1.0
                }
                if (progress >= 1.0) {
                    exportProgress.text = getString(R.string.editor_exported, out.name)
                    share(out)
                } else if (progress < 0.0) {
                    exportProgress.text = getString(R.string.editor_export_failed)
                } else {
                    exportProgress.text = getString(R.string.editor_exporting)
                    preview.postDelayed({ pollExport(out) }, 500)
                }
            }
        }
    }

    /** Hand the video to whatever the user wants to share it with. */
    private fun share(file: File) {
        if (!file.exists()) return
        try {
            val uri = putInTheGallery(file)
            if (uri == null) {
                Toast.makeText(this, file.absolutePath, Toast.LENGTH_LONG).show()
                return
            }
            val i = Intent(Intent.ACTION_SEND).apply {
                type = "video/mp4"
                putExtra(Intent.EXTRA_STREAM, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            startActivity(Intent.createChooser(i, getString(R.string.editor_share)))
        } catch (e: Exception) {
            Log.e(TAG, "could not share ${file.absolutePath}", e)
            Toast.makeText(this, file.absolutePath, Toast.LENGTH_LONG).show()
        }
    }

    private fun putInTheGallery(file: File): android.net.Uri? {
        val values = android.content.ContentValues().apply {
            put(android.provider.MediaStore.Video.Media.DISPLAY_NAME, file.name)
            put(android.provider.MediaStore.Video.Media.MIME_TYPE, "video/mp4")
            if (android.os.Build.VERSION.SDK_INT >= 29) {
                put(
                    android.provider.MediaStore.Video.Media.RELATIVE_PATH,
                    "Movies/CapRust",
                )
            }
        }
        val uri = contentResolver.insert(
            android.provider.MediaStore.Video.Media.EXTERNAL_CONTENT_URI, values,
        ) ?: return null
        contentResolver.openOutputStream(uri)?.use { out ->
            file.inputStream().use { it.copyTo(out) }
        }
        return uri
    }
}
