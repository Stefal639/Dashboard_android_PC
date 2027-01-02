# Dashboard Android per PC

Un telefono Android collegato via USB o Wi-Fi mostra a schermo intero una dashboard per
comandare il PC Windows.

| Cartella | Contenuto |
|---|---|
| `pc/` | `DashboardPC.exe`, in Rust: icona vicino all'orologio, finestra di configurazione (Tauri), server locale |
| `android/` | App Android, in Kotlin e Jetpack Compose |

## Stato

- [x] **Fase 1**: collegamento USB, schermo intero, app aperte e passaggio da una all'altra
- [x] **Fase 2**: app preferite e finestra di configurazione
- [x] **Fase 3**: funzioni di Inventor con cambio automatico dei pulsanti
- [x] **Fase 4**: profili per altre app, Wi-Fi, installer, avvio con Windows

## Installazione

**Sul PC** servono Windows 10 o 11 e `adb`, lo strumento di Google per il collegamento USB. Da PowerShell:

```powershell
winget install Google.PlatformTools
```

Poi esegui `DashboardPC_…_x64-setup.exe`, che installa il programma solo per il tuo utente,
senza diritti di amministratore. Se preferisci non installare nulla basta avviare `DashboardPC.exe`.
In alternativa a winget, copia la cartella `platform-tools` di Google accanto a `DashboardPC.exe`.

Il programma non ha una firma digitale: al primo avvio Windows può mostrare
"PC protetto da Windows". Scegli *Ulteriori informazioni* → *Esegui comunque*.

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

**Funzioni dei programmi:** quando è attivo un programma con dei pulsanti dedicati, il telefono
li mostra al centro. Si personalizzano nella scheda *Funzioni*: nome, icona, ordine, aggiunte.

- **Inventor**: i pulsanti cambiano da soli tra parte, lamiera, schizzo, schizzo 3D, assieme, tavola e
  presentazione. Con Inventor aperto si può cercare e aggiungere qualsiasi suo comando.
  I comandi che la tua versione di Inventor non ha restano nascosti sul telefono.
- **Altri programmi**: aprili, scegli *Aggiungi programma…* e associa a ogni pulsante una scorciatoia.

**Schede del browser:** tocca Chrome, Edge o un altro browser simile già aperto, tra le preferite o tra le finestre: passa in
primo piano e il telefono ne elenca le schede. Un tocco passa alla scheda; *Indietro* torna alle app. La pagina si chiude
da sola se sul PC passi a un altro programma. Il telefono riceve solo i titoli.

**Wi-Fi:** attivalo nella scheda *Opzioni*, poi collega una volta il telefono con il cavo. Da quel
momento, senza cavo, il telefono raggiunge il PC sulla stessa rete. Se ci sono entrambi si collega con il cavo.

**Avvio con Windows:** si attiva nella scheda *Opzioni*.

**Musica e volume:** la colonna a sinistra mostra il brano in riproduzione (Spotify, browser, VLC e
gli altri programmi che usano i controlli multimediali di Windows), con play/pausa, precedente e
successivo. Toccando l'altoparlante compare il cursore del volume generale.

**Viste di Inventor:** con un modello aperto, la colonna a destra orienta la vista (isometrica,
frontale, dall'alto, destra), guarda la faccia selezionata o inquadra tutto.

**Riunioni:** mentre un'app usa il microfono o la videocamera compaiono in alto a sinistra i pulsanti
per bloccarli. Verde: in uso. Rosso: bloccato. Perché la videocamera si spenga anche durante una
chiamata attiva *Spegni del tutto la videocamera* nella scheda *Opzioni*: Windows chiede una volta il permesso
di amministratore. Se non l'hai fatto, il primo tocco sul pulsante lo chiede sul PC. Senza, le app che la stanno già usando la mantengono (pulsante arancione). Il blocco vale per tutti i programmi finché non lo togli.

**Bloccare il PC:** scorri da sinistra a destra e premi il lucchetto.

**Barra multimediale:** con le funzioni di Inventor o di un altro programma la barra a sinistra si chiude per lasciare
spazio. Scorri da sinistra verso destra per richiamarla e verso sinistra per chiuderla (si chiude anche da sola);
quando è aperta, un altro scorrimento verso destra offre il blocco del PC.

**Se qualcosa non va:** in *Opzioni* premi *Mostra registro* e allega `log.txt` alla segnalazione.

**Sbloccare il PC con l'impronta:** attiva *Sblocca il PC con l'impronta del telefono* nella scheda *Opzioni*
(Windows chiede il permesso di amministratore), poi scrivi la password di Windows nell'app sul telefono. Da quel
momento, a PC bloccato, tocca lo schermo del telefono e appoggia il dito. Serve la password dell'account: il PIN
non basta. Se la cambi, disattiva e riattiva l'opzione. Se Windows rifiuta la password, per quella
volta sblocca dalla tastiera; poi l'app la chiede di nuovo. PIN e password continuano a funzionare come prima.

**Mostrare il desktop:** il pulsante in alto a sinistra riduce a icona tutte le finestre, come Win+D;
premuto di nuovo le riporta.

**Ora e impegni:** quando il PC è bloccato o inattivo il telefono mostra l'ora e i prossimi impegni di
Google Calendar. Li legge il PC, quindi il telefono non ha bisogno di Internet. Nella scheda *Calendari*
incolla l'*Indirizzo segreto in formato iCal* di ogni calendario (Google Calendar → Impostazioni del
calendario → Integra calendario). Non serve renderli pubblici. Si aggiornano ogni 5 minuti.

**Aspetto:** il colore principale e lo sfondo sono quelli di Windows e cambiano con loro.

**Sul telefono:**

| | Tocco | Pressione lunga |
|---|---|---|
| **Preferite** | passa all'app, o la avvia se è chiusa | apre una nuova finestra |
| **Aperte** | porta la finestra in primo piano, anche se è minimizzata | mostra "Minimizza" e "Chiudi" |

Una lineetta sotto l'icona indica che l'app preferita è già aperta.

L'orologio compare quando il PC è bloccato, inattivo da 10 minuti o scollegato. Un tocco riporta la dashboard.

## Se qualcosa non va

Passa il mouse sull'icona di DashboardPC vicino all'orologio: indica lo stato del collegamento.
Il registro è in `%APPDATA%\DashboardPC\log.txt`.

Avvia DashboardPC e i programmi normalmente, non come amministratore: con privilegi diversi Windows non
lascia comunicare DashboardPC con Inventor. Se lo avvii come amministratore, si riapre da solo nel modo
normale. Le finestre aperte come amministratore restano quindi fuori dal suo controllo.

Il programma e l'app Android vanno aggiornati insieme: se le versioni sono diverse
il telefono lo segnala.

## Sicurezza

Il programma accetta comandi solo da telefoni abbinati, e ci si può abbinare solo tramite il cavo.
Nella scheda *Opzioni* si possono revocare gli abbinamenti.

Di norma ascolta solo su `127.0.0.1`, quindi non è raggiungibile dalla rete. Attivando il Wi-Fi apre
la porta 38918 con un collegamento cifrato; il telefono accetta solo il certificato di quel PC.

Gli indirizzi segreti dei calendari permettono a chiunque li conosca di leggerli. Restano solo sul PC, in
`%APPDATA%\DashboardPC\config.json`. Per annullarne uno usa *Reimposta* nelle impostazioni di Google Calendar.

La password per lo sblocco si digita solo sul telefono, che la conserva cifrata con una chiave utilizzabile
solo dopo l'impronta. Al PC arriva cifrata per la schermata di blocco: DashboardPC la trasporta senza poterla
leggere, e nessuno la salva su disco. Chiunque abbia un'impronta registrata sul telefono può sbloccare il PC.
Per questa funzione si installa un componente in `C:\Program Files\DashboardPC`: disattiva l'opzione prima di
disinstallare il programma. Se desse problemi, in modalità provvisoria Windows non lo carica.

## Compilazione

A ogni push GitHub Actions prova e compila entrambi i programmi; i file si scaricano
dalla pagina dell'esecuzione, sezione *Artifacts*. In locale:

```bash
cd pc && cargo test && cargo build --release
cd android && ./gradlew testDebugUnitTest assembleDebug
```

Il protocollo tra i due programmi è definito in `pc/src/protocol.rs` e
`android/app/src/main/java/it/dashboardpc/android/Protocol.kt`, da modificare insieme.
