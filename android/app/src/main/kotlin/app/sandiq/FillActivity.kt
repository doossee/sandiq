// the builders that replace the old ones came only with Android 13
@file:Suppress("DEPRECATION")

package app.sandiq

import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.Parcelable
import android.service.autofill.Dataset
import android.view.autofill.AutofillId
import android.view.autofill.AutofillManager
import android.view.autofill.AutofillValue
import android.widget.RemoteViews
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/** A screen the system opens over another app: every use asks for the finger or the master password. */
abstract class OutsideActivity : ComponentActivity() {
    private var opened = false
    private var handedOver = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        keepPrivate()
        Model.start()
    }

    /** Unlocks, then shows what `next` draws. */
    protected fun show(title: String, detail: String? = null, next: suspend () -> (@Composable () -> Unit)?) = setContent {
        var content by remember { mutableStateOf<(@Composable () -> Unit)?>(null) }
        SandiqTheme {
            val ready = content
            when {
                ready != null -> ready()
                Model.stage == Model.Stage.Loading -> Unit
                !Model.connected -> Message("База ещё не подключена", "Откройте приложение Sandiq и подключите базу.")
                else -> UnlockScreen(title, detail) {
                    opened = true
                    try {
                        next()?.let { content = it }
                    } catch (e: CoreError) {
                        content = { Message("Не получилось", e.message.orEmpty()) }
                    }
                }
            }
        }
    }

    @Composable
    protected fun Message(title: String, text: String) = Page("Sandiq", ::finish, closing = true) { Empty(title, text) }

    /** Done: the vault closes after a sync. */
    protected fun done(result: Intent?) {
        setResult(RESULT_OK, result)
        handedOver = true
        Model.afterOutside()
        finish()
    }

    override fun onStop() {
        super.onStop()
        // left without an answer: nothing stays open behind it
        if (opened && !handedOver && !isChangingConfigurations) {
            Model.closeOutside()
            finish()
        }
    }
}

/** Fills a form, or saves the login just typed in one. */
class FillActivity : OutsideActivity() {
    companion object {
        const val SERVICE = "service"
        const val LABEL = "label"
        const val USERNAME = "username"
        const val PASSWORD = "password"
        const val CODE = "code"
        const val SAVE = "save"
    }

    private lateinit var target: Target
    private val username by lazy { field(USERNAME) }
    private val password by lazy { field(PASSWORD) }
    private val code by lazy { field(CODE) }

    private fun field(name: String): AutofillId? = parcelable(intent, name)

    @Suppress("DEPRECATION")
    private inline fun <reified T : Parcelable> parcelable(intent: Intent, name: String): T? =
        if (Build.VERSION.SDK_INT >= 33) intent.getParcelableExtra(name, T::class.java) else intent.getParcelableExtra(name)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (intent.hasExtra(SAVE)) return save(Typed.take(intent.getIntExtra(SAVE, 0)))
        target = Target(intent.getStringExtra(SERVICE) ?: return finish(), intent.getStringExtra(LABEL).orEmpty())
        show(target.label, if (target.isApp) "Вход в приложение" else "Вход на сайт") {
            val found = Core.list("match", json("services" to org.json.JSONArray(listOf(target.service)))).objects().map(::Entry)
            // a page without encryption: the person decides each time
            if (found.size == 1 && !target.isInsecure && usable(found[0])) {
                fill(found[0], false)
                null
            } else {
                { Choose(found) }
            }
        }
    }

    private val onlyCode get() = password == null && username == null
    private fun usable(e: Entry) = !onlyCode || e.hasOtp

    private suspend fun fill(e: Entry, remember: Boolean) {
        var data = EntryDetail(Core.obj("entry", json("id" to e.id))).data
        if (remember) {
            val more = data.copy(urls = data.urls + target.service)
            Core.call("save", json("id" to e.id, "data" to more.json()))
            data = more
        }
        val otp = if (e.hasOtp) Core.obj("code", json("id" to e.id)).getString("code") else null
        val dataset = Dataset.Builder(RemoteViews(packageName, R.layout.suggestion))
        username?.let { dataset.setValue(it, AutofillValue.forText(data.username)) }
        password?.let { dataset.setValue(it, AutofillValue.forText(data.password)) }
        code?.let { dataset.setValue(it, otp?.let(AutofillValue::forText)) }
        if (otp != null && code == null && password != null) {
            Clipboard.copy(otp)
            Toast.makeText(applicationContext, "Код 2FA скопирован на минуту", Toast.LENGTH_LONG).show()
        }
        done(Intent().putExtra(AutofillManager.EXTRA_AUTHENTICATION_RESULT, dataset.build()))
    }

    @Composable
    private fun Choose(matching: List<Entry>) {
        var query by remember { mutableStateOf("") }
        var others by remember { mutableStateOf<List<Entry>>(emptyList()) }
        var asking by remember { mutableStateOf<Entry?>(null) }
        var error by remember { mutableStateOf<String?>(null) }
        fun go(e: Entry, remember: Boolean) = Model.scope.launch {
            try {
                fill(e, remember)
            } catch (x: CoreError) {
                error = x.message
            }
        }
        LaunchedEffect(query) {
            others = runCatching { Core.list("entries", json("query" to query)).objects().map(::Entry) }.getOrDefault(emptyList())
                .filter { usable(it) && matching.none { m -> m.id == it.id } }
        }
        Page(target.label, ::finish, closing = true) {
            Column {
                if (target.isInsecure) ErrorText("Сайт открыт без шифрования: пароль увидит любой в той же сети.", Modifier.padding(16.dp))
                error?.let { ErrorText(it, Modifier.padding(16.dp)) }
                SearchField(query) { query = it }
                LazyColumn(Modifier.fillMaxSize()) {
                    val fits = matching.filter(::usable)
                    if (query.isEmpty() && fits.isNotEmpty()) {
                        item { Header("Подходят") }
                        items(fits, { it.id }) { e -> EntryRow(e) { go(e, false) } }
                    }
                    if (others.isNotEmpty()) {
                        item { Header(if (query.isEmpty()) "Остальные" else "Найдено") }
                        items(others, { it.id }) { e -> EntryRow(e) { asking = e } }
                    }
                }
            }
        }
        asking?.let { e ->
            // the vault does not know this pair: the last guard against a fake page
            AlertDialog(
                { asking = null },
                {
                    Column {
                        TextButton({ asking = null; go(e, true) }) { Text("Подставить и запомнить") }
                        TextButton({ asking = null; go(e, false) }) { Text("Подставить один раз") }
                    }
                },
                dismissButton = { TextButton({ asking = null }) { Text("Отмена") } },
                title = { Text("Это другой ${if (target.isApp) "адресат" else "сайт"}") },
                text = {
                    val where = if (target.isApp) "приложения «${target.label}» (${target.service.removePrefix(APP_SCHEME)})" else "сайта ${target.label}"
                    Text("В записи «${e.name}» нет $where. Подставляйте, только если уверены, что это не подделка.")
                },
            )
        }
    }

    private fun save(typed: Typed?) {
        if (typed == null) {
            Toast.makeText(applicationContext, "Не получилось сохранить: введите пароль ещё раз", Toast.LENGTH_LONG).show()
            return finish()
        }
        show("Сохранить пароль в Sandiq?", listOf(typed.target.label, typed.username).filter(String::isNotEmpty).joinToString("\n")) {
            Core.call("save_login", json(
                "service" to typed.target.service, "title" to if (typed.target.isApp) typed.target.label else "",
                "username" to typed.username, "password" to typed.password,
            ))
            Typed.forget()
            Toast.makeText(applicationContext, "Сохранено в Sandiq", Toast.LENGTH_SHORT).show()
            done(null)
            null
        }
    }
}
