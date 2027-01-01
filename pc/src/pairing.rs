//! Abbinamento con codice a 6 cifre mostrato sul PC e digitato sul telefono.

use std::sync::Mutex;
use std::time::{Duration, Instant};

const LIFETIME: Duration = Duration::from_secs(180);
const COOLDOWN: Duration = Duration::from_secs(30);
const MAX_ATTEMPTS: u32 = 5;

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Active { code: String, expires: Instant, attempts_left: u32 },
    Blocked { until: Instant },
}

#[derive(Default)]
pub struct Pairing(Mutex<State>);

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Accepted,
    Wrong,
    /// Troppi errori: bisogna aspettare prima di chiedere un nuovo codice.
    Blocked,
    /// Il codice non è più valido: ne serve uno nuovo.
    Expired,
}

impl Pairing {
    /// Restituisce un codice nuovo da mostrare, oppure `None` se ce n'è già
    /// uno valido o se i tentativi sono momentaneamente bloccati.
    pub fn begin(&self) -> Option<String> {
        self.begin_at(Instant::now())
    }

    fn begin_at(&self, now: Instant) -> Option<String> {
        let mut state = self.0.lock().unwrap();
        match &*state {
            State::Active { expires, .. } if now < *expires => return None,
            State::Blocked { until } if now < *until => return None,
            _ => {}
        }
        let code = random_code();
        *state = State::Active {
            code: code.clone(),
            expires: now + LIFETIME,
            attempts_left: MAX_ATTEMPTS,
        };
        Some(code)
    }

    pub fn verify(&self, attempt: &str) -> Outcome {
        self.verify_at(attempt, Instant::now())
    }

    fn verify_at(&self, attempt: &str, now: Instant) -> Outcome {
        let mut state = self.0.lock().unwrap();
        match &mut *state {
            State::Active { code, expires, attempts_left } if now < *expires => {
                if attempt == code {
                    *state = State::Idle;
                    return Outcome::Accepted;
                }
                *attempts_left -= 1;
                if *attempts_left == 0 {
                    *state = State::Blocked { until: now + COOLDOWN };
                    return Outcome::Blocked;
                }
                Outcome::Wrong
            }
            State::Blocked { until } if now < *until => Outcome::Blocked,
            _ => Outcome::Expired,
        }
    }

    pub fn current_code(&self) -> Option<String> {
        match &*self.0.lock().unwrap() {
            State::Active { code, expires, .. } if Instant::now() < *expires => Some(code.clone()),
            _ => None,
        }
    }
}

fn random_code() -> String {
    // Si scartano i valori oltre l'ultimo multiplo intero per non favorire alcuni codici.
    const LIMIT: u32 = u32::MAX - u32::MAX % 1_000_000;
    loop {
        let n = getrandom::u32().expect("generatore casuale del sistema non disponibile");
        if n < LIMIT {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrong(code: &str) -> &'static str {
        if code == "000000" { "111111" } else { "000000" }
    }

    #[test]
    fn code_is_single_use() {
        let p = Pairing::default();
        let code = p.begin().unwrap();
        assert_eq!(code.len(), 6);
        assert_eq!(p.begin(), None, "il codice attivo non va rigenerato");
        assert_eq!(p.verify(wrong(&code)), Outcome::Wrong);
        assert_eq!(p.verify(&code), Outcome::Accepted);
        assert_eq!(p.verify(&code), Outcome::Expired);
    }

    #[test]
    fn blocks_after_too_many_attempts() {
        let p = Pairing::default();
        let now = Instant::now();
        let code = p.begin_at(now).unwrap();
        for _ in 1..MAX_ATTEMPTS {
            assert_eq!(p.verify_at(wrong(&code), now), Outcome::Wrong);
        }
        assert_eq!(p.verify_at(wrong(&code), now), Outcome::Blocked);
        assert_eq!(p.verify_at(&code, now), Outcome::Blocked, "nemmeno il codice giusto passa");
        assert_eq!(p.begin_at(now), None);
        assert!(p.begin_at(now + COOLDOWN).is_some());
    }

    #[test]
    fn code_expires() {
        let p = Pairing::default();
        let now = Instant::now();
        let code = p.begin_at(now).unwrap();
        assert_eq!(p.verify_at(&code, now + LIFETIME), Outcome::Expired);
        assert!(p.begin_at(now + LIFETIME).is_some());
    }
}
