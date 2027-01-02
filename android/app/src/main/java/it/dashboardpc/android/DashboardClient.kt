package it.dashboardpc.android

import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import java.time.Instant
import java.time.ZoneId
import java.time.ZonedDateTime
import java.util.Base64
import java.util.concurrent.TimeUnit

private const val UNLOCK_LIMIT_MS = 20_000L
private const val UNLOCK_RETRY_MS = 500L

sealed interface Phase {
    data object Connecting : Phase
    data class Pairing(val error: String? = null) : Phase
    data object Ready : Phase

    /** Il PC non riconosce più il telefono: bisogna abbinarlo di nuovo via cavo. */
    data object NeedsCable : Phase
    data object Incompatible : Phase
}

data class DashboardState(
    val phase: Phase = Phase.Connecting,
    val pcName: String = "",
    val favorites: List<FavoriteInfo> = emptyList(),
    val windows: List<WindowInfo> = emptyList(),
    /** PNG ricevuti, per identificativo. */
    val icons: Map<String, ByteArray> = emptyMap(),
    val panel: PanelInfo? = null,
    /** Le ultime schede lette da un browser. */
    val tabs: ServerMessage.Tabs? = null,
    val track: MediaInfo? = null,
    /** Immagine della copertina. */
    val cover: ByteArray? = null,
    val volume: VolumeInfo? = null,
    val capture: Capture = Capture(),
    val calendar: CalendarInfo? = null,
    val clock: PcClock = PcClock(),
    val accent: String? = null,
    /** Immagine già sfumata dello sfondo del desktop. */
    val wallpaper: ByteArray? = null,
    /** Chiave del PC per lo sblocco con l'impronta, se attivo. */
    val unlockKey: String? = null,
    val locked: Boolean = false,
    val away: Boolean = false,
    val notice: Notice? = null,
)

/** L'ora del PC: il telefono non è in rete e la sua può essere sbagliata. */
data class PcClock(val aheadMs: Long = 0, val zone: ZoneId = ZoneId.systemDefault()) {
    fun now(): ZonedDateTime = Instant.now().plusMillis(aheadMs).atZone(zone)
}

/** Ogni avviso è un oggetto distinto, così lo stesso testo può ricomparire. */
class Notice(val text: String, val isError: Boolean = true)

/** Ciò che il telefono ricorda del PC abbinato. */
interface PairingStore {
    var token: String?
    var wifi: WifiInfo?
}

/** Mantiene il collegamento con il PC e ne espone lo stato. */
class DashboardClient(
    private val usbUrl: String,
    private val deviceName: String,
    private val pairing: PairingStore,
    private val retryDelayMs: Long = 1000,
) {
    private val http = OkHttpClient.Builder()
        .connectTimeout(3, TimeUnit.SECONDS)
        .readTimeout(0, TimeUnit.SECONDS)
        .pingInterval(5, TimeUnit.SECONDS)
        .build()

    /** Chiamata se il PC rifiuta la password conservata. */
    var onWrongPassword: () -> Unit = {}
    private val challenges = Channel<String?>(Channel.CONFLATED)

    private val _state = MutableStateFlow(DashboardState())
    val state: StateFlow<DashboardState> = _state.asStateFlow()

    @Volatile
    private var socket: WebSocket? = null

    /** Resta collegato finché la coroutine non viene annullata. */
    suspend fun run() {
        while (true) {
            // Prima il cavo; il Wi-Fi solo se l'abbinamento è già avvenuto.
            if (!session(http, usbUrl)) {
                pairing.wifi?.takeIf { pairing.token != null }?.let { wifi ->
                    val pinned = http.trustingOnly(wifi.fingerprint)
                    wifi.hosts.any { session(pinned, "wss://$it:${wifi.port}") }
                }
            }
            delay(retryDelayMs)
        }
    }

    fun send(message: ClientMessage) {
        socket?.send(protocolJson.encodeToString(ClientMessage.serializer(), message))
    }

    /** Passa all'app preferita o la avvia; l'avvio è lento, quindi lo si annuncia. */
    fun open(favorite: FavoriteInfo, newWindow: Boolean) {
        send(ClientMessage.Open(favorite.id, newWindow))
        if (newWindow || !favorite.open) {
            _state.update { it.copy(notice = Notice("Avvio di ${favorite.name}…", isError = false)) }
        }
    }

    fun notify(text: String, isError: Boolean = true) = _state.update { it.copy(notice = Notice(text, isError)) }

    /** Consegna la password alla schermata di blocco del PC, poi la azzera. */
    suspend fun unlock(password: ByteArray) {
        try {
            val key = state.value.unlockKey ?: return
            val challenge = withTimeoutOrNull(UNLOCK_LIMIT_MS) { challenge() }
            if (challenge == null) {
                if (state.value.locked) notify("Il PC non risponde: sbloccalo dalla tastiera")
                return
            }
            val decoder = Base64.getDecoder()
            val message = UnlockCrypto.seal(password, decoder.decode(key), decoder.decode(challenge))
            send(ClientMessage.Unlock(Base64.getEncoder().encodeToString(message)))
        } finally {
            password.fill(0)
        }
    }

    /** Insiste finché la schermata di blocco non è pronta; `null` se nel frattempo il PC si sblocca. */
    private suspend fun challenge(): String? {
        var explained = false
        while (state.value.locked) {
            challenges.tryReceive()
            send(ClientMessage.UnlockRequest)
            withTimeoutOrNull(UNLOCK_RETRY_MS * 4) { challenges.receive() }?.let { return it }
            if (!explained) notify("Premi un tasto sulla tastiera del PC", isError = false)
            explained = true
            delay(UNLOCK_RETRY_MS)
        }
        return null
    }

    fun clearNotice(notice: Notice) =
        _state.update { if (it.notice === notice) it.copy(notice = null) else it }

    /** Una connessione, dall'inizio alla fine. Vero se il PC ha risposto. */
    private suspend fun session(http: OkHttpClient, url: String): Boolean {
        var answered = false
        val incoming = Channel<ServerMessage>(Channel.UNLIMITED)
        val listener = object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                val hello = ClientMessage.Hello(PROTOCOL_VERSION, deviceName, pairing.token)
                webSocket.send(protocolJson.encodeToString(ClientMessage.serializer(), hello))
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                // Un messaggio illeggibile fa chiudere la connessione (onFailure).
                incoming.trySend(protocolJson.decodeFromString(ServerMessage.serializer(), text))
            }

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                webSocket.close(1000, null)
                incoming.close()
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                incoming.close()
            }
        }
        val current = http.newWebSocket(Request.Builder().url(url).build(), listener)
        socket = current
        try {
            for (message in incoming) {
                answered = true
                handle(message)
            }
        } finally {
            socket = null
            current.cancel()
            _state.update {
                // "Incompatibile" resta visibile: il PC chiude subito dopo averlo detto.
                // Durante l'abbinamento si evita di far sparire il tastierino.
                val phase = if (it.phase == Phase.Ready) Phase.Connecting else it.phase
                // Orologio e aspetto servono anche mentre il PC è spento.
                DashboardState(
                    phase = phase,
                    calendar = it.calendar,
                    clock = it.clock,
                    accent = it.accent,
                    wallpaper = it.wallpaper,
                )
            }
        }
        return answered
    }

    private fun handle(message: ServerMessage) {
        when (message) {
            is ServerMessage.Paired -> pairing.token = message.token
            is ServerMessage.Wifi -> pairing.wifi = message.info
            is ServerMessage.UnlockChallenge -> challenges.trySend(message.challenge)
            is ServerMessage.UnlockFailed -> if (message.wrongPassword) onWrongPassword()
            else -> {}
        }
        _state.update {
            when (message) {
                is ServerMessage.Incompatible -> it.copy(phase = Phase.Incompatible)
                ServerMessage.PairRequired ->
                    if (it.phase is Phase.Pairing) it else it.copy(phase = Phase.Pairing())
                is ServerMessage.PairFailed -> it.copy(phase = Phase.Pairing(message.message))
                ServerMessage.Unpaired -> it.copy(phase = Phase.NeedsCable)
                is ServerMessage.Paired, is ServerMessage.Wifi, is ServerMessage.UnlockChallenge -> it
                is ServerMessage.UnlockKey -> it.copy(unlockKey = message.key)
                is ServerMessage.UnlockFailed -> it.copy(notice = Notice(message.message))
                is ServerMessage.Panel -> it.copy(panel = message.panel)
                is ServerMessage.Tabs -> it.copy(tabs = message)
                is ServerMessage.Media -> it.copy(track = message.track)
                is ServerMessage.Cover ->
                    it.copy(cover = message.image?.let(Base64.getDecoder()::decode))
                is ServerMessage.Calendar -> it.copy(
                    calendar = message.calendar,
                    clock = PcClock(
                        message.now - System.currentTimeMillis(),
                        runCatching { ZoneId.of(message.zone) }.getOrDefault(ZoneId.systemDefault()),
                    ),
                )
                is ServerMessage.Theme -> it.copy(accent = message.accent)
                is ServerMessage.Wallpaper ->
                    it.copy(wallpaper = message.image?.let(Base64.getDecoder()::decode))
                is ServerMessage.CaptureChanged -> it.copy(capture = message.capture)
                is ServerMessage.Volume -> it.copy(volume = message.volume)
                // Il PC invia la chiave subito dopo, ma solo se lo sblocco è attivo.
                is ServerMessage.Ready ->
                    it.copy(phase = Phase.Ready, pcName = message.pcName, unlockKey = null)
                is ServerMessage.Icon ->
                    it.copy(icons = it.icons + (message.id to Base64.getDecoder().decode(message.png)))
                is ServerMessage.Favorites -> it.copy(favorites = message.items)
                is ServerMessage.Windows -> it.copy(windows = message.items)
                is ServerMessage.Status -> it.copy(locked = message.locked, away = message.away)
                is ServerMessage.Error -> it.copy(notice = Notice(message.message))
            }
        }
    }
}
