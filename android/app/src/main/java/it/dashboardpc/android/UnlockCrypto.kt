package it.dashboardpc.android

import java.math.BigInteger
import java.security.KeyFactory
import java.security.KeyPair
import java.security.KeyPairGenerator
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import java.security.spec.ECPoint
import java.security.spec.ECPublicKeySpec
import javax.crypto.Cipher
import javax.crypto.KeyAgreement
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Cifra la password di Windows per la schermata di blocco del PC: nessun altro, nemmeno
 * DashboardPC, può leggerla. Il corrispondente Rust, con la descrizione, è `unlock/src/crypto.rs`.
 */
object UnlockCrypto {
    /** Byte della password in UTF-8. */
    const val MAX_PASSWORD = 510
    private const val VERSION: Byte = 1
    private const val PADDED = MAX_PASSWORD + 2
    private val LABEL = "DashboardPC sblocco v1".toByteArray()

    fun newKeyPair(): KeyPair =
        KeyPairGenerator.getInstance("EC").apply { initialize(ECGenParameterSpec("secp256r1")) }.generateKeyPair()

    fun seal(
        password: ByteArray,
        pcKey: ByteArray,
        challenge: ByteArray,
        phone: KeyPair = newKeyPair(),
    ): ByteArray {
        require(password.size in 1..MAX_PASSWORD)
        val phoneKey = encode(phone.public as ECPublicKey)
        val shared = KeyAgreement.getInstance("ECDH").run {
            init(phone.private)
            doPhase(decode(pcKey, phone.public as ECPublicKey), true)
            generateSecret()
        }
        val key = hkdf(shared, challenge, LABEL + pcKey + phoneKey)
        val plain = ByteArray(PADDED)
        plain[0] = (password.size shr 8).toByte()
        plain[1] = password.size.toByte()
        password.copyInto(plain, 2)
        // La chiave vale per un solo messaggio, quindi il nonce può essere fisso.
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, ByteArray(12)))
        val encrypted = cipher.doFinal(plain)
        plain.fill(0)
        key.fill(0)
        shared.fill(0)
        return byteArrayOf(VERSION) + phoneKey + encrypted
    }

    /** HKDF-SHA256, limitato a un blocco: 32 byte. */
    private fun hkdf(secret: ByteArray, salt: ByteArray, info: ByteArray): ByteArray {
        fun hmac(key: ByteArray, data: ByteArray) =
            Mac.getInstance("HmacSHA256").run { init(SecretKeySpec(key, "HmacSHA256")); doFinal(data) }
        return hmac(hmac(salt, secret), info + 1)
    }

    private fun encode(key: ECPublicKey): ByteArray =
        byteArrayOf(4) + bytes(key.w.affineX) + bytes(key.w.affineY)

    private fun bytes(number: BigInteger): ByteArray {
        val raw = number.toByteArray()
        return ByteArray(32).also { raw.copyInto(it, maxOf(0, 32 - raw.size), maxOf(0, raw.size - 32)) }
    }

    private fun decode(key: ByteArray, sameCurve: ECPublicKey) = run {
        require(key.size == 65 && key[0] == 4.toByte())
        val point = ECPoint(BigInteger(1, key.copyOfRange(1, 33)), BigInteger(1, key.copyOfRange(33, 65)))
        KeyFactory.getInstance("EC").generatePublic(ECPublicKeySpec(point, sameCurve.params))
    }
}
