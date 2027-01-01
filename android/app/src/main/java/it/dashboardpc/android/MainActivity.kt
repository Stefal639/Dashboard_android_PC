package it.dashboardpc.android

import android.app.Application
import android.content.Context
import android.os.Build
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.getValue
import androidx.core.content.edit
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.launch
import kotlinx.serialization.encodeToString

private const val USB_URL = "ws://127.0.0.1:38917"

class DashboardViewModel(app: Application) : AndroidViewModel(app) {
    private val preferences = app.getSharedPreferences("dashboard", Context.MODE_PRIVATE)

    val vault = UnlockVault(preferences)

    val client = DashboardClient(
        usbUrl = USB_URL,
        deviceName = "${Build.MANUFACTURER} ${Build.MODEL}",
        pairing = object : PairingStore {
            override var token: String?
                get() = preferences.getString("token", null)
                set(value) = preferences.edit { putString("token", value) }
            override var wifi: WifiInfo?
                get() = preferences.getString("wifi", null)?.let(protocolJson::decodeFromString)
                set(value) =
                    preferences.edit { putString("wifi", value?.let(protocolJson::encodeToString)) }
        },
    )
}

class MainActivity : ComponentActivity() {
    private val model: DashboardViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            window.attributes = window.attributes.apply {
                layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
        hideSystemBars()

        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) { model.client.run() }
        }
        model.client.onWrongPassword = model.vault::forget
        setContent {
            // Telefono dedicato: il tasto indietro non deve chiudere la dashboard.
            BackHandler {}
            val state by model.client.state.collectAsStateWithLifecycle()
            DashboardApp(
                state = state,
                send = model.client::send,
                open = model.client::open,
                clearNotice = model.client::clearNotice,
                setDimmed = ::setDimmed,
                unlock = unlockUi(state.unlockKey),
            )
        }
    }

    private fun unlockUi(pcKey: String?): UnlockUi {
        val (client, vault) = model.client to model.vault
        if (pcKey == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.P || !vault.isSupported(this)) return UnlockUi()
        val configured = vault.isConfigured(pcKey)
        return UnlockUi(
            configured = configured,
            offered = !configured && !vault.isDeclined(pcKey),
            start = {
                vault.reveal(this, { password -> lifecycleScope.launch { client.unlock(password) } }, client::notify)
            },
            save = { password ->
                val done = { client.notify("Fatto: ora puoi sbloccare il PC con l'impronta", isError = false) }
                vault.save(this, pcKey, password.toByteArray(), done, client::notify)
            },
            decline = { vault.decline(pcKey) },
        )
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) hideSystemBars()
    }

    private fun hideSystemBars() {
        WindowCompat.getInsetsController(window, window.decorView).apply {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            hide(WindowInsetsCompat.Type.systemBars())
        }
    }

    private fun setDimmed(dimmed: Boolean) {
        window.attributes = window.attributes.apply {
            screenBrightness =
                if (dimmed) 0.1f else WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
        }
    }
}
