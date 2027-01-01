# Dashboard Android per PC

Un telefono Android collegato via USB mostra a schermo intero una dashboard per
comandare il PC Windows.

| Cartella | Contenuto |
|---|---|
| `pc/` | `DashboardPC.exe`, in Rust: icona vicino all'orologio, elenco finestre, server locale |
| `android/` | App Android, in Kotlin e Jetpack Compose |

## Stato

- [x] **Fase 1**: collegamento USB, schermo intero, app aperte e passaggio da una all'altra
- [ ] **Fase 2**: app preferite e finestra di configurazione
- [ ] **Fase 3**: funzioni di Inventor con cambio automatico dei pulsanti
- [ ] **Fase 4**: profili per altre app, Wi-Fi, installer, avvio con Windows

## Installazione

**Sul PC** serve `adb`, lo strumento di Google per il collegamento USB. Da PowerShell:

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

- **Tocco**: porta la finestra in primo piano, anche se è minimizzata.
- **Pressione lunga**: mostra "Minimizza" e "Chiudi".
- Lo schermo del telefono si oscura quando il PC è bloccato, inattivo da 10 minuti o scollegato. Un tocco lo riaccende.

## Se qualcosa non va

Passa il mouse sull'icona di DashboardPC vicino all'orologio: indica lo stato del collegamento.
Il registro è in `%APPDATA%\DashboardPC\log.txt`.

Le finestre aperte come amministratore si possono comandare solo se anche
DashboardPC è avviato come amministratore.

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
