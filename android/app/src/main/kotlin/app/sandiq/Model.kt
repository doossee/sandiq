package app.sandiq

import android.app.Application
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

class SandiqApp : Application() {
    override fun onCreate() {
        super.onCreate()
        context = this
    }

    companion object {
        lateinit var context: Context
            private set
    }
}

/**
 * The state of the app. AutoFill and passkey screens run in the same process
 * and share the open vault with it, so all of it lives here, on the main thread.
 */
object Model {
    enum class Stage { Loading, Connect, Locked, Open }

    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    var stage by mutableStateOf(Stage.Loading)
        private set
    var entries by mutableStateOf<List<Entry>>(emptyList())
        private set
    var repo by mutableStateOf<String?>(null)
        private set
    var status by mutableStateOf<String?>(null)
        private set
    var signedIn by mutableStateOf(false)
        private set
    var syncing by mutableStateOf(false)
        private set
    var query by mutableStateOf("")
        private set
    var error by mutableStateOf<String?>(null)

    /** The master password was changed on another device. */
    var askNewPassword by mutableStateOf(false)

    private val token = SecretFile("github-token")
    private val starting = Mutex()
    private var started = false
    private var leftAt: Long? = null
    private val timer = Handler(Looper.getMainLooper())
    private const val LOCK_AFTER = 5 * 60 * 1000L

    /** Tells the core where the vault is. Any screen or service may be the first. */
    suspend fun ready() = starting.withLock {
        if (started) return@withLock
        val home = File(SandiqApp.context.noBackupFilesDir, "vault")
        val kept = withContext(Dispatchers.IO) { token.load() }
        take(Core.obj("open", json("home" to home.path, "device" to Build.MODEL, "token" to kept)))
        started = true
    }

    private fun take(s: JSONObject) {
        repo = s.textOrNull("repo")
        status = s.textOrNull("status")
        signedIn = s.optBoolean("signed_in")
        if (stage == Stage.Loading) stage = if (s.getBoolean("initialized")) Stage.Locked else Stage.Connect
    }

    val connected get() = stage != Stage.Loading && stage != Stage.Connect

    fun start() = scope.launch {
        try {
            ready()
        } catch (e: Exception) {
            error = e.message
        }
    }

    suspend fun signedIn(answer: JSONObject) {
        answer.textOrNull("token")?.let { withContext(Dispatchers.IO) { token.save(it) } }
        signedIn = true
    }

    /** The vault has just been opened or connected by the app itself. */
    suspend fun opened() {
        refresh()
        stage = Stage.Open
        Index.update()
        scope.launch { sync() }
    }

    suspend fun refresh() {
        runCatching { take(Core.obj("state")) }
        reload()
    }

    fun search(q: String) {
        query = q
        scope.launch { reload() }
    }

    private suspend fun reload() {
        val q = query
        val found = runCatching { Core.list("entries", json("query" to q)).objects().map(::Entry) }.getOrNull()
        if (q == query && found != null) entries = found
    }

    suspend fun sync(password: String? = null, loud: Boolean = false) {
        if (syncing || stage != Stage.Open) return
        syncing = true
        try {
            val r = Core.obj("sync", json("password" to password))
            // the key behind the finger opens the old password only
            if (password != null) QuickUnlock.remove()
            val warnings = r.getJSONArray("warnings").strings()
            if (warnings.isNotEmpty()) error = warnings.joinToString("\n")
        } catch (e: CoreError) {
            if (e.kind == "remote_password") askNewPassword = true
            else if (loud || password != null) error = e.message
        } finally {
            syncing = false
        }
        if (stage != Stage.Open) return
        refresh()
        Index.update()
    }

    /** Runs a change, shows it, then sends it. False: it failed. */
    suspend fun change(work: suspend () -> Unit): Boolean {
        try {
            work()
        } catch (e: CoreError) {
            error = e.message
            return false
        }
        refresh()
        scope.launch { sync() }
        return true
    }

    fun lock() {
        stage = Stage.Locked
        entries = emptyList()
        query = ""
        error = null
        askNewPassword = false
        scope.launch { closeUnlessOpen() }
    }

    private suspend fun closeUnlessOpen() {
        if (stage != Stage.Open) runCatching { Core.call("lock") }
    }

    private val lockLater = Runnable { if (stage == Stage.Open) lock() }

    fun left() {
        leftAt = SystemClock.elapsedRealtime()
        timer.postDelayed(lockLater, LOCK_AFTER)
    }

    fun came() {
        timer.removeCallbacks(lockLater)
        val away = leftAt?.let { SystemClock.elapsedRealtime() - it }
        leftAt = null
        if (stage != Stage.Open || away == null) return
        // the timer sleeps together with the phone
        if (away > LOCK_AFTER) lock() else scope.launch { sync() }
    }

    /**
     * A form was filled or a passkey used while the app was closed: exchange
     * changes with GitHub, then close the vault again.
     */
    fun afterOutside() {
        scope.launch {
            Index.update()
            if (stage == Stage.Open) {
                refresh()
                sync()
            } else {
                // an error waits for the app itself to be opened
                runCatching { Core.call("sync") }
                Index.update()
                closeUnlessOpen()
            }
        }
    }

    fun closeOutside() {
        scope.launch { closeUnlessOpen() }
    }
}

/**
 * Sites, logins and passkey names, never passwords or keys: what Android shows
 * before the vault is open. Encrypted with a Keystore key.
 */
object Index {
    private val file = SecretFile("suggestions")

    suspend fun update() {
        val found = runCatching { Core.list("identities") }.getOrNull() ?: return
        withContext(Dispatchers.IO) { runCatching { file.save(found.toString()) } }
    }

    fun read(): List<JSONObject> = file.load()?.let { JSONArray(it).objects() } ?: emptyList()
}

/** Passwords and codes leave the clipboard after a minute. */
object Clipboard {
    private val timer = Handler(Looper.getMainLooper())
    private const val KEEP = 60_000L

    fun copy(value: String) {
        val board = SandiqApp.context.getSystemService(ClipboardManager::class.java)
        val clip = ClipData.newPlainText("Sandiq", value)
        // keyboards and the system then do not show it
        clip.description.extras = PersistableBundle().apply {
            putBoolean(if (Build.VERSION.SDK_INT >= 33) ClipDescription.EXTRA_IS_SENSITIVE else "android.content.extra.IS_SENSITIVE", true)
        }
        board.setPrimaryClip(clip)
        timer.removeCallbacksAndMessages(null)
        timer.postDelayed({
            // in the background Android does not say what is there: clear it anyway
            val label = board.primaryClipDescription?.label
            if (label == null || label == "Sandiq") board.clearPrimaryClip()
        }, KEEP)
    }
}
