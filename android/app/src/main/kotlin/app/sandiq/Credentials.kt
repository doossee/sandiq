package app.sandiq

import android.content.Intent
import android.os.Bundle
import android.os.CancellationSignal
import android.os.OutcomeReceiver
import androidx.annotation.RequiresApi
import androidx.credentials.CreatePasswordRequest
import androidx.credentials.CreatePasswordResponse
import androidx.credentials.CreatePublicKeyCredentialRequest
import androidx.credentials.CreatePublicKeyCredentialResponse
import androidx.credentials.GetCredentialResponse
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PasswordCredential
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.ClearCredentialException
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.CreateCredentialUnknownException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.GetCredentialUnknownException
import androidx.credentials.exceptions.domerrors.InvalidStateError
import androidx.credentials.exceptions.domerrors.NotSupportedError
import androidx.credentials.exceptions.publickeycredential.CreatePublicKeyCredentialDomException
import androidx.credentials.provider.BeginCreateCredentialRequest
import androidx.credentials.provider.BeginCreateCredentialResponse
import androidx.credentials.provider.BeginCreatePasswordCredentialRequest
import androidx.credentials.provider.BeginCreatePublicKeyCredentialRequest
import androidx.credentials.provider.BeginGetCredentialRequest
import androidx.credentials.provider.BeginGetCredentialResponse
import androidx.credentials.provider.BeginGetPasswordOption
import androidx.credentials.provider.BeginGetPublicKeyCredentialOption
import androidx.credentials.provider.CallingAppInfo
import androidx.credentials.provider.CreateEntry
import androidx.credentials.provider.CredentialEntry
import androidx.credentials.provider.CredentialProviderService
import androidx.credentials.provider.PasswordCredentialEntry
import androidx.credentials.provider.PendingIntentHandler
import androidx.credentials.provider.ProviderClearCredentialStateRequest
import androidx.credentials.provider.PublicKeyCredentialEntry
import org.json.JSONObject
import java.security.MessageDigest
import java.util.Base64

private fun base64(bytes: ByteArray) = Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)

/** The asking site or app, as WebAuthn writes it. Null: a stranger speaks for a site. */
private fun CallingAppInfo.webOrigin(): String? {
    if (isOriginPopulated()) return runCatching { getOrigin(Browsers.list) }.getOrNull()?.trimEnd('/')
    val signer = signingInfo.apkContentsSigners.firstOrNull() ?: return null
    return "android:apk-key-hash:" + base64(MessageDigest.getInstance("SHA-256").digest(signer.toByteArray()))
}

/** Passkeys, and passwords for the apps that ask for them this way. Android 14 and newer. */
@RequiresApi(34)
class SandiqCredentialService : CredentialProviderService() {
    override fun onBeginGetCredentialRequest(
        request: BeginGetCredentialRequest, cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<BeginGetCredentialResponse, GetCredentialException>,
    ) {
        val app = request.callingAppInfo?.packageName
        val known = Index.read()
        val entries = mutableListOf<CredentialEntry>()
        for (option in request.beginGetCredentialOptions) when (option) {
            is BeginGetPublicKeyCredentialOption -> runCatching {
                val wanted = JSONObject(option.requestJson)
                val allowed = wanted.optJSONArray("allowCredentials")?.objects()?.map { it.getString("id").trimEnd('=') }.orEmpty()
                for (e in known) {
                    val p = e.optJSONObject("passkey") ?: continue
                    val id = p.getString("credential_id")
                    if (p.getString("relying_party") != wanted.getString("rpId") || allowed.isNotEmpty() && id !in allowed) continue
                    val name = p.getString("username").ifEmpty { e.getString("title").ifEmpty { "Passkey" } }
                    entries += PublicKeyCredentialEntry.Builder(this, name, open(CredentialActivity.GET) { putExtra(CredentialActivity.ID, id) }, option).build()
                }
            }
            is BeginGetPasswordOption -> for (e in known) {
                if (app == null || !e.getBoolean("password") || app !in e.getJSONArray("apps").strings()) continue
                val name = e.getString("username").ifEmpty { e.getString("title").ifEmpty { "Без логина" } }
                if (option.allowedUserIds.isNotEmpty() && name !in option.allowedUserIds) continue
                entries += PasswordCredentialEntry.Builder(this, name, open(CredentialActivity.PASSWORD) { putExtra(CredentialActivity.ID, e.getString("id")) }, option).build()
            }
            else -> Unit
        }
        callback.onResult(BeginGetCredentialResponse(entries))
    }

    override fun onBeginCreateCredentialRequest(
        request: BeginCreateCredentialRequest, cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<BeginCreateCredentialResponse, CreateCredentialException>,
    ) {
        if (request !is BeginCreatePublicKeyCredentialRequest && request !is BeginCreatePasswordCredentialRequest) {
            return callback.onError(CreateCredentialUnknownException())
        }
        callback.onResult(BeginCreateCredentialResponse(listOf(CreateEntry("Sandiq", open(CredentialActivity.CREATE)))))
    }

    override fun onClearCredentialStateRequest(
        request: ProviderClearCredentialStateRequest, cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<Void?, ClearCredentialException>,
    ) = callback.onResult(null)

    private fun open(action: String, more: Intent.() -> Unit = {}) =
        openLater(Intent(this, CredentialActivity::class.java).setAction(action).apply(more))
}

/** Unlocks the vault and answers one request of the Credential Manager. */
class CredentialActivity : OutsideActivity() {
    companion object {
        const val GET = "app.sandiq.GET"
        const val PASSWORD = "app.sandiq.PASSWORD"
        const val CREATE = "app.sandiq.CREATE"
        const val ID = "id"
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (android.os.Build.VERSION.SDK_INT < 34) return finish()
        when (intent.action) {
            GET, PASSWORD -> get()
            CREATE -> create()
            else -> finish()
        }
    }

    // the system wants RESULT_OK with an error inside as well
    @RequiresApi(34)
    private fun fail(e: GetCredentialException) = done(Intent().also { PendingIntentHandler.setGetCredentialException(it, e) })

    @RequiresApi(34)
    private fun fail(e: CreateCredentialException) = done(Intent().also { PendingIntentHandler.setCreateCredentialException(it, e) })

    @RequiresApi(34)
    private fun get() {
        val request = PendingIntentHandler.retrieveProviderGetCredentialRequest(intent) ?: return finish()
        val id = intent.getStringExtra(ID) ?: return finish()
        val caller = request.callingAppInfo
        if (intent.action == PASSWORD) {
            return show(appTarget(this, caller.packageName).label, "Вход в приложение") {
                val e = EntryDetail(Core.obj("entry", json("id" to id))).data
                answer(GetCredentialResponse(PasswordCredential(e.username, e.password)))
            }
        }
        val option = request.credentialOptions.filterIsInstance<GetPublicKeyCredentialOption>().firstOrNull() ?: return finish()
        val origin = caller.webOrigin() ?: return fail(GetCredentialUnknownException("неизвестный браузер"))
        val site = runCatching { JSONObject(option.requestJson).getString("rpId") }.getOrNull() ?: return finish()
        show(site, "Вход с passkey") {
            val made = Core.obj("passkey_get_json", json(
                "request" to option.requestJson, "origin" to origin, "credential_id" to id,
                "client_data_hash" to option.clientDataHash?.let(::base64),
            ))
            answer(GetCredentialResponse(PublicKeyCredential(made.toString())))
        }
    }

    @RequiresApi(34)
    private fun answer(response: GetCredentialResponse): Nothing? {
        done(Intent().also { PendingIntentHandler.setGetCredentialResponse(it, response) })
        return null
    }

    @RequiresApi(34)
    private fun create() {
        val request = PendingIntentHandler.retrieveProviderCreateCredentialRequest(intent) ?: return finish()
        val caller = request.callingAppInfo
        when (val r = request.callingRequest) {
            is CreatePasswordRequest -> {
                val target = appTarget(this, caller.packageName)
                show("Сохранить пароль в Sandiq?", "${target.label}\n${r.id}") {
                    Core.call("save_login", json("service" to target.service, "title" to target.label, "username" to r.id, "password" to r.password))
                    done(Intent().also { PendingIntentHandler.setCreateCredentialResponse(it, CreatePasswordResponse()) })
                    null
                }
            }
            is CreatePublicKeyCredentialRequest -> {
                val origin = caller.webOrigin() ?: return fail(CreateCredentialUnknownException("неизвестный браузер"))
                val wanted = runCatching { JSONObject(r.requestJson) }.getOrNull() ?: return finish()
                val site = wanted.optJSONObject("rp")?.optString("id").orEmpty()
                val user = wanted.optJSONObject("user")?.optString("name").orEmpty()
                show("Новый passkey для $site", user) {
                    try {
                        val made = Core.obj("passkey_create_json", json(
                            "request" to r.requestJson, "origin" to origin, "client_data_hash" to r.clientDataHash?.let(::base64),
                        ))
                        done(Intent().also { PendingIntentHandler.setCreateCredentialResponse(it, CreatePublicKeyCredentialResponse(made.toString())) })
                    } catch (e: CoreError) {
                        when (e.kind) {
                            "exists" -> fail(CreatePublicKeyCredentialDomException(InvalidStateError(), e.message))
                            "unsupported" -> fail(CreatePublicKeyCredentialDomException(NotSupportedError(), e.message))
                            else -> throw e
                        }
                    }
                    null
                }
            }
            else -> finish()
        }
    }
}
