package app.sandiq

import android.content.Context
import android.content.pm.PackageManager
import org.json.JSONObject
import java.security.MessageDigest

/** Who asks for a login: a site in a browser or an app. */
data class Target(
    /** What the core looks up: `https://site` or `androidapp://package`. */
    val service: String,
    /** What the person sees: the site or the name of the app. */
    val label: String,
) {
    val isApp get() = service.startsWith(APP_SCHEME)
    val isInsecure get() = service.startsWith("http://")
}

/**
 * Browsers whose word about the open site is taken: Google's list of apps that
 * may ask for passkeys for sites, name and signature together. Any other app
 * could name a site it does not show.
 */
object Browsers {
    val list: String by lazy { SandiqApp.context.assets.open("browsers.json").bufferedReader().use { it.readText() } }

    private val known: Map<String, Set<String>> by lazy {
        JSONObject(list).getJSONArray("apps").objects().map { it.getJSONObject("info") }.groupBy { it.getString("package_name") }
            .mapValues { (_, apps) ->
                apps.flatMap { it.getJSONArray("signatures").objects() }
                    // a build made for tests of the system itself is not on a normal phone
                    .filter { it.optString("build") != "userdebug" }
                    .map { it.getString("cert_fingerprint_sha256").uppercase() }.toSet()
            }
    }

    fun trusts(context: Context, app: String): Boolean {
        val allowed = known[app] ?: return false
        val info = runCatching { context.packageManager.getPackageInfo(app, PackageManager.GET_SIGNING_CERTIFICATES) }.getOrNull()
        val signers = info?.signingInfo?.apkContentsSigners ?: return false
        return signers.isNotEmpty() && signers.all { fingerprint(it.toByteArray()) in allowed }
    }

    private fun fingerprint(cert: ByteArray) =
        MessageDigest.getInstance("SHA-256").digest(cert).joinToString(":") { "%02X".format(it) }
}

fun appTarget(context: Context, app: String): Target {
    val label = runCatching {
        context.packageManager.run { getApplicationLabel(getApplicationInfo(app, 0)).toString() }
    }.getOrDefault(app)
    return Target(APP_SCHEME + app, label)
}
