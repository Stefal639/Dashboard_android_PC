package it.dashboardpc.android

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/** Messaggi scambiati con il PC. Il corrispondente Rust è in `protocol.rs`. */
const val PROTOCOL_VERSION = 3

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

    @Serializable
    @SerialName("wifi")
    data class Wifi(val info: WifiInfo? = null) : ServerMessage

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
)

@Serializable
data class FavoriteInfo(
    val id: String,
    val name: String,
    val icon: String? = null,
    val open: Boolean,
    val active: Boolean,
)

/** Pulsanti per il programma in primo piano sul PC. */
@Serializable
data class PanelInfo(
    val title: String,
    val hint: String? = null,
    val buttons: List<PanelButton>,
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
