package app.sandiq

import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.credentials.CredentialManager
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import android.view.autofill.AutofillManager
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject

private fun Context.browse(url: String) {
    try {
        startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
    } catch (e: ActivityNotFoundException) {
        Model.error = "На телефоне нет браузера. Откройте на другом устройстве: $url"
    }
}

/** First start: GitHub, the repository with the vault, the master password. */
@Composable
fun ConnectScreen() {
    val activity = LocalActivity.current!!
    val scope = rememberCoroutineScope()
    var login by remember { mutableStateOf<JSONObject?>(null) }
    var install by remember { mutableStateOf<String?>(null) }
    var repos by remember { mutableStateOf<List<String>?>(null) }
    var repo by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var quick by remember { mutableStateOf(QuickUnlock.available) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var refused by remember { mutableStateOf(false) }

    suspend fun loadRepos() {
        repos = null
        error = null
        try {
            val found = Core.list("repos").strings()
            repos = found
            repo = found.firstOrNull { "vault" in it.lowercase() || "sandiq" in it.lowercase() } ?: found.firstOrNull().orEmpty()
        } catch (e: CoreError) {
            if (e.kind == "github") refused = true else repos = emptyList()
            error = e.message
        }
    }

    suspend fun signIn() {
        busy = true
        error = null
        try {
            val l = Core.obj("login_start")
            login = l
            install = l.textOrNull("install_url")
            val deadline = SystemClock.elapsedRealtime() + l.getLong("expires_in") * 1000
            while (true) {
                try {
                    Model.signedIn(Core.obj("login_wait", l))
                    break
                } catch (e: CoreError) {
                    // Android may cut the connection while the browser is in front
                    if (e.kind != "offline" || SystemClock.elapsedRealtime() > deadline) throw e
                    delay(l.getLong("interval") * 1000)
                }
            }
            refused = false
            loadRepos()
        } catch (e: CoreError) {
            error = e.message
        } finally {
            login = null
            busy = false
        }
    }

    suspend fun connect() {
        busy = true
        error = null
        try {
            Core.call("connect", json("repo" to repo, "password" to password))
            password = ""
            if (quick) runCatching { QuickUnlock.save(activity, Core.text("key")) }.onFailure { Model.error = it.message }
            Model.opened()
        } catch (e: CoreError) {
            error = e.message
        } finally {
            busy = false
        }
    }

    val signedIn = Model.signedIn && !refused
    LaunchedEffect(Unit) { if (signedIn) loadRepos() }
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().imePadding().verticalScroll(rememberScrollState()).padding(24.dp),
        Arrangement.spacedBy(16.dp),
    ) {
        Text("Подключить базу", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.Bold)
        val l = login
        if (l != null) {
            val code = l.getString("user_code")
            Text("Введите этот код на странице GitHub:")
            Text(code, style = MaterialTheme.typography.displaySmall, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.Bold)
            Wide("Скопировать код и открыть GitHub") {
                Clipboard.copy(code)
                activity.browse(l.getString("verification_uri"))
            }
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Progress()
                Text("Жду подтверждения. Потом вернитесь сюда.")
            }
        } else if (!signedIn) {
            Text("База хранится зашифрованной в вашем репозитории GitHub, в том же, что и на компьютере.")
            Wide("Войти через GitHub", busy) { scope.launch { signIn() } }
        } else {
            val found = repos
            when {
                found == null && error == null -> Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) { Progress(); Text("Ищу репозитории") }
                found.isNullOrEmpty() -> {
                    Text("Sandiq не видит ни одного закрытого репозитория.")
                    install?.let { url -> TextButton({ activity.browse(url) }) { Text("Дать доступ к репозиторию") } }
                    TextButton({ scope.launch { loadRepos() } }) { Text("Проверить ещё раз") }
                }
                else -> {
                    Text("Репозиторий с базой", style = MaterialTheme.typography.titleMedium)
                    found.forEach { name ->
                        Row(
                            Modifier.fillMaxWidth().selectable(name == repo, role = Role.RadioButton) { repo = name }.heightIn(min = 48.dp),
                            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
                        ) {
                            RadioButton(name == repo, null)
                            Text(name)
                        }
                    }
                    MasterField(password, { password = it }, !busy) { if (password.isNotEmpty()) scope.launch { connect() } }
                    Text("Тот же мастер-пароль, что на компьютере. Он не покидает этот телефон.", style = MaterialTheme.typography.bodySmall)
                    if (QuickUnlock.available) Toggle("Открывать по отпечатку или лицу", quick) { quick = it }
                    Wide("Подключить", busy, repo.isNotEmpty() && password.isNotEmpty()) { scope.launch { connect() } }
                }
            }
        }
        (error ?: Model.error)?.let { ErrorText(it) }
    }
}

@Composable
private fun Wide(text: String, busy: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) =
    Button(onClick, Modifier.fillMaxWidth().height(48.dp), enabled = enabled && !busy) { if (busy) Progress() else Text(text) }

@Composable
private fun Toggle(text: String, on: Boolean, modifier: Modifier = Modifier, onChange: (Boolean) -> Unit) = Row(
    modifier.fillMaxWidth().toggleable(on, role = Role.Switch, onValueChange = onChange).heightIn(min = 56.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Text(text, Modifier.weight(1f))
    Switch(on, null)
}

/** Whether Android and Chrome hand forms to Sandiq, and the settings to turn it on. */
private object Filling {
    private const val CHROME = "com.android.chrome"

    fun isOn(context: Context): Boolean = context.getSystemService(AutofillManager::class.java).hasEnabledAutofillServices()

    fun passkeysOn(context: Context): Boolean = Build.VERSION.SDK_INT >= 34 && runCatching {
        context.getSystemService(CredentialManager::class.java)
            .isEnabledCredentialProviderService(ComponentName(context, SandiqCredentialService::class.java))
    }.getOrDefault(false)

    fun turnOn(context: Context) {
        val here = Uri.parse("package:${context.packageName}")
        val screens = listOfNotNull(
            // Android 14 and newer: passwords and passkeys together
            if (Build.VERSION.SDK_INT >= 34) Intent(Settings.ACTION_CREDENTIAL_PROVIDER, here) else null,
            Intent(Settings.ACTION_REQUEST_SET_AUTOFILL_SERVICE, here),
            Intent(Settings.ACTION_SETTINGS),
        )
        screens.any { runCatching { context.startActivity(it) }.isSuccess }
    }

    /** Null: no Chrome, or one that does not tell. */
    fun chrome(context: Context): Boolean? = runCatching {
        val state = Uri.parse("content://$CHROME.AutofillThirdPartyModeContentProvider/autofill_third_party_mode")
        context.contentResolver.query(state, arrayOf("autofill_third_party_state"), null, null, null)?.use {
            if (it.moveToFirst()) it.getInt(0) != 0 else null
        }
    }.getOrNull()

    fun openChrome(context: Context) {
        val settings = Intent(Intent.ACTION_APPLICATION_PREFERENCES)
            .addCategory(Intent.CATEGORY_DEFAULT).addCategory(Intent.CATEGORY_APP_BROWSER).addCategory(Intent.CATEGORY_PREFERENCE)
            .setPackage(CHROME)
        if (runCatching { context.startActivity(settings) }.isFailure) {
            Model.error = "Откройте Chrome › Настройки › Автозаполнение и выберите «Автозаполнение с помощью другого сервиса»."
        }
    }
}

@Composable
fun SettingsScreen(back: () -> Unit, onTrash: () -> Unit) {
    val activity = LocalActivity.current!!
    val scope = rememberCoroutineScope()
    var filling by remember { mutableStateOf(false) }
    var passkeys by remember { mutableStateOf(false) }
    var chrome by remember { mutableStateOf<Boolean?>(null) }
    var quick by remember { mutableStateOf(QuickUnlock.isOn) }
    // also after coming back from the system settings
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        filling = Filling.isOn(activity)
        passkeys = Filling.passkeysOn(activity)
        chrome = Filling.chrome(activity)
    }
    Page("Настройки", back) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 32.dp)) {
            Header("Автозаполнение")
            Card {
                State("Пароли в приложениях и на сайтах", filling) { Filling.turnOn(activity) }
                if (Build.VERSION.SDK_INT >= 34) State("Passkey", passkeys) { Filling.turnOn(activity) }
                chrome?.let { on -> State("Разрешение в Chrome", on) { Filling.openChrome(activity) } }
            }
            Note(
                if (chrome == false) "В Chrome выберите «Автозаполнение с помощью другого сервиса», иначе он предлагает только свои пароли."
                else "Sandiq подставит пароль или код после отпечатка, лица или мастер-пароля."
            )
            Header("Синхронизация")
            Card {
                Line("GitHub", Model.repo ?: "Не настроена")
                Model.status?.let { Line("Состояние", it) }
                if (Model.repo != null) Action(if (Model.syncing) "Синхронизация…" else "Синхронизировать сейчас", !Model.syncing) {
                    Model.scope.launch { Model.sync(loud = true) }
                }
            }
            Header("Безопасность")
            Card {
                if (QuickUnlock.available) Toggle("Открывать по отпечатку или лицу", quick, Modifier.padding(horizontal = 16.dp)) { on ->
                    scope.launch {
                        if (on) runCatching { QuickUnlock.save(activity, Core.text("key")) }.onFailure { Model.error = it.message }
                        else QuickUnlock.remove()
                        quick = QuickUnlock.isOn
                    }
                }
                Action("Заблокировать сейчас") { Model.lock() }
            }
            Note("Sandiq сам закрывает базу через пять минут после того, как вы ушли из приложения.")
            Header("Записи")
            Card { Action("Корзина", onClick = onTrash) }
            Note("Версия ${BuildConfig.VERSION_NAME} (${BuildConfig.VERSION_CODE})")
        }
    }
}

@Composable
private fun Line(name: String, value: String) = Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp)) {
    Text(name, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    Text(value)
}

@Composable
private fun Action(text: String, enabled: Boolean = true, onClick: () -> Unit) = Row(
    Modifier.fillMaxWidth().clickable(enabled, onClick = onClick).heightIn(min = 52.dp).padding(horizontal = 16.dp),
    verticalAlignment = Alignment.CenterVertically,
) { Text(text, color = MaterialTheme.colorScheme.primary) }

@Composable
private fun State(text: String, on: Boolean, onClick: () -> Unit) = Row(
    Modifier.fillMaxWidth().clickable(onClick = onClick).heightIn(min = 56.dp).padding(horizontal = 16.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Text(text, Modifier.weight(1f))
    if (on) Text("Включено", color = MaterialTheme.colorScheme.onSurfaceVariant)
    else Text("Включить", color = MaterialTheme.colorScheme.primary, fontWeight = FontWeight.SemiBold)
}
