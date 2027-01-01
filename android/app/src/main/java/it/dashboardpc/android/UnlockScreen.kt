package it.dashboardpc.android

import android.app.Activity
import android.view.WindowManager
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

private const val FINGERPRINT =
    "M12 4a8 8 0 0 0-8 8v2M20 14v-2a8 8 0 0 0-4-6.9M8 20c.7-2 1-4.500 1-8a3 3 0 0 1 6 0c0 3.500-.3 6-1 8.500" +
        "M12 12c0 4-.3 6.500-1.200 9M17.800 19c.4-1.500.6-3 .7-5M5.500 18.500c.3-1.200.5-2.500.5-4"

/** Lo sblocco del PC visto dall'interfaccia. */
data class UnlockUi(
    /** La password è già sul telefono. */
    val configured: Boolean = false,
    /** Il PC lo permette, ma manca la password. */
    val offered: Boolean = false,
    val start: () -> Unit = {},
    val save: (String) -> Unit = {},
    val decline: () -> Unit = {},
)

/** Il PC è bloccato: si tocca ovunque per usare l'impronta. */
@Composable
internal fun LockedScreen(pcName: String, start: () -> Unit) {
    Column(
        Modifier.fillMaxSize().clickable(onClick = start),
        verticalArrangement = Arrangement.spacedBy(20.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(
            "$pcName è bloccato",
            Modifier.plate(PillShape).padding(horizontal = 28.dp, vertical = 10.dp),
            color = TextPrimary,
            fontSize = 28.sp,
            fontWeight = FontWeight.SemiBold,
        )
        Row(
            Modifier.pill(TileActive).padding(horizontal = 28.dp, vertical = 14.dp),
            horizontalArrangement = Arrangement.spacedBy(14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            VectorIcon(FINGERPRINT, 36.dp, Accent)
            Text("Sblocca con l'impronta", color = TextPrimary, fontSize = 18.sp)
        }
    }
}

/** Unico posto in cui si digita la password di Windows. */
@Composable
internal fun UnlockSetupScreen(unlock: UnlockUi) {
    var password by remember { mutableStateOf("") }
    val valid = password.toByteArray().size in 1..UnlockCrypto.MAX_PASSWORD
    val save = { if (valid) unlock.save(password) }
    HideFromScreenshots()
    Column(
        Modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState()).plate().padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text("Sblocca il PC con l'impronta", color = TextPrimary, fontSize = 22.sp, fontWeight = FontWeight.SemiBold)
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                value = password,
                onValueChange = { password = it },
                modifier = Modifier.width(340.dp).semantics { contentDescription = "Password di Windows" },
                placeholder = { Text("Password di Windows", color = TextSecondary) },
                singleLine = true,
                shape = PillShape,
                visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = KeyboardOptions(
                    autoCorrectEnabled = false,
                    keyboardType = KeyboardType.Password,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions { save() },
                colors = OutlinedTextFieldDefaults.colors(
                    focusedTextColor = TextPrimary,
                    unfocusedTextColor = TextPrimary,
                    focusedBorderColor = Accent,
                    unfocusedBorderColor = Accent,
                    cursorColor = Accent,
                ),
            )
            TextPill("Salva", if (valid) TileActive else Tile) { save() }
            TextPill("Non ora", Tile, unlock.decline)
        }
        Text(
            "Scrivi la password dell'account, non il PIN. Resta cifrata su questo telefono e si apre solo con la tua " +
                "impronta: il PC non la salva. Chiunque abbia un'impronta registrata qui potrà sbloccare il PC.",
            Modifier.widthIn(max = 640.dp),
            color = TextSecondary,
            fontSize = 15.sp,
        )
    }
}

@Composable
private fun TextPill(label: String, color: Color, onClick: () -> Unit) {
    Box(
        Modifier.height(52.dp).pill(color).clickable(onClick = onClick).padding(horizontal = 24.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.Medium)
    }
}

/** Mentre si digita la password, niente catture dello schermo. */
@Composable
private fun HideFromScreenshots() {
    val window = (LocalView.current.context as? Activity)?.window
    DisposableEffect(window) {
        window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        onDispose { window?.clearFlags(WindowManager.LayoutParams.FLAG_SECURE) }
    }
}
