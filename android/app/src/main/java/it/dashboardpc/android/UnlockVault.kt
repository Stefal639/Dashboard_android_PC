package it.dashboardpc.android

import android.app.Activity
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import androidx.annotation.RequiresApi
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.edit
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private const val KEYSTORE = "AndroidKeyStore"
private const val ALIAS = "sblocco"
private const val PC_KEY = "unlock_pc"
private const val DATA = "unlock_data"
private const val DECLINED = "unlock_declined"

/**
 * La password di Windows, cifrata con una chiave che il telefono usa solo dopo aver
 * riconosciuto l'impronta. È legata alla chiave del PC: se cambia, va inserita di nuovo.
 */
class UnlockVault(private val preferences: SharedPreferences) {
    /** Cambia a ogni modifica, così l'interfaccia si aggiorna. */
    private var version by mutableStateOf(0)

    fun isSupported(activity: Activity) =
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.P &&
            activity.packageManager.hasSystemFeature(PackageManager.FEATURE_FINGERPRINT)

    fun isConfigured(pcKey: String?): Boolean {
        version
        return pcKey != null && preferences.getString(PC_KEY, null) == pcKey && preferences.contains(DATA)
    }

    fun isDeclined(pcKey: String?): Boolean {
        version
        return preferences.getString(DECLINED, null) == pcKey
    }

    fun decline(pcKey: String) {
        preferences.edit { putString(DECLINED, pcKey) }
        version++
    }

    fun forget() {
        preferences.edit { remove(PC_KEY).remove(DATA).remove(DECLINED) }
        runCatching { keyStore().deleteEntry(ALIAS) }
        version++
    }

    /** Chiede l'impronta e conserva la password. */
    @RequiresApi(Build.VERSION_CODES.P)
    fun save(activity: Activity, pcKey: String, password: ByteArray, done: () -> Unit, failed: (String) -> Unit) {
        try {
            val cipher = cipher().apply { init(Cipher.ENCRYPT_MODE, newKey()) }
            authenticate(activity, "Conferma con l'impronta", cipher, failed) {
                val data = it.iv + it.doFinal(password)
                password.fill(0)
                preferences.edit {
                    putString(PC_KEY, pcKey)
                    putString(DATA, Base64.getEncoder().encodeToString(data))
                }
                version++
                done()
            }
        } catch (_: GeneralSecurityException) {
            failed("Registra prima un'impronta nelle impostazioni di Android")
        }
    }

    /** Chiede l'impronta e consegna la password, che chi la riceve deve azzerare. */
    @RequiresApi(Build.VERSION_CODES.P)
    fun reveal(activity: Activity, found: (ByteArray) -> Unit, failed: (String) -> Unit) {
        try {
            val data = Base64.getDecoder().decode(preferences.getString(DATA, null) ?: return)
            val key = keyStore().getKey(ALIAS, null) as? SecretKey ?: throw KeyPermanentlyInvalidatedException()
            val cipher = cipher().apply { init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, data, 0, IV)) }
            authenticate(activity, "Sblocca il PC", cipher, failed) { found(it.doFinal(data, IV, data.size - IV)) }
        } catch (_: KeyPermanentlyInvalidatedException) {
            forget()
            failed("Le impronte del telefono sono cambiate: a PC sbloccato, inserisci di nuovo la password")
        } catch (_: GeneralSecurityException) {
            failed("Impronta non disponibile: riprova")
        }
    }

    @RequiresApi(Build.VERSION_CODES.P)
    private fun authenticate(
        activity: Activity,
        title: String,
        cipher: Cipher,
        failed: (String) -> Unit,
        use: (Cipher) -> Unit,
    ) {
        val cancel = CancellationSignal()
        val prompt = BiometricPrompt.Builder(activity)
            .setTitle(title)
            .setNegativeButton("Annulla", activity.mainExecutor) { _, _ -> cancel.cancel() }
            .apply {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_STRONG)
                }
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) setConfirmationRequired(false)
            }
            .build()
        val callback = object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                try {
                    use(result.cryptoObject!!.cipher!!)
                } catch (_: GeneralSecurityException) {
                    failed("Impronta non disponibile: riprova")
                }
            }

            override fun onAuthenticationError(code: Int, message: CharSequence) {
                val cancelled = code == BiometricPrompt.BIOMETRIC_ERROR_CANCELED ||
                    code == BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED
                if (!cancelled) failed(message.toString())
            }
        }
        prompt.authenticate(BiometricPrompt.CryptoObject(cipher), cancel, activity.mainExecutor, callback)
    }

    private fun cipher() = Cipher.getInstance("AES/GCM/NoPadding")

    private fun keyStore() = KeyStore.getInstance(KEYSTORE).apply { load(null) }

    private fun newKey(): SecretKey {
        val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        val spec = KeyGenParameterSpec.Builder(ALIAS, purposes)
            .setKeySize(256)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            // A ogni uso, e solo con le impronte registrate adesso.
            .setUserAuthenticationRequired(true)
            .setInvalidatedByBiometricEnrollment(true)
            .apply {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
                }
            }
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE).run {
            init(spec)
            generateKey()
        }
    }

    private companion object {
        /** Byte del vettore iniziale di AES-GCM. */
        const val IV = 12
    }
}
