package domica.caprust.common

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.ImageView
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.BufferedWriter
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.net.InetSocketAddress
import java.net.Socket
import java.util.concurrent.Executors

/**
 * Talks JSON-RPC over one socket: to a CapRust on another machine
 * (the remote companion) or to the engine on this phone (the editor).
 *
 * The whole conversation is newline-delimited JSON on one socket, the
 * same shape the desktop MCP server uses over stdio. That is why this
 * app needs no dependency: org.json ships with Android.
 *
 * Request/response runs on one serial thread, which is what keeps
 * replies matched to their requests.
 *
 * Connection setup deliberately does NOT run there. A screen-off
 * leaves a read blocked waiting for a reply that will never arrive, and
 * on a shared serial executor that stalls every queued Connect behind
 * it -- the button appears to do nothing. Connect gets its own thread
 * so it can close the socket and unblock the stuck read.
 *
 * `generation` fences the two. A reply from a socket that has since
 * been replaced is dropped rather than delivered to whichever call
 * happens to be waiting now.
 */
class Client(private val ctx: Context) {

    private val io = Executors.newSingleThreadExecutor()
    private val net = Executors.newSingleThreadExecutor()

    /** How many lines may arrive before a reply is given up on. Bounds
     *  the id-matching loop in [raw]; a server sending only
     *  notifications would otherwise spin here. */
    private val MAX_LINES_PER_REPLY = 16
    private val main = Handler(Looper.getMainLooper())

    private var socket: Socket? = null
    private var writer: BufferedWriter? = null
    private var reader: BufferedReader? = null
    private var nextId = 1

    @Volatile
    private var generation = 0

    /** Token from a completed pairing. Persisted so a reconnect does not
     *  need the six-digit code again. */
    var token: String? = null
        private set

    /** Lines shown in the in-app log. Also the only diagnostic surface:
     *  the app has no adb access on a normal install, so if something
     *  goes wrong this is what the user can read back. */
    val log = ArrayList<String>()

    /** Called with every raw response line, on the main thread. */
    var onEvent: ((String) -> Unit)? = null

    private fun post(f: () -> Unit) = main.post(f)

    private fun note(line: String) {
        synchronized(log) {
            log.add(line)
            // A runaway server should not grow this without bound.
            while (log.size > 500) log.removeAt(0)
        }
        post { onEvent?.invoke(line) }
    }

    /** Open the socket. Returns once the TCP connection is up; the
     *  handshake is a separate [call] so a wrong code reports itself
     *  rather than looking like a network failure. */
    fun connect(host: String, port: Int, then: (Boolean, String) -> Unit) = net.execute {
        // Bump first: any reply still in flight on the old socket is
        // now stale and will be discarded when it arrives.
        val gen = ++generation
        try {
            closeQuietly()
            val s = Socket()
            // Short connect timeout: a wrong IP should say so in a few
            // seconds rather than hanging the button forever.
            s.connect(InetSocketAddress(host, port), 4000)
            // Generous. The desktop answers requests from its UI tick,
            // so a busy or backgrounded window makes the reply late --
            // it does not make it wrong, and a stale reply is now
            // skipped by id rather than handed to the wrong caller.
            s.soTimeout = 20000
            if (gen != generation) {
                // A newer connect won the race while we were dialling.
                s.close()
                return@execute
            }
            socket = s
            writer = BufferedWriter(OutputStreamWriter(s.getOutputStream(), Charsets.UTF_8))
            reader = BufferedReader(InputStreamReader(s.getInputStream(), Charsets.UTF_8))
            post { then(true, "") }
        } catch (e: Exception) {
            closeQuietly()
            val why = e.message ?: e.javaClass.simpleName
            post { then(false, why) }
        }
    }

    /**
     * Trade a pairing code for the long-lived token.
     *
     * `auth` is one of the few methods reachable without a token, so
     * this has to work before one exists.
     */
    fun pair(code: String, then: (Boolean, String) -> Unit) {
        val params = JSONObject().put("code", code.trim())
        raw("auth", params) { ok, resp, err ->
            if (!ok) {
                post { then(false, err) }
                return@raw
            }
            val t = resp.optString("token")
            if (t.isNullOrEmpty()) {
                post { then(false, "no token in response") }
                return@raw
            }
            token = t
            ctx.getSharedPreferences("caprust", Context.MODE_PRIVATE)
                .edit().putString("token", t).apply()
            post { then(true, t) }
        }
    }

    /**
     * Call a tool.
     *
     * The token rides inside params, not a header: the server speaks
     * newline-delimited JSON with no request headers, and a client that
     * invented one would not work against the stdio transport.
     */
    fun call(name: String, args: JSONObject = JSONObject(), then: (Boolean, String) -> Unit) {
        val params = JSONObject().put("name", name).put("arguments", args)
        token?.let { params.put("token", it) }
        raw("tools/call", params) { ok, resp, err ->
            if (!ok) {
                post { then(false, err) }
                return@raw
            }
            if (resp.optBoolean("isError", false)) {
                val msg = resp.optJSONArray("content")?.optJSONObject(0)
                    ?.optString("text").orEmpty()
                post { then(false, msg.ifEmpty { err }) }
                return@raw
            }
            val text = resp.optJSONArray("content")?.optJSONObject(0)
                ?.optString("text").orEmpty()
            post { then(true, text) }
        }
    }

    /** Low-level send/receive. Kept separate so [pair] can reach a
     *  method that is not a tool call. */
    private fun raw(method: String, params: JSONObject, done: (Boolean, JSONObject, String) -> Unit) =
        io.execute {
            // Captured before the send: if the socket is replaced while
            // this is waiting, the reply belongs to a connection nobody
            // is using any more.
            val gen = generation
            try {
                val w = writer ?: throw IllegalStateException("not connected")
                val r = reader ?: throw IllegalStateException("not connected")
                val id = nextId++
                val req = JSONObject()
                    .put("jsonrpc", "2.0")
                    .put("id", id)
                    .put("method", method)
                    .put("params", params)
                w.write(req.toString())
                w.newLine()
                w.flush()
                note("> $req")

                // Read until the reply carries *our* id. The transport is
                // one request/one response in order, so under normal use
                // the first line is already the right one -- but a call
                // that timed out leaves its reply sitting in the socket,
                // and the next call used to hand that reply to whoever
                // asked next. That is how pairing reported "no token in
                // response" against a desktop that had paired fine: the
                // line read belonged to the earlier tools/list.
                //
                // Bounded, so a server that only ever sends notifications
                // cannot spin here forever.
                var line: String? = null
                // `attempt` rather than `_`: Kotlin reserves the underscore for unused
                // parameters and rejects it as a loop variable here.
                for (attempt in 0..MAX_LINES_PER_REPLY) {
                    val got = r.readLine() ?: throw IllegalStateException("connection closed")
                    note("< $got")
                    val envelope = runCatching { JSONObject(got) }.getOrNull()
                    if (envelope == null) {
                        line = got
                        break
                    }
                    if (!envelope.has("id") || envelope.optLong("id", -1L) == id.toLong()) {
                        line = got
                        break
                    }
                    note("~ skipped a reply for id ${envelope.optLong("id", -1L)}")
                }
                val text = line
                    ?: throw IllegalStateException("no reply for id $id after $MAX_LINES_PER_REPLY lines")
                if (gen != generation) {
                    note("~ reply dropped: connection was replaced")
                    return@execute
                }
                val v = JSONObject(text)
                if (v.has("error")) {
                    val e = v.getJSONObject("error")
                    done(false, v, "(${e.optInt("code")}) ${e.optString("message")}")
                } else {
                    done(true, v.optJSONObject("result") ?: JSONObject(), "")
                }
            } catch (e: Exception) {
                val why = e.message ?: e.javaClass.simpleName
                note("! $why")
                // A read that failed leaves the stream at an unknown
                // offset. Anything still in flight would be handed to the
                // next caller, so the socket is now unusable: say so
                // rather than return a stranger's reply.
                if (gen != generation) {
                    note("~ failure ignored: connection was replaced")
                    return@execute
                }
                kill()
                done(false, JSONObject(), why)
            }
        }

    /** Drop the socket without touching the reconnect bookkeeping.
     *
     * Called when a read has failed, so the next call cannot inherit a
     * half-consumed stream. The user reconnects; [onEvent] tells them.
     */
    private fun kill() {
        writer = null
        reader = null
        closeQuietly()
        post { onEvent?.invoke("-- link lost") }
    }

    fun disconnect() = net.execute {
        generation++
        closeQuietly()
        post { onEvent?.invoke("-- disconnected") }
    }

    private fun closeQuietly() {
        try { socket?.close() } catch (_: Exception) {}
        socket = null
        reader = null
        writer = null
    }

    /** Reload a persisted token so a reconnect is automatic. */
    fun loadToken() {
        token = ctx.getSharedPreferences("caprust", Context.MODE_PRIVATE)
            .getString("token", null)
    }

    /**
     * Adopt a token stored for a different computer.
     *
     * Needed because the token belongs to a desktop, not to the app: a
     * pairing earned on one machine is rejected by another, so loading
     * the saved one on switch is the whole point of saving it.
     */
    /**
     * Ask which tools this server offers.
     *
     * `tools/list` needs no token, so this works before pairing and is
     * the one call that can tell a too-old desktop apart from a
     * missing pairing.
     */
    fun listTools(then: (Boolean, List<String>) -> Unit) {
        raw("tools/list", JSONObject()) { ok, resp, err ->
            if (!ok) {
                post { then(false, emptyList()) }
                return@raw
            }
            val names = ArrayList<String>()
            // raw() already unwraps "result" before calling back -- that
            // is why call() reads resp.optString("token") and
            // resp.optJSONArray("content") with no "result" hop. Looking
            // for a nested "result" here found nothing, so the tool list
            // came back empty and every connect ended at "could not read
            // the tool list". The array is directly on resp.
            resp.optJSONArray("tools")?.let { arr ->
                for (i in 0 until arr.length()) {
                    arr.optJSONObject(i)?.optString("name")?.let { names.add(it) }
                }
            }
            post { then(names.isNotEmpty(), names) }
        }
    }

    fun setToken(v: String?) {
        token = v
    }

    /**
     * Forget a token the server has rejected.
     *
     * Must clear storage too, not just the field. A token that was
     * only cleared in memory comes back on the next launch and the app
     * believes it is paired again -- the same dead end, once per
     * restart.
     */
    fun clearToken() {
        token = null
        ctx.getSharedPreferences("caprust", Context.MODE_PRIVATE)
            .edit().remove("token").apply()
    }

    /** True once a pairing has completed this session or been loaded
     *  from storage. Used to label saved connections honestly. */
    fun isPaired(): Boolean = !token.isNullOrEmpty()

    /** Drop the captured traffic. */
    fun clearLog() {
        synchronized(log) { log.clear() }
    }
}
