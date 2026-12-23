//! The window's languages: which one to use, and looking texts up in it.
//! The English text is the key, so the code reads as the English window.
use super::strings::TABLE;
use std::collections::HashMap;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang { En, Pt, Es, Fr, Zh, Ja, Ko, Nl, Nb, Ru }

impl Lang {
    pub const ALL: [Lang; 10] = [Lang::En, Lang::Pt, Lang::Es, Lang::Fr, Lang::Zh, Lang::Ja, Lang::Ko, Lang::Nl, Lang::Nb, Lang::Ru];

    pub fn code(self) -> &'static str {
        ["en", "pt", "es", "fr", "zh", "ja", "ko", "nl", "nb", "ru"][self as usize]
    }

    /// The language's own name for itself.
    pub fn name(self) -> &'static str {
        ["English", "Português", "Español", "Français", "中文", "日本語", "한국어", "Nederlands", "Norsk", "Русский"][self as usize]
    }

    /// From a locale such as `pt_BR.UTF-8`; None for one LinRAR does not speak.
    pub fn from_locale(locale: &str) -> Option<Self> {
        let code = locale.split(['_', '.', '@', '-']).next()?.to_ascii_lowercase();
        match code.as_str() {
            "no" | "nn" => Some(Lang::Nb),
            _ => Lang::ALL.into_iter().find(|l| l.code() == code),
        }
    }
}

// tests run side by side, each in its own language
#[cfg(test)]
mod current {
    thread_local!(static CURRENT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });
    pub fn get() -> usize { CURRENT.get() }
    pub fn set(i: usize) { CURRENT.set(i); }
}
#[cfg(not(test))]
mod current {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CURRENT: AtomicUsize = AtomicUsize::new(0);
    pub fn get() -> usize { CURRENT.load(Ordering::Relaxed) }
    pub fn set(i: usize) { CURRENT.store(i, Ordering::Relaxed); }
}

pub fn set(lang: Lang) { current::set(lang as usize); }

pub fn lang() -> Lang { Lang::ALL[current::get()] }

/// `english` in the current language.
pub fn tr(english: &'static str) -> &'static str {
    static ROWS: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    let rows = ROWS.get_or_init(|| TABLE.iter().enumerate().map(|(i, row)| (row[0], i)).collect());
    rows.get(english).map_or(english, |&i| TABLE[i][current::get()])
}

/// The same, with each `{}` filled in from `args`.
pub fn trf(english: &'static str, args: &[&dyn Display]) -> String {
    let mut parts = tr(english).split("{}");
    let mut out = parts.next().unwrap_or_default().to_string();
    for (i, part) in parts.enumerate() {
        if let Some(a) = args.get(i) { out += &a.to_string(); }
        out += part;
    }
    out
}

/// What the desktop and the system say the user reads, most specific first.
/// `var` reads the environment, `file` a file.
pub fn detect(var: impl Fn(&str) -> Option<String>, file: impl Fn(&str) -> Option<String>) -> Lang {
    let home = var("HOME").unwrap_or_default();
    let config = var("XDG_CONFIG_HOME").filter(|d| !d.is_empty()).unwrap_or_else(|| format!("{home}/.config"));
    let mut wishes: Vec<String> = Vec::new();
    // KDE and LXQt keep the desktop's language in their own files; `list` values use ':'
    let desktop = var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_ascii_uppercase();
    let own = if desktop.contains("KDE") {
        Some(format!("{config}/plasma-localerc"))
    } else if desktop.contains("LXQT") {
        Some(format!("{config}/lxqt/session.conf"))
    } else {
        None
    };
    if let Some(text) = own.and_then(|p| file(&p)) {
        for key in ["LANGUAGE=", "LANG="] {
            wishes.extend(text.lines().filter_map(|l| l.trim().strip_prefix(key)).map(str::to_string));
        }
    }
    // GNOME, Cinnamon, MATE and XFCE hand their setting to programs through these
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| var(k).filter(|v| !v.is_empty()));
    // as in gettext: LANGUAGE does not apply to the plain "C" locale
    if !matches!(locale.as_deref(), Some("C" | "POSIX")) {
        wishes.extend(var("LANGUAGE").filter(|v| !v.is_empty()));
    }
    wishes.extend(locale);
    // a program started without a locale: the system-wide one
    if wishes.is_empty() {
        for path in ["/etc/locale.conf", "/etc/default/locale"] {
            if let Some(text) = file(path) {
                wishes.extend(text.lines().filter_map(|l| l.strip_prefix("LANG=")).map(|v| v.trim_matches('"').to_string()));
            }
        }
    }
    wishes.iter().flat_map(|w| w.split(':')).find_map(Lang::from_locale).unwrap_or(Lang::En)
}

pub fn detected() -> Lang {
    detect(|k| std::env::var(k).ok(), |p| std::fs::read_to_string(p).ok())
}

/// Where Settings are kept: `$XDG_CONFIG_HOME`, else `~/.config`.
fn config_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()).map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

pub fn saved_in(config: &Path) -> Option<Lang> {
    std::fs::read_to_string(config.join("linrar/language")).ok().and_then(|t| Lang::from_locale(t.trim()))
}

pub fn save_in(config: &Path, choice: Option<Lang>) -> std::io::Result<()> {
    std::fs::create_dir_all(config.join("linrar"))?;
    std::fs::write(config.join("linrar/language"), choice.map_or("auto", Lang::code))
}

/// The language chosen in Settings; None means automatic.
pub fn saved() -> Option<Lang> {
    // tests are in English whatever the machine speaks, and write nothing of the user's
    if cfg!(test) { return Some(Lang::En); }
    saved_in(&config_dir()?)
}

pub fn save(choice: Option<Lang>) -> std::io::Result<()> {
    if cfg!(test) { return Ok(()); }
    config_dir().map_or(Ok(()), |dir| save_in(&dir, choice))
}
