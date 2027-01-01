//! Impegni dei calendari Google, letti dal PC tramite il loro "indirizzo segreto
//! in formato iCal": i calendari restano privati e non serve alcun accesso.

use crate::ics;
use crate::log;
use crate::protocol::{CalendarEvent, CalendarInfo};
use crate::settings::{CalendarSource, Settings};
use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

const REFRESH: std::time::Duration = std::time::Duration::from_secs(5 * 60);
const RETRY: std::time::Duration = std::time::Duration::from_secs(60);
const DAYS: i64 = 7;
const MAX_EVENTS: usize = 50;

pub enum FetchError {
    Status(u16),
    Network(String),
}

type Fetch = Box<dyn Fn(&str) -> Result<Vec<u8>, FetchError> + Send + Sync>;

/// Un calendario come lo mostra la finestra di configurazione.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CalendarStatus {
    pub name: String,
    /// Impegni dei prossimi giorni, se è già stato letto.
    pub events: Option<usize>,
    pub error: Option<String>,
}

#[derive(Default)]
struct Loaded {
    /// L'ultima versione letta: senza rete si continua a usare quella.
    calendar: Option<ics::Calendar>,
    error: Option<String>,
}

pub struct Calendars {
    settings: Arc<Settings>,
    fetch: Fetch,
    /// Per indirizzo.
    loaded: Mutex<HashMap<String, Loaded>>,
    info: watch::Sender<CalendarInfo>,
}

pub fn now() -> DateTime<Utc> {
    Utc::now()
}

/// Il fuso orario del PC.
pub fn zone() -> Tz {
    iana_time_zone::get_timezone().ok().and_then(|z| z.parse().ok()).unwrap_or(Tz::UTC)
}

impl Calendars {
    pub fn new(
        settings: Arc<Settings>,
        fetch: impl Fn(&str) -> Result<Vec<u8>, FetchError> + Send + Sync + 'static,
    ) -> Self {
        let configured = !settings.calendars().is_empty();
        let info = watch::Sender::new(CalendarInfo { configured, events: vec![] });
        Self { settings, fetch: Box::new(fetch), loaded: Mutex::default(), info }
    }

    pub fn info(&self) -> watch::Receiver<CalendarInfo> {
        self.info.subscribe()
    }

    pub async fn run(self: Arc<Self>) {
        loop {
            let calendars = self.clone();
            let failed = tokio::task::spawn_blocking(move || calendars.refresh()).await.unwrap_or(true);
            tokio::time::sleep(if failed { RETRY } else { REFRESH }).await;
        }
    }

    /// Rilegge tutti i calendari; vero se qualcuno non è raggiungibile.
    pub fn refresh(&self) -> bool {
        let mut failed = false;
        for source in self.settings.calendars() {
            let result = self.read(&source.url);
            failed |= result.is_err();
            let mut loaded = self.loaded.lock().unwrap();
            let entry = loaded.entry(source.url).or_default();
            match result {
                Ok(calendar) => *entry = Loaded { calendar: Some(calendar), error: None },
                Err(e) => {
                    if entry.error.as_ref() != Some(&e) {
                        log!("calendario \"{}\": {e}", source.name);
                    }
                    entry.error = Some(e);
                }
            }
        }
        self.publish();
        failed
    }

    pub fn add(&self, address: &str) -> Result<(), String> {
        let url = check_address(address)?;
        let mut sources = self.settings.calendars();
        if sources.iter().any(|s| s.url == url) {
            return Err("Questo calendario c'è già".into());
        }
        let calendar = self.read(&url)?;
        let name = if calendar.name.is_empty() { "Calendario".into() } else { calendar.name.clone() };
        sources.push(CalendarSource { name, url: url.clone() });
        self.save(sources)?;
        self.loaded.lock().unwrap().insert(url, Loaded { calendar: Some(calendar), error: None });
        self.publish();
        Ok(())
    }

    pub fn remove(&self, index: usize) -> Result<(), String> {
        let mut sources = self.settings.calendars();
        if index < sources.len() {
            let removed = sources.remove(index);
            self.save(sources)?;
            self.loaded.lock().unwrap().remove(&removed.url);
            self.publish();
        }
        Ok(())
    }

    pub fn status(&self) -> Vec<CalendarStatus> {
        let loaded = self.loaded.lock().unwrap();
        let sources = self.settings.calendars();
        let status = sources.into_iter().map(|source| {
            let loaded = loaded.get(&source.url);
            CalendarStatus {
                name: source.name,
                events: loaded.and_then(|l| l.calendar.as_ref()).map(|c| upcoming(c).len()),
                error: loaded.and_then(|l| l.error.clone()),
            }
        });
        status.collect()
    }

    fn save(&self, sources: Vec<CalendarSource>) -> Result<(), String> {
        self.settings.set_calendars(sources).map_err(|e| format!("{e:#}"))
    }

    fn read(&self, url: &str) -> Result<ics::Calendar, String> {
        // Gli errori non devono contenere l'indirizzo, che è segreto.
        let bytes = (self.fetch)(url).map_err(|e| match e {
            FetchError::Status(403 | 404) => {
                "Google non riconosce più questo indirizzo: copialo di nuovo dalle impostazioni del calendario".into()
            }
            FetchError::Status(code) => format!("Google ha risposto con l'errore {code}"),
            FetchError::Network(e) => format!("Google Calendar non è raggiungibile ({e})"),
        })?;
        ics::parse(&String::from_utf8_lossy(&bytes), owner(url).as_deref(), zone())
    }

    fn publish(&self) {
        let sources = self.settings.calendars();
        let loaded = self.loaded.lock().unwrap();
        let mut events: Vec<CalendarEvent> = sources
            .iter()
            .filter_map(|s| loaded.get(&s.url)?.calendar.as_ref())
            .flat_map(upcoming)
            .collect();
        // Lo stesso invito può trovarsi in più calendari.
        let mut seen = HashSet::new();
        events.retain(|e| seen.insert((e.start, e.end, e.title.clone())));
        events.sort_by_key(|e| e.start);
        events.truncate(MAX_EVENTS);
        let new = CalendarInfo { configured: !sources.is_empty(), events };
        self.info.send_if_modified(|old| {
            let changed = *old != new;
            *old = new;
            changed
        });
    }
}

fn upcoming(calendar: &ics::Calendar) -> Vec<CalendarEvent> {
    calendar.between(now(), now() + Duration::days(DAYS), zone())
}

fn check_address(address: &str) -> Result<String, String> {
    let address = address.trim();
    let google = address.starts_with("https://calendar.google.com/calendar/ical/") && address.ends_with(".ics");
    if google || (cfg!(feature = "e2e") && address.starts_with("http://127.0.0.1:")) {
        return Ok(address.to_owned());
    }
    Err("Non è l'indirizzo giusto: serve l'\"Indirizzo segreto in formato iCal\", che inizia con \
         https://calendar.google.com/calendar/ical/ e finisce con .ics"
        .into())
}

/// L'indirizzo email del calendario, contenuto nel percorso (`%40` è la chiocciola).
fn owner(url: &str) -> Option<String> {
    Some(url.split("/ical/").nth(1)?.split('/').next()?.replace("%40", "@"))
}
