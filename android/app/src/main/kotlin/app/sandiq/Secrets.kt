package app.sandiq

import android.content.Context
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import kotlinx.coroutines.suspendCancellableCoroutine
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlin.coroutines.resume

private const val KEYSTORE = "AndroidKeyStore"
private const val NONCE = 12

private fun cipher(): Cipher = Cipher.getInstance("AES/GCM/NoPadding")

private fun key(alias: String): SecretKey? =
    KeyStore.getInstance(KEYSTORE).apply { load(null) }.getKey(alias, null) as? SecretKey

private fun newKey(alias: String, more: KeyGenParameterSpec.Builder.() -> Unit = {}): SecretKey {
    val spec = KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .setKeySize(256)
        .apply(more)
        .build()
    return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE).apply { init(spec) }.generateKey()
}

private fun file(name: String): File = File(SandiqApp.context.noBackupFilesDir, name)

private fun File.writeWhole(bytes: ByteArray) {
    val fresh = File(path + ".new")
    fresh.writeBytes(bytes)
    check(fresh.renameTo(this)) { "не удалось записать файл" }
}

/** A small file encrypted with a key that never leaves the Android Keystore. */
class SecretFile(private val name: String) {
    @Synchronized
    fun save(text: String) {
        val c = cipher().apply { init(Cipher.ENCRYPT_MODE, key(name) ?: newKey(name)) }
        file(name).writeWhole(c.iv + c.doFinal(text.toByteArray()))
    }

    /** Null: nothing kept, or the key is gone. */
    @Synchronized
    fun load(): String? = runCatching {
        val bytes = file(name).readBytes()
        val c = cipher().apply { init(Cipher.DECRYPT_MODE, key(name), GCMParameterSpec(128, bytes, 0, NONCE)) }
        String(c.doFinal(bytes, NONCE, bytes.size - NONCE))
    }.getOrNull()
}

/**
 * The vault key behind a fingerprint or face. Android drops the Keystore key
 * when a new finger or face is added: then the master password is needed again.
 */
object QuickUnlock {
    private const val NAME = "quick-unlock"
    private const val STRONG = BiometricManager.Authenticators.BIOMETRIC_STRONG

    val available: Boolean
        get() = SandiqApp.context.getSystemService(BiometricManager::class.java)
            .canAuthenticate(STRONG) == BiometricManager.BIOMETRIC_SUCCESS

    val isOn: Boolean get() = file(NAME).exists()

    fun remove() {
        file(NAME).delete()
        runCatching { KeyStore.getInstance(KEYSTORE).apply { load(null) }.deleteEntry(NAME) }
    }

    /** Asks for the finger. False: cancelled. */
    suspend fun save(context: Context, vaultKey: String): Boolean {
        remove()
        val key = newKey(NAME) {
            setUserAuthenticationRequired(true)
            setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
            setInvalidatedByBiometricEnrollment(true)
        }
        val c = cipher().apply { init(Cipher.ENCRYPT_MODE, key) }
        val ready = ask(context, "Открывать Sandiq по отпечатку или лицу", c) ?: return false
        file(NAME).writeWhole(ready.iv + ready.doFinal(vaultKey.toByteArray()))
        return true
    }

    /** Null: cancelled, or the key is gone (then [isOn] is false). */
    suspend fun key(context: Context, title: String): String? {
        val bytes = runCatching { file(NAME).readBytes() }.getOrNull() ?: return null
        val c = cipher()
        try {
            c.init(Cipher.DECRYPT_MODE, key(NAME), GCMParameterSpec(128, bytes, 0, NONCE))
        } catch (e: KeyPermanentlyInvalidatedException) {
            remove()
            return null
        } catch (e: java.security.InvalidKeyException) {
            remove()
            return null
        }
        val ready = ask(context, title, c) ?: return null
        return runCatching { String(ready.doFinal(bytes, NONCE, bytes.size - NONCE)) }.getOrNull()
    }

    private suspend fun ask(context: Context, title: String, cipher: Cipher): Cipher? = suspendCancellableCoroutine { done ->
        val cancel = CancellationSignal()
        done.invokeOnCancellation { cancel.cancel() }
        val executor = context.mainExecutor
        BiometricPrompt.Builder(context)
            .setTitle(title)
            .setAllowedAuthenticators(STRONG)
            .setConfirmationRequired(false)
            .setNegativeButton("Отмена", executor) { _, _ -> if (done.isActive) done.resume(null) }
            .build()
            .authenticate(BiometricPrompt.CryptoObject(cipher), cancel, executor, object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(r: BiometricPrompt.AuthenticationResult) {
                    if (done.isActive) done.resume(r.cryptoObject?.cipher)
                }

                override fun onAuthenticationError(code: Int, text: CharSequence) {
                    if (done.isActive) done.resume(null)
                }
            })
    }
}
