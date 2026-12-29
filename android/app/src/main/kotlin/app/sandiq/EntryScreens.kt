package app.sandiq

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private const val DOTS = "••••••••••"

@Composable
fun EntryScreen(id: String, back: () -> Unit, onEdit: (EntryData) -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    var entry by remember { mutableStateOf<EntryDetail?>(null) }
    var shown by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    var copied by remember { mutableStateOf<String?>(null) }
    val copy = { name: String, value: String ->
        Clipboard.copy(value)
        copied = name
    }
    // a save or a sync refreshes the list: read the record again then
    LaunchedEffect(Model.entries) {
        entry = runCatching { EntryDetail(Core.obj("entry", json("id" to id))) }.getOrNull() ?: entry
    }
    Page("", back, actions = { TextButton({ entry?.let { onEdit(it.data) } }, enabled = entry != null) { Text("Изменить") } }) {
        val e = entry ?: return@Page
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            Row(Modifier.padding(horizontal = 24.dp, vertical = 8.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                Monogram(e.summary, 56.dp)
                Column {
                    Text(e.summary.name, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                    e.summary.site?.let { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                }
            }
            Spacer(Modifier.height(16.dp))
            Card {
                if (e.data.username.isNotEmpty()) ValueRow("Логин", e.data.username) { copy("Логин", e.data.username) }
                if (e.data.password.isNotEmpty()) {
                    ValueRow("Пароль", if (shown) e.data.password else DOTS, hidden = !shown, mono = true, end = {
                        IconButton({ shown = !shown }) {
                            Glyph(if (shown) R.drawable.eye_off else R.drawable.eye, if (shown) "Скрыть пароль" else "Показать пароль")
                        }
                    }) { copy("Пароль", e.data.password) }
                }
                if (e.data.otp.isNotEmpty()) CodeRow(id, shown) { copy("Код 2FA", it) }
                e.passkey?.let { ValueRow("Passkey", it) }
            }
            Note(copied?.let { "$it: скопировано на минуту" } ?: "Нажмите на строку, чтобы скопировать.")
            if (e.data.urls.isNotEmpty()) {
                Header("Сайты и приложения")
                Card {
                    e.data.urls.forEach { u ->
                        val app = u.startsWith(APP_SCHEME)
                        val link = if ("://" in u) u else "https://$u"
                        val open = if (link.startsWith("http")) {
                            { runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(link))) }; Unit }
                        } else null
                        ValueRow(if (app) "Приложение" else "Сайт", if (app) u.removePrefix(APP_SCHEME) else u, onClick = open)
                    }
                }
            }
            if (e.data.fields.isNotEmpty()) {
                Header("Поля")
                Card {
                    e.data.fields.forEach { f ->
                        val hidden = f.protected && !shown
                        ValueRow(f.name, if (hidden) DOTS else f.value, hidden) { copy(f.name, f.value) }
                    }
                }
            }
            if (e.data.notes.isNotEmpty()) {
                Header("Заметки")
                Card { SelectionContainer { Text(e.data.notes, Modifier.fillMaxWidth().padding(16.dp)) } }
            }
            TextButton({ deleting = true }, Modifier.padding(16.dp)) { Text("Удалить", color = MaterialTheme.colorScheme.error) }
        }
    }
    if (deleting) {
        AlertDialog(
            { deleting = false },
            {
                TextButton({
                    deleting = false
                    scope.launch { if (Model.change { Core.call("delete", json("id" to id)) }) back() }
                }) { Text("В корзину", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton({ deleting = false }) { Text("Отмена") } },
            title = { Text("Удалить запись?") }, text = { Text("Она пролежит в корзине 30 дней.") },
        )
    }
}

@Composable
private fun ValueRow(
    name: String, value: String, hidden: Boolean = false, mono: Boolean = false,
    end: @Composable () -> Unit = {}, onClick: (() -> Unit)? = null,
) = Row(
    Modifier.fillMaxWidth().then(if (onClick != null) Modifier.clickable(onClickLabel = "Скопировать", onClick = onClick) else Modifier)
        .heightIn(min = 60.dp).padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 8.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    Column(Modifier.weight(1f)) {
        Text(name, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(
            value, if (hidden) Modifier.semantics { contentDescription = "скрыто" } else Modifier,
            maxLines = 3, overflow = TextOverflow.Ellipsis,
            style = MaterialTheme.typography.bodyLarge, fontFamily = if (mono) FontFamily.Monospace else null,
        )
    }
    end()
}

/** The code stays hidden like the password, and is not even asked from the vault before that. */
@Composable
private fun CodeRow(id: String, shown: Boolean, onCopy: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    var code by remember { mutableStateOf<Code?>(null) }
    suspend fun read() = runCatching { Code(Core.obj("code", json("id" to id))) }.getOrNull()
    LaunchedEffect(shown) {
        code = null
        while (shown) {
            code = read()
            delay(1000)
        }
    }
    ValueRow("Код 2FA", code?.code ?: "••••••", hidden = code == null, mono = true, end = {
        code?.let {
            Text(
                "${it.remaining} с", Modifier.padding(end = 8.dp),
                color = if (it.remaining <= 5) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }) { scope.launch { read()?.let { onCopy(it.code) } } }
}

@Composable
fun EditScreen(id: String?, start: EntryData, back: () -> Unit) {
    val scope = rememberCoroutineScope()
    var data by remember { mutableStateOf(start) }
    var urls by remember { mutableStateOf(start.urls.joinToString("\n")) }
    var busy by remember { mutableStateOf(false) }
    var leaving by remember { mutableStateOf(false) }
    val leave = { if (data != start || urls != start.urls.joinToString("\n")) leaving = true else back() }
    BackHandler { leave() }

    fun save() {
        busy = true
        val whole = data.copy(urls = urls.split(Regex("\\s+")).filter(String::isNotEmpty))
        scope.launch {
            if (Model.change { Core.call("save", json("id" to id, "data" to whole.json())) }) back()
            busy = false
        }
    }
    Page(if (id == null) "Новая запись" else "Изменить", leave, closing = true, actions = {
        TextButton(::save, Modifier.testTag("save"), enabled = !busy) { Text("Сохранить") }
    }) {
        Column(
            Modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
            Arrangement.spacedBy(12.dp),
        ) {
            Input("Название", data.title, tag = "title", sentences = true) { data = data.copy(title = it) }
            Input("Логин или почта", data.username, KeyboardType.Email, "username") { data = data.copy(username = it) }
            Input("Пароль", data.password, KeyboardType.Password, "password", mono = true) { data = data.copy(password = it) }
            TextButton({ scope.launch { runCatching { Core.text("generate") }.onSuccess { data = data.copy(password = it) } } }) {
                Text("Придумать надёжный")
            }
            Input("Сайты, по одному в строке", urls, KeyboardType.Uri, "urls", lines = 4) { urls = it }
            Input("Код 2FA: ключ или otpauth://", data.otp, KeyboardType.Password, "otp") { data = data.copy(otp = it) }
            Input("Заметки", data.notes, tag = "notes", lines = 8, sentences = true) { data = data.copy(notes = it) }
        }
    }
    if (leaving) {
        AlertDialog(
            { leaving = false }, { TextButton(back) { Text("Не сохранять", color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton({ leaving = false }) { Text("Остаться") } },
            title = { Text("Выйти без сохранения?") },
        )
    }
}

@Composable
private fun Input(
    label: String, value: String, type: KeyboardType = KeyboardType.Text, tag: String,
    lines: Int = 1, mono: Boolean = false, sentences: Boolean = false, onChange: (String) -> Unit,
) = OutlinedTextField(
    value, onChange, Modifier.fillMaxWidth().testTag(tag), label = { Text(label) }, singleLine = lines == 1, maxLines = lines,
    textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = if (mono) FontFamily.Monospace else null),
    keyboardOptions = KeyboardOptions(if (sentences) KeyboardCapitalization.Sentences else KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = type),
)
