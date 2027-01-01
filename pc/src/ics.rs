//! Lettura di un calendario in formato iCalendar (RFC 5545), come lo esporta Google.

use crate::protocol::CalendarEvent;
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use rrule::{RRule, RRuleSet, Unvalidated};
use std::collections::HashSet;

/// Nessuna regola sensata produce più occorrenze di così in pochi giorni.
const MAX_OCCURRENCES: u16 = 500;

#[derive(Debug, Default)]
pub struct Calendar {
    pub name: String,
    events: Vec<Event>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum When {
    Date(NaiveDate),
    Time(DateTime<Tz>),
}

impl When {
    /// Per le ricorrenze i giorni interi si contano in UTC, che non ha l'ora legale.
    fn to_rule(self) -> DateTime<rrule::Tz> {
        match self {
            When::Date(date) => rrule::Tz::UTC.from_utc_datetime(&date.and_time(Default::default())),
            When::Time(time) => time.with_timezone(&time.timezone().into()),
        }
    }

    /// L'istante, con i giorni interi che iniziano alla mezzanotte locale.
    fn instant(self, zone: Tz) -> DateTime<Utc> {
        match self {
            When::Date(date) => resolve(date.and_time(Default::default()), zone).to_utc(),
            When::Time(time) => time.to_utc(),
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Event {
    uid: String,
    title: String,
    location: String,
    start: Option<When>,
    length: Duration,
    rule: Option<String>,
    extra: Vec<When>,
    excluded: Vec<When>,
    /// Quale occorrenza di una serie questo evento sostituisce.
    replaces: Option<When>,
    cancelled: bool,
}

/// Una riga come `DTSTART;TZID=Europe/Rome:20270104T090000`.
struct Line<'a> {
    name: String,
    parameters: Vec<(String, &'a str)>,
    value: &'a str,
}

impl<'a> Line<'a> {
    fn parse(text: &'a str) -> Option<Self> {
        // I due punti dentro le virgolette fanno parte di un parametro.
        let (mut quoted, mut cuts, mut colon) = (false, vec![], None);
        for (i, c) in text.char_indices() {
            match c {
                '"' => quoted = !quoted,
                ';' if !quoted => cuts.push(i),
                ':' if !quoted => {
                    colon = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let colon = colon?;
        cuts.push(colon);
        let parameters = cuts
            .windows(2)
            .filter_map(|w| text[w[0] + 1..w[1]].split_once('='))
            .map(|(k, v)| (k.to_ascii_uppercase(), v.trim_matches('"')))
            .collect();
        Some(Self { name: text[..cuts[0]].to_ascii_uppercase(), parameters, value: &text[colon + 1..] })
    }

    fn parameter(&self, name: &str) -> Option<&'a str> {
        self.parameters.iter().find(|(k, _)| k == name).map(|(_, v)| *v)
    }

    fn whens(&self, default: Tz) -> impl Iterator<Item = When> {
        let zone = self.parameter("TZID").and_then(|z| z.parse().ok()).unwrap_or(default);
        self.value.split(',').filter_map(move |v| parse_when(v, zone))
    }
}

/// `owner` è l'indirizzo del proprietario: serve a riconoscere gli inviti che ha
/// rifiutato. `zone` vale per gli orari senza fuso.
pub fn parse(text: &str, owner: Option<&str>, zone: Tz) -> Result<Calendar, String> {
    // Le righe lunghe proseguono in quella dopo, che inizia con uno spazio.
    let text = text.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let lines: Vec<Line> = text.lines().filter_map(Line::parse).collect();
    if !lines.first().is_some_and(|l| l.name.ends_with("BEGIN") && l.value == "VCALENDAR") {
        return Err("L'indirizzo non contiene un calendario".into());
    }
    let property = |name| lines.iter().find(|l| l.name == name).map(|l| l.value);
    let zone = property("X-WR-TIMEZONE").and_then(|z| z.parse().ok()).unwrap_or(zone);
    let mut calendar = Calendar { name: unescape(property("X-WR-CALNAME").unwrap_or_default()), events: vec![] };

    let mut event: Option<Event> = None;
    let mut end = None;
    let mut nested = 0;
    for line in &lines {
        match (line.name.as_str(), line.value) {
            ("BEGIN", "VEVENT") => (event, end, nested) = (Some(Event::default()), None, 0),
            ("END", "VEVENT") => {
                let Some(mut event) = event.take() else { continue };
                let Some(start) = event.start else { continue };
                if let Some(end) = end {
                    event.length = plain(end, zone) - plain(start, zone);
                } else if matches!(start, When::Date(_)) && event.length.is_zero() {
                    event.length = Duration::days(1);
                }
                calendar.events.push(event);
            }
            ("BEGIN", _) => nested += 1,
            ("END", _) => nested -= 1,
            _ => {}
        }
        // I promemoria dentro l'evento hanno proprietà con gli stessi nomi.
        let Some(event) = event.as_mut().filter(|_| nested == 0) else { continue };
        match line.name.as_str() {
            "UID" => event.uid = line.value.into(),
            "SUMMARY" => event.title = unescape(line.value),
            "LOCATION" => event.location = unescape(line.value),
            "DTSTART" => event.start = line.whens(zone).next(),
            "DTEND" => end = line.whens(zone).next(),
            "DURATION" => event.length = parse_duration(line.value).unwrap_or_default(),
            "RRULE" => event.rule = Some(line.value.into()),
            "RDATE" => event.extra.extend(line.whens(zone)),
            "EXDATE" => event.excluded.extend(line.whens(zone)),
            "RECURRENCE-ID" => event.replaces = line.whens(zone).next(),
            "STATUS" => event.cancelled |= line.value.eq_ignore_ascii_case("CANCELLED"),
            "ATTENDEE" => {
                let address = line.value.rsplit(':').next().unwrap_or_default();
                let declined = line.parameter("PARTSTAT").is_some_and(|p| p.eq_ignore_ascii_case("DECLINED"));
                event.cancelled |= declined && owner.is_some_and(|o| o.eq_ignore_ascii_case(address));
            }
            _ => {}
        }
    }
    Ok(calendar)
}

/// Per le durate: i giorni interi valgono sempre 24 ore.
fn plain(when: When, zone: Tz) -> DateTime<Utc> {
    match when {
        When::Date(date) => date.and_time(Default::default()).and_utc(),
        When::Time(_) => when.instant(zone),
    }
}

impl Calendar {
    /// Gli impegni che cadono almeno in parte tra `from` e `to`.
    pub fn between(&self, from: DateTime<Utc>, to: DateTime<Utc>, zone: Tz) -> Vec<CalendarEvent> {
        let replaced: HashSet<(&str, DateTime<Utc>)> = self
            .events
            .iter()
            .filter_map(|e| Some((e.uid.as_str(), e.replaces?.instant(zone))))
            .collect();
        let mut found = Vec::new();
        for event in self.events.iter().filter(|e| !e.cancelled) {
            for start in event.starts(from, to) {
                let begin = start.instant(zone);
                if event.replaces.is_none() && replaced.contains(&(event.uid.as_str(), begin)) {
                    continue;
                }
                let end = match start {
                    When::Date(date) => When::Date(date + event.length).instant(zone),
                    When::Time(_) => begin + event.length,
                };
                if end > from && begin < to {
                    let event = CalendarEvent {
                        title: event.title.chars().take(200).collect(),
                        location: event.location.chars().take(200).collect(),
                        start: begin.timestamp_millis(),
                        end: end.timestamp_millis(),
                        all_day: matches!(start, When::Date(_)),
                    };
                    found.push(event);
                }
            }
        }
        found
    }
}

impl Event {
    fn starts(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<When> {
        let Some(start) = self.start else { return vec![] };
        if self.replaces.is_some() || (self.rule.is_none() && self.extra.is_empty()) {
            return vec![start];
        }
        let first = start.to_rule();
        let mut set = RRuleSet::new(first);
        if let Some(rule) = &self.rule {
            let Some(rule) = parse_rule(rule).and_then(|r| r.validate(first).ok()) else { return vec![] };
            set = set.rrule(rule);
        } else {
            set = set.rdate(first);
        }
        let set = self.extra.iter().fold(set, |s, w| s.rdate(w.to_rule()));
        let set = self.excluded.iter().fold(set, |s, w| s.exdate(w.to_rule()));
        // Un giorno di margine, perché i giorni interi sono in UTC.
        let margin = Duration::days(1);
        let set = set
            .after((from - self.length - margin).with_timezone(&rrule::Tz::UTC))
            .before((to + margin).with_timezone(&rrule::Tz::UTC));
        set.all(MAX_OCCURRENCES)
            .dates
            .into_iter()
            .map(|found| match start {
                When::Date(_) => When::Date(found.date_naive()),
                When::Time(time) => When::Time(found.with_timezone(&time.timezone())),
            })
            .collect()
    }
}

fn parse_rule(rule: &str) -> Option<RRule<Unvalidated>> {
    let parts: Vec<String> = rule
        .split(';')
        .map(|part| match part.split_once('=') {
            // La libreria vuole sempre un istante in UTC.
            Some(("UNTIL", date)) if date.len() == 8 => format!("UNTIL={date}T235959Z"),
            Some(("UNTIL", date)) if !date.ends_with('Z') => format!("UNTIL={date}Z"),
            _ => part.to_owned(),
        })
        .collect();
    parts.join(";").parse().ok()
}

fn parse_when(text: &str, zone: Tz) -> Option<When> {
    if text.len() == 8 {
        return NaiveDate::parse_from_str(text, "%Y%m%d").ok().map(When::Date);
    }
    let (text, zone) = text.strip_suffix('Z').map_or((text, zone), |t| (t, Tz::UTC));
    NaiveDateTime::parse_from_str(text, "%Y%m%dT%H%M%S").ok().map(|t| When::Time(resolve(t, zone)))
}

/// Un orario saltato dal passaggio all'ora legale vale come quello di un'ora dopo.
fn resolve(time: NaiveDateTime, zone: Tz) -> DateTime<Tz> {
    zone.from_local_datetime(&time)
        .earliest()
        .or_else(|| zone.from_local_datetime(&(time + Duration::hours(1))).earliest())
        .unwrap_or_else(|| zone.from_utc_datetime(&time))
}

/// Una durata come `P1D` o `PT1H30M`.
fn parse_duration(text: &str) -> Option<Duration> {
    let mut total = Duration::zero();
    let mut digits = String::new();
    for c in text.trim_start_matches(['+', 'P']).chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if c == 'T' {
            continue;
        }
        let seconds = match c {
            'W' => 7 * 86_400,
            'D' => 86_400,
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => return None,
        };
        let count: i64 = digits.parse().ok()?;
        total += Duration::try_seconds(count.checked_mul(seconds)?)?;
        digits.clear();
    }
    Some(total)
}

fn unescape(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n' | 'N') => result.push(' '),
                other => result.extend(other),
            },
            _ => result.push(c),
        }
    }
    result.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROME: Tz = Tz::Europe__Rome;

    fn week(events: &str) -> Vec<String> {
        let text = format!("BEGIN:VCALENDAR\r\nX-WR-CALNAME:Lavoro\r\nX-WR-TIMEZONE:Europe/Rome\r\n{}\r\nEND:VCALENDAR\r\n", events.trim().replace('\n', "\r\n"));
        // Il fuso del PC è volutamente diverso da quello del calendario.
        let calendar = parse(&text, Some("io@example.com"), Tz::UTC).unwrap();
        assert_eq!(calendar.name, "Lavoro");
        let day = |d| resolve(NaiveDate::from_ymd_opt(2027, 3, d).unwrap().and_hms_opt(0, 0, 0).unwrap(), ROME).to_utc();
        let mut found = calendar.between(day(25), day(31), ROME);
        found.sort_by_key(|e| e.start);
        let show = |ms| DateTime::from_timestamp_millis(ms).unwrap().with_timezone(&ROME).format("%d %H:%M").to_string();
        found.iter().map(|e| format!("{} {}-{}{}", e.title, show(e.start), show(e.end), if e.all_day { " giorno" } else { "" })).collect()
    }

    #[test]
    fn reads_single_events() {
        let found = week(
            "BEGIN:VEVENT\nUID:a\nDTSTART:20270326T080000Z\nDTEND:20270326T090000Z\nSUMMARY:Ufficio\\, sala\n  A\nBEGIN:VALARM\nSUMMARY:Promemoria\nDURATION:P9D\nEND:VALARM\nEND:VEVENT
BEGIN:VEVENT\nUID:b\nDTSTART;VALUE=DATE:20270328\nDTEND;VALUE=DATE:20270330\nSUMMARY:Fiera\nEND:VEVENT
BEGIN:VEVENT\nUID:c\nDTSTART;TZID=America/New_York:20270327T120000\nDURATION:PT1H30M\nSUMMARY:Cliente\nEND:VEVENT
BEGIN:VEVENT\nUID:d\nDTSTART:20270410T080000Z\nSUMMARY:Lontano\nEND:VEVENT
BEGIN:VEVENT\nUID:e\nDTSTART:20270326T080000Z\nSTATUS:CANCELLED\nSUMMARY:Annullato\nEND:VEVENT
BEGIN:VEVENT\nUID:f\nDTSTART:20270326T080000Z\nSUMMARY:Rifiutato\nATTENDEE;CN=\"Io: me\";PARTSTAT=DECLINED:mailto:io@example.com\nEND:VEVENT
BEGIN:VEVENT\nUID:g\nDTSTART:20270326T120000\nDTEND:20270326T130000\nSUMMARY:Accettato\nATTENDEE;PARTSTAT=DECLINED:mailto:altri@example.com\nEND:VEVENT",
        );
        assert_eq!(
            found,
            [
                "Ufficio, sala A 26 09:00-26 10:00",
                "Accettato 26 12:00-26 13:00",
                "Cliente 27 17:00-27 18:30",
                // Il 28 marzo inizia l'ora legale: i giorni interi restano da mezzanotte a mezzanotte.
                "Fiera 28 00:00-30 00:00 giorno",
            ]
        );
    }

    #[test]
    fn expands_recurring_events() {
        let found = week(
            "BEGIN:VEVENT\nUID:s\nDTSTART;TZID=Europe/Rome:20200106T090000\nDTEND;TZID=Europe/Rome:20200106T093000\nRRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR\nEXDATE;TZID=Europe/Rome:20270325T090000\nSUMMARY:Punto\nEND:VEVENT
BEGIN:VEVENT\nUID:s\nRECURRENCE-ID;TZID=Europe/Rome:20270326T090000\nDTSTART;TZID=Europe/Rome:20270326T150000\nDTEND;TZID=Europe/Rome:20270326T153000\nSUMMARY:Punto spostato\nEND:VEVENT
BEGIN:VEVENT\nUID:s\nRECURRENCE-ID;TZID=Europe/Rome:20270330T090000\nDTSTART;TZID=Europe/Rome:20270330T090000\nSTATUS:CANCELLED\nSUMMARY:Punto\nEND:VEVENT
BEGIN:VEVENT\nUID:c\nDTSTART;VALUE=DATE:19800328\nRRULE:FREQ=YEARLY\nSUMMARY:Compleanno\nEND:VEVENT
BEGIN:VEVENT\nUID:f\nDTSTART;TZID=Europe/Rome:20270301T180000\nRRULE:FREQ=DAILY;UNTIL=20270325\nSUMMARY:Finito\nEND:VEVENT
BEGIN:VEVENT\nUID:v\nDTSTART;TZID=Europe/Rome:20270301T180000\nRRULE:FREQ=DAILY;UNTIL=20270228T225959Z\nSUMMARY:Vuoto\nEND:VEVENT",
        );
        assert_eq!(
            found,
            [
                "Finito 25 18:00-25 18:00",
                "Punto spostato 26 15:00-26 15:30",
                "Compleanno 28 00:00-29 00:00 giorno",
                // Dopo il cambio dell'ora resta alle 9.
                "Punto 29 09:00-29 09:30",
            ]
        );
    }

    #[test]
    fn rejects_web_pages() {
        assert!(parse("<!doctype html><p>a:b", None, ROME).is_err());
        assert!(parse("", None, ROME).is_err());
    }
}
