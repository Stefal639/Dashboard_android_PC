package it.dashboardpc.android

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.tls.HandshakeCertificates
import okhttp3.tls.HeldCertificate
import org.junit.Assert.assertEquals
import org.junit.Test
import java.security.MessageDigest
import java.security.interfaces.ECPublicKey
import java.util.Base64
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

class DashboardClientTest {
    private class Store(
        override var token: String? = null,
        override var wifi: WifiInfo? = null,
    ) : PairingStore

    /** Finto PC: risponde ai messaggi e registra quelli ricevuti. */
    private class FakePc(private val reply: WebSocket.(String) -> Unit) : WebSocketListener() {
        val received = LinkedBlockingQueue<String>()
        val sockets = LinkedBlockingQueue<WebSocket>()
        override fun onOpen(webSocket: WebSocket, response: Response) { sockets.put(webSocket) }
        override fun onMessage(webSocket: WebSocket, text: String) {
            received.put(text)
            webSocket.reply(text)
        }
    }

    private fun MockWebServer.wsUrl() = url("/").toString().replace("http", "ws")

    private suspend fun DashboardClient.await(check: (DashboardState) -> Boolean) =
        withTimeout(5000) { state.first(check) }

    @Test
    fun pairsSavesTokenAndReconnects() = runBlocking {
        val pc = FakePc { text ->
            when {
                "\"pair\"" in text && "123456" in text -> {
                    send("""{"type":"paired","token":"abc"}""")
                    send("""{"type":"ready","pc_name":"UFFICIO"}""")
                }
                "\"pair\"" in text -> send("""{"type":"pair_failed","message":"Codice errato"}""")
                "\"abc\"" in text -> send("""{"type":"ready","pc_name":"UFFICIO"}""")
                else -> send("""{"type":"pair_required"}""")
            }
        }
        val server = MockWebServer()
        repeat(2) { server.enqueue(MockResponse().withWebSocketUpgrade(pc)) }
        val store = Store()
        val client = DashboardClient(server.wsUrl(), "Tel", store, retryDelayMs = 50)
        val job = launch(Dispatchers.Default) { client.run() }

        client.await { it.phase == Phase.Pairing() }
        client.send(ClientMessage.Pair("000000"))
        client.await { it.phase == Phase.Pairing("Codice errato") }
        client.send(ClientMessage.Pair("123456"))
        client.await { it.phase == Phase.Ready }
        assertEquals("abc", store.token)

        pc.sockets.take().close(1000, null)
        client.await { it.phase == Phase.Connecting }
        client.await { it.phase == Phase.Ready && it.pcName == "UFFICIO" }
        job.cancel()
    }

    @Test
    fun receivesWindowsAndSendsCommands() = runBlocking {
        val pc = FakePc { text ->
            if ("hello" in text) {
                send("""{"type":"ready","pc_name":"PC"}""")
                send("""{"type":"calendar","now":${System.currentTimeMillis() + 7_200_000},"zone":"Asia/Tokyo","calendar":{"configured":true,"events":[{"title":"Fiera","location":"","start":1,"end":2,"all_day":true}]}}""")
                send("""{"type":"icon","id":"i","png":"AQI="}""")
                send("""{"type":"favorites","items":[{"id":"X","name":"Excel","icon":null,"open":false,"active":false}]}""")
                send("""{"type":"windows","items":[{"id":5,"title":"T","app":"A","icon":"i","active":true,"minimized":false,"futuro":1}]}""")
            }
        }
        val server = MockWebServer()
        server.enqueue(MockResponse().withWebSocketUpgrade(pc))
        val client = DashboardClient(server.wsUrl(), "Tel", Store("t"))
        val job = launch(Dispatchers.Default) { client.run() }

        val state = client.await { it.windows.isNotEmpty() }
        assertEquals(WindowInfo(5, "T", "A", "i", active = true, minimized = false), state.windows.single())
        assertEquals(listOf<Byte>(1, 2), state.icons.getValue("i").toList())

        assertEquals("""{"type":"hello","version":7,"device":"Tel","token":"t"}""", pc.received.poll(5, TimeUnit.SECONDS))
        assertEquals("Fiera", state.calendar!!.events.single().title)
        assertEquals("Asia/Tokyo", state.clock.zone.id)
        assertEquals(7_200_000.0, state.clock.aheadMs.toDouble(), 5_000.0)
        client.send(ClientMessage.Activate(5))
        assertEquals("""{"type":"activate","id":5}""", pc.received.poll(5, TimeUnit.SECONDS))

        client.open(state.favorites.single(), newWindow = false)
        assertEquals("""{"type":"open","id":"X","new_window":false}""", pc.received.poll(5, TimeUnit.SECONDS))
        assertEquals("Avvio di Excel…", client.state.value.notice?.text)
        job.cancel()
    }

    @Test
    fun unlocksWithTheChallengeAndForgetsTheWrongPassword() = runBlocking {
        val pcKey = Base64.getEncoder().encodeToString(byteArrayOf(4) + with(UnlockCrypto.newKeyPair().public as ECPublicKey) {
            listOf(w.affineX, w.affineY).map { it.toByteArray().takeLast(32).toByteArray().let { b -> ByteArray(32 - b.size) + b } }.reduce(ByteArray::plus)
        })
        var requests = 0
        val pc = FakePc { text ->
            when {
                "hello" in text -> {
                    send("""{"type":"ready","pc_name":"PC"}""")
                    send("""{"type":"unlock_key","key":"$pcKey"}""")
                    send("""{"type":"status","locked":true,"away":true}""")
                }
                // La prima volta la schermata di blocco non è ancora pronta.
                "unlock_request" in text -> {
                    val challenge = if (requests++ == 0) "null" else "\"${Base64.getEncoder().encodeToString(ByteArray(32))}\""
                    send("""{"type":"unlock_challenge","challenge":$challenge}""")
                }
                "\"unlock\"" in text -> send("""{"type":"unlock_failed","wrong_password":true,"message":"Errata"}""")
            }
        }
        val server = MockWebServer()
        server.enqueue(MockResponse().withWebSocketUpgrade(pc))
        val client = DashboardClient(server.wsUrl(), "Tel", Store("t"))
        var forgotten = false
        client.onWrongPassword = { forgotten = true }
        val job = launch(Dispatchers.Default) { client.run() }
        client.await { it.locked && it.unlockKey == pcKey }

        val password = "segreta".toByteArray()
        client.unlock(password)
        assertEquals("va azzerata", ByteArray(7).toList(), password.toList())
        client.await { it.notice?.text == "Errata" }
        assertEquals(true, forgotten)
        assertEquals(2, requests)
        assertEquals(true, pc.received.none { "segreta" in it })
        job.cancel()
    }

    private suspend fun connectOverWifi(fingerprint: (ByteArray) -> String): DashboardState? {
        val certificate = HeldCertificate.Builder().commonName("dashboardpc.local").build()
        val pc = FakePc { send("""{"type":"ready","pc_name":"WIFI"}""") }
        val server = MockWebServer()
        server.useHttps(
            HandshakeCertificates.Builder().heldCertificate(certificate).build().sslSocketFactory(),
            false,
        )
        repeat(20) { server.enqueue(MockResponse().withWebSocketUpgrade(pc)) }
        val wifi = WifiInfo(listOf("127.0.0.1"), server.port, fingerprint(certificate.certificate.encoded))
        // Nessuno ascolta sulla porta del cavo.
        val client = DashboardClient("ws://127.0.0.1:1", "Tel", Store("t", wifi), retryDelayMs = 50)
        val job = CoroutineScope(Dispatchers.Default).launch { client.run() }
        return withTimeoutOrNull(3000) { client.state.first { it.phase == Phase.Ready } }
            .also { job.cancel() }
    }

    @Test
    fun fallsBackToWifiOnlyWithTheKnownCertificate() = runBlocking {
        val sha256 = { data: ByteArray ->
            MessageDigest.getInstance("SHA-256").digest(data).joinToString("") { "%02x".format(it) }
        }
        assertEquals("WIFI", connectOverWifi(sha256)?.pcName)
        assertEquals(null, connectOverWifi { "00".repeat(32) })
    }

    @Test
    fun remembersWifiFromCable() = runBlocking {
        val pc = FakePc {
            send("""{"type":"ready","pc_name":"PC"}""")
            send("""{"type":"wifi","info":{"hosts":["10.0.0.2"],"port":38918,"fingerprint":"ab"}}""")
            send("""{"type":"panel","panel":{"title":"Inventor","hint":null,"buttons":[{"id":"b","label":"Linea","icon":"M0 0"}]}}""")
        }
        val server = MockWebServer()
        server.enqueue(MockResponse().withWebSocketUpgrade(pc))
        val store = Store("t")
        val client = DashboardClient(server.wsUrl(), "Tel", store)
        val job = launch(Dispatchers.Default) { client.run() }
        assertEquals("Linea", client.await { it.panel != null }.panel!!.buttons.single().label)
        assertEquals(WifiInfo(listOf("10.0.0.2"), 38918, "ab"), store.wifi)
        job.cancel()
    }
}
