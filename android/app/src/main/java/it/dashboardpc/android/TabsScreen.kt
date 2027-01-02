package it.dashboardpc.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay

private const val REFRESH_MS = 1_500L

/** Le schede aperte in un browser: un tocco ci passa, e la pagina resta aperta per il prossimo. */
@Composable
internal fun TabsScreen(
    browser: String,
    state: DashboardState,
    send: (ClientMessage) -> Unit,
    close: () -> Unit,
) {
    LaunchedEffect(browser) {
        while (true) {
            send(ClientMessage.Tabs(browser))
            delay(REFRESH_MS)
        }
    }
    val haptics = LocalHapticFeedback.current
    val tabs = state.tabs?.takeIf { it.browser == browser }
    val windows = tabs?.windows.orEmpty().filter { it.tabs.isNotEmpty() }
    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(
                Modifier.height(48.dp).pill().clickable(onClick = close).padding(horizontal = 20.dp),
                contentAlignment = Alignment.Center,
            ) { Text("‹  Indietro", color = TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium) }
            val name = state.windows.firstOrNull { it.browser == browser }?.app.orEmpty()
            SectionTitle("SCHEDE DI ${name.uppercase()}")
        }
        if (windows.isEmpty()) {
            Text(
                if (tabs == null) "Leggo le schede…" else tabs.problem ?: "Nessuna scheda trovata",
                Modifier.plate().padding(horizontal = 16.dp, vertical = 10.dp),
                color = TextPrimary,
                fontSize = 16.sp,
            )
        }
        LazyVerticalGrid(
            columns = GridCells.Adaptive(minSize = 196.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            windows.forEachIndexed { index, window ->
                if (windows.size > 1) {
                    item(key = window.id, span = { GridItemSpan(maxLineSpan) }) {
                        Row { SectionTitle("FINESTRA ${index + 1}") }
                    }
                }
                items(window.tabs, key = { it.id }) { tab ->
                    Box(
                        Modifier
                            .fillMaxWidth()
                            .height(58.dp)
                            .pill(if (tab.active) TileActive else Tile)
                            .clickable {
                                haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                send(ClientMessage.SelectTab(tab.id))
                            }
                            .padding(horizontal = 18.dp),
                        contentAlignment = Alignment.CenterStart,
                    ) {
                        Text(
                            tab.title.ifEmpty { "Senza titolo" },
                            color = TextPrimary,
                            fontSize = 14.sp,
                            lineHeight = 17.sp,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }
    }
}
