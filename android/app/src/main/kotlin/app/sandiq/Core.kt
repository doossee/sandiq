package app.sandiq

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** crates/sandiq-android. */
object Native {
    init {
        System.loadLibrary("sandiq_android")
    }

    @JvmStatic
    external fun call(method: ByteArray, json: ByteArray): ByteArray?
}

/** An error from the Rust core, already worded for the person. */
class CoreError(message: String, val kind: String) : Exception(message)

/** Calls into the core. They block (key derivation, network), so they run on IO threads. */
object Core {
    suspend fun call(method: String, args: JSONObject = JSONObject()): Any? = withContext(Dispatchers.IO) {
        val raw = Native.call(method.toByteArray(), args.toString().toByteArray())
            ?: throw CoreError("Нет ответа ядра", "other")
        val answer = JSONObject(String(raw, Charsets.UTF_8))
        if (answer.has("error")) throw CoreError(answer.getString("error"), answer.optString("kind", "other"))
        answer.opt("ok").takeUnless { it == JSONObject.NULL }
    }

    suspend fun obj(method: String, args: JSONObject = JSONObject()) = call(method, args) as JSONObject
    suspend fun list(method: String, args: JSONObject = JSONObject()) = call(method, args) as JSONArray
    suspend fun text(method: String, args: JSONObject = JSONObject()) = call(method, args) as String
}

fun json(vararg pairs: Pair<String, Any?>) = JSONObject().apply { pairs.forEach { (k, v) -> put(k, v ?: JSONObject.NULL) } }

fun JSONArray.objects(): List<JSONObject> = (0 until length()).map(::getJSONObject)
fun JSONArray.strings(): List<String> = (0 until length()).map(::getString)

/** Null for a missing key and for JSON null, which org.json turns into "null". */
fun JSONObject.textOrNull(key: String): String? = if (isNull(key)) null else getString(key)

/** What the core answers. */
data class Entry(
    val id: String, val title: String, val username: String, val urls: List<String>,
    val hasOtp: Boolean, val hasPasskey: Boolean,
) {
    constructor(o: JSONObject) : this(
        o.getString("id"), o.optString("title"), o.optString("username"), o.getJSONArray("urls").strings(),
        o.optBoolean("has_otp"), o.optBoolean("has_passkey"),
    )

    val site: String?
        get() {
            val first = urls.firstOrNull { !it.startsWith(APP_SCHEME) } ?: return null
            val host = runCatching { java.net.URI(if ("://" in first) first else "https://$first").host }.getOrNull()
            return host?.removePrefix("www.")
        }
    val name get() = title.ifEmpty { site ?: "Без названия" }
}

data class Field(val name: String, val value: String, val protected: Boolean)

data class EntryData(
    val title: String = "", val username: String = "", val password: String = "", val urls: List<String> = emptyList(),
    val notes: String = "", val tags: List<String> = emptyList(), val fields: List<Field> = emptyList(), val otp: String = "",
) {
    constructor(o: JSONObject) : this(
        o.optString("title"), o.optString("username"), o.optString("password"), o.getJSONArray("urls").strings(),
        o.optString("notes"), o.getJSONArray("tags").strings(),
        o.getJSONArray("fields").objects().map { Field(it.getString("name"), it.getString("value"), it.optBoolean("protected")) },
        o.optString("otp"),
    )

    fun json() = json(
        "title" to title, "username" to username, "password" to password, "urls" to JSONArray(urls), "notes" to notes,
        "tags" to JSONArray(tags), "otp" to otp,
        "fields" to JSONArray(fields.map { json("name" to it.name, "value" to it.value, "protected" to it.protected) }),
    )
}

data class EntryDetail(val summary: Entry, val data: EntryData, val passkey: String?) {
    constructor(o: JSONObject) : this(
        Entry(o.getJSONObject("summary")), EntryData(o.getJSONObject("data")),
        o.optJSONObject("passkey")?.let { it.optString("username").ifEmpty { it.optString("relying_party") } },
    )
}

data class Code(val code: String, val remaining: Int) {
    constructor(o: JSONObject) : this(o.getString("code"), o.getDouble("remaining").toInt())
}

/** How an app is written in the addresses of an entry. */
const val APP_SCHEME = "androidapp://"
