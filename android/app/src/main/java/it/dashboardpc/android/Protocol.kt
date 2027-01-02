package it.dashboardpc.android

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.time.Instant

/** Messaggi scambiati con il PC. Il corrispondente Rust è in `protocol.rs`. */
const val PROTOCOL_VERSION = 7

val protocolJson = Json {
    ignoreUnknownKeys = true
    classDiscriminator = "type"
}

@Serializable
sealed interface ClientMessage {
    @Serializable
    @SerialName("hello")
    data class Hello(val version: Int, val device: String, val token: String?) : ClientMessage

    @Serializable
    @SerialName("pair")
    data class Pair(val code: String) : ClientMessage

    @Serializable
    @SerialName("activate")
    data class Activate(val id: Long) : ClientMessage

    @Serializable
    @SerialName("minimize")
    data class Minimize(val id: Long) : ClientMessage

    @Serializable
    @SerialName("close")
    data class Close(val id: Long) : ClientMessage

    /** Passa all'app preferita, avviandola se è chiusa. */
    @Serializable
    @SerialName("open")
    data class Open(val id: String, @SerialName("new_window") val newWindow: Boolean) : ClientMessage

    /** Preme un pulsante del pannello del programma attivo. */
    @Serializable
    @SerialName("press")
    data class Press(val id: String) : ClientMessage

    @Serializable
    @SerialName("media")
    data class Media(val action: MediaAction) : ClientMessage

    /** Volume generale, da 0 a 100. */
    @Serializable
    @SerialName("volume")
    data class Volume(val level: Int) : ClientMessage

    @Serializable
    @SerialName("mute")
    data class Mute(val muted: Boolean) : ClientMessage

    @Serializable
    @SerialName("block_microphone")
    data class BlockMicrophone(val blocked: Boolean) : ClientMessage

    @Serializable
    @SerialName("block_camera")
    data class BlockCamera(val blocked: Boolean) : ClientMessage

    /** Riduce a icona tutte le finestre, o le riporta, come Win+D. */
    @Serializable
    @SerialName("show_desktop")
    data object ShowDesktop : ClientMessage

    /** Chiede le schede aperte in un browser ([WindowInfo.browser]). */
    @Serializable
    @SerialName("tabs")
    data class Tabs(val browser: String) : ClientMessage

    /** Passa a una scheda e alla sua finestra. */
    @Serializable
    @SerialName("select_tab")
    data class SelectTab(val id: String) : ClientMessage

    /** Blocca il PC, come Win+L. */
    @Serializable
    @SerialName("lock")
    data object Lock : ClientMessage

    /** Chiede la sfida per sbloccare il PC. */
    @Serializable
    @SerialName("unlock_request")
    data object UnlockRequest : ClientMessage

    /** Password cifrata con [UnlockCrypto], in base64. */
    @Serializable
    @SerialName("unlock")
    data class Unlock(val message: String) : ClientMessage
}

@Serializable
sealed interface ServerMessage {
    @Serializable
    @SerialName("incompatible")
    data class Incompatible(val version: Int) : ServerMessage

    @Serializable
    @SerialName("pair_required")
    data object PairRequired : ServerMessage

    /** Via Wi-Fi non ci si può abbinare: serve il cavo. */
    @Serializable
    @SerialName("unpaired")
    data object Unpaired : ServerMessage

    @Serializable
    @SerialName("pair_failed")
    data class PairFailed(val message: String) : ServerMessage

    @Serializable
    @SerialName("paired")
    data class Paired(val token: String) : ServerMessage

    @Serializable
    @SerialName("ready")
    data class Ready(@SerialName("pc_name") val pcName: String) : ServerMessage

    @Serializable
    @SerialName("icon")
    data class Icon(val id: String, val png: String) : ServerMessage

    @Serializable
    @SerialName("favorites")
    data class Favorites(val items: List<FavoriteInfo>) : ServerMessage

    @Serializable
    @SerialName("windows")
    data class Windows(val items: List<WindowInfo>) : ServerMessage

    @Serializable
    @SerialName("panel")
    data class Panel(val panel: PanelInfo? = null) : ServerMessage

    /** Risposta a [ClientMessage.Tabs]. */
    @Serializable
    @SerialName("tabs")
    data class Tabs(
        val browser: String,
        val windows: List<BrowserWindow>,
        val problem: String? = null,
    ) : ServerMessage

    /** Il brano in riproduzione, se sul PC c'è un lettore aperto. */
    @Serializable
    @SerialName("media")
    data class Media(val track: MediaInfo? = null) : ServerMessage

    /** Copertina del brano, in base64. */
    @Serializable
    @SerialName("cover")
    data class Cover(val image: String? = null) : ServerMessage

    /** `null` se il PC non ha un dispositivo audio. */
    @Serializable
    @SerialName("volume")
    data class Volume(val volume: VolumeInfo? = null) : ServerMessage

    /** Microfono e videocamera, se sul PC qualche app li sta usando. */
    @Serializable
    @SerialName("capture")
    data class CaptureChanged(val capture: Capture) : ServerMessage

    /** Impegni dei prossimi giorni, con ora (millisecondi dal 1970) e fuso del PC. */
    @Serializable
    @SerialName("calendar")
    data class Calendar(val now: Long, val zone: String, val calendar: CalendarInfo) : ServerMessage

    /** Il colore principale di Windows, come `#D98C5A`. */
    @Serializable
    @SerialName("theme")
    data class Theme(val accent: String?) : ServerMessage

    /** Sfondo del desktop, già sfumato: PNG in base64. */
    @Serializable
    @SerialName("wallpaper")
    data class Wallpaper(val image: String?) : ServerMessage

    @Serializable
    @SerialName("wifi")
    data class Wifi(val info: WifiInfo? = null) : ServerMessage

    /** Chiave con cui cifrare la password di Windows; `null` se lo sblocco è disattivato. */
    @Serializable
    @SerialName("unlock_key")
    data class UnlockKey(val key: String? = null) : ServerMessage

    /** `null` se la schermata di blocco del PC non è ancora pronta. */
    @Serializable
    @SerialName("unlock_challenge")
    data class UnlockChallenge(val challenge: String? = null) : ServerMessage

    @Serializable
    @SerialName("unlock_failed")
    data class UnlockFailed(
        @SerialName("wrong_password") val wrongPassword: Boolean,
        val message: String,
    ) : ServerMessage

    @Serializable
    @SerialName("status")
    data class Status(val locked: Boolean, val away: Boolean) : ServerMessage

    @Serializable
    @SerialName("error")
    data class Error(val message: String) : ServerMessage
}

@Serializable
data class WindowInfo(
    val id: Long,
    val title: String,
    val app: String,
    val icon: String? = null,
    val active: Boolean,
    val minimized: Boolean,
    /** Il browser di cui si possono elencare le schede. */
    val browser: String? = null,
)

@Serializable
data class BrowserWindow(val id: Long, val tabs: List<BrowserTab>)

@Serializable
data class BrowserTab(
    val id: String,
    val title: String,
    /** Quella visibile nella sua finestra. */
    val active: Boolean,
)

@Serializable
data class FavoriteInfo(
    val id: String,
    val name: String,
    val icon: String? = null,
    val open: Boolean,
    val active: Boolean,
    /** Come [WindowInfo.browser], se è aperto. */
    val browser: String? = null,
)

/** Pulsanti per il programma in primo piano sul PC. */
@Serializable
data class PanelInfo(
    val title: String,
    val hint: String? = null,
    val buttons: List<PanelButton>,
    /** Viste del modello, sempre allo stesso posto. */
    val views: List<PanelButton> = emptyList(),
)

@Serializable
data class PanelButton(
    val id: String,
    val label: String,
    /** Tracciato SVG in un riquadro 24×24. */
    val icon: String,
)

/** Come raggiungere il PC senza cavo. */
@Serializable
data class WifiInfo(
    val hosts: List<String>,
    val port: Int,
    /** SHA-256 del certificato del PC, in esadecimale. */
    val fingerprint: String,
)

@Serializable
enum class MediaAction {
    @SerialName("previous")
    Previous,

    @SerialName("toggle")
    Toggle,

    @SerialName("next")
    Next,
}

@Serializable
data class MediaInfo(
    val title: String,
    val artist: String,
    val playing: Boolean,
    @SerialName("can_previous") val canPrevious: Boolean,
    @SerialName("can_next") val canNext: Boolean,
)

@Serializable
data class VolumeInfo(val level: Int, val muted: Boolean)

@Serializable
data class Capture(val microphone: CaptureState? = null, val camera: CaptureState? = null)

@Serializable
data class CaptureState(
    /** Un'app lo sta usando in questo momento. */
    @SerialName("in_use") val inUse: Boolean,
    val blocked: Boolean,
)

@Serializable
data class CalendarInfo(
    /** Falso se sul PC non è stato aggiunto alcun calendario. */
    val configured: Boolean,
    val events: List<CalendarEvent>,
)

@Serializable
data class CalendarEvent(
    val title: String,
    val location: String,
    /** Millisecondi dal 1970. */
    val start: Long,
    val end: Long,
    @SerialName("all_day") val allDay: Boolean,
) {
    val startsAt: Instant get() = Instant.ofEpochMilli(start)
    val endsAt: Instant get() = Instant.ofEpochMilli(end)
}
