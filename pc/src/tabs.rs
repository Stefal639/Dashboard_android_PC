//! Schede dei browser: cosa si riconosce come browser e come si ripuliscono i titoli.

/// Programmi di cui si sanno leggere le schede.
const BROWSERS: [&str; 5] = ["chrome.exe", "msedge.exe", "brave.exe", "vivaldi.exe", "opera.exe"];

/// Il browser a cui appartiene una finestra. I siti installati come app usano lo stesso
/// programma ma non hanno schede: si distinguono dall'AppUserModelID.
pub fn browser_of(exe: &str, aumid: Option<&str>) -> Option<&'static str> {
    let is_site = aumid.is_some_and(|id| id.contains("_crx_") || id.contains('!'));
    BROWSERS.into_iter().find(|b| *b == exe).filter(|_| !is_site)
}

/// Chrome può aggiungere in coda al titolo la memoria usata dalla scheda.
pub fn clean_title(name: &str) -> &str {
    let Some((title, last)) = name.rsplit_once(" - ") else { return name };
    if !(last.ends_with("MB") || last.ends_with("GB")) || !last.contains(|c: char| c.is_ascii_digit()) {
        return name;
    }
    match title.rsplit_once(" - ") {
        Some((title, label)) if label.to_lowercase().contains("memor") => title,
        _ if last.to_lowercase().contains("memor") => title,
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_browsers_but_not_installed_sites() {
        assert_eq!(browser_of("chrome.exe", None), Some("chrome.exe"));
        assert_eq!(browser_of("chrome.exe", Some("Chrome")), Some("chrome.exe"));
        assert_eq!(browser_of("chrome.exe", Some("Chrome._crx_abc")), None);
        assert_eq!(browser_of("msedge.exe", Some("meet.google.com-1_x!App")), None);
        assert_eq!(browser_of("excel.exe", None), None);
    }

    #[test]
    fn removes_only_the_memory_usage() {
        assert_eq!(clean_title("Posta - Gmail - Memory usage - 85.3 MB"), "Posta - Gmail");
        assert_eq!(clean_title("Posta - Utilizzo memoria: 85,3 MB"), "Posta");
        assert_eq!(clean_title("Posta - Gmail"), "Posta - Gmail");
        assert_eq!(clean_title("Scarica - 20 MB"), "Scarica - 20 MB");
    }
}
