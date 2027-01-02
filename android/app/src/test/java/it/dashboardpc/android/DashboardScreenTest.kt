package it.dashboardpc.android

import android.graphics.Bitmap
import android.graphics.Canvas
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.swipeRight
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.ByteArrayOutputStream
import java.io.File
import java.time.Instant
import java.time.ZoneId

/** Oltre a verificare i tocchi, salva gli screenshot in `build/screenshots`. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w800dp-h360dp-land-xhdpi")
class DashboardScreenTest {
    @get:Rule
    val compose = createComposeRule()

    private val sent = mutableListOf<ClientMessage>()
    private val opened = mutableListOf<Pair<String, Boolean>>()
    private var dimmed = false

    private fun show(state: DashboardState, unlock: UnlockUi = UnlockUi()) = compose.setContent {
        DashboardApp(state, sent::add, { f, new -> opened += f.id to new }, {}, { dimmed = it }, unlock)
    }

    private fun screenshot(name: String) {
        val file = File("build/screenshots/$name.png").apply { parentFile!!.mkdirs() }
        // captureToImage() va in timeout con Robolectric: si disegna la vista a mano.
        val view = (compose.onRoot().fetchSemanticsNode().root as ViewRootForTest).view
        val bitmap = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
        compose.runOnUiThread { view.draw(Canvas(bitmap)) }
        file.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private val ready = DashboardState(
        phase = Phase.Ready,
        pcName = "UFFICIO",
        accent = "#D98C5A",
        wallpaper = wallpaper(),
        favorites = listOf(
            FavoriteInfo("inv", "Autodesk Inventor", null, open = true, active = true),
            FavoriteInfo("xls", "Excel", null, open = true, active = false),
            FavoriteInfo("out", "Outlook", null, open = true, active = false),
            FavoriteInfo("calc", "Calcolatrice", null, open = false, active = false),
            FavoriteInfo("teams", "Teams", null, open = false, active = false),
        ),
        windows = listOf(
            WindowInfo(1, "Staffa.ipt", "Autodesk Inventor", null, active = true, minimized = false),
            WindowInfo(2, "Preventivo 2027 revisione finale.xlsx", "Excel", null, active = false, minimized = false),
            WindowInfo(3, "Posta in arrivo", "Outlook", null, active = false, minimized = true),
            WindowInfo(4, "Nuova scheda", "Google Chrome", null, active = false, minimized = false),
            WindowInfo(5, "Documenti", "Esplora risorse", null, active = false, minimized = false),
            WindowInfo(6, "Appunti", "Blocco note", null, active = false, minimized = false),
        ),
    )

    @Test
    fun tapSwitchesAndLongPressOffersActions() {
        show(ready)
        screenshot("finestre")
        compose.onNodeWithText("Posta in arrivo").performClick()
        compose.onNodeWithText("Nuova scheda").performTouchInput { longClick() }
        screenshot("menu")
        compose.onNodeWithText("Chiudi").performClick()
        compose.onNodeWithText("Nuova scheda").assertExists()
        assertEquals(listOf(ClientMessage.Activate(3), ClientMessage.Close(4)), sent)
    }

    @Test
    fun favoritesOpenOrStartNewWindow() {
        show(ready)
        compose.onNodeWithText("Calcolatrice").performClick()
        compose.onNodeWithText("Teams").performTouchInput { longClick() }
        assertEquals(listOf("calc" to false, "teams" to true), opened)
    }

    @Test
    fun tappingABrowserShowsItsTabs() {
        fun tab(id: Int, title: String, active: Boolean = false) = BrowserTab("4/$id", title, active)
        val titles = listOf("Posta in arrivo (3) - Gmail", "Google Calendar - Settimana", "Ordine 2214 | Portale fornitori di viteria e minuteria", "YouTube", "Listino acciai 2027")
        val first = BrowserWindow(4, listOf(tab(0, "Meet - Riunione commessa", active = true)) + titles.mapIndexed { i, t -> tab(i + 1, t) })
        val second = BrowserWindow(7, listOf(BrowserTab("7/1", "Meteo", true)))
        val windows = ready.windows.map { if (it.id == 4L) it.copy(browser = "chrome.exe") else it }
        var state by mutableStateOf(ready.copy(windows = windows))
        compose.setContent { DashboardApp(state, sent::add, { f, new -> opened += f.id to new }, {}, {}) }
        compose.onNodeWithText("Nuova scheda").performClick()
        compose.onNodeWithText("Leggo le schede…").assertExists()
        assertEquals(listOf(ClientMessage.Activate(4), ClientMessage.Tabs("chrome.exe")), sent)
        state = state.copy(
            tabs = ServerMessage.Tabs("chrome.exe", listOf(first, second)),
            windows = windows.map { it.copy(active = it.id == 4L) },
        )
        compose.onNodeWithText("YouTube").performClick()
        compose.waitForIdle()
        screenshot("schede")
        assertTrue(ClientMessage.SelectTab("4/4") in sent)
        compose.onNodeWithText("‹  Indietro").performClick()
        compose.onNodeWithText("Posta in arrivo").assertExists()

        // Passando a un altro programma sul PC la pagina si chiude da sola.
        compose.onNodeWithText("Nuova scheda").performClick()
        compose.onNodeWithText("YouTube").assertExists()
        state = state.copy(windows = windows)
        compose.onNodeWithText("YouTube").assertDoesNotExist()
    }

    @Test
    fun panelTakesTheCenterAndKeepsSwitching() {
        // Le stesse icone usate dal PC.
        val icons = Json.parseToJsonElement(File("../../pc/ui/icons.json").readText()).jsonObject
        fun button(label: String, icon: String) =
            PanelButton(label, label, icons.getValue(icon).jsonPrimitive.content)
        val buttons = listOf(
            button("Linea", "line"), button("Cerchio", "circle"), button("Rettangolo", "rect"),
            button("Arco", "arc"), button("Quota", "dimension"), button("Taglia", "trim"),
            button("Estendi", "extend"), button("Offset", "offset"), button("Specchio", "mirror"),
            button("Raccordo", "fillet"), button("Proietta geometria", "project"),
            button("Poligono", "polygon"), button("Spline", "spline"), button("Fine schizzo", "check"),
        )
        val views = listOf(
            button("Isometrica", "view-iso"), button("Frontale", "view-front"), button("Dall'alto", "view-top"),
            button("Destra", "view-right"), button("Faccia", "view-face"), button("Tutto", "zoom"),
        )
        show(
            playing.copy(
                panel = PanelInfo("Inventor – Schizzo", null, buttons, views),
                capture = Capture(CaptureState(inUse = true, blocked = true), CaptureState(inUse = true, blocked = false)),
            ),
        )
        screenshot("inventor")
        compose.onNodeWithText("Dall'alto").performClick()
        assertEquals(listOf<ClientMessage>(ClientMessage.Press("Dall'alto")), sent)
        sent.clear()
        compose.onNodeWithText("Cerchio").performClick()
        compose.onNodeWithText("Posta in arrivo").performClick()
        compose.onNodeWithText("Staffa.ipt").performTouchInput { longClick() }
        compose.onNodeWithText("Minimizza").performClick()
        val expected =
            listOf(ClientMessage.Press("Cerchio"), ClientMessage.Activate(3), ClientMessage.Minimize(1))
        assertEquals(expected, sent)
    }

    private val playing = ready.copy(
        track = MediaInfo("Nuvole bianche", "Ludovico Einaudi", playing = true, canPrevious = false, canNext = true),
        cover = cover(),
        volume = VolumeInfo(40, muted = false),
    )

    @Test
    fun showsTheDesktop() {
        show(ready)
        compose.onNodeWithContentDescription("Mostra desktop").performClick()
        assertEquals(listOf<ClientMessage>(ClientMessage.ShowDesktop), sent)
    }

    @Test
    fun darkAccentsAreLightened() {
        assertEquals(Color(0xFFD98C5A), parseAccent("#D98C5A"))
        listOf("#000000", "#1A0A3C").forEach { assertTrue(it, parseAccent(it).luminance() >= 0.3f) }
        assertEquals(parseAccent(null), parseAccent("boh"))
    }

    /** Un paesaggio chiaro: il caso più difficile per la leggibilità. */
    private fun wallpaper(): ByteArray {
        val bitmap = Bitmap.createBitmap(1920, 1080, Bitmap.Config.ARGB_8888)
        val pixels = IntArray(1920 * 1080) { i ->
            val (x, y) = i % 1920 / 20 to i / 1920 / 20
            // Le righe sottili mostrano se l'immagine resta nitida.
            if (i % 1920 % 160 < 2) android.graphics.Color.WHITE else android.graphics.Color.rgb(255 - y * 2, 240 - x, 150 + x)
        }
        bitmap.setPixels(pixels, 0, 1920, 0, 0, 1920, 1080)
        return ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
    }

    private fun cover(): ByteArray {
        val bitmap = Bitmap.createBitmap(300, 300, Bitmap.Config.ARGB_8888)
        bitmap.eraseColor(0xFF7A4E8A.toInt())
        return ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
    }

    @Test
    fun controlsTheCurrentTrack() {
        show(playing)
        screenshot("musica")
        compose.onNodeWithContentDescription("Pausa").performClick()
        compose.onNodeWithContentDescription("Precedente").performClick() // Non disponibile.
        compose.onNodeWithContentDescription("Successivo").performClick()
        val expected = listOf(ClientMessage.Media(MediaAction.Toggle), ClientMessage.Media(MediaAction.Next))
        assertEquals(expected, sent)
    }

    @Test
    fun volumeSliderFollowsTheFingerAndClosesItself() {
        val buttons = listOf(PanelButton("a", "Linea", "M5 19L19 5"))
        show(playing.copy(panel = PanelInfo("Inventor – Schizzo", null, buttons)))
        compose.onRoot().performTouchInput { swipeRight() }
        compose.onNodeWithContentDescription("Volume").performClick()
        compose.onNodeWithContentDescription("Regola volume").performTouchInput { down(bottomCenter) }
        compose.onNodeWithContentDescription("Regola volume").performTouchInput { moveTo(center) }
        compose.waitForIdle()
        screenshot("volume")
        compose.onNodeWithContentDescription("Regola volume").performTouchInput { up() }
        compose.waitForIdle()
        assertEquals(ClientMessage.Volume(50), sent.last())
        compose.onNodeWithContentDescription("Disattiva audio").performClick()
        assertEquals(ClientMessage.Mute(true), sent.last())
        compose.mainClock.advanceTimeBy(6_000)
        compose.onNodeWithContentDescription("Pausa").assertExists()
    }

    @Test
    fun meetingButtonsAppearOnlyWhenNeeded() {
        var state by mutableStateOf(playing)
        compose.setContent { DashboardApp(state, sent::add, { _, _ -> }, {}, {}) }
        compose.onNodeWithContentDescription("Blocca microfono").assertDoesNotExist()
        state = playing.copy(capture = Capture(microphone = CaptureState(inUse = true, blocked = false)))
        compose.onNodeWithContentDescription("Blocca microfono").performClick()
        compose.onNodeWithContentDescription("Blocca videocamera").assertDoesNotExist()
        state = ready.copy(capture = Capture(camera = CaptureState(inUse = false, blocked = true)))
        compose.onNodeWithContentDescription("Sblocca videocamera").performClick()
        assertEquals(listOf(ClientMessage.BlockMicrophone(true), ClientMessage.BlockCamera(false)), sent)
    }

    @Test
    fun swipingRightOffersToLock() {
        show(playing)
        compose.onRoot().performTouchInput { swipeLeft() }
        compose.onNodeWithText("Blocca il PC").assertDoesNotExist()
        // Riportare indietro l'elenco delle finestre non deve far comparire nulla.
        compose.onNodeWithText("Preventivo 2027 revisione finale.xlsx").performTouchInput { swipeLeft(400f, 0f) }
        compose.onNodeWithText("Blocca il PC").assertDoesNotExist()
        // Anche partendo da un elenco che scorre in orizzontale.
        compose.onNodeWithText("Teams").performTouchInput { swipeRight(startX = 0f, endX = 500f) }
        compose.onNodeWithText("Blocca il PC").assertExists()
        screenshot("blocco")
        assertEquals("lo scorrimento da solo non deve fare nulla", emptyList<ClientMessage>(), sent)
        compose.onNodeWithText("Blocca il PC").performClick()
        assertEquals(listOf<ClientMessage>(ClientMessage.Lock), sent)
        assertEquals(emptyList<Pair<String, Boolean>>(), opened)
        compose.onNodeWithContentDescription("Pausa").performTouchInput { swipeRight(startX = 0f, endX = 500f) }
        compose.onNodeWithText("Blocca il PC").assertExists()
        compose.mainClock.advanceTimeBy(6_000)
        compose.onNodeWithText("Blocca il PC").assertDoesNotExist()
    }

    @Test
    fun mediaBarLeavesRoomToTheFunctionsUntilSwiped() {
        var state by mutableStateOf(playing.copy(panel = PanelInfo("Inventor", "Non è ancora pronto", emptyList())))
        compose.setContent { DashboardApp(state, sent::add, { _, _ -> }, {}, {}) }
        val pause = compose.onNodeWithContentDescription("Pausa")
        pause.assertDoesNotExist()
        screenshot("barra-chiusa")
        compose.onRoot().performTouchInput { swipeRight() }
        pause.assertExists()
        compose.onNodeWithText("Blocca il PC").assertDoesNotExist()
        compose.waitForIdle()
        screenshot("barra-aperta")
        compose.onRoot().performTouchInput { swipeLeft() }
        pause.assertDoesNotExist()
        // Da aperta, un altro scorrimento offre il blocco.
        compose.onRoot().performTouchInput { swipeRight() }
        compose.onRoot().performTouchInput { swipeRight() }
        compose.onNodeWithText("Blocca il PC").assertExists()
        compose.mainClock.advanceTimeBy(12_000)
        pause.assertDoesNotExist()
        // In riunione il microfono resta a portata di mano anche così.
        state = state.copy(capture = Capture(microphone = CaptureState(inUse = true, blocked = false)))
        compose.onNodeWithContentDescription("Blocca microfono").performClick()
        assertEquals(listOf<ClientMessage>(ClientMessage.BlockMicrophone(true)), sent)
        state = playing
        pause.assertExists()
    }

    @Test
    fun clockShowsEventsWhenIdle() {
        val now = Instant.now()
        fun event(title: String, minutes: Long, place: String = "") =
            now.toEpochMilli().plus(minutes * 60_000).let { CalendarEvent(title, place, it, it + 3_600_000, false) }
        val events = listOf(
            event("Riunione commessa 214", 12, "Sala riunioni"),
            event("Chiamata fornitore", 26 * 60),
            event("Consegna disegni", 50 * 60),
        )
        show(ready.copy(locked = true, away = true, calendar = CalendarInfo(true, events)))
        compose.waitForIdle()
        screenshot("orologio")
        compose.onNodeWithText("Riunione commessa 214").assertExists()
    }

    @Test
    fun clockFollowsThePcAndExplainsCalendars() {
        val wrong = PcClock(aheadMs = 0, ZoneId.of("Asia/Tokyo"))
        show(ready.copy(away = true, clock = wrong, calendar = CalendarInfo(false, emptyList())))
        compose.onNodeWithText("Calendari", substring = true).assertExists()
        compose.onNodeWithText(TIME.format(wrong.now())).assertExists()
    }

    @Test
    fun keypadSubmitsAfterSixDigits() {
        show(DashboardState(phase = Phase.Pairing("Codice errato, riprova")))
        "1290".forEach { compose.onNodeWithText(it.toString()).performClick() }
        screenshot("abbinamento")
        compose.onNodeWithText("⌫").performClick()
        "456".forEach { compose.onNodeWithText(it.toString()).performClick() }
        assertEquals(listOf<ClientMessage>(ClientMessage.Pair("129456")), sent)
    }

    @Test
    fun dimsWhenAwayAndFirstTouchOnlyWakes() {
        show(ready.copy(away = true))
        compose.waitForIdle()
        assertEquals(true, dimmed)
        compose.onRoot().performTouchInput { down(center); up() }
        compose.waitForIdle()
        assertEquals(false, dimmed)
        assertEquals(emptyList<ClientMessage>(), sent)
    }

    @Test
    fun tapOnTheLockedClockAsksForTheFingerprint() {
        var started = 0
        show(ready.copy(locked = true, away = true), UnlockUi(configured = true, start = { started++ }))
        compose.waitForIdle()
        compose.onRoot().performTouchInput { down(center); up() }
        compose.waitForIdle()
        assertEquals(1, started)
        screenshot("sblocco")
        compose.onNodeWithText("Sblocca con l'impronta").performClick()
        assertEquals(2, started)
    }

    @Test
    fun passwordIsTypedOnlyOnThePhone() {
        val saved = mutableListOf<String>()
        var declined = false
        show(ready, UnlockUi(offered = true, save = saved::add, decline = { declined = true }))
        compose.onNodeWithText("Salva").performClick()
        assertEquals("vuota non si salva", emptyList<String>(), saved)
        compose.onNodeWithContentDescription("Password di Windows").performTextInput("prova")
        screenshot("password")
        val shown = compose.onNodeWithContentDescription("Password di Windows").fetchSemanticsNode()
        assertEquals("•".repeat(5), shown.config[SemanticsProperties.EditableText].text)
        compose.onNodeWithText("Salva").performClick()
        assertEquals(listOf("prova"), saved)
        compose.onNodeWithText("Non ora").performClick()
        assertEquals(true, declined)
        assertEquals(emptyList<ClientMessage>(), sent)
    }
}
