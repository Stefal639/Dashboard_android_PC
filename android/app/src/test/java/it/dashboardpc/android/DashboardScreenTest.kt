package it.dashboardpc.android

import android.graphics.Bitmap
import android.graphics.Canvas
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

/** Oltre a verificare i tocchi, salva gli screenshot in `build/screenshots`. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w800dp-h360dp-land-xhdpi")
class DashboardScreenTest {
    @get:Rule
    val compose = createComposeRule()

    private val sent = mutableListOf<ClientMessage>()
    private val opened = mutableListOf<Pair<String, Boolean>>()
    private var dimmed = false

    private fun show(state: DashboardState) =
        compose.setContent { DashboardApp(state, sent::add, { f, new -> opened += f.id to new }, {}, { dimmed = it }) }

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
}
