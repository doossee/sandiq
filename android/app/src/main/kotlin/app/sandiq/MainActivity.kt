package app.sandiq

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        keepPrivate()
        Model.start()
        setContent { SandiqTheme { Root() } }
    }

    override fun onStart() {
        super.onStart()
        Model.came()
    }

    override fun onStop() {
        super.onStop()
        // turning the phone is not leaving
        if (!isChangingConfigurations) Model.left()
    }
}

/** Screens over the list. */
sealed interface Screen {
    data class View(val id: String) : Screen
    data class Edit(val id: String?, val data: EntryData) : Screen
    data object Settings : Screen
    data object Trash : Screen
}

@Composable
private fun Root() {
    when (Model.stage) {
        Model.Stage.Loading -> Box(Modifier.fillMaxSize().padding(32.dp), Alignment.Center) {
            Model.error?.let { ErrorText(it) } ?: CircularProgressIndicator()
        }
        Model.Stage.Connect -> ConnectScreen()
        Model.Stage.Locked -> UnlockScreen { Model.opened() }
        Model.Stage.Open -> Open()
    }
}

@Composable
private fun Open() {
    // the stack lives as long as the vault is open: locking closes the screens too
    var stack by remember { mutableStateOf<List<Screen>>(emptyList()) }
    val list = rememberLazyListState()
    val back = { stack = stack.dropLast(1) }
    val go = { s: Screen -> stack = stack + s }
    BackHandler(stack.isNotEmpty() && stack.last() !is Screen.Edit) { back() }
    when (val top = stack.lastOrNull()) {
        null -> ListScreen(list, go)
        is Screen.View -> EntryScreen(top.id, back) { go(Screen.Edit(top.id, it)) }
        is Screen.Edit -> EditScreen(top.id, top.data, back)
        Screen.Settings -> SettingsScreen(back) { go(Screen.Trash) }
        Screen.Trash -> TrashScreen(back)
    }
    Dialogs()
}

@Composable
private fun Dialogs() {
    val scope = rememberCoroutineScope()
    Model.error?.let { text ->
        AlertDialog(
            { Model.error = null }, { TextButton({ Model.error = null }) { Text("Понятно") } },
            title = { Text("Не получилось") }, text = { Text(text) },
        )
    }
    if (Model.askNewPassword) {
        var password by remember { mutableStateOf("") }
        val close = { Model.askNewPassword = false }
        val go = {
            close()
            Model.scope.launch { Model.sync(password) }
            Unit
        }
        AlertDialog(
            close, { TextButton(go, enabled = password.isNotEmpty()) { Text("Продолжить") } },
            dismissButton = { TextButton(close) { Text("Отмена") } },
            title = { Text("Мастер-пароль сменился") },
            text = {
                Column {
                    Text("Его сменили на другом устройстве. Введите новый, чтобы синхронизация продолжилась.", Modifier.padding(bottom = 16.dp))
                    MasterField(password, { password = it }, true) { if (password.isNotEmpty()) go() }
                }
            },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ListScreen(list: androidx.compose.foundation.lazy.LazyListState, go: (Screen) -> Unit) {
    var pulled by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    Scaffold(
        topBar = {
            TopAppBar({ Text("Пароли") }, actions = {
                IconButton({ go(Screen.Settings) }) { Glyph(R.drawable.settings, "Настройки") }
            })
        },
        floatingActionButton = {
            FloatingActionButton({ go(Screen.Edit(null, EntryData())) }, containerColor = MaterialTheme.colorScheme.primary) {
                Glyph(R.drawable.add, "Добавить", tint = MaterialTheme.colorScheme.onPrimary)
            }
        },
    ) { inner ->
        Column(Modifier.padding(inner)) {
            SearchField(Model.query, Model::search)
            PullToRefreshBox(pulled, {
                scope.launch {
                    pulled = true
                    Model.sync(loud = true)
                    pulled = false
                }
            }, Modifier.fillMaxSize()) {
                // the last row stays clear of the button
                LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(bottom = 96.dp)) {
                    items(Model.entries, { it.id }) { e -> EntryRow(e) { go(Screen.View(e.id)) } }
                }
                if (Model.entries.isEmpty()) {
                    if (Model.query.isEmpty()) Empty("Пока пусто", "Добавьте первый пароль или подождите, пока придут записи с компьютера.")
                    else Empty("Ничего не найдено", "Попробуйте другое слово.")
                }
            }
        }
    }
}

@Composable
fun SearchField(query: String, onChange: (String) -> Unit) = TextField(
    query, onChange, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).testTag("search"),
    placeholder = { Text("Поиск") }, singleLine = true, shape = RoundedCornerShape(28.dp),
    leadingIcon = { Glyph(R.drawable.search, null) },
    trailingIcon = { if (query.isNotEmpty()) IconButton({ onChange("") }) { Glyph(R.drawable.close, "Очистить") } },
    // the keyboard must not learn what is searched for
    keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Password),
    colors = TextFieldDefaults.colors(focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent),
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Page(title: String, back: () -> Unit, closing: Boolean = false, actions: @Composable () -> Unit = {}, content: @Composable () -> Unit) = Scaffold(
    topBar = {
        TopAppBar(
            { Text(title) },
            navigationIcon = { IconButton(back) { Glyph(if (closing) R.drawable.close else R.drawable.back, if (closing) "Отмена" else "Назад") } },
            actions = { actions() },
        )
    },
) { inner -> Box(Modifier.padding(inner).fillMaxSize()) { content() } }

@Composable
private fun TrashScreen(back: () -> Unit) {
    val scope = rememberCoroutineScope()
    var entries by remember { mutableStateOf<List<Entry>?>(null) }
    suspend fun load() {
        entries = runCatching { Core.list("entries", json("trash" to true)).objects().map(::Entry) }.getOrDefault(emptyList())
    }
    LaunchedEffect(Unit) { load() }
    Page("Корзина", back) {
        if (entries?.isEmpty() == true) Empty("Корзина пуста", "Удалённые записи лежат здесь 30 дней.")
        LazyColumn(Modifier.fillMaxSize()) {
            items(entries.orEmpty(), { it.id }) { e ->
                EntryRow(e, end = {
                    TextButton({
                        scope.launch {
                            Model.change { Core.call("restore", json("id" to e.id)) }
                            load()
                        }
                    }) { Text("Вернуть") }
                })
            }
        }
    }
}
