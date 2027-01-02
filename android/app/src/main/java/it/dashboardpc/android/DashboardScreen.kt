package it.dashboardpc.android

import android.graphics.BitmapFactory
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay


private const val DIM_AFTER_DISCONNECT_MS = 60_000L
private const val AWAKE_AFTER_TOUCH_MS = 30_000L
private const val NOTICE_MS = 4_000L
private const val TILE_MENU_MS = 5_000L

@Composable
fun DashboardApp(
    state: DashboardState,
    send: (ClientMessage) -> Unit,
    open: (favorite: FavoriteInfo, newWindow: Boolean) -> Unit,
    clearNotice: (Notice) -> Unit,
    setDimmed: (Boolean) -> Unit,
    unlock: UnlockUi = UnlockUi(),
) {
    val accent = remember(state.accent) { parseAccent(state.accent) }
    CompositionLocalProvider(LocalAccent provides accent) {
        Box(Modifier.fillMaxSize().background(Background)) {
            Wallpaper(state.wallpaper)
            Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.displayCutout).padding(12.dp)) {
                when (val phase = state.phase) {
                    Phase.Connecting -> Message(
                        "In attesa del PC…",
                        "Avvia DashboardPC su Windows e collega il cavo USB, oppure attiva il Wi-Fi.",
                    )
                    Phase.NeedsCable -> Message(
                        "Telefono non abbinato",
                        "Collega il cavo USB per abbinarlo di nuovo al PC.",
                    )
                    Phase.Incompatible -> Message(
                        "Versioni diverse",
                        "Aggiorna sia l'app sul telefono sia DashboardPC sul PC.",
                    )
                    is Phase.Pairing -> PairingScreen(phase) { send(ClientMessage.Pair(it)) }
                    Phase.Ready -> ReadyScreen(state, send, open, unlock)
                }
            }
            val canUnlock = state.phase == Phase.Ready && state.locked && unlock.configured
            IdleScreen(state, setDimmed, touched = { if (canUnlock) unlock.start() }) {
                ClockScreen(state.calendar, state.clock)
            }
            // Sopra l'orologio, altrimenti durante lo sblocco non si vedrebbe.
            state.notice?.let { notice ->
                LaunchedEffect(notice) {
                    delay(NOTICE_MS)
                    clearNotice(notice)
                }
                Text(
                    notice.text,
                    Modifier
                        .align(Alignment.BottomCenter)
                        .padding(12.dp)
                        .pill(if (notice.isError) Danger else TileActive)
                        .padding(horizontal = 20.dp, vertical = 12.dp),
                    color = TextPrimary,
                    fontSize = 16.sp,
                )
            }
        }
    }
}

/** Lo sfondo del desktop, com'è: il testo ha sempre un fondo scuro suo. */
@Composable
private fun Wallpaper(picture: ByteArray?) {
    Crossfade(picture, animationSpec = tween(1_500), label = "sfondo") { current ->
        val image = remember(current) {
            current?.let { BitmapFactory.decodeByteArray(it, 0, it.size) }?.asImageBitmap()
        }
        if (image != null) {
            Image(
                image,
                contentDescription = null,
                Modifier.fillMaxSize(),
                contentScale = ContentScale.Crop,
                filterQuality = FilterQuality.High,
            )
        }
    }
}

/** Sostituisce la dashboard quando nessuno usa il PC; un tocco la riporta per un po'. */
@Composable
private fun IdleScreen(
    state: DashboardState,
    setDimmed: (Boolean) -> Unit,
    touched: () -> Unit,
    content: @Composable () -> Unit,
) {
    val delayMs = when {
        state.phase == Phase.Connecting -> DIM_AFTER_DISCONNECT_MS
        state.phase == Phase.Ready && state.away -> 0L
        else -> null
    }
    var dimmed by remember { mutableStateOf(false) }
    val currentTouched by rememberUpdatedState(touched)
    var touches by remember { mutableIntStateOf(0) }
    LaunchedEffect(delayMs) {
        dimmed = false
        if (delayMs != null) {
            delay(delayMs)
            dimmed = true
        }
    }
    LaunchedEffect(touches) {
        if (touches > 0) {
            dimmed = false
            delay(AWAKE_AFTER_TOUCH_MS)
            dimmed = delayMs != null
        }
    }
    LaunchedEffect(dimmed) { setDimmed(dimmed) }
    if (dimmed) {
        // Il tocco che riaccende non deve premere il pulsante sottostante.
        Box(
            Modifier
                .fillMaxSize()
                .background(Color.Black)
                .pointerInput(Unit) { detectTapGestures { touches++; currentTouched() } },
        ) { content() }
    }
}

@Composable
private fun Message(title: String, detail: String) {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Column(
            Modifier.plate().padding(horizontal = 32.dp, vertical = 20.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(title, color = TextPrimary, fontSize = 28.sp, fontWeight = FontWeight.SemiBold)
            Spacer(Modifier.height(8.dp))
            Text(detail, color = TextSecondary, fontSize = 17.sp, textAlign = TextAlign.Center)
        }
    }
}

@Composable
private fun ReadyScreen(
    state: DashboardState,
    send: (ClientMessage) -> Unit,
    open: (FavoriteInfo, Boolean) -> Unit,
    unlock: UnlockUi,
) {
    if (state.locked && unlock.configured) {
        LockedScreen(state.pcName, unlock.start)
        return
    }
    if (state.locked) {
        Message("${state.pcName} è bloccato", "Sblocca il PC per usare la dashboard.")
        return
    }
    if (unlock.offered) {
        UnlockSetupScreen(unlock)
        return
    }
    // Toccando un browser lo si porta in primo piano e se ne vedono le schede.
    var browser by remember { mutableStateOf<String?>(null) }
    val openOrList = { favorite: FavoriteInfo, newWindow: Boolean ->
        open(favorite, newWindow)
        if (!newWindow && favorite.open) browser = favorite.browser
    }
    val switch = { message: ClientMessage ->
        send(message)
        if (message is ClientMessage.Activate) browser = state.windows.find { it.id == message.id }?.browser
    }
    ClosesWithBrowser(browser, state.windows) { browser = null }
    // Con le funzioni di un programma lo spazio serve a loro: la barra si richiama.
    val collapsible = state.panel != null
    var mediaOpen by remember(collapsible) { mutableStateOf(false) }
    LockSwipe(
        lock = { send(ClientMessage.Lock) },
        swipedRight = { (collapsible && !mediaOpen).also { if (it) mediaOpen = true } },
        swipedLeft = { mediaOpen.also { mediaOpen = false } },
    ) {
        Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            if (!collapsible) {
                MediaColumn(state, send)
            } else {
                AnimatedVisibility(mediaOpen) {
                    ClosesWhenUnused(close = { mediaOpen = false }) { MediaColumn(state, send) }
                }
                if (!mediaOpen) CollapsedMedia(state.capture, send)
            }
            Box(Modifier.weight(1f)) {
                val panel = state.panel
                val shown = browser
                if (shown != null) {
                    TabsScreen(shown, state, send) { browser = null }
                } else if (panel != null) {
                    PanelScreen(state, panel, switch, openOrList)
                } else {
                    AppsScreen(state, switch, openOrList)
                }
            }
            val views = state.panel?.views.orEmpty()
            if (views.isNotEmpty() && browser == null) ViewColumn(views, send)
        }
    }
}

/** Chiude la pagina delle schede se il browser si chiude, o se sul PC si passa a un altro programma. */
@Composable
private fun ClosesWithBrowser(browser: String?, windows: List<WindowInfo>, close: () -> Unit) {
    val active = windows.find { it.active }
    val closed = windows.none { it.browser == browser }
    var reached by remember(browser) { mutableStateOf(false) }
    LaunchedEffect(browser, active, closed) {
        when {
            browser == null -> {}
            closed -> close()
            active?.browser == browser -> reached = true
            active != null && reached -> close()
        }
    }
}

@Composable
private fun AppsScreen(
    state: DashboardState,
    send: (ClientMessage) -> Unit,
    open: (FavoriteInfo, Boolean) -> Unit,
) {
    Column(Modifier.fillMaxSize()) {
        if (state.favorites.isNotEmpty()) {
            SectionTitle("PREFERITE")
            LazyRow(Modifier.pill(shape = TileShape), contentPadding = PaddingValues(5.dp)) {
                items(state.favorites, key = { it.id }) { favorite ->
                    FavoriteTile(
                        favorite = favorite,
                        png = favorite.icon?.let(state.icons::get),
                        onClick = { open(favorite, false) },
                        onLongClick = { open(favorite, true) },
                    )
                }
            }
            Spacer(Modifier.height(12.dp))
        }
        if (state.windows.isEmpty()) {
            Message("Nessuna finestra aperta", state.pcName)
        } else {
            SectionTitle("APERTE")
            WindowGrid(state, send)
        }
    }
}

/** Concentrica al riquadro che la contiene. */
private val InnerShape = RoundedCornerShape(23.dp)

/** Le funzioni del programma attivo al centro; il resto si riduce ai bordi. */
@Composable
private fun PanelScreen(
    state: DashboardState,
    panel: PanelInfo,
    send: (ClientMessage) -> Unit,
    open: (FavoriteInfo, Boolean) -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (state.favorites.isNotEmpty()) {
            LazyRow(Modifier.pill(), contentPadding = PaddingValues(horizontal = 10.dp, vertical = 3.dp)) {
                items(state.favorites, key = { it.id }) { favorite ->
                    FavoriteTile(
                        favorite = favorite,
                        png = favorite.icon?.let(state.icons::get),
                        compact = true,
                        onClick = { open(favorite, false) },
                        onLongClick = { open(favorite, true) },
                    )
                }
            }
        }
        Column(Modifier.weight(1f).fillMaxWidth()) {
            SectionTitle(panel.title.uppercase())
            if (panel.hint != null) {
                Text(
                    panel.hint,
                    Modifier.padding(bottom = 6.dp).plate().padding(horizontal = 16.dp, vertical = 10.dp),
                    color = TextPrimary,
                    fontSize = 16.sp,
                )
            }
            LazyVerticalGrid(
                columns = GridCells.Adaptive(minSize = 104.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                items(panel.buttons, key = { it.id }) { button ->
                    FunctionTile(button) {
                        haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                        send(ClientMessage.Press(button.id))
                    }
                }
            }
        }
        WindowStrip(state, send)
    }
}

/** Viste del modello lungo il bordo destro, da premere senza guardare. */
@Composable
private fun ViewColumn(views: List<PanelButton>, send: (ClientMessage) -> Unit) {
    val haptics = LocalHapticFeedback.current
    Column(Modifier.width(72.dp).fillMaxHeight(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        views.forEach { view ->
            Column(
                Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .pill(shape = TileShape)
                    .clickable {
                        haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                        send(ClientMessage.Press(view.id))
                    },
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                VectorIcon(view.icon, 26.dp, Accent)
                Text(view.label, color = TextPrimary, fontSize = 11.sp, lineHeight = 13.sp, maxLines = 1)
            }
        }
    }
}

@Composable
private fun FunctionTile(button: PanelButton, onClick: () -> Unit) {
    Column(
        Modifier
            .fillMaxWidth()
            .height(78.dp)
            .pill(shape = TileShape)
            .clickable(onClick = onClick)
            .padding(horizontal = 6.dp, vertical = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.SpaceBetween,
    ) {
        VectorIcon(button.icon, 34.dp, Accent)
        Text(
            button.label,
            color = TextPrimary,
            fontSize = 13.sp,
            lineHeight = 15.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** Disegna un tracciato SVG in un riquadro 24×24, di solo contorno. */
@Composable
internal fun VectorIcon(data: String, size: Dp, color: Color) {
    val path = remember(data) {
        runCatching { PathParser().parsePathString(data).toPath() }.getOrDefault(Path())
    }
    Canvas(Modifier.size(size)) {
        scale(this.size.width / 24f, pivot = Offset.Zero) {
            drawPath(path, color, style = Stroke(1.6f, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }
}

/** Le finestre aperte in una sola riga. */
@Composable
private fun WindowStrip(state: DashboardState, send: (ClientMessage) -> Unit) {
    val menu = rememberWindowMenu()
    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        items(state.windows, key = { it.id }) { window ->
            if (menu.window == window.id) {
                Row(Modifier.height(48.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    WindowActions(window, menu, send, Modifier.width(108.dp).fillMaxHeight())
                }
            } else {
                Row(
                    Modifier
                        .height(48.dp)
                        .widthIn(max = 190.dp)
                        .pill(if (window.active) TileActive else Tile)
                        .combinedClickable(
                            onClick = { menu.window = null; send(ClientMessage.Activate(window.id)) },
                            onLongClick = { menu.window = window.id },
                        )
                        .padding(start = 12.dp, end = 16.dp)
                        .alpha(if (window.minimized) 0.55f else 1f),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    val name = window.app.ifEmpty { window.title }
                    AppIcon(window.icon?.let(state.icons::get), name, 26.dp)
                    Text(
                        window.title,
                        color = TextPrimary,
                        fontSize = 13.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
    }
}

/** La finestra di cui si stanno mostrando le azioni; si chiude da solo. */
private class WindowMenu {
    var window by mutableStateOf<Long?>(null)
}

@Composable
private fun rememberWindowMenu(): WindowMenu {
    val menu = remember { WindowMenu() }
    LaunchedEffect(menu.window) {
        if (menu.window != null) {
            delay(TILE_MENU_MS)
            menu.window = null
        }
    }
    return menu
}

/**
 * Le azioni sostituiscono il riquadro invece di aprire un popup: un popup
 * sarebbe una finestra separata e farebbe ricomparire le barre di sistema.
 */
@Composable
private fun WindowActions(
    window: WindowInfo,
    menu: WindowMenu,
    send: (ClientMessage) -> Unit,
    modifier: Modifier,
) {
    ActionButton("Minimizza", Tile, modifier) {
        send(ClientMessage.Minimize(window.id))
        menu.window = null
    }
    ActionButton("Chiudi", Danger, modifier) {
        send(ClientMessage.Close(window.id))
        menu.window = null
    }
}

@Composable
internal fun SectionTitle(text: String) = Text(
    text,
    Modifier.padding(bottom = 6.dp).plate(PillShape).padding(horizontal = 12.dp, vertical = 3.dp),
    color = TextPrimary,
    fontSize = 13.sp,
    fontWeight = FontWeight.SemiBold,
    letterSpacing = 1.5.sp,
)

@Composable
private fun FavoriteTile(
    favorite: FavoriteInfo,
    png: ByteArray?,
    compact: Boolean = false,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    Column(
        Modifier
            .width(if (compact) 62.dp else 96.dp)
            .height(if (compact) 54.dp else 86.dp)
            .clip(if (compact) PillShape else InnerShape)
            .background(if (favorite.active) TileActive else Color.Transparent)
            .combinedClickable(
                onClick = {
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    onClick()
                },
                onClickLabel = favorite.name,
                onLongClickLabel = "Nuova finestra",
                onLongClick = onLongClick,
            )
            .padding(horizontal = 8.dp, vertical = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.SpaceBetween,
    ) {
        AppIcon(png, favorite.name, if (compact) 36.dp else 42.dp)
        if (!compact) {
            Text(
                favorite.name,
                color = TextPrimary,
                fontSize = 12.sp,
                lineHeight = 14.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        // Come nella barra di Windows: una lineetta sotto le app aperte.
        Box(
            Modifier
                .width(if (favorite.active) 24.dp else 10.dp)
                .height(3.dp)
                .clip(CircleShape)
                .background(if (favorite.open) Accent else Color.Transparent),
        )
    }
}

@Composable
private fun AppIcon(png: ByteArray?, name: String, size: Dp) {
    val image: ImageBitmap? = remember(png) {
        png?.let { BitmapFactory.decodeByteArray(it, 0, it.size) }?.asImageBitmap()
    }
    if (image != null) {
        Image(image, contentDescription = null, Modifier.size(size))
    } else {
        Box(
            Modifier.size(size).clip(CircleShape).background(Accent.copy(alpha = 0.25f)),
            contentAlignment = Alignment.Center,
        ) {
            Text(name.take(1).uppercase(), color = TextPrimary, fontSize = 20.sp)
        }
    }
}

@Composable
private fun WindowGrid(state: DashboardState, send: (ClientMessage) -> Unit) {
    val menu = rememberWindowMenu()
    LazyVerticalGrid(
        columns = GridCells.Adaptive(minSize = 196.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        items(state.windows, key = { it.id }) { window ->
            if (menu.window == window.id) {
                Row(
                    Modifier.fillMaxWidth().height(TileHeight),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    WindowActions(window, menu, send, Modifier.weight(1f).fillMaxHeight())
                }
            } else {
                WindowTile(
                    window = window,
                    png = window.icon?.let(state.icons::get),
                    onClick = { menu.window = null; send(ClientMessage.Activate(window.id)) },
                    onLongClick = { menu.window = window.id },
                )
            }
        }
    }
}

private val TileHeight = 66.dp

@Composable
private fun WindowTile(
    window: WindowInfo,
    png: ByteArray?,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    Row(
        Modifier
            .fillMaxWidth()
            .height(TileHeight)
            .pill(if (window.active) TileActive else Tile)
            .combinedClickable(
                onClick = {
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    onClick()
                },
                onLongClick = onLongClick,
            )
            .padding(start = 14.dp, end = 20.dp)
            .alpha(if (window.minimized) 0.55f else 1f),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        AppIcon(png, window.app.ifEmpty { window.title }, 40.dp)
        Column {
            Text(
                window.title,
                color = TextPrimary,
                fontSize = 15.sp,
                lineHeight = 19.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                window.app,
                color = TextSecondary,
                fontSize = 13.sp,
                lineHeight = 16.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun ActionButton(
    label: String,
    color: Color,
    modifier: Modifier,
    onClick: () -> Unit,
) {
    Box(
        modifier.pill(color).clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium)
    }
}

private const val CODE_LENGTH = 6

@Composable
private fun PairingScreen(phase: Phase.Pairing, submit: (String) -> Unit) {
    var code by remember { mutableStateOf("") }
    Row(
        Modifier.fillMaxSize(),
        horizontalArrangement = Arrangement.SpaceEvenly,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.widthIn(max = 360.dp).plate().padding(20.dp)) {
            Text("Abbina il PC", color = TextPrimary, fontSize = 28.sp, fontWeight = FontWeight.SemiBold)
            Spacer(Modifier.height(8.dp))
            Text("Digita il codice mostrato sullo schermo del PC.", color = TextSecondary, fontSize = 17.sp)
            Spacer(Modifier.height(20.dp))
            Text(
                code.padEnd(CODE_LENGTH, '–').chunked(3).joinToString("  "),
                color = Accent,
                fontSize = 36.sp,
                letterSpacing = 4.sp,
            )
            Spacer(Modifier.height(12.dp))
            // Lo spazio resta occupato anche senza errore, per non spostare il resto.
            Text(phase.error.orEmpty(), color = Color(0xFFFF8A80), fontSize = 15.sp, minLines = 2)
        }
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("123", "456", "789", " 0⌫").forEach { row ->
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    row.forEach { key ->
                        val size = Modifier.width(84.dp).height(64.dp)
                        if (key == ' ') {
                            Spacer(size)
                        } else {
                            ActionButton(key.toString(), Tile, size) {
                                if (key == '⌫') {
                                    code = code.dropLast(1)
                                } else {
                                    code += key
                                    if (code.length == CODE_LENGTH) {
                                        submit(code)
                                        code = ""
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
