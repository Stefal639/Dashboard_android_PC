package it.dashboardpc.android

import org.junit.Assert.assertEquals
import org.junit.Test
import java.math.BigInteger
import java.security.AlgorithmParameters
import java.security.KeyFactory
import java.security.KeyPair
import java.security.MessageDigest
import java.security.spec.ECGenParameterSpec
import java.security.spec.ECParameterSpec
import java.security.spec.ECPoint
import java.security.spec.ECPrivateKeySpec
import java.security.spec.ECPublicKeySpec

class UnlockCryptoTest {
    private fun hex(text: String) = text.chunked(2).map { it.toInt(16).toByte() }.toByteArray()

    /** Lo stesso valore è verificato in `unlock/src/crypto.rs`. */
    @Test
    fun matchesTheLockScreen() {
        val curve = AlgorithmParameters.getInstance("EC")
            .apply { init(ECGenParameterSpec("secp256r1")) }.getParameterSpec(ECParameterSpec::class.java)
        val factory = KeyFactory.getInstance("EC")
        val public = hex(PHONE_PUBLIC)
        val point = ECPoint(BigInteger(1, public.copyOfRange(1, 33)), BigInteger(1, public.copyOfRange(33, 65)))
        val phone = KeyPair(
            factory.generatePublic(ECPublicKeySpec(point, curve)),
            factory.generatePrivate(ECPrivateKeySpec(BigInteger(1, ByteArray(32) { 9 }), curve)),
        )
        val message = UnlockCrypto.seal("pässwörd €".toByteArray(), hex(PC_PUBLIC), ByteArray(32) { 5 }, phone)
        val hash = MessageDigest.getInstance("SHA-256").digest(message).joinToString("") { "%02x".format(it) }
        assertEquals("be08682133cd584f3cd56b42efa05110b6901032dda82b830a8c6c7f2ebfc1cc", hash)
    }

    private companion object {
        /** Chiavi pubbliche delle chiavi private di prova, 32 byte uguali a 7 e a 9. */
        const val PC_PUBLIC = "041e18532fd4754c02f3041d9c75ceb33b83ffd81ac7ce4fe882ccb1c98bc5896ea46c311c4e2ff40dd96a3653e6e45445d32dfe486eced75c7a90c6a18881c0a3"
        const val PHONE_PUBLIC = "047135fa4fd93a09dce98bbf681b4bfcf50e7c0d6354e62afb0bff2a3429617865ed4c1f02ddb9023ee56a557e515d6a9dc66c11f220960de594334df588776724"
    }
}
