package app.sandiq

import android.app.Activity
import android.view.WindowManager
import androidx.activity.compose.LocalActivity
import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch

// the colours of the desktop app (app/src/styles.css)
private val Light = lightColorScheme(
    primary = Color(0xFF0066CC), onPrimary = Color.White, primaryContainer = Color(0xFFDCEAFA), onPrimaryContainer = Color(0xFF003A75),
    secondaryContainer = Color(0xFFDCEAFA), onSecondaryContainer = Color(0xFF003A75),
    background = Color.White, onBackground = Color(0xFF1D1D1F), surface = Color.White, onSurface = Color(0xFF1D1D1F),
    surfaceContainerLow = Color(0xFFF5F5F7), surfaceContainer = Color(0xFFF5F5F7), surfaceContainerHigh = Color(0xFFF5F5F7),
    surfaceContainerHighest = Color(0xFFECECEE),
    onSurfaceVariant = Color(0xFF5C5C61), outline = Color(0xFF8A8A8F), outlineVariant = Color(0x1A000000), error = Color(0xFFC4001A),
)
private val Dark = darkColorScheme(
    primary = Color(0xFF4DA3FF), onPrimary = Color(0xFF00264D), primaryContainer = Color(0xFF0A3E78), onPrimaryContainer = Color(0xFFD6E7FF),
    secondaryContainer = Color(0xFF0A3E78), onSecondaryContainer = Color(0xFFD6E7FF),
    background = Color(0xFF1E1E20), onBackground = Color(0xFFF5F5F7), surface = Color(0xFF1E1E20), onSurface = Color(0xFFF5F5F7),
    surfaceContainerLow = Color(0xFF2C2C2E), surfaceContainer = Color(0xFF2C2C2E), surfaceContainerHigh = Color(0xFF2C2C2E),
    surfaceContainerHighest = Color(0xFF3A3A3C),
    onSurfaceVariant = Color(0xFFA9A9B0), outline = Color(0xFF7C7C82), outlineVariant = Color(0x1AFFFFFF), error = Color(0xFFFF6961),
)

@Composable
fun SandiqTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = if (isSystemInDarkTheme()) Dark else Light) {
        // the tags are how the test finds fields
        Surface(Modifier.fillMaxSize().semantics { testTagsAsResourceId = true }, color = MaterialTheme.colorScheme.background, content = content)
    }
}

/** No screenshots, no picture in the list of recent apps, no taps through a window on top. */
fun Activity.keepPrivate() {
    if (!BuildConfig.DEBUG) window.setFlags(WindowManager.LayoutParams.FLAG_SECURE, WindowManager.LayoutParams.FLAG_SECURE)
    window.decorView.filterTouchesWhenObscured = true
}

@Composable
fun Glyph(@DrawableRes id: Int, description: String?, modifier: Modifier = Modifier, tint: Color = MaterialTheme.colorScheme.onSurfaceVariant) =
    Icon(painterResource(id), description, modifier, tint)

/**
 * A letter on a colour picked from the site, the same as on the computer
 * (app/src/lib/avatar.ts). No site icons are fetched: that would tell the
 * network which sites the vault holds.
 */
@Composable
fun Monogram(entry: Entry, size: Dp = 40.dp) {
    val key = (entry.site ?: entry.title.ifEmpty { "?" }).lowercase()
    val hash = key.fold(2166136261u) { h, c -> (h xor c.code.toUInt()) * 16777619u }
    val (a, b) = Palette[(hash % Palette.size.toUInt()).toInt()]
    val letter = entry.name.firstOrNull(Char::isLetterOrDigit)?.uppercase() ?: "?"
    Box(
        Modifier.size(size).clip(RoundedCornerShape(size * 0.24f)).background(Brush.verticalGradient(listOf(Color(a), Color(b)))).clearAndSetSemantics {},
        Alignment.Center,
    ) { Text(letter, color = Color.White, fontSize = (size.value * 0.5f).sp, fontWeight = FontWeight.SemiBold) }
}

private val Palette = listOf(
    0xFF4F9CF9 to 0xFF1D6FE0, 0xFF7B7BF0 to 0xFF4B4BC8, 0xFFB57BE8 to 0xFF8A46C9, 0xFFF272A6 to 0xFFD6336C, 0xFFF47B6F to 0xFFD93A2F,
    0xFFF9A64D to 0xFFE0761A, 0xFFE3B341 to 0xFFC08A12, 0xFF5CC977 to 0xFF2F9E4F, 0xFF4EC3C9 to 0xFF16929B, 0xFFA1A1A8 to 0xFF6E6E76,
)

@Composable
fun EntryRow(entry: Entry, modifier: Modifier = Modifier, end: @Composable () -> Unit = {}, onClick: (() -> Unit)? = null) {
    Row(
        modifier.fillMaxWidth().then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
            .heightIn(min = 64.dp).padding(horizontal = 16.dp, vertical = 8.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Monogram(entry)
        Column(Modifier.weight(1f)) {
            Text(entry.name, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyLarge)
            if (entry.username.isNotEmpty()) {
                Text(
                    entry.username, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        if (entry.hasPasskey) Glyph(R.drawable.key, "Есть passkey", Modifier.size(20.dp))
        end()
    }
}

/** A field for the master password: a long phrase is easier to type when it can be seen. */
@Composable
fun MasterField(value: String, onChange: (String) -> Unit, enabled: Boolean, onDone: () -> Unit) {
    var shown by rememberSaveable { mutableStateOf(false) }
    OutlinedTextField(
        value, onChange, Modifier.fillMaxWidth().testTag("master"),
        enabled = enabled, singleLine = true, label = { Text("Мастер-пароль") },
        visualTransformation = if (shown) VisualTransformation.None else PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Password, imeAction = ImeAction.Go),
        keyboardActions = KeyboardActions { onDone() },
        trailingIcon = {
            IconButton({ shown = !shown }) {
                Glyph(if (shown) R.drawable.eye_off else R.drawable.eye, if (shown) "Скрыть пароль" else "Показать пароль")
            }
        },
    )
}

/** Finger, face or the master password. */
@Composable
fun UnlockScreen(title: String = "Sandiq", detail: String? = null, onOpen: suspend () -> Unit) {
    val activity = LocalActivity.current!!
    val scope = rememberCoroutineScope()
    var password by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var quick by remember { mutableStateOf(QuickUnlock.isOn) }
    var asked by rememberSaveable { mutableStateOf(false) }

    suspend fun unlock(name: String, value: String) {
        busy = true
        error = null
        try {
            Core.call("unlock", json(name to value))
            password = ""
            onOpen()
        } catch (e: CoreError) {
            if (name == "key" && e.kind == "password") {
                // the master password was changed on another device
                QuickUnlock.remove()
                quick = false
                error = "Мастер-пароль сменился. Введите новый."
            } else {
                error = e.message
            }
        } finally {
            busy = false
        }
    }

    suspend fun useFinger() {
        val key = QuickUnlock.key(activity, title)
        if (key != null) return unlock("key", key)
        if (quick && !QuickUnlock.isOn) {
            quick = false
            error = "На телефоне сменились отпечатки или лицо. Введите мастер-пароль."
        }
    }

    fun open() {
        if (password.isNotEmpty() && !busy) scope.launch { unlock("password", password) }
    }

    LaunchedEffect(Unit) {
        if (quick && !asked) {
            asked = true
            useFinger()
        }
    }
    Box(Modifier.fillMaxSize().safeDrawingPadding().imePadding(), Alignment.Center) {
        Column(
            Modifier.widthIn(max = 460.dp).verticalScroll(rememberScrollState()).padding(horizontal = 32.dp, vertical = 24.dp),
            Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally,
        ) {
            Glyph(R.drawable.lock, null, Modifier.size(48.dp), MaterialTheme.colorScheme.primary)
            Text(title, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
            if (detail != null) Text(detail, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
            MasterField(password, { password = it }, !busy, ::open)
            error?.let { ErrorText(it) }
            Button(::open, Modifier.fillMaxWidth().height(48.dp).testTag("open"), enabled = password.isNotEmpty() && !busy) {
                if (busy) Progress() else Text("Открыть")
            }
            if (quick) TextButton({ scope.launch { useFinger() } }, enabled = !busy) { Text("По отпечатку или лицу") }
        }
    }
}

@Composable
fun Progress() = CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)

@Composable
fun ErrorText(text: String, modifier: Modifier = Modifier) = Text(text, modifier, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)

@Composable
fun Header(text: String) = Text(
    text, Modifier.padding(start = 16.dp, end = 16.dp, top = 24.dp, bottom = 8.dp),
    style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
)

/** Rows that belong together. */
@Composable
fun Card(content: @Composable () -> Unit) = Surface(
    Modifier.fillMaxWidth().padding(horizontal = 16.dp), RoundedCornerShape(16.dp), MaterialTheme.colorScheme.surfaceContainer,
) { Column { content() } }

@Composable
fun Note(text: String) = Text(
    text, Modifier.padding(horizontal = 32.dp, vertical = 8.dp),
    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
)

@Composable
fun Empty(title: String, text: String) = Column(
    Modifier.fillMaxSize().padding(32.dp), Arrangement.Center, Alignment.CenterHorizontally,
) {
    Text(title, style = MaterialTheme.typography.titleMedium)
    Spacer(Modifier.height(8.dp))
    Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
}
