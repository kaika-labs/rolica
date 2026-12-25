//! The fonts that are installed on this machine and can show the user's language.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

fn folders(home: &Path) -> Vec<PathBuf> {
    let at = |p: &str| home.join(p);
    if cfg!(windows) {
        let windows = std::env::var_os("WINDIR").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        vec![windows.join("Fonts"), at(r"AppData\Local\Microsoft\Windows\Fonts")]
    } else if cfg!(target_os = "macos") {
        vec!["/System/Library/Fonts".into(), "/Library/Fonts".into(), at("Library/Fonts")]
    } else {
        vec![
            "/usr/share/fonts".into(),
            "/usr/local/share/fonts".into(),
            "/run/current-system/sw/share/X11/fonts".into(),
            at(".local/share/fonts"),
            at(".fonts"),
        ]
    }
}

/// A letter that a font for this language must have.
fn sample(lang: &str) -> char {
    match lang {
        "vi" => 'ệ',
        "zh" => '的',
        "ja" => 'の',
        "ko" => '한',
        "hi" => 'ह',
        "ru" => 'ж',
        "en" | "id" => 'e',
        _ => 'é',
    }
}

fn files(dir: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 5 {
                files(&p, depth + 1, out);
            }
        } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| ["ttf", "otf", "ttc", "otc"].contains(&x.to_lowercase().as_str())) {
            out.push(p);
        }
    }
}

/// Name of the family, and whether it has this letter.
fn read(data: &[u8], n: u32, letter: char) -> Option<(String, bool)> {
    use ttf_parser::name_id::{FAMILY, TYPOGRAPHIC_FAMILY};
    let f = ttf_parser::Face::parse(data, n).ok()?;
    // The upright one speaks for its family.
    if f.is_italic() {
        return None;
    }
    let name = |id: u16| {
        let all = f.names().into_iter().filter(|x| x.name_id == id && x.is_unicode());
        let mut all: Vec<_> = all.collect();
        // What programs ask for is the English name.
        all.sort_by_key(|x| x.language_id != 0x409);
        all.first().and_then(|x| x.to_string())
    };
    let family = name(TYPOGRAPHIC_FAMILY).or_else(|| name(FAMILY))?;
    Some((family, f.glyph_index(letter).is_some() && f.glyph_index('a').is_some()))
}

/// Families in alphabetical order. The first look at a slow disk takes a moment, so it is kept.
pub fn installed(home: &Path, lang: &str) -> Vec<String> {
    static KNOWN: Mutex<BTreeMap<char, Vec<String>>> = Mutex::new(BTreeMap::new());
    let letter = sample(lang);
    if let Some(k) = KNOWN.lock().unwrap().get(&letter) {
        return k.clone();
    }
    let mut all = vec![];
    folders(home).iter().for_each(|d| files(d, 0, &mut all));
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for p in all.iter().take(8000) {
        let Ok(file) = std::fs::File::open(p) else { continue };
        // SAFETY: font files are replaced and not rewritten; only the few pages with names are read.
        let Ok(map) = (unsafe { memmap2::Mmap::map(&file) }) else { continue };
        for n in 0..ttf_parser::fonts_in_collection(&map).unwrap_or(1).min(32) {
            if let Some((family, true)) = read(&map, n, letter)
                && !family.starts_with('.')
            {
                out.entry(family.to_lowercase()).or_insert(family);
            }
        }
    }
    let list: Vec<String> = out.into_values().collect();
    KNOWN.lock().unwrap().insert(letter, list.clone());
    list
}
