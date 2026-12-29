// the builders that replace the old ones came only with Android 13
@file:Suppress("DEPRECATION")

package app.sandiq

import android.annotation.SuppressLint
import android.app.PendingIntent
import android.app.slice.Slice
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.os.CancellationSignal
import android.service.autofill.AutofillService
import android.service.autofill.Dataset
import android.service.autofill.FillCallback
import android.service.autofill.FillRequest
import android.service.autofill.FillResponse
import android.service.autofill.InlinePresentation
import android.service.autofill.SaveCallback
import android.service.autofill.SaveInfo
import android.service.autofill.SaveRequest
import android.widget.RemoteViews
import android.widget.inline.InlinePresentationSpec
import androidx.autofill.inline.UiVersions
import androidx.autofill.inline.v1.InlineSuggestionUi
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger

private val numbers = AtomicInteger()

/** An intent only the system can start, one for each request. */
fun Context.openLater(intent: Intent): PendingIntent =
    // the system adds what it knows about the request to it
    PendingIntent.getActivity(this, numbers.incrementAndGet(), intent, PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_CANCEL_CURRENT)

/** What Android asks when a form with a login is on the screen. */
class SandiqAutofillService : AutofillService() {
    override fun onFillRequest(request: FillRequest, cancel: CancellationSignal, callback: FillCallback) {
        val form = runCatching { Form.read(this, request.fillContexts.last().structure) }.getOrNull()
        if (form == null) return callback.onSuccess(null)
        val fill = openLater(
            Intent(this, FillActivity::class.java)
                .putExtra(FillActivity.SERVICE, form.target.service).putExtra(FillActivity.LABEL, form.target.label)
                .putExtra(FillActivity.USERNAME, form.username).putExtra(FillActivity.PASSWORD, form.password)
                .putExtra(FillActivity.CODE, form.code)
        )
        val text = if (form.password == null && form.username == null) "Код из Sandiq" else "Войти с Sandiq"
        val views = RemoteViews(packageName, R.layout.suggestion).apply { setTextViewText(R.id.text, "$text: ${form.target.label}") }
        val inline = request.inlineSuggestionsRequest?.inlinePresentationSpecs?.firstOrNull()?.let { inline(it, text) }
        val dataset = Dataset.Builder(views)
        // no values here: they come from FillActivity once the vault is open
        for (id in form.fields) if (inline != null) dataset.setValue(id, null, views, inline) else dataset.setValue(id, null, views)
        dataset.setAuthentication(fill.intentSender)

        val response = FillResponse.Builder().addDataset(dataset.build())
        form.password?.let { password ->
            val save = SaveInfo.Builder(SaveInfo.SAVE_DATA_TYPE_USERNAME or SaveInfo.SAVE_DATA_TYPE_PASSWORD, arrayOf(password))
                // sites send the form without closing the page
                .setFlags(SaveInfo.FLAG_SAVE_ON_ALL_VIEWS_INVISIBLE)
            form.username?.let { save.setOptionalIds(arrayOf(it)) }
            response.setSaveInfo(save.build())
        }
        callback.onSuccess(response.build())
    }

    /** The same suggestion inside the keyboard. */
    @SuppressLint("RestrictedApi") // the library has no other way to get the slice
    private fun inline(spec: InlinePresentationSpec, text: String): InlinePresentation? {
        if (UiVersions.INLINE_UI_VERSION_1 !in UiVersions.getVersions(spec.style)) return null
        val about = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val slice: Slice = InlineSuggestionUi.newContentBuilder(about)
            .setTitle(text).setStartIcon(Icon.createWithResource(this, R.drawable.lock)).setContentDescription(text)
            .build().slice
        return InlinePresentation(slice, spec, false)
    }

    override fun onSaveRequest(request: SaveRequest, callback: SaveCallback) {
        val forms = request.fillContexts.mapNotNull { runCatching { Form.read(this, it.structure) }.getOrNull() }
        val last = forms.lastOrNull { it.value(it.password).isNotEmpty() } ?: return callback.onSuccess()
        // many sites ask for the login on the page before
        val username = forms.filter { it.target == last.target }.asReversed().map { it.value(it.username) }.firstOrNull(String::isNotEmpty).orEmpty()
        val id = Typed.keep(Typed(last.target, username, last.value(last.password)))
        callback.onSuccess(openLater(Intent(this, FillActivity::class.java).putExtra(FillActivity.SAVE, id)).intentSender)
    }
}

/** A login just typed. It waits in memory: an intent would carry it through the system. */
class Typed(val target: Target, val username: String, val password: String) {
    companion object {
        private val waiting = ConcurrentHashMap<Int, Typed>()
        private val ids = AtomicInteger()

        fun keep(t: Typed): Int {
            waiting.clear()
            return ids.incrementAndGet().also { waiting[it] = t }
        }

        fun take(id: Int): Typed? = waiting[id]
        fun forget() = waiting.clear()
    }
}
