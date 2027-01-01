# Dashboard Android per PC

Un telefono Android collegato via USB mostra a schermo intero una dashboard per
comandare il PC Windows.

| Cartella | Contenuto |
|---|---|
| `pc/` | `DashboardPC.exe`, in Rust: icona vicino all'orologio, finestra di configurazione (Tauri), server locale |
| `android/` | App Android, in Kotlin e Jetpack Compose |

## Stato

- [x] **Fase 1**: collegamento USB, schermo intero, app aperte e passaggio da una all'altra
- [x] **Fase 2**: app preferite e finestra di configurazione
- [ ] **Fase 3**: funzioni di Inventor con cambio automatico dei pulsanti
- [ ] **Fase 4**: profili per altre app, Wi-Fi, installer, avvio con Windows

## Installazione

**Sul PC** servono Windows 10 o 11 e `adb`, lo strumento di Google per il collegamento USB. Da PowerShell:

```powershell
winget install Google.PlatformTools
```

Poi avvia `DashboardPC.exe`. In alternativa a winget, copia la cartella
`platform-tools` di Google accanto a `DashboardPC.exe`.

**Sul telefono** (Android 8 o successivo):

1. Impostazioni → Informazioni sul telefono → tocca 7 volte "Numero build".
2. Impostazioni → Opzioni sviluppatore → attiva **Debug USB**.
3. Collega il cavo e accetta "Consentire debug USB?", spuntando "Consenti sempre".
4. Installa l'APK, aprendolo dal telefono oppure dal PC con `adb install app-debug.apk`.
5. Apri **Dashboard PC** e digita il codice a 6 cifre che compare sul PC. Serve solo la prima volta.

## Uso

**Scegliere le app preferite:** clicca l'icona di DashboardPC vicino all'orologio (al primo
avvio la finestra si apre da sola). A destra ci sono le app installate, dalle più usate;
a sinistra quelle mostrate sul telefono, da trascinare per riordinarle.

**Sul telefono:**

| | Tocco | Pressione lunga |
|---|---|---|
| **Preferite** | passa all'app, o la avvia se è chiusa | apre una nuova finestra |
| **Aperte** | porta la finestra in primo piano, anche se è minimizzata | mostra "Minimizza" e "Chiudi" |

Una lineetta sotto l'icona indica che l'app preferita è già aperta.

Lo schermo del telefono si oscura quando il PC è bloccato, inattivo da 10 minuti o scollegato. Un tocco lo riaccende.

## Se qualcosa non va

Passa il mouse sull'icona di DashboardPC vicino all'orologio: indica lo stato del collegamento.
Il registro è in `%APPDATA%\DashboardPC\log.txt`.

Le finestre aperte come amministratore si possono comandare solo se anche
DashboardPC è avviato come amministratore. In quel caso lo saranno anche le app
avviate dal telefono.

Il programma e l'app Android vanno aggiornati insieme: se le versioni sono diverse
il telefono lo segnala.

## Sicurezza

Il server ascolta solo su `127.0.0.1`, quindi non è raggiungibile dalla rete, e accetta
comandi solo da telefoni abbinati. Dal menu dell'icona si possono revocare gli abbinamenti.

## Compilazione

A ogni push GitHub Actions prova e compila entrambi i programmi; i file si scaricano
dalla pagina dell'esecuzione, sezione *Artifacts*. In locale:

```bash
cd pc && cargo test && cargo build --release
cd android && ./gradlew testDebugUnitTest assembleDebug
```

Il protocollo tra i due programmi è definito in `pc/src/protocol.rs` e
`android/app/src/main/java/it/dashboardpc/android/Protocol.kt`, da modificare insieme.
