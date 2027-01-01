//! Interpretazione delle scorciatoie da tastiera, per esempio "Ctrl+Shift+S".

#[derive(Debug, Clone, PartialEq)]
pub struct Chord {
    /// Codici virtuali dei modificatori, nell'ordine in cui premerli.
    pub modifiers: Vec<u16>,
    pub key: Key,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Key {
    /// Codice virtuale di Windows.
    Virtual(u16),
    /// Carattere la cui posizione dipende dalla tastiera in uso.
    Char(char),
}

/// Più combinazioni separate da spazi si premono una dopo l'altra.
pub fn parse(text: &str) -> Result<Vec<Chord>, String> {
    let chords: Result<Vec<_>, _> = text.split_whitespace().map(parse_chord).collect();
    match chords {
        Ok(chords) if chords.is_empty() => Err("Scorciatoia vuota".into()),
        other => other,
    }
}

fn parse_chord(text: &str) -> Result<Chord, String> {
    let mut modifiers = Vec::new();
    let mut parts = text.split('+').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            let key = parse_key(part).ok_or_else(|| format!("Tasto non riconosciuto: «{text}»"))?;
            return Ok(Chord { modifiers, key });
        }
        modifiers.push(match part.to_lowercase().as_str() {
            "ctrl" => 0x11,
            "shift" => 0x10,
            "alt" => 0x12,
            "win" => 0x5B,
            _ => return Err(format!("Modificatore non riconosciuto: «{part}»")),
        });
    }
    Err("Scorciatoia vuota".into())
}

fn parse_key(name: &str) -> Option<Key> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Some(match c.to_ascii_uppercase() {
            // Lettere e cifre hanno come codice il proprio valore ASCII.
            c @ ('A'..='Z' | '0'..='9') => Key::Virtual(c as u16),
            _ => Key::Char(c),
        });
    }
    let lower = name.to_lowercase();
    if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=24).contains(&n).then(|| Key::Virtual(0x6F + n));
    }
    Some(Key::Virtual(match lower.as_str() {
        "backspace" => 0x08,
        "tab" => 0x09,
        "enter" => 0x0D,
        "esc" => 0x1B,
        "space" => 0x20,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "insert" => 0x2D,
        "delete" => 0x2E,
        "plus" => return Some(Key::Char('+')),
        _ => return None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_shortcuts() {
        let chord = |modifiers: &[u16], key| Chord { modifiers: modifiers.to_vec(), key };
        assert_eq!(parse("Ctrl+Shift+s").unwrap(), [chord(&[0x11, 0x10], Key::Virtual(0x53))]);
        assert_eq!(
            parse("Ctrl+K F12").unwrap(),
            [chord(&[0x11], Key::Virtual(0x4B)), chord(&[], Key::Virtual(0x7B))]
        );
        assert_eq!(parse("Ctrl+Plus").unwrap(), [chord(&[0x11], Key::Char('+'))]);
        assert_eq!(parse("Alt+ò").unwrap(), [chord(&[0x12], Key::Char('ò'))]);
        for bad in ["", "Ctrl+", "Foo+A", "F99", "Pippo"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
