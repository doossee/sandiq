package app.sandiq

import android.app.assist.AssistStructure
import android.app.assist.AssistStructure.ViewNode
import android.content.Context
import android.text.InputType
import android.view.View
import android.view.autofill.AutofillId

/** A login form as Android describes it: which fields are the login, the password, the code. */
class Form(val target: Target, val username: AutofillId?, val password: AutofillId?, val code: AutofillId?, private val values: Map<AutofillId, String>) {
    val fields get() = listOfNotNull(username, password, code)
    fun value(id: AutofillId?) = id?.let(values::get).orEmpty()

    private enum class Kind { Username, Password, NewPassword, Code, Text }
    private class Found(val id: AutofillId, val kind: Kind, val site: String?, val focused: Boolean, val value: String)

    companion object {
        /** Null: nothing here is for a password manager. */
        fun read(context: Context, structure: AssistStructure): Form? {
            val app = structure.activityComponent.packageName
            if (app == context.packageName && !BuildConfig.DEBUG) return null
            val found = mutableListOf<Found>()
            for (i in 0 until structure.windowNodeCount) walk(structure.getWindowNodeAt(i).rootViewNode, null, found)
            val focused = found.firstOrNull { it.focused }
            // a page may hold frames of other sites: only the one being typed in counts
            val here = focused?.let { f -> found.filter { it.site == f.site } } ?: found.filter { it.site == found.firstOrNull()?.site }

            val password = here.lastOrNull { it.kind == Kind.Password && it.focused } ?: here.firstOrNull { it.kind == Kind.Password }
                ?: here.firstOrNull { it.kind == Kind.NewPassword }
            val code = here.firstOrNull { it.kind == Kind.Code }
            val username = here.firstOrNull { it.kind == Kind.Username }
                // a nameless field right before the password
                ?: password?.let { p -> here.takeWhile { it !== p }.lastOrNull { it.kind == Kind.Text } }
            if (password == null && code == null && username == null) return null
            // a search or a comment next to a login form is not our business
            if (focused != null && focused !== password && focused !== code && focused !== username && focused.kind != Kind.NewPassword) return null

            val site = here.firstOrNull()?.site
            val target = if (site != null && Browsers.trusts(context, app)) Target(site, site.substringAfter("://")) else appTarget(context, app)
            return Form(target, username?.id, password?.id, code?.id, here.associate { it.id to it.value })
        }

        private fun walk(node: ViewNode, parentSite: String?, out: MutableList<Found>) {
            val site = node.webDomain?.takeIf(String::isNotEmpty)?.let { "${if (node.webScheme == "http") "http" else "https"}://$it" } ?: parentSite
            val id = node.autofillId
            if (id != null && node.autofillType == View.AUTOFILL_TYPE_TEXT && node.visibility == View.VISIBLE) {
                kind(node)?.let {
                    val value = node.autofillValue?.takeIf { v -> v.isText }?.textValue?.toString().orEmpty()
                    out += Found(id, it, site, node.isFocused, value)
                }
            }
            for (i in 0 until node.childCount) walk(node.getChildAt(i), site, out)
        }

        /** Null: not a text field. */
        private fun kind(node: ViewNode): Kind? {
            val html = node.htmlInfo
            val attributes = html?.attributes.orEmpty().associate { it.first.lowercase() to it.second.orEmpty().lowercase() }
            val type = attributes["type"].orEmpty()
            val variation = node.inputType and (InputType.TYPE_MASK_CLASS or InputType.TYPE_MASK_VARIATION)
            val isInput = html?.tag?.lowercase() == "input" || node.inputType != 0 || !node.autofillHints.isNullOrEmpty()
            if (!isInput) return null

            val told = node.autofillHints.orEmpty().map(String::lowercase) + attributes["autocomplete"].orEmpty().split(' ')
            for (t in told) when (t) {
                "one-time-code", "smsotpcode", "2faappotpcode", "otp" -> return Kind.Code
                "newpassword", "new-password" -> return Kind.NewPassword
                "password", "current-password" -> return Kind.Password
                "username", "newusername", "emailaddress", "email", "webauthn", "phone", "phonenumber", "tel" -> return Kind.Username
                "cc-number", "cc-csc", "cc-exp", "creditcardnumber", "creditcardsecuritycode", "postalcode", "postal-code", "search" -> return null
            }
            val words = listOf(node.idEntry, node.hint, attributes["name"], attributes["id"], attributes["placeholder"], attributes["label"])
                .joinToString(" ") { it.orEmpty() }.lowercase()
            if (CODE.containsMatchIn(words)) return Kind.Code
            if (type == "password" || variation in PASSWORDS) return Kind.Password
            if (type in setOf("search", "hidden", "checkbox", "radio", "submit", "button", "date", "file")) return null
            if (type == "email" || variation in EMAILS || NAMES.containsMatchIn(words)) return Kind.Username
            return Kind.Text
        }

        private val PASSWORDS = setOf(
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD,
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD,
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD,
            InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_VARIATION_PASSWORD,
        )
        private val EMAILS = setOf(
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_WEB_EMAIL_ADDRESS,
        )
        private val NAMES = Regex("user.?name|user.?id|login|e-?mail|логин|почт|имя пользователя")
        private val CODE = Regex("(^|[^a-z])(otp|totp|2fa|mfa)([^a-z]|$)|one.?time|одноразов|verification.?code|код подтверждения")
    }
}
