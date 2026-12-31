//! The 13 languages of BN and the files of one of them. Screen text exists in
//! Korean and English; the files translate names of the data.

mod catalog;

use std::{
    borrow::Cow,
    fmt, fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use anyhow::{ensure, Context, Result};
use crt_core::mods::ModPlan;

pub(crate) use catalog::{Library, Text};

use crate::{compat::Notice, mission::Mission, view::Language};

/// Larger files are no translation.
const MAX_FILE: u64 = 128 << 20;

thread_local! {
    static MESSAGE_KOREAN: std::cell::Cell<Option<Language>> = const { std::cell::Cell::new(None) };
}

/// One record of data/raw/languages.json.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Locale {
    pub id: &'static str,
    pub name: &'static str,
}

const fn locale(id: &'static str, name: &'static str) -> Locale {
    Locale { id, name }
}

/// In the order of languages.json. A test compares the two.
pub(crate) static LOCALES: [Locale; 13] = [
    locale("en_US", "English"),
    locale("de_DE", "Deutsch"),
    locale("es_AR", "Español (Argentina)"),
    locale("es_ES", "Español (España)"),
    locale("fr_FR", "Français"),
    locale("hu_HU", "Magyar"),
    locale("ja_JP", "日本語"),
    locale("ko_KR", "한국어"),
    locale("pl_PL", "Polski"),
    locale("pt_BR", "Português (Brasil)"),
    locale("ru_RU", "Русский"),
    locale("zh_CN", "中文 (天朝)"),
    locale("zh_TW", "中文 (台灣)"),
];

impl Locale {
    /// A full id, or the language part if only one id has it.
    pub fn named(text: &str) -> Option<&'static Self> {
        if let Some(found) = LOCALES.iter().find(|l| l.id == text) {
            return Some(found);
        }
        let mut short = LOCALES
            .iter()
            .filter(|l| l.id.split('_').next() == Some(text));
        let found = short.next()?;
        short.next().is_none().then_some(found)
    }

    /// Whether the screen text is Korean. Otherwise it is English.
    pub fn korean(&self) -> bool {
        self.id == "ko_KR"
    }

    /// The language without any file.
    pub fn screen(&self) -> Language {
        if self.korean() {
            Language::Ko
        } else {
            Language::En
        }
    }

    #[cfg(any(test, feature = "graphics"))]
    pub fn index(&self) -> usize {
        let found = LOCALES.iter().position(|l| l.id == self.id);
        found.expect("a listed language")
    }
}

/// One language with its files. It lives until the program ends.
pub(crate) struct Tongue {
    pub locale: &'static Locale,
    library: Library,
    /// Only new web survivors use the bundled character-creation vocabulary.
    pub survivor_names: bool,
}

impl Tongue {
    /// Scenario filters must recognize the bundled names even after a reload
    /// on a host with different language files or a different player locale.
    pub(crate) fn bundled_korean() -> Language {
        static KOREAN: OnceLock<Tongue> = OnceLock::new();
        Language::Loaded(KOREAN.get_or_init(|| Self {
            locale: Language::Ko.locale(),
            library: Library::new(Vec::new()),
            survivor_names: true,
        }))
    }

    /// Run `f` with `language`'s loaded Korean mod catalogs available to
    /// bilingual log/notice formatting (#440).
    pub(crate) fn with_message_korean<R>(language: Language, f: impl FnOnce() -> R) -> R {
        struct Reset(Option<Language>);
        impl Drop for Reset {
            fn drop(&mut self) {
                MESSAGE_KOREAN.with(|slot| slot.set(self.0));
            }
        }
        let next = match language {
            Language::Loaded(tongue) if tongue.locale.korean() => Some(language),
            _ => None,
        };
        let prev = MESSAGE_KOREAN.with(|slot| {
            let prev = slot.get();
            slot.set(next);
            prev
        });
        let _reset = Reset(prev);
        f()
    }

    /// Active Korean catalog for bilingual log/notice formatting, falling back
    /// to bundled Korean when no mod-loaded Korean catalog is scoped (#440).
    pub(crate) fn message_korean() -> Language {
        MESSAGE_KOREAN
            .with(|slot| slot.get())
            .unwrap_or_else(Self::bundled_korean)
    }

    #[cfg(any(test, feature = "graphics"))]
    pub fn is_empty(&self) -> bool {
        self.library.is_empty()
    }

    pub fn find(&self, text: &Text, count: Option<u64>) -> Option<&str> {
        self.library.find(text, count)
    }

    /// A loaded language from the text of one PO file.
    #[cfg(test)]
    pub fn from_po(id: &str, po: &str) -> Language {
        let catalog = catalog::Catalog::from_po(po).expect("PO text");
        Self::leak(
            Locale::named(id).expect("id"),
            Library::new(vec![catalog]),
            false,
        )
    }

    /// A loaded language from the bytes of one MO file.
    #[cfg(test)]
    pub fn from_mo(id: &str, bytes: &[u8]) -> Language {
        let catalog = catalog::Catalog::from_mo(bytes).expect("MO bytes");
        Self::leak(
            Locale::named(id).expect("id"),
            Library::new(vec![catalog]),
            false,
        )
    }

    fn leak(locale: &'static Locale, library: Library, survivor_names: bool) -> Language {
        Language::Loaded(Box::leak(Box::new(Self {
            locale,
            library,
            survivor_names,
        })))
    }
}

impl PartialEq for Tongue {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for Tongue {}

impl fmt::Debug for Tongue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.locale.id)
    }
}

/// Finds the files of a language and reads each language once.
pub(crate) struct Languages {
    /// BN's base path. None if the data has no two parents.
    root: Option<PathBuf>,
    mods: Vec<PathBuf>,
    open: [Option<Language>; 13],
    survivor_names: bool,
    #[cfg(test)]
    pub reads: usize,
}

/// The directories of the mods in their load order.
fn folders(plan: Option<&ModPlan>) -> Vec<PathBuf> {
    let Some(plan) = plan else {
        return Vec::new();
    };
    plan.ids()
        .filter_map(|id| plan.root(id))
        .map(Path::to_path_buf)
        .collect()
}

impl Languages {
    pub fn new(data_dir: &Path, plan: Option<&ModPlan>) -> Self {
        let root = data_dir.canonicalize().ok();
        let root = root
            .as_deref()
            .and_then(Path::parent)
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        Self::at(root, folders(plan))
    }

    /// The mods of the plan that bring translations. Two plans with the same
    /// ones read the same files.
    pub fn translated(plan: Option<&ModPlan>) -> Vec<PathBuf> {
        let mut folders = folders(plan);
        folders.retain(|folder| folder.join("lang").is_dir());
        folders
    }

    fn at(root: Option<PathBuf>, mods: Vec<PathBuf>) -> Self {
        Self {
            root,
            mods,
            open: [None; 13],
            survivor_names: false,
            #[cfg(test)]
            reads: 0,
        }
    }

    /// The same folders again change nothing. Others forget what was read.
    #[cfg(feature = "graphics")]
    pub fn set_mods(&mut self, plan: Option<&ModPlan>) {
        self.set_folders(folders(plan));
    }

    #[cfg(any(test, feature = "graphics"))]
    fn set_folders(&mut self, mods: Vec<PathBuf>) {
        if mods != self.mods {
            self.mods = mods;
            self.open = [None; 13];
        }
    }

    #[cfg(all(test, feature = "graphics"))]
    pub fn mods(&self) -> &[PathBuf] {
        &self.mods
    }

    /// Call before opening the first locale for a character creator, a resumed
    /// survivor or an imported world of Bright Nights. Old games retain their original display and search text.
    pub fn enable_survivor_names(&mut self) {
        if !self.survivor_names {
            self.survivor_names = true;
            for cached in &mut self.open {
                if cached.is_some_and(Language::korean) {
                    *cached = None;
                }
            }
        }
    }

    /// Worlds that began on the map of Bright Nights, or came from it, have
    /// survivors with names of their own.
    pub fn enable_names_of(&mut self, mission: &Mission) {
        let created = mission.character_options();
        if created.is_some_and(|options| options.map_start) || mission.imported_world() {
            self.enable_survivor_names();
        }
    }

    /// The language, and one notice for each file that cannot be read.
    pub fn open(&mut self, locale: &'static Locale) -> (Language, Vec<Notice>) {
        let index = LOCALES.iter().position(|l| l.id == locale.id);
        let index = index.expect("a listed language");
        if let Some(language) = self.open[index] {
            return (language, Vec::new());
        }
        #[cfg(test)]
        {
            self.reads += 1;
        }
        let mut notices = Vec::new();
        let catalogs = self.read(locale, &mut notices);
        let library = Library::new(catalogs);
        let survivor_names = self.survivor_names && locale.korean();
        let language =
            if !survivor_names && matches!(locale.id, "ko_KR" | "en_US") && library.is_empty() {
                locale.screen()
            } else {
                Tongue::leak(locale, library, survivor_names)
            };
        self.open[index] = Some(language);
        (language, notices)
    }

    /// Candidate catalog folders and relative file paths for `locale`.
    fn candidates(&self, locale: &Locale) -> Vec<(PathBuf, Vec<String>)> {
        let Some(root) = &self.root else {
            return Vec::new();
        };
        let short = locale.id.split('_').next().unwrap_or(locale.id);
        let names = [locale.id, short];
        let names = &names[..if short == locale.id { 1 } else { 2 }];
        let base = names
            .iter()
            .map(|n| format!("mo/{n}/LC_MESSAGES/cataclysm-bn.mo"))
            .chain(names.iter().map(|n| format!("po/{n}.po")));
        let mut found = vec![(root.join("lang"), base.collect::<Vec<_>>())];
        for folder in &self.mods {
            let mo = names.iter().map(|n| format!("{n}.mo"));
            let po = names.iter().map(|n| format!("{n}.po"));
            found.push((folder.join("lang"), mo.chain(po).collect()));
        }
        found
    }

    /// Returns whether at least one `.mo` or `.po` catalog file exists on disk for `locale`.
    pub fn has_catalog(&self, locale: &Locale) -> bool {
        self.candidates(locale)
            .into_iter()
            .any(|(folder, names)| names.iter().any(|n| folder.join(n).is_file()))
    }

    /// The base file, then each mod. Each is the first candidate that is a
    /// regular file, and a broken one is reported and passed over.
    fn read(&self, locale: &Locale, notices: &mut Vec<Notice>) -> Vec<catalog::Catalog> {
        let found = self.candidates(locale);
        let mut catalogs = Vec::new();
        for (folder, candidates) in found {
            let Some(name) = candidates.iter().find(|n| folder.join(n).is_file()) else {
                continue;
            };
            match read_file(&folder.join(name)) {
                Ok(catalog) => catalogs.push(catalog),
                Err(error) => {
                    eprintln!("{}: {error:#}", folder.join(name).display());
                    notices.push(Notice::new(
                        format!("번역 파일을 읽을 수 없습니다: {name}"),
                        format!("Cannot read the translation file: {name}"),
                    ));
                }
            }
        }
        catalogs
    }
}

fn read_file(path: &Path) -> Result<catalog::Catalog> {
    let size = fs::metadata(path)?.len();
    ensure!(size <= MAX_FILE, "translation file too large");
    let bytes = fs::read(path)?;
    if path.extension().is_some_and(|e| e == "mo") {
        catalog::Catalog::from_mo(&bytes)
    } else {
        let text = std::str::from_utf8(&bytes).context("not UTF-8")?;
        catalog::Catalog::from_po(text)
    }
}

/// Strip BN `<color_...>` and `</color>` markup tags from translated strings
/// so mod PO/MO entries never leak raw tag syntax onto terminal or web views.
pub(crate) fn strip_markup(text: &str) -> Cow<'_, str> {
    if !text.contains("<color_") && !text.contains("</color>") {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("</color>") {
            rest = after;
            continue;
        }
        if let Some(after) = rest.strip_prefix("<color_") {
            if let Some(end) = after.find('>') {
                if after[..end]
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    rest = &after[end + 1..];
                    continue;
                }
            }
        }
        let step = rest.chars().next().map_or(1, char::len_utf8);
        let next = rest[step..].find('<').map_or(rest.len(), |idx| idx + step);
        out.push_str(&rest[..next]);
        rest = &rest[next..];
    }
    Cow::Owned(out)
}

/// Safe printf-style placeholder formatting (`%s`, `%d`, `%i`, `%u`, `%f`,
/// positional `%1$s` / `%2$d`, and `%%`) for translated templates. Never
/// panics on malformed, reordered, or out-of-range specifiers in PO files.
pub(crate) fn format_printf(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len());
    let bytes = template.as_bytes();
    let mut i = 0;
    let mut seq = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i] != b'%' {
                i += 1;
            }
            out.push_str(&template[start..i]);
            continue;
        }
        if i + 1 >= bytes.len() {
            out.push('%');
            break;
        }
        if bytes[i + 1] == b'%' {
            out.push('%');
            i += 2;
            continue;
        }
        // Optional positional index: `%<digits>$`.
        let mut cursor = i + 1;
        let mut pos_index: Option<usize> = None;
        let digits_start = cursor;
        while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
            cursor += 1;
        }
        if cursor > digits_start && cursor < bytes.len() && bytes[cursor] == b'$' {
            if let Ok(n) = template[digits_start..cursor].parse::<usize>() {
                if n > 0 {
                    pos_index = Some(n - 1);
                    cursor += 1;
                }
            }
        } else {
            cursor = i + 1;
        }
        // Skip optional printf flags / width / precision (e.g. `02`, `.1`, `+`).
        while cursor < bytes.len()
            && matches!(
                bytes[cursor],
                b'-' | b'+' | b' ' | b'#' | b'0'..=b'9' | b'.' | b'l' | b'h' | b'z'
            )
        {
            cursor += 1;
        }
        if cursor < bytes.len()
            && matches!(
                bytes[cursor],
                b's' | b'd' | b'i' | b'u' | b'f' | b'g' | b'x' | b'X'
            )
        {
            let idx = match pos_index {
                Some(idx) => idx,
                None => {
                    let cur = seq;
                    seq = seq.saturating_add(1);
                    cur
                }
            };
            if let Some(arg) = args.get(idx) {
                out.push_str(arg);
            } else {
                out.push_str(&template[i..=cursor]);
            }
            i = cursor + 1;
        } else {
            out.push('%');
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests;
