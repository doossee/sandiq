package app.sandiq

import android.content.Intent
import android.graphics.Bitmap
import androidx.credentials.CreatePublicKeyCredentialRequest
import androidx.credentials.CreatePublicKeyCredentialResponse
import androidx.credentials.CredentialManager
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PublicKeyCredential
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import kotlinx.coroutines.async
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.FixMethodOrder
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TestName
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters
import java.io.File

/** Walks through the app on an emulator, with a made-up vault. */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class ScreensTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val app = instrumentation.targetContext
    private val phone = UiDevice.getInstance(instrumentation)
    private val shop = "app.sandiq.test"

    @get:Rule
    val test = TestName()

    private fun shell(command: String) = phone.executeShellCommand(command)

    private fun see(what: BySelector, wait: Long = 20_000): UiObject2 {
        val found = phone.wait(Until.findObject(what), wait)
        if (found == null) shot("0-missing-${test.methodName}")
        assertNotNull("нет на экране: $what", found)
        return found
    }

    private fun shot(name: String) {
        phone.waitForIdle()
        val dir = File(app.getExternalFilesDir(null), "shots").apply { mkdirs() }
        val whole = instrumentation.uiAutomation.takeScreenshot()
        File(dir, "$name.png").outputStream().use { whole.compress(Bitmap.CompressFormat.PNG, 90, it) }
        val small = Bitmap.createScaledBitmap(whole, 420, whole.height * 420 / whole.width, true)
        File(dir, "small").mkdirs()
        File(dir, "small/$name.jpg").outputStream().use { small.compress(Bitmap.CompressFormat.JPEG, 60, it) }
    }

    private fun master() {
        see(By.res("master")).text = PASSWORD
        see(By.res("open").enabled(true)).click()
    }

    private fun launch() {
        app.startActivity(Intent(app, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
    }

    @Before
    fun vault() = runBlocking {
        phone.wakeUp()
        shell("wm dismiss-keyguard")
        if (made) {
            instrumentation.runOnMainSync { Model.lock() }
            return@runBlocking
        }
        made = true
        val home = File(app.noBackupFilesDir, "vault")
        app.noBackupFilesDir.listFiles()?.forEach { it.deleteRecursively() }
        Core.call("open", json("home" to home.path, "device" to "Emulator"))
        Core.call("create", json("password" to PASSWORD))
        for (d in listOf(
            EntryData("GitHub", "demo@example.com", "demo-git-1", listOf("https://github.com"), otp = "JBSWY3DPEHPK3PXP"),
            EntryData("Магазин", "shop@example.com", "demo-shop-2", listOf(APP_SCHEME + shop)),
            EntryData("Почта", "demo@example.com", "demo-mail-3", listOf("https://mail.example.com"), "Запасная почта: demo2@example.com"),
            EntryData("Банк", "+7 900 000-00-00", "demo-bank-4", listOf("https://bank.example.org")),
        )) Core.call("save", json("data" to d.json()))
        Index.update()
        Core.call("lock")
        Unit
    }

    @After
    fun home() {
        phone.pressHome()
    }

    @Test
    fun a_looks_and_edits() {
        launch()
        see(By.res("master"))
        shot("1-unlock")
        see(By.res("master")).text = "wrong password here"
        see(By.res("open").enabled(true)).click()
        see(By.textContains("пароль").pkg("app.sandiq"))
        master()
        see(By.text("GitHub"))
        shot("2-list")
        see(By.res("search")).text = "банк"
        assertTrue(phone.wait(Until.gone(By.text("GitHub")), 10_000))
        see(By.desc("Очистить")).click()
        see(By.text("GitHub")).click()
        see(By.desc("Показать пароль")).click()
        see(By.text("demo-git-1"))
        shot("3-entry")
        see(By.text("Изменить")).click()
        see(By.res("title")).text = "GitHub work"
        shot("4-edit")
        see(By.text("Сохранить")).click()
        see(By.text("GitHub work"))
        see(By.desc("Назад")).click()
        see(By.desc("Настройки")).click()
        see(By.text("Автозаполнение"))
        shot("5-settings")
        see(By.text("Заблокировать сейчас")).click()
        see(By.res("master"))
    }

    @Test
    fun b_fills_a_form_of_another_app() {
        shell("settings put secure autofill_service app.sandiq/app.sandiq.SandiqAutofillService")
        shell("am start -W -n $shop/app.sandiq.test.LoginActivity")
        see(By.desc("Почта")).click()
        val offer = see(By.textContains("Войти с Sandiq"))
        shot("6-suggestion")
        offer.click()
        see(By.res("master"))
        shot("7-fill-unlock")
        master()
        see(By.text("shop@example.com").pkg(shop))
        shot("8-filled")
    }

    @Test
    fun c_saves_a_new_login() {
        shell("settings put secure autofill_service app.sandiq/app.sandiq.SandiqAutofillService")
        shell("am start -W -S -n $shop/app.sandiq.test.LoginActivity")
        see(By.desc("Почта")).click()
        see(By.textContains("Войти с Sandiq"))
        see(By.desc("Почта")).text = "new@example.com"
        see(By.desc("Секрет")).text = "typed-by-hand"
        phone.pressBack()
        see(By.text("ВОЙТИ")).click()
        see(By.res("android:id/autofill_save_yes")).click()
        see(By.textContains("Сохранить пароль"))
        shot("9-save")
        master()
        phone.wait(Until.gone(By.res("master")), 20_000)
        launch()
        master()
        see(By.text("new@example.com"))
    }

    @Test
    fun d_reaches_github() = runBlocking {
        // no vault there; what matters is that the certificates of the phone are trusted
        val e = runCatching {
            Core.call("connect", json("repo" to "octocat/Hello-World", "password" to PASSWORD))
        }.exceptionOrNull() as CoreError
        assertTrue("${e.kind}: ${e.message}", e.kind != "offline" && "ertificate" !in e.message.orEmpty() && "SSL" !in e.message.orEmpty())
    }

    @Test
    fun e_makes_and_uses_a_passkey() {
        shell("settings put secure credential_service app.sandiq/app.sandiq.SandiqCredentialService")
        shell("settings put secure credential_service_primary app.sandiq/app.sandiq.SandiqCredentialService")
        launch()
        master()
        see(By.desc("Настройки"))
        val activity = instrumentation.run {
            var found: android.app.Activity? = null
            runOnMainSync {
                found = androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry.getInstance()
                    .getActivitiesInStage(androidx.test.runner.lifecycle.Stage.RESUMED).first()
            }
            found!!
        }
        val manager = CredentialManager.create(activity)
        val scope = CoroutineScope(Dispatchers.Main)
        val request = json(
            "challenge" to "Y2hhbGxlbmdl", "rp" to json("id" to "example.com", "name" to "Example"),
            "user" to json("id" to "dTE", "name" to "demo@example.com", "displayName" to "Demo"),
            "pubKeyCredParams" to JSONArray(listOf(json("type" to "public-key", "alg" to -7))),
        )
        val making = scope.async { manager.createCredential(activity, CreatePublicKeyCredentialRequest(request.toString())) }
        confirm("10-passkey-create")
        val made = runBlocking { making.await() } as CreatePublicKeyCredentialResponse
        val id = JSONObject(made.registrationResponseJson).getString("id")

        phone.waitForIdle()
        val wanted = json("challenge" to "bmV4dA", "rpId" to "example.com", "userVerification" to "required")
        val using = scope.async { manager.getCredential(activity, GetCredentialRequest(listOf(GetPublicKeyCredentialOption(wanted.toString())))) }
        confirm("11-passkey-use")
        val used = runBlocking { using.await() }.credential as PublicKeyCredential
        assertEquals(id, JSONObject(used.authenticationResponseJson).getString("id"))
    }

    /** The system's own sheet, then the unlock screen of Sandiq. */
    private fun confirm(name: String) {
        val button = see(By.text(java.util.regex.Pattern.compile("(?i)continue|create|sign in|продолжить|создать|войти")))
        shot(name)
        button.click()
        see(By.textContains("asskey").pkg("app.sandiq"))
        master()
    }

    private companion object {
        const val PASSWORD = "plum raven tiger ocean lamp"
        var made = false
    }
}
