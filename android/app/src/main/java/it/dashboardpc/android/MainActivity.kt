package it.dashboardpc.android

import android.Manifest
import android.app.Application
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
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
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.encodeToString

private const val USB_URL = "ws://127.0.0.1:38917"
private const val CALENDAR_EVERY_MS = 60_000L

class DashboardViewModel(app: Application) : AndroidViewModel(app) {
    private val preferences = app.getSharedPreferences("dashboard", Context.MODE_PRIVATE)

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

    private val calendar = GoogleCalendar(app)
    private val _events = MutableStateFlow<List<CalendarEvent>?>(emptyList())

    /** I prossimi impegni; `null` se manca il permesso. */
    val events = _events.asStateFlow()

    suspend fun refreshCalendar() {
        _events.value = withContext(Dispatchers.IO) { calendar.upcoming() }
    }
}

class MainActivity : ComponentActivity() {
    private val model: DashboardViewModel by viewModels()

    private val calendarPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            if (granted) {
                lifecycleScope.launch { model.refreshCalendar() }
            } else if (!shouldShowRequestPermissionRationale(Manifest.permission.READ_CALENDAR)) {
                // Dopo due rifiuti Android non mostra più la richiesta.
                val details = Settings.ACTION_APPLICATION_DETAILS_SETTINGS
                startActivity(Intent(details, Uri.fromParts("package", packageName, null)))
            }
        }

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
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                while (true) {
                    model.refreshCalendar()
                    delay(CALENDAR_EVERY_MS)
                }
            }
        }
        setContent {
            // Telefono dedicato: il tasto indietro non deve chiudere la dashboard.
            BackHandler {}
            val events by model.events.collectAsStateWithLifecycle()
            val state by model.client.state.collectAsStateWithLifecycle()
            DashboardApp(
                state = state,
                send = model.client::send,
                open = model.client::open,
                clearNotice = model.client::clearNotice,
                setDimmed = ::setDimmed,
                events = events,
                askCalendar = { calendarPermission.launch(Manifest.permission.READ_CALENDAR) },
            )
        }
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
