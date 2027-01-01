//! Collegamento con Autodesk Inventor tramite la sua API COM.
//!
//! Tutto avviene in un thread dedicato: mentre Inventor calcola, le chiamate
//! possono restare in attesa e non devono fermare il resto della dashboard.

use super::Wake;
use super::dispatch::{self, Object};
use super::elevation;
use crate::log;
use crate::panel::{ButtonAction, Command, CommandRef, INVENTOR_EXE, Task, inventor_context, views};
use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{RPC_E_CALL_REJECTED, RPC_E_SERVERCALL_RETRYLATER};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::{Error, HRESULT};

const POLL: Duration = Duration::from_millis(300);
const COMMAND_LIMIT: Duration = Duration::from_secs(4);
const LIST_LIMIT: Duration = Duration::from_secs(60);
const BUSY: &str = "Inventor è occupato, riprova";
/// Un errore passeggero non deve far sparire i pulsanti.
const PROBLEM_AFTER: Duration = Duration::from_secs(5);
const RECHECK_COMMANDS: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    /// Contesto attuale, o `None` se ancora sconosciuto.
    pub context: Option<&'static str>,
    pub problem: Option<String>,
}

enum Request {
    Execute { task: Task, deadline: Instant, reply: mpsc::Sender<Result<(), String>> },
    List { reply: mpsc::Sender<Result<Vec<Command>, String>> },
}

#[derive(Default)]
struct Shared {
    /// Si interroga Inventor solo mentre è in primo piano.
    foreground: AtomicBool,
    state: Mutex<State>,
    /// Comandi già verificati: `None` se questo Inventor non li ha.
    resolved: Mutex<HashMap<CommandRef, Option<String>>>,
}

pub struct Inventor {
    requests: Mutex<mpsc::Sender<Request>>,
    shared: Arc<Shared>,
}

impl Inventor {
    pub fn start(settings: Arc<Settings>, wake: Arc<Wake>) -> Self {
        let (requests, receiver) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let worker_shared = shared.clone();
        // Gli oggetti COM restano nel thread che li usa: il worker nasce lì.
        let work = move || {
            let worker = Worker {
                shared: worker_shared,
                cache: settings.dir().join("inventor-commands.json"),
                settings,
                wake,
                app: None,
                commands: None,
                failing_since: None,
                checked: Instant::now(),
            };
            worker.run(receiver);
        };
        std::thread::Builder::new()
            .name("inventor".into())
            .spawn(move || super::with_com(work))
            .expect("avvio del thread di Inventor");
        Self { requests: Mutex::new(requests), shared }
    }

    pub fn set_foreground(&self, foreground: bool) {
        self.shared.foreground.store(foreground, Ordering::Relaxed);
    }

    pub fn state(&self) -> State {
        self.shared.state.lock().unwrap().clone()
    }

    /// `false` solo se si è verificato che il comando non esiste.
    pub fn is_available(&self, command: &CommandRef) -> bool {
        !matches!(self.shared.resolved.lock().unwrap().get(command), Some(None))
    }

    pub fn execute(&self, task: Task) -> Result<(), String> {
        let deadline = Instant::now() + COMMAND_LIMIT;
        self.ask(COMMAND_LIMIT, |reply| Request::Execute { task, deadline, reply })
    }

    /// Tutti i comandi dell'Inventor installato.
    pub fn commands(&self) -> Result<Vec<Command>, String> {
        self.ask(LIST_LIMIT, |reply| Request::List { reply })
    }

    fn ask<T>(
        &self,
        limit: Duration,
        request: impl FnOnce(mpsc::Sender<Result<T, String>>) -> Request,
    ) -> Result<T, String> {
        let (reply, answer) = mpsc::channel();
        self.requests.lock().unwrap().send(request(reply)).map_err(|_| BUSY)?;
        answer.recv_timeout(limit).map_err(|_| BUSY)?
    }
}

#[derive(Serialize, Deserialize)]
struct CommandCache {
    version: String,
    /// Quanti ne dichiarava Inventor: mentre si avvia sono ancora pochi.
    #[serde(default)]
    count: i32,
    commands: Vec<Command>,
}

struct Worker {
    shared: Arc<Shared>,
    settings: Arc<Settings>,
    wake: Arc<Wake>,
    cache: PathBuf,
    app: Option<Object>,
    commands: Option<CommandCache>,
    failing_since: Option<Instant>,
    /// Ultima verifica dei comandi non trovati.
    checked: Instant,
}

impl Worker {
    fn run(mut self, requests: mpsc::Receiver<Request>) {
        loop {
            match requests.recv_timeout(POLL) {
                Ok(Request::Execute { task, deadline, reply }) => {
                    // Oltre il limite l'utente ha già visto un errore: un comando
                    // eseguito in ritardo sarebbe una sorpresa.
                    if Instant::now() < deadline {
                        let result = self.execute(&task);
                        let _ = reply.send(self.explain(result));
                        self.update();
                    }
                }
                Ok(Request::List { reply }) => {
                    let result = self.load_commands().cloned();
                    let _ = reply.send(match result {
                        Err(_) if self.app.is_none() => {
                            // Inventor chiuso: può bastare l'elenco letto in precedenza.
                            self.read_cache().map(|c| c.commands).ok_or_else(|| "Avvia Inventor per leggere i suoi comandi".into())
                        }
                        other => self.explain(other),
                    });
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if self.shared.foreground.load(Ordering::Relaxed) {
                        self.update();
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Aggiorna il contesto e verifica i comandi dei pulsanti.
    fn update(&mut self) {
        let state = match self.context() {
            Ok(context) => {
                self.failing_since = None;
                State { context, problem: None }
            }
            Err(e) => {
                let busy = is_busy(&e);
                if !busy {
                    self.app = None;
                }
                let since = *self.failing_since.get_or_insert_with(Instant::now);
                let known = self.shared.state.lock().unwrap().context.is_some();
                if known && (busy || since.elapsed() < PROBLEM_AFTER) {
                    return; // Resta valido l'ultimo stato.
                }
                State { context: None, problem: Some(describe(&e)) }
            }
        };
        self.publish(state);
        if self.app.is_some() {
            if let Err(e) = self.resolve_buttons() {
                if !is_busy(&e) {
                    log!("verifica dei comandi di Inventor: {e}");
                }
            }
        }
    }

    fn publish(&self, state: State) {
        let mut current = self.shared.state.lock().unwrap();
        if *current != state {
            if state.problem != current.problem {
                if let Some(problem) = &state.problem {
                    log!("{problem}");
                }
            }
            *current = state;
            drop(current);
            self.wake.wake();
        }
    }

    fn app(&mut self) -> Result<Object, Error> {
        if let Some(app) = &self.app {
            return Ok(app.clone());
        }
        let app = dispatch::running("Inventor.Application")?;
        self.app = Some(app.clone());
        Ok(app)
    }

    fn context(&mut self) -> Result<Option<&'static str>, Error> {
        let app = self.app()?;
        // In certi momenti non c'è: il documento basta comunque a scegliere i pulsanti.
        let active = app.object("UserInterfaceManager").and_then(|m| m.object("ActiveEnvironment"));
        let mut environment = optional(active.and_then(|e| e.text("InternalName")))?.unwrap_or_default();
        if let Some(name) = optional(app.object("ActiveEditObject").and_then(|o| o.type_name()))? {
            environment.push(' ');
            environment.push_str(&name);
        }
        let document = match optional(app.object("ActiveEditDocument"))? {
            Some(document) => Some(document),
            None => optional(app.object("ActiveDocument"))?,
        };
        let (kind, sub_type) = match document {
            Some(d) => (Some(d.number("DocumentType")?), optional(d.text("SubType"))?.unwrap_or_default()),
            None => (None, String::new()),
        };
        Ok(inventor_context(&environment, kind, &sub_type))
    }

    fn resolve_buttons(&mut self) -> Result<(), Error> {
        if self.checked.elapsed() > RECHECK_COMMANDS {
            self.checked = Instant::now();
            self.retry_missing()?;
        }
        let missing: Vec<CommandRef> = {
            let resolved = self.shared.resolved.lock().unwrap();
            self.settings
                .profiles()
                .into_iter()
                .filter(|p| p.exe == INVENTOR_EXE)
                .flat_map(|p| p.contexts)
                .flat_map(|c| c.buttons)
                .filter_map(|b| match b.action {
                    ButtonAction::Inventor(command) if !resolved.contains_key(&command) => Some(command),
                    _ => None,
                })
                .chain(views().iter().filter_map(|v| match &v.task {
                    Task::Command(command) if !resolved.contains_key(command) => Some(command.clone()),
                    _ => None,
                }))
                .collect()
        };
        if missing.is_empty() {
            return Ok(());
        }
        let mut unknown = Vec::new();
        for command in missing {
            let found = self.resolve(&command)?;
            if found.is_none() {
                unknown.extend(command.commands.first().cloned());
            }
            self.shared.resolved.lock().unwrap().insert(command, found);
        }
        if !unknown.is_empty() {
            log!("comandi non trovati in Inventor: {}", unknown.join(", "));
        }
        self.wake.wake();
        Ok(())
    }

    /// Inventor carica molti comandi solo dopo l'avvio: se intanto sono cambiati, quelli
    /// non trovati si cercano di nuovo.
    fn retry_missing(&mut self) -> Result<(), Error> {
        let read = match &self.commands {
            Some(cache) if self.shared.resolved.lock().unwrap().values().any(Option::is_none) => cache.count,
            _ => return Ok(()),
        };
        if self.definitions()?.number("Count")? != read {
            self.commands = None;
            self.shared.resolved.lock().unwrap().retain(|_, found| found.is_some());
        }
        Ok(())
    }

    fn resolve(&mut self, command: &CommandRef) -> Result<Option<String>, Error> {
        if let Some(known) = self.shared.resolved.lock().unwrap().get(command) {
            return Ok(known.clone());
        }
        // La richiesta diretta è veloce; l'elenco completo serve solo se fallisce.
        let definitions = self.definitions()?;
        for id in &command.commands {
            if optional(definitions.item(id.as_str()))?.is_some() {
                return Ok(Some(id.clone()));
            }
        }
        Ok(command.resolve(self.load_commands()?).map(str::to_owned))
    }

    fn definitions(&mut self) -> Result<Object, Error> {
        self.app()?.object("CommandManager")?.object("ControlDefinitions")
    }

    fn execute(&mut self, task: &Task) -> Result<(), Error> {
        let command = match task {
            Task::Command(command) => command,
            Task::View(_) | Task::Fit => {
                let camera = self.app()?.object("ActiveView")?.object("Camera")?;
                match task {
                    Task::View(orientation) => camera.set("ViewOrientationType", *orientation)?,
                    _ => camera.call("Fit", vec![])?,
                }
                return camera.call("Apply", vec![]);
            }
        };
        let Some(id) = self.resolve(command)? else {
            return Err(Error::new(HRESULT(0), "Comando non trovato: sceglilo nella configurazione sul PC"));
        };
        let definition = self.definitions()?.item(id.as_str())?;
        if !definition.flag("Enabled").unwrap_or(true) {
            return Err(Error::new(HRESULT(0), "Comando non disponibile in questo momento"));
        }
        // `false`: non aspetta la fine del comando, che spesso richiede l'utente.
        definition.call("Execute2", vec![false.into()])
    }

    fn load_commands(&mut self) -> Result<&Vec<Command>, Error> {
        let version = self.app()?.object("SoftwareVersion")?.text("DisplayVersion")?;
        let definitions = self.definitions()?;
        let count = definitions.number("Count")?;
        if self.commands.is_none() {
            self.commands = self.read_cache().filter(|c| c.version == version && c.count == count);
        }
        if self.commands.is_none() {
            let start = Instant::now();
            let mut commands = Vec::new();
            for index in 1..=count {
                let Some(definition) = optional(definitions.item(index))? else { continue };
                if let Some(id) = optional(definition.text("InternalName"))? {
                    let name = optional(definition.text("DisplayName"))?.unwrap_or_default();
                    commands.push(Command { id, name });
                }
            }
            log!("Inventor {version}: {} comandi letti in {:?}", commands.len(), start.elapsed());
            let cache = CommandCache { version, count, commands };
            if let Err(e) = serde_json::to_vec(&cache).map_err(Into::into).and_then(|d| std::fs::write(&self.cache, d)) {
                log!("salvataggio dei comandi di Inventor: {e}");
            }
            self.commands = Some(cache);
        }
        Ok(&self.commands.as_ref().expect("appena letti").commands)
    }

    fn read_cache(&self) -> Option<CommandCache> {
        serde_json::from_slice(&std::fs::read(&self.cache).ok()?).ok()
    }

    fn explain<T>(&mut self, result: Result<T, Error>) -> Result<T, String> {
        result.map_err(|e| {
            if is_busy(&e) {
                BUSY.into()
            } else if e.code().0 == 0 {
                e.message()
            } else {
                self.app = None; // Inventor potrebbe essere stato riavviato.
                format!("Inventor non ha eseguito il comando: {}", e.message())
            }
        })
    }
}

/// Perché non ci sono pulsanti, in modo che l'utente possa rimediare.
fn describe(e: &Error) -> String {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    match (elevation::is_elevated(pid), elevation::is_elevated(std::process::id())) {
        (true, false) => "Inventor è aperto come amministratore e Windows non ci lascia comunicare: chiudilo e riaprilo normalmente".into(),
        (false, true) => "DashboardPC è aperto come amministratore e Windows non lo lascia comunicare con Inventor: chiudilo e riaprilo normalmente".into(),
        _ if is_busy(e) => "Inventor è occupato: i pulsanti compaiono appena risponde".into(),
        _ => format!("Inventor non è ancora pronto: i pulsanti compaiono appena risponde ({})", e.code()),
    }
}

/// Con un dialogo aperto o un calcolo in corso Inventor rifiuta le chiamate.
fn is_busy(e: &Error) -> bool {
    [RPC_E_CALL_REJECTED, RPC_E_SERVERCALL_RETRYLATER].contains(&e.code())
}

/// `None` se l'oggetto richiesto non c'è; gli errori di comunicazione restano tali.
fn optional<T>(result: Result<T, Error>) -> Result<Option<T>, Error> {
    /// Inventor chiuso o non più raggiungibile, nelle forme in cui lo dice COM.
    const GONE: [u32; 7] = [0x800706BA, 0x800706BE, 0x800706BF, 0x80010007, 0x80010012, 0x80010108, 0x800401FD];
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if is_busy(&e) || GONE.contains(&(e.code().0 as u32)) => Err(e),
        Err(_) => Ok(None),
    }
}
