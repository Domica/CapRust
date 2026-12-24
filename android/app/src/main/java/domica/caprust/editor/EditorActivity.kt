package domica.caprust.editor

import android.app.Activity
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
    /** Progress text for an export (hidden unless one is running). */
    private lateinit var exportProgress: TextView
    /** Floating play/pause button over the preview, and its time code. */
    private lateinit var playButton: TextView
    private lateinit var timecode: TextView
    /** The tool sheet that slides in above the tool row (add / edit / presets / ...). */
    private lateinit var toolPanel: LinearLayout
    /** Which tool sheet is open (null = none, timeline visible). */
    private var openTool: String? = null
    /** Last timeline time the editor knows about, so seeking can redraw a paused preview. */
    private var lastAtMs: Long = 0L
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
    /** Project settings shown in the Ratio sheet (from get_project_summary). */
    private var aspectLabel: String = "9:16"
    private var projectW: Int = 1080
    private var projectH: Int = 1920
    private var projectFps: String = "30 fps"
    /** Horizontal row of imported media chips that can be dragged.
     *  Created lazily when the Add sheet is first opened. */
    private var mediaBinRow: LinearLayout? = null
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
        // Any sheet belongs to the old screen; rebuilding drops it.
        openTool = null
        mediaBinRow = null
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
        // The editor follows the layout every phone editor uses (CapCut,
        // VivaCut, EasyCut, InShot, VN): a slim top bar, a near-full-width
        // preview, a timeline row that sits right under it, and a tool row
        // docked at the bottom. The preview takes the flexible space so it
        // grows on tall phones and shrinks on short ones, while the top bar
        // and tool row keep a fixed height. Media (add, bin) and export are
        // panels that slide in over the timeline instead of permanent rows,
        // so the timeline never gets pushed off the screen.
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(0xFF0E0E12.toInt())
        }

        // 1. Top bar: back, project name, Export (right).
        val header = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(6), dp(6), dp(8), dp(6))
            setBackgroundColor(0xFF15151B.toInt())
        }
        header.addView(
            TextView(this).apply {
                text = "‹"
                textSize = 26f
                setTextColor(0xFFE8EAED.toInt())
                gravity = Gravity.CENTER
                setPadding(dp(10), 0, dp(6), 0)
                setOnClickListener {
                    hidePanel()
                    backToHome()
                }
            },
            LinearLayout.LayoutParams(dp(38), dp(44)),
        )
        headerTitle = TextView(this).apply {
            text = projectTitle()
            textSize = 16f
            setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD))
            setTextColor(0xFFE8EAED.toInt())
            maxLines = 1
            ellipsize = android.text.TextUtils.TruncateAt.END
        }
        header.addView(
            headerTitle,
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
        )
        header.addView(
            TextView(this).apply {
                text = getString(R.string.editor_export)
                textSize = 14f
                setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD))
                setTextColor(0xFF0E0E12.toInt())
                setBackgroundColor(0xFF5AB6F0.toInt())
                setPadding(dp(14), dp(7), dp(14), dp(7))
                setOnClickListener {
                    hidePanel()
                    startExport()
                }
            },
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ),
        )
        root.addView(
            header,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(54)),
        )

        // 2. Preview: the flexible area. A FrameLayout lets the play/pause
        // button float over the lower-right corner of the frame.
        val previewFrame = android.widget.FrameLayout(this).apply {
            setBackgroundColor(0xFF101014.toInt())
        }
        preview = ImageView(this).apply {
            // FIT_CENTER letterboxes the frame inside its box. With
            // adjustViewBounds the ImageView grew to the video's full
            // 9:16 aspect ratio and hid the timeline below it.
            scaleType = ImageView.ScaleType.FIT_CENTER
            setBackgroundColor(0xFF101014.toInt())
            contentDescription = getString(R.string.editor_preview)
        }
        previewFrame.addView(
            preview,
            android.widget.FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        // Time code in the top-left of the preview.
        timecode = TextView(this).apply {
            text = "0:00 / 0:00"
            textSize = 11f
            setTextColor(0xFFE8EAED.toInt())
            setBackgroundColor(0x99000000.toInt())
            setPadding(dp(6), dp(2), dp(6), dp(2))
            setOnClickListener { hidePanel() }
        }
        previewFrame.addView(
            timecode,
            android.widget.FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                leftMargin = dp(8)
                topMargin = dp(8)
            },
        )
        // Floating play/pause button.
        playButton = TextView(this).apply {
            text = "▶"
            textSize = 20f
            gravity = Gravity.CENTER
            setTextColor(0xFFE8EAED.toInt())
            setBackgroundColor(0xCC1A1A20.toInt())
            contentDescription = getString(R.string.editor_play_pause)
            setOnClickListener { transport("toggle") }
        }
        previewFrame.addView(
            playButton,
            android.widget.FrameLayout.LayoutParams(dp(48), dp(48)).apply {
                gravity = Gravity.BOTTOM or Gravity.END
                rightMargin = dp(8)
                bottomMargin = dp(8)
            },
        )
        // Tapping the picture plays/pauses, the way every phone editor
        // behaves. The floating button stays for discoverability.
        preview.setOnClickListener { transport("toggle") }
        // Preview area = everything left after the fixed rows.
        root.addView(
            previewFrame,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f),
        )

        // 3. Timeline: ruler + rows, right below the preview.
        timelineView = TimelineView(this).apply {
            onPick = { id ->
                selectedClip = id
                setSelected(id)
                // CapCut-style: the bottom row becomes the clip's contextual
                // menu (split, length, volume, speed, fade, effects).
                showPanel("edit", getString(R.string.editor_tool_edit), buildEditPanel(id))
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
            onSeek = { atMs ->
                hidePanel()
                setPlayheadAt(atMs)
            }
        }
        root.addView(
            timelineView,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ),
        )
        // Keep the timeline height in step with the track count after
        // it has been measured, so a multi-track project shows every row
        // (it can grow into the preview area, which is why the view is
        // wrapped in a height that adapts).
        timelineView.post { resizeTimeline() }

        // Status / export progress: one ellipsized line under the timeline.
        status = TextView(this).apply {
            text = getString(R.string.editor_ready)
            setTextColor(0xFF9AA0A6.toInt())
            textSize = 12f
            // A full "-32000 render the preview frame at ... frame file
            // missing: /data/user/0/.../frame-xxx.jpg" message is long
            // enough to wrap to many lines and push the timeline off
            // the screen. One ellipsized line keeps the layout stable.
            maxLines = 1
            ellipsize = android.text.TextUtils.TruncateAt.END
            setPadding(dp(12), dp(2), dp(12), dp(2))
        }
        root.addView(
            status,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )
        exportProgress = TextView(this).apply {
            setTextColor(0xFF8AB4F8.toInt())
            textSize = 12f
            setPadding(dp(12), 0, dp(12), dp(2))
            visibility = View.GONE
        }
        root.addView(
            exportProgress,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )

        // 4. Tool panels (hidden until the matching tool is tapped): they
        // slide in over the timeline area, exactly like CapCut's tool
        // sheets. The panel is a simple vertical container the tools fill.
        toolPanel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(0xFF15151B.toInt())
            setPadding(dp(10), dp(8), dp(10), dp(8))
            visibility = View.GONE
        }
        root.addView(
            toolPanel,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )

        // 5. Bottom tool row: horizontally scrollable, one entry per tool
        // group. Ordered like the phone editors: Add, Edit, Effects &
        // Filters, Speed, Ratio, Undo, Redo.
        val toolScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
        }
        val toolRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        fun tool(id: String, onClick: () -> Unit) {
            val chip = TextView(this).apply {
                text = id
                textSize = 13f
                gravity = Gravity.CENTER
                setTextColor(0xFFE8EAED.toInt())
                setBackgroundColor(0xFF20202A.toInt())
                setPadding(dp(14), dp(8), dp(14), dp(8))
                setOnClickListener { onClick() }
            }
            toolRow.addView(
                chip,
                LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                ).apply { setMargins(dp(4), dp(2), dp(4), dp(2)) },
            )
        }
        tool(getString(R.string.editor_tool_add)) { toggleAddPanel() }
        tool(getString(R.string.editor_tool_edit)) { toggleEditPanel() }
        tool(getString(R.string.editor_tool_effects_filters)) { togglePresetPanel() }
        tool(getString(R.string.editor_tool_speed)) { toggleSpeedPanel() }
        tool(getString(R.string.editor_tool_ratio)) { toggleRatioPanel() }
        tool(getString(R.string.editor_tool_undo)) {
            engineCall("undo") { refresh() }
        }
        tool(getString(R.string.editor_tool_redo)) {
            engineCall("redo") { refresh() }
        }
        toolScroll.addView(
            toolRow,
            ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ),
        )
        root.addView(
            toolScroll,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(58)),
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

    private fun button(label: String, onClick: () -> Unit): Button = textButton(label, onClick)

    private fun button(label: Int, onClick: () -> Unit): Button = textButton(getString(label), onClick)

    private fun textButton(label: String, onClick: () -> Unit): Button =
        Button(this).apply {
            text = label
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
                if (s != null) {
                    val aspect = s.optString("aspect_ratio", "")
                    aspectLabel = aspectText(aspect)
                    val base = s.optInt("base_resolution", 1080)
                    val dims = aspectDimensions(aspect, base)
                    projectW = dims.first
                    projectH = dims.second
                    projectFps = fpsLabel(s.optString("frame_rate", "30 fps"))
                }
            }
        }
    }

    /** "Portrait9x16" -> "9:16", "Landscape16x9" -> "16:9", etc. */
    private fun aspectText(raw: String): String {
        val digits = raw.filter { it.isDigit() }
        return if (digits.length >= 4) {
            "${digits.substring(0, 2)}:${digits.substring(2, 4)}"
        } else {
            "9:16"
        }
    }

    /** Match the engine's aspect_ratio::dimensions (same integer math). */
    private fun aspectDimensions(raw: String, base: Int): Pair<Int, Int> = when {
        raw.startsWith("Landscape16x9") -> (base * 16 / 9) to base
        raw.startsWith("Portrait9x16") -> base to (base * 16 / 9)
        raw.startsWith("Portrait4x5") -> base to (base * 5 / 4)
        raw.startsWith("Square1x1") -> base to base
        raw.startsWith("Cinema2x1") -> (base * 2) to base
        raw.startsWith("Widescreen21x9") -> 2560 to 1080
        else -> base to (base * 16 / 9)
    }

    /** "FPS30" -> "30 fps", "FPS29_97" -> "29.97 fps". */
    private fun fpsLabel(raw: String): String = when {
        raw.contains("29_97") -> "29.97 fps"
        else -> raw.filter { it.isDigit() }.ifEmpty { "30" } + " fps"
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
        val row = mediaBinRow ?: return
        row.removeAllViews()
        if (mediaCache.length() == 0) {
            row.addView(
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
            row.addView(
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
                    // While playing, the stream drives the picture; only a
                    // pause needs a still frame re-rendered.
                    val wasPlaying = isPlaying
                    val playing = if (ok) {
                        try { JSONObject(text).optBoolean("playing") } catch (e: Exception) { false }
                    } else false
                    val reported = if (ok) {
                        try { JSONObject(text).optLong("at_ms", 0L) } catch (e: Exception) { 0L }
                    } else 0L
                    // preview_status reports a live wall-clock position while
                    // playing, but on pause the daemon returns the last
                    // advance() tick, which can be a little behind. Prefer
                    // the time the app knows when the transport just paused.
                    val at = if (!playing && wasPlaying) maxOf(reported, lastAtMs) else reported
                    lastAtMs = at
                    timelineView.setPlayhead(at)
                    updatePlayButton(playing)
                    updateTimecode(at)
                    if (playing) {
                        if (isPlaying) {
                            // A seek while playing: the daemon published a
                            // new stream on the same socket, so keep reading.
                        } else {
                            startStreaming()
                        }
                    } else {
                        stopStreaming()
                        if (wasPlaying) {
                            // Freeze the frame the stream stopped on.
                            renderPreview()
                        }
                    }
                }
            }
        }
    }

    /** Move the playhead to [atMs]; the transport then syncs preview + stream. */
    private fun setPlayheadAt(atMs: Long) {
        lastAtMs = atMs
        timelineView.setPlayhead(atMs)
        updateTimecode(atMs)
        transport("seek", atMs = atMs)
    }

    private fun updatePlayButton(playing: Boolean) {
        playButton.text = if (playing) "❚❚" else "▶"
    }

    private fun updateTimecode(atMs: Long) {
        val now = atMs.coerceAtLeast(0L) / 1000L
        timecode.text = "${fmtClock(now)} / ${fmtClock(totalMs())}"
    }

    private fun fmtClock(sec: Long): String =
        "${sec / 60}:${(sec % 60).toString().padStart(2, '0')}"

    private fun totalMs(): Long {
        var total = 0L
        for (i in 0 until clipsCache.length()) {
            val c = clipsCache.optJSONObject(i) ?: continue
            total = maxOf(total, c.optLong("start_time_ms") + c.optLong("duration_ms", 1L))
        }
        return total
    }

    // ---- tool sheets ----------------------------------------------------
    //
    // CapCut / VivaCut / EasyCut keep the timeline visible and slide one
    // short sheet of controls in above the bottom tool row. Selecting a
    // clip turns that row into the clip's contextual menu. Each method
    // below builds one sheet; the row calls them through toggle*, and a
    // clip tap calls showPanel("edit", ...) directly so the sheet opens
    // with that clip's numbers.

    /** Hide whichever tool sheet is open; the timeline comes back. */
    private fun hidePanel() {
        openTool = null
        toolPanel.visibility = View.GONE
        toolPanel.removeAllViews()
    }

    /** Show [panel] above the tool row, replacing whatever was open. */
    private fun showPanel(name: String, title: String, panel: View) {
        openTool = name
        toolPanel.removeAllViews()
        // Row 0 is the sheet's title bar; tapping it closes the sheet.
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        bar.addView(
            TextView(this).apply {
                text = title
                textSize = 13f
                setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD))
                setTextColor(0xFFE8EAED.toInt())
            },
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
        )
        bar.addView(
            TextView(this).apply {
                text = "▾"
                textSize = 16f
                setTextColor(0xFF9AA0A6.toInt())
                setPadding(dp(12), 0, dp(4), 0)
                setOnClickListener { hidePanel() }
            },
        )
        toolPanel.addView(
            bar,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                dp(26),
            ),
        )
        toolPanel.addView(panel)
        toolPanel.visibility = View.VISIBLE
    }

    private fun togglePanel(name: String, title: String, build: () -> View) {
        if (openTool == name) {
            hidePanel()
        } else {
            showPanel(name, title, build())
        }
    }

    /** A small rounded chip used inside the sheets. */
    private fun chip(label: String, selected: Boolean, onClick: () -> Unit): TextView =
        TextView(this).apply {
            text = label
            textSize = 12f
            gravity = Gravity.CENTER
            setPadding(dp(10), dp(7), dp(10), dp(7))
            setTextColor(if (selected) 0xFF0E0E12.toInt() else 0xFFE8EAED.toInt())
            setBackgroundColor(if (selected) 0xFF5AB6F0.toInt() else 0xFF20202A.toInt())
            setOnClickListener { onClick() }
        }

    /** One horizontal, scrollable line of chips. */
    private fun chipRow(inner: LinearLayout): HorizontalScrollView {
        val hs = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
        }
        hs.addView(
            inner,
            ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ),
        )
        return hs
    }

    private fun warnMissingClip(box: LinearLayout) {
        box.addView(
            TextView(this).apply {
                text = getString(R.string.editor_no_selection)
                textSize = 12f
                setTextColor(0xFF9AA0A6.toInt())
                setPadding(0, dp(4), 0, dp(4))
            },
        )
    }

    /** Add sheet: pick a file, and the imported-media bin to drag. */
    private fun toggleAddPanel() {
        togglePanel("add", getString(R.string.editor_tool_add)) {
            val box = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
            box.addView(
                button(R.string.editor_add_media) { pickMedia() },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(42)),
            )
            box.addView(
                TextView(this).apply {
                    text = getString(R.string.editor_media_bin)
                    textSize = 11f
                    setTextColor(0xFF9AA0A6.toInt())
                    setPadding(0, dp(6), 0, dp(2))
                },
            )
            mediaBinRow = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
            }
            box.addView(
                chipRow(mediaBinRow!!),
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(44)),
            )
            renderMediaBin()
            box
        }
    }

    /** Row button: Edit. When a clip is selected, open its sheet. */
    private fun toggleEditPanel() {
        val id = selectedClip
        if (id != null) {
            togglePanel("edit", getString(R.string.editor_tool_edit)) { buildEditPanel(id) }
        } else {
            togglePanel("edit", getString(R.string.editor_tool_edit)) {
                LinearLayout(this).apply {
                    orientation = LinearLayout.VERTICAL
                    warnMissingClip(this)
                }
            }
        }
    }

    /** The contextual clip sheet: split, length, volume, fade, speed, presets. */
    private fun buildEditPanel(clipId: String): LinearLayout {
        val box = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val clip = findClip(clipId) ?: run { warnMissingClip(box); return box }
        val durMs = clip.optLong("duration_ms", 0L)
        val volDb = clip.optDouble("volume_db", 0.0)
        val speed = clip.optDouble("speed", 1.0)
        val tIn = clip.optString("transition_in")
        val tOut = clip.optString("transition_out")
        val effects = clip.optJSONArray("effects")
        val filterId = clip.optString("lut")

        // Summary line: name, length, volume, speed.
        box.addView(
            TextView(this).apply {
                val nm = clip.optString("name").ifEmpty { clip.optString("kind", "clip") }
                text = "${clipLabel(nm)}  ·  ${fmtClock(durMs / 1000L)}  ·  " +
                    "${fmtDb(volDb)} dB  ·  ${fmtSpeed(speed)}x"
                textSize = 11f
                setTextColor(0xFF9AA0A6.toInt())
                maxLines = 1
                ellipsize = android.text.TextUtils.TruncateAt.END
                setPadding(0, 0, 0, dp(4))
            },
        )

        fun row(): LinearLayout =
            LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }

        fun addRow(r: LinearLayout, top: Int = 4) {
            box.addView(
                r,
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(42)).apply {
                    setMargins(0, dp(top), 0, 0)
                },
            )
        }

        // Row 1: Split / Length -1s / Length +1s.
        val r1 = row()
        fun cell(r: LinearLayout, label: Int, weight: Float, onClick: () -> Unit) {
            r.addView(
                button(label, onClick),
                LinearLayout.LayoutParams(0, dp(40), weight).apply {
                    setMargins(dp(3), 0, dp(3), 0)
                },
            )
        }
        fun cellText(r: LinearLayout, label: String, weight: Float, onClick: () -> Unit) {
            r.addView(
                textButton(label, onClick),
                LinearLayout.LayoutParams(0, dp(40), weight).apply {
                    setMargins(dp(3), 0, dp(3), 0)
                },
            )
        }
        cell(r1, R.string.editor_split, 1.3f) {
            engineCall("split_clip", JSONObject().put("clip_id", clipId).put("at_ms", durMs / 2L)) { refresh() }
            hidePanel()
        }
        cell(r1, R.string.editor_duration_minus, 1f) {
            engineCall(
                "set_clip_duration",
                JSONObject().put("clip_id", clipId)
                    .put("duration_ms", (durMs - 1000L).coerceAtLeast(1000L)),
            ) { refresh() }
        }
        cell(r1, R.string.editor_duration_plus, 1f) {
            engineCall(
                "set_clip_duration",
                JSONObject().put("clip_id", clipId).put("duration_ms", durMs + 1000L),
            ) { refresh() }
        }
        addRow(r1)

        // Row 2: Volume -, Volume +, Fade.
        val r2 = row()
        cell(r2, R.string.editor_vol_down, 1f) {
            engineCall(
                "set_clip_volume",
                JSONObject().put("clip_id", clipId).put("db", (volDb - 6.0).coerceAtLeast(-60.0)),
            ) { refresh() }
        }
        cell(r2, R.string.editor_vol_up, 1f) {
            engineCall(
                "set_clip_volume",
                JSONObject().put("clip_id", clipId).put("db", (volDb + 6.0).coerceAtMost(20.0)),
            ) { refresh() }
        }
        cell(r2, R.string.editor_fade, 1f) {
            engineCall(
                "set_clip_fade",
                JSONObject().put("clip_id", clipId)
                    .put("fade_in_ms", if (clip.optLong("fade_in_ms", 0L) > 0) 0L else 1000L)
                    .put("fade_out_ms", if (clip.optLong("fade_out_ms", 0L) > 0) 0L else 1000L),
            ) { refresh() }
        }
        addRow(r2)

        // Row 3: speed halve / double and a link to the Speed sheet.
        val r3 = row()
        cellText(r3, "${fmtSpeed(speed * 0.5)}x", 1f) {
            engineCall(
                "set_clip_speed",
                JSONObject().put("clip_id", clipId).put("speed", (speed * 0.5).coerceAtLeast(0.1)),
            ) { refresh() }
        }
        cellText(r3, "${fmtSpeed(speed * 2.0)}x", 1f) {
            engineCall(
                "set_clip_speed",
                JSONObject().put("clip_id", clipId).put("speed", (speed * 2.0).coerceAtMost(100.0)),
            ) { refresh() }
        }
        cell(r3, R.string.editor_tool_effects_filters, 1.6f) {
            togglePresetPanel()
        }
        addRow(r3)

        // Row 4: what is applied, with one-tap remove for effects.
        val status = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val applied = ArrayList<String>()
        if (tIn.isNotEmpty() && tIn != "none") applied.add("in: $tIn")
        if (tOut.isNotEmpty() && tOut != "none") applied.add("out: $tOut")
        if (filterId.isNotEmpty() && filterId != "none") applied.add("filter: $filterId")
        if (applied.isNotEmpty()) {
            status.addView(
                TextView(this).apply {
                    text = applied.joinToString("  ·  ")
                    textSize = 11f
                    setTextColor(0xFF5AB6F0.toInt())
                    maxLines = 1
                    ellipsize = android.text.TextUtils.TruncateAt.END
                },
            )
        }
        if (effects != null && effects.length() > 0) {
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
            }
            row.addView(
                TextView(this).apply {
                    text = "fx:"
                    textSize = 11f
                    setTextColor(0xFF5AB6F0.toInt())
                    setPadding(0, 0, dp(4), 0)
                },
            )
            for (i in 0 until effects.length()) {
                val eid = effects.optJSONObject(i)?.optString("effect_id") ?: continue
                if (eid.isEmpty()) continue
                row.addView(
                    chip("$eid ✕", false) {
                        engineCall(
                            "remove_effect",
                            JSONObject().put("clip_id", clipId).put("effect_id", eid),
                        ) { refresh() }
                    },
                    LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                    ).apply { setMargins(0, 0, dp(4), 0) },
                )
            }
            box.addView(
                chipRow(row),
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(34)).apply {
                    setMargins(0, dp(4), 0, 0)
                },
            )
        } else if (applied.isNotEmpty()) {
            box.addView(status)
        }
        return box
    }

    /** Effects / filters / transitions sheet for the selected clip. */
    private fun togglePresetPanel() {
        val clipId = selectedClip
        togglePanel("presets", getString(R.string.editor_tool_effects_filters)) {
            val box = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
            if (clipId == null || findClip(clipId) == null) {
                warnMissingClip(box)
            } else {
                val cached = assetsCache
                if (cached == null) {
                    box.addView(
                        TextView(this).apply {
                            text = "…"
                            textSize = 14f
                            setTextColor(0xFF9AA0A6.toInt())
                        },
                    )
                    client.call("list_assets") { ok, text ->
                        runOnUiThread {
                            if (!ok) return@runOnUiThread
                            val assets = try { JSONObject(text) } catch (e: Exception) { JSONObject() }
                            assetsCache = assets
                            if (openTool == "presets") fillPresets(box, clipId, assets)
                        }
                    }
                } else {
                    fillPresets(box, clipId, cached)
                }
            }
            box
        }
    }

    /** Append the four preset rows (transitions in/out, effects, filters). */
    private fun fillPresets(box: LinearLayout, clipId: String, assets: JSONObject) {
        box.removeAllViews()
        val clip = findClip(clipId)
        val currentIn = clip?.optString("transition_in", "") ?: ""
        val currentOut = clip?.optString("transition_out", "") ?: ""
        val currentFilter = clip?.optString("lut", "") ?: ""
        val appliedEffects = HashSet<String>()
        val effectsArr = clip?.optJSONArray("effects")
        if (effectsArr != null) {
            for (i in 0 until effectsArr.length()) {
                effectsArr.optJSONObject(i)?.optString("effect_id")?.let { appliedEffects.add(it) }
            }
        }

        fun addRow(label: Int, ids: JSONArray?, isActive: (String) -> Boolean, onPick: (String) -> Unit) {
            box.addView(
                TextView(this).apply {
                    text = getString(label)
                    textSize = 11f
                    setTextColor(0xFF9AA0A6.toInt())
                    setPadding(0, dp(5), 0, dp(2))
                },
            )
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
            }
            if (ids != null) {
                for (i in 0 until ids.length()) {
                    val id = ids.optString(i)
                    row.addView(
                        chip(id, isActive(id)) { onPick(id) },
                        LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                        ).apply { setMargins(0, 0, dp(5), 0) },
                    )
                }
            }
            box.addView(
                chipRow(row),
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(36)),
            )
        }

        val transitions = assets.optJSONArray("transitions")
        addRow(R.string.editor_trans_in, transitions, { it == currentIn }) { id ->
            applyTransition(clipId, "in", id)
        }
        addRow(R.string.editor_trans_out, transitions, { it == currentOut }) { id ->
            applyTransition(clipId, "out", id)
        }
        addRow(R.string.editor_effects, assets.optJSONArray("effects"), { appliedEffects.contains(it) }) { id ->
            engineCall(
                "apply_preset",
                JSONObject().put("clip_id", clipId).put("kind", "effect").put("preset_id", id),
            ) { refresh() }
            // Re-render the sheet so the applied effect is highlighted.
            assetsCache?.let { a -> if (openTool == "presets") fillPresets(box, clipId, a) }
        }
        addRow(R.string.editor_filters, assets.optJSONArray("filters"), { it == currentFilter }) { id ->
            applyFilter(clipId, id)
        }
    }

    /** Set or clear a transition; "none" clears it. */
    private fun applyTransition(clipId: String, edge: String, id: String) {
        if (id == "none") {
            engineCall(
                "set_transition",
                JSONObject().put("clip_id", clipId).put("edge", edge).put("transition_id", org.json.JSONObject.NULL),
            ) { refresh() }
        } else {
            engineCall(
                "set_transition",
                JSONObject().put("clip_id", clipId).put("edge", edge).put("transition_id", id),
            ) { refresh() }
        }
        // Refresh the preset sheet after the engine answers so the
        // highlight follows the stored value.
        preview.postDelayed({ assetsCache?.let { a -> fillPresetsIfOpen(clipId, a) } }, 350)
    }

    /** Set or clear the clip's colour filter; "none" clears it. */
    private fun applyFilter(clipId: String, id: String) {
        engineCall(
            "apply_preset",
            JSONObject().put("clip_id", clipId).put("kind", "filter").put("preset_id", id),
        ) { refresh() }
        preview.postDelayed({ assetsCache?.let { a -> fillPresetsIfOpen(clipId, a) } }, 350)
    }

    private fun fillPresetsIfOpen(clipId: String, assets: JSONObject) {
        if (openTool != "presets") return
        val box = toolPanel.getChildAt(1) as? LinearLayout ?: return
        // Keep the same LayoutParams the sheet gave the box.
        fillPresets(box, clipId, assets)
    }

    /** Speed sheet: a row of speed chips for the selected clip. */
    private fun toggleSpeedPanel() {
        val clipId = selectedClip
        togglePanel("speed", getString(R.string.editor_tool_speed)) {
            val box = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
            val clip = if (clipId != null) findClip(clipId) else null
            if (clip == null) {
                warnMissingClip(box)
                return@togglePanel box
            }
            val speed = clip.optDouble("speed", 1.0)
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
            }
            val values = listOf("0.25x" to 0.25, "0.5x" to 0.5, "1x" to 1.0, "1.5x" to 1.5, "2x" to 2.0)
            for ((label, v) in values) {
                row.addView(
                    chip(label, kotlin.math.abs(speed - v) < 0.01) {
                        engineCall(
                            "set_clip_speed",
                            JSONObject().put("clip_id", clipId).put("speed", v),
                        ) { refresh() }
                    },
                    LinearLayout.LayoutParams(0, dp(38), 1f).apply { setMargins(dp(3), 0, dp(3), 0) },
                )
            }
            box.addView(row)
            box
        }
    }

    /** Ratio sheet: shows the project's aspect, resolution and frame rate. */
    private fun toggleRatioPanel() {
        togglePanel("ratio", getString(R.string.editor_tool_ratio)) {
            val box = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
            box.addView(
                TextView(this).apply {
                    text = getString(
                        R.string.editor_ratio_current,
                        aspectLabel,
                        "${projectW}x${projectH} · $projectFps",
                    )
                    textSize = 13f
                    setTextColor(0xFFE8EAED.toInt())
                    setPadding(0, dp(2), 0, dp(2))
                },
            )
            box.addView(
                TextView(this).apply {
                    text = getString(R.string.editor_ratio_locked)
                    textSize = 11f
                    setTextColor(0xFF9AA0A6.toInt())
                    setPadding(0, dp(4), 0, 0)
                },
            )
            box
        }
    }

    // ---- clip helpers ---------------------------------------------------

    private fun findClip(id: String): JSONObject? {
        for (i in 0 until clipsCache.length()) {
            val c = clipsCache.optJSONObject(i) ?: continue
            if (c.optString("id") == id) return c
        }
        return null
    }

    /** Media names arrive as "1759...-clip.mp4"; show the part a human wrote. */
    private fun clipLabel(raw: String): String {
        val t = raw.replace(Regex("^\\d+[-_]"), "")
        return if (t.isNotEmpty()) t else raw
    }

    private fun fmtDb(db: Double): String {
        val r = kotlin.math.round(db)
        return if (kotlin.math.abs(db - r) < 0.05) r.toInt().toString() else String.format("%.1f", db)
    }

    private fun fmtSpeed(v: Double): String = when {
        kotlin.math.abs(v - kotlin.math.round(v)) < 0.005 -> kotlin.math.round(v).toInt().toString()
        else -> String.format("%.2f", v).trimEnd('0').trimEnd('.')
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
