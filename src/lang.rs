//! Texts for people. They are written in English, which is also their key in the catalogs of `lang/`.
//!
//! A message keeps its parts until somebody reads it: `tr!("{0} is missing", name)` gives a string that holds the
//! text and the name between control characters. It travels through errors, joins and the database like any other
//! string. The page and the terminal then show it in the language of the settings, even one chosen much later,
//! and agents and logs get plain English.
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    fmt::Display,
    sync::{
        LazyLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

const START: char = '\u{2}';
const NEXT: char = '\u{1f}';
/// Before the same text in a person's language, as its author wrote it.
const ALSO: char = '\u{1e}';
const END: char = '\u{3}';

pub const ENGLISH: &str = "en";
pub const DEFAULT: &str = "vi";

/// A text for people. `{0}` stands for the first value, `{0:file|files}` for the word that goes with that number.
macro_rules! tr {
    ($text:literal) => { concat!("\u{2}", $text, "\u{3}") };
    ($text:literal, $($value:expr),+ $(,)?) => { $crate::lang::pack($text, &[$(&$value as &dyn std::fmt::Display),+]) };
}

/// Print a text in the user's language.
macro_rules! say {
    ($($text:tt)*) => { println!("{}", $crate::lang::local(&tr!($($text)*))) };
}

pub fn pack(text: &str, values: &[&dyn Display]) -> String {
    let mut s = format!("{START}{text}");
    for v in values {
        s.push(NEXT);
        let v = v.to_string();
        s.push_str(&v);
        // A value that was cut short must not swallow the next.
        let open = v.matches(START).count().saturating_sub(v.matches(END).count());
        s.extend(std::iter::repeat_n(END, open));
    }
    s.push(END);
    s
}

/// A text by an agent that wrote it twice: in English for the team, and in the user's language.
pub fn both(english: &str, theirs: &str) -> String {
    let clean = |s: &str| s.replace([START, NEXT, ALSO, END], "").trim().to_string();
    let (english, theirs, lang) = (clean(english), clean(theirs), current());
    if theirs.is_empty() || theirs == english || lang == ENGLISH { english } else { format!("{START}{english}{ALSO}{lang}:{theirs}{END}") }
}

/// What the user was shown when such a text was made, whatever the language is now.
pub fn theirs(s: &str) -> Cow<'_, str> {
    show(s, "")
}

#[derive(rust_embed::RustEmbed)]
#[folder = "lang/"]
struct Files;

pub type Words = BTreeMap<String, String>;

static CATALOGS: LazyLock<BTreeMap<String, Words>> = LazyLock::new(|| {
    Files::iter()
        .filter_map(|f| Some((f.strip_suffix(".json")?.to_string(), serde_json::from_slice(&Files::get(&f)?.data).unwrap_or_default())))
        .collect()
});

/// The languages of the page and the terminal, each by its own name. English first after the default.
pub const LANGUAGES: [(&str, &str); 12] = [
    ("vi", "Tiếng Việt"),
    ("en", "English"),
    ("zh", "简体中文"),
    ("es", "Español"),
    ("hi", "हिन्दी"),
    ("pt", "Português"),
    ("ru", "Русский"),
    ("ja", "日本語"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("ko", "한국어"),
    ("id", "Bahasa Indonesia"),
];

/// What agents call a language.
pub fn english_name(code: &str) -> &'static str {
    match code {
        "vi" => "Vietnamese",
        "zh" => "Simplified Chinese",
        "es" => "Spanish",
        "hi" => "Hindi",
        "pt" => "Brazilian Portuguese",
        "ru" => "Russian",
        "ja" => "Japanese",
        "fr" => "French",
        "de" => "German",
        "ko" => "Korean",
        "id" => "Indonesian",
        _ => "English",
    }
}

pub fn known(code: &str) -> bool {
    LANGUAGES.iter().any(|l| l.0 == code)
}

pub fn catalog(code: &str) -> Option<&'static Words> {
    CATALOGS.get(code)
}

static CURRENT: LazyLock<RwLock<String>> = LazyLock::new(|| RwLock::new(DEFAULT.into()));

pub fn set(code: &str) {
    *CURRENT.write().unwrap() = if known(code) { code } else { DEFAULT }.into();
}

pub fn current() -> String {
    CURRENT.read().unwrap().clone()
}

/// A text from outside of the program, which may be one that Rolica suggested itself.
pub fn perhaps(s: &str) -> String {
    if CATALOGS.values().any(|w| w.contains_key(s)) { pack(s, &[]) } else { s.into() }
}

/// The text screen of Linux has room for a few hundred letters only. There the accents of Vietnamese are left out,
/// and languages with letters of their own give way to English.
static BARE: AtomicBool = AtomicBool::new(false);
pub fn for_console() {
    if std::env::var("TERM").is_ok_and(|t| t == "linux") {
        match current().as_str() {
            "vi" => BARE.store(true, Ordering::Relaxed),
            "zh" | "ja" | "ko" | "hi" | "ru" => set(ENGLISH),
            _ => {}
        }
    }
}

/// Without accents: `Đội ngũ` becomes `Doi ngu`.
pub fn bare(s: &str) -> String {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
    s.nfd()
        .filter(|c| !is_combining_mark(*c))
        .map(|c| {
            if c == 'đ' {
                'd'
            } else if c == 'Đ' {
                'D'
            } else {
                c
            }
        })
        .nfc()
        .collect()
}

/// The text in the user's language.
pub fn local(s: &str) -> String {
    let s = if s.contains(START) { show(s, &current()).into_owned() } else { s.into() };
    if BARE.load(Ordering::Relaxed) { bare(&s) } else { s }
}

/// The text as agents and logs get it.
pub fn english(s: &str) -> Cow<'_, str> {
    show(s, ENGLISH)
}

const MARKS: [char; 4] = [START, NEXT, ALSO, END];

/// Every message inside `s` in the given language; anything around them stays.
pub fn show<'a>(s: &'a str, lang: &str) -> Cow<'a, str> {
    if !s.contains(MARKS) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find(MARKS) {
        out.push_str(&rest[..at]);
        rest = if rest[at..].starts_with(START) {
            let (text, after) = message(&rest[at + 1..], lang);
            out.push_str(&text);
            after
        } else {
            &rest[at + 1..]
        };
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// One message, from after its start. A message that was cut short ends with the string.
fn message<'a>(s: &'a str, lang: &str) -> (String, &'a str) {
    let mut parts = vec![String::new()];
    let mut also: Option<String> = None;
    let mut rest = s;
    loop {
        let at = rest.find(MARKS);
        let last = also.as_mut().unwrap_or_else(|| parts.last_mut().unwrap());
        last.push_str(&rest[..at.unwrap_or(rest.len())]);
        let Some(at) = at else {
            rest = "";
            break;
        };
        let mark = rest[at..].chars().next();
        rest = &rest[at + 1..];
        match mark {
            Some(START) => {
                let (inner, after) = message(rest, lang);
                last.push_str(&inner);
                rest = after;
            }
            Some(NEXT) => parts.push(String::new()),
            Some(ALSO) => also = Some(String::new()),
            _ => break,
        }
    }
    if let Some((of, text)) = also.as_deref().and_then(|a| a.split_once(':'))
        && (lang == of || lang.is_empty())
    {
        return (text.into(), rest);
    }
    let text = CATALOGS.get(lang).and_then(|c| c.get(&parts[0])).filter(|t| !t.is_empty()).unwrap_or(&parts[0]).clone();
    (fill(&text, &parts[1..], lang), rest)
}

fn fill(text: &str, values: &[String], lang: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let place = rest.find('}').and_then(|end| {
            let (n, forms) = rest[1..end].split_once(':').map_or((&rest[1..end], None), |(n, f)| (n, Some(f)));
            let value = values.get(n.parse::<usize>().ok()?)?;
            let word = match forms {
                None => value.as_str(),
                Some(f) => {
                    let all: Vec<&str> = f.split('|').collect();
                    all[plural(value.trim().parse().unwrap_or(2), lang).min(all.len() - 1)]
                }
            };
            Some((word, end + 1))
        });
        let (word, len) = place.unwrap_or(("{", 1));
        out.push_str(word);
        rest = &rest[len..];
    }
    out.push_str(rest);
    out
}

/// Which of a word's forms goes with a number. The page has the same rule in `lang.svelte.js`.
fn plural(n: u64, lang: &str) -> usize {
    match lang {
        "vi" | "zh" | "ja" | "ko" | "id" => 0,
        "fr" | "pt" | "hi" => (n > 1) as usize,
        "ru" => match (n % 10, n % 100) {
            (1, h) if h != 11 => 0,
            (2..=4, h) if !(12..=14).contains(&h) => 1,
            _ => 2,
        },
        _ => (n != 1) as usize,
    }
}

/// Writes logs, in English.
pub struct Plain<W>(pub W);
impl<W: std::io::Write> std::io::Write for Plain<W> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.write_all(english(&String::from_utf8_lossy(b)).as_bytes())?;
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// Every text inside a JSON value in the given language.
pub fn show_all(v: &mut Value, lang: &str) {
    match v {
        Value::String(s) => {
            if let Cow::Owned(t) = show(s, lang) {
                *s = t;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| show_all(v, lang)),
        Value::Object(o) => o.values_mut().for_each(|v| show_all(v, lang)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_nesting_joining_and_cutting() {
        let inner = tr!("{0} {0:minute|minutes}", 3);
        let m = tr!("The data is back as it was {0} ago. The file from before is kept in {1}.", inner, "a{0}b");
        assert_eq!(english(&m), "The data is back as it was 3 minutes ago. The file from before is kept in a{0}b.");
        assert_eq!(show(&m, "vi"), "Đã lấy lại dữ liệu sao lưu cách đây 3 phút. Tệp trước đó được giữ ở a{0}b.");
        assert_eq!(english(&format!("x: {}; {}", tr!("Paused"), tr!("{0:file|files}", 1))), "x: Paused; file");
        let two = format!("{START}Sort photos{ALSO}vi:Xếp ảnh{END}");
        assert_eq!([english(&two), show(&two, "vi"), show(&two, "fr"), theirs(&two)], ["Sort photos", "Xếp ảnh", "Sort photos", "Xếp ảnh"]);
        let halved = tr!("{0} is running; please try again later, {1}", m.chars().take(20).collect::<String>(), 7);
        assert!(english(&halved).ends_with("please try again later, 7"));
        let cut: String = m.chars().take(20).collect();
        assert_eq!(english(&cut), "The data is back as");
        assert_eq!(english("plain {0} text"), "plain {0} text");
        assert_eq!([1, 2, 5, 11, 21, 22].map(|n| plural(n, "ru")), [0, 1, 2, 2, 0, 1]);
    }

    /// The text of a Rust string that starts at `s`, after its quote.
    fn literal(s: &str) -> String {
        let (mut out, mut c) = (String::new(), s.chars().peekable());
        while let Some(x) = c.next() {
            match x {
                '"' => break,
                '\\' => match c.next() {
                    Some('n') => out.push('\n'),
                    Some('\n') => while c.next_if(|x| x.is_whitespace()).is_some() {},
                    Some(x) => out.push(x),
                    None => {}
                },
                x => out.push(x),
            }
        }
        out
    }

    /// The key of a text of the page that starts at `s`, after its backtick, and those inside its values.
    fn template(s: &str, keys: &mut Vec<String>) {
        let (mut out, mut n, mut i) = (String::new(), 0, 0);
        let b = s.as_bytes();
        while i < b.len() && b[i] != b'`' {
            if b[i] == b'\\' {
                out.push(if b[i + 1] == b'n' { '\n' } else { b[i + 1] as char });
                i += 2;
            } else if s[i..].starts_with("${") {
                let (from, mut depth, mut quoted) = (i, 1, 0);
                i += 2;
                while depth > 0 {
                    match b[i] {
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        b'`' => quoted += 1,
                        _ => {}
                    }
                    i += 1;
                }
                assert!(quoted % 2 == 0, "{}", &s[from..i]);
                out.push_str(&format!("{{{n}}}"));
                n += 1;
            } else {
                let c = s[i..].chars().next().unwrap();
                out.push(c);
                i += c.len_utf8();
            }
        }
        keys.push(out);
    }

    fn all_texts() -> Vec<String> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut keys = vec![];
        let mut dirs = vec![root.join("src"), root.join("ui/src")];
        while let Some(d) = dirs.pop() {
            for f in std::fs::read_dir(d).unwrap().flatten().map(|f| f.path()) {
                if f.is_dir() {
                    dirs.push(f);
                    continue;
                }
                let text = std::fs::read_to_string(&f).unwrap().replace("\r\n", "\n");
                if f.extension().is_some_and(|x| x == "rs") {
                    let code = text.split("#[cfg(test)]\nmod ").next().unwrap();
                    for (i, _) in code.match_indices("tr!(").chain(code.match_indices("say!(")) {
                        // Not the end of another macro's name.
                        if code[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                            continue;
                        }
                        let rest = code[i..].split_once('(').unwrap().1.trim_start();
                        if let Some(s) = rest.strip_prefix('"') {
                            keys.push(literal(s));
                        }
                    }
                } else if !f.ends_with("lang.svelte.js") {
                    text.match_indices("tr`").for_each(|(i, _)| template(&text[i + 3..], &mut keys));
                }
            }
        }
        for f in std::fs::read_dir(root.join("assets/roles")).unwrap().flatten() {
            let r = crate::roles::Role::parse(&std::fs::read_to_string(f.path()).unwrap()).unwrap();
            keys.extend([r.title, r.description]);
        }
        let picks: toml::Table = std::fs::read_to_string(root.join("assets/picks.toml")).unwrap().parse().unwrap();
        for p in picks["pick"].as_array().unwrap() {
            keys.extend(["name", "about"].map(|k| p[k].as_str().unwrap().to_string()));
            let source: Value = serde_json::from_str(p["source"].as_str().unwrap()).unwrap_or_default();
            for s in source.as_object().into_iter().flat_map(|o| o.values()) {
                keys.extend(s["needs"].as_object().into_iter().flat_map(|n| n.values()).map(|v| v.as_str().unwrap().to_string()));
            }
        }
        keys.sort();
        keys.dedup();
        keys
    }

    fn places(s: &str) -> Vec<&str> {
        let mut v: Vec<&str> =
            s.match_indices('{').filter_map(|(i, _)| s[i + 1..].split(['}', ':']).next()).filter(|n| n.parse::<u8>().is_ok()).collect();
        v.sort();
        v.dedup();
        v
    }

    #[test]
    fn every_text_is_there_in_every_language() {
        let keys = all_texts();
        assert!(keys.len() > 1000, "{}", keys.len());
        for (code, _) in LANGUAGES.iter().filter(|l| l.0 != ENGLISH) {
            let words = catalog(code).unwrap_or_else(|| panic!("no catalog for {code}"));
            let missing: Vec<&String> = keys.iter().filter(|k| !words.contains_key(*k)).collect();
            assert!(missing.is_empty(), "{code} lacks {}: {}", missing.len(), serde_json::to_string_pretty(&missing).unwrap());
            let unused: Vec<&String> = words.keys().filter(|k| keys.binary_search(k).is_err()).collect();
            assert!(unused.is_empty(), "{code}: nobody says {unused:#?}");
            for (k, v) in words {
                assert_eq!(places(k), places(v), "{code}: {k:?} and {v:?}");
                let forms = |s: &str| s.matches('|').count();
                let most = if *code == "ru" { 2 } else { 1 };
                assert!(!k.contains('|') || forms(v) <= forms(k) * most, "{code}: {v:?}");
                // What stands at the edge of a text joins it to its neighbours.
                let edge = |s: &str| (s.starts_with(char::is_whitespace), s.ends_with('\n'));
                assert_eq!(edge(k), edge(v), "{code}: {k:?} and {v:?}");
            }
        }
    }
}
