package it.dashboardpc.android

import android.annotation.SuppressLint
import okhttp3.OkHttpClient
import java.security.MessageDigest
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import javax.net.ssl.SSLContext
import javax.net.ssl.X509TrustManager

/**
 * Accetta solo il certificato del PC abbinato, la cui impronta è arrivata
 * tramite il cavo. È più restrittivo dei controlli normali: nome e autorità di
 * certificazione non contano perché il certificato ammesso è uno solo.
 */
@SuppressLint("CustomX509TrustManager")
private class PinnedCertificate(private val fingerprint: String) : X509TrustManager {
    override fun checkServerTrusted(chain: Array<out X509Certificate>, authType: String) {
        val digest = MessageDigest.getInstance("SHA-256").digest(chain.first().encoded)
        val found = digest.joinToString("") { "%02x".format(it) }
        if (found != fingerprint) throw CertificateException("Certificato del PC non riconosciuto")
    }

    override fun checkClientTrusted(chain: Array<out X509Certificate>, authType: String) =
        throw CertificateException("Non previsto")

    override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
}

fun OkHttpClient.trustingOnly(fingerprint: String): OkHttpClient {
    val trust = PinnedCertificate(fingerprint)
    val context = SSLContext.getInstance("TLS").apply { init(null, arrayOf(trust), null) }
    return newBuilder()
        .sslSocketFactory(context.socketFactory, trust)
        .hostnameVerifier { _, _ -> true }
        .build()
}
