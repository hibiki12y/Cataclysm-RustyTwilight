//! The 13 languages of BN and the files of one of them. Screen text exists in
//! Korean and English; the files translate names of the data.

mod catalog;

use std::{
    fmt, fs,
    path::{Path, PathBuf},
};

use anyhow::{ensure, Context, Result};
use crt_core::mods::ModPlan;

pub(crate) use catalog::{Library, Text};

use crate::{compat::Notice, view::Language};

/// Larger files are no translation.
const MAX_FILE: u64 = 128 << 20;

/// One record of data/raw/languages.json.
#[derive(Debug, PartialEq, Eq)]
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
}

impl Tongue {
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
        Self::leak(Locale::named(id).expect("id"), Library::new(vec![catalog]))
    }

    fn leak(locale: &'static Locale, library: Library) -> Language {
        Language::Loaded(Box::leak(Box::new(Self { locale, library })))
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

    fn at(root: Option<PathBuf>, mods: Vec<PathBuf>) -> Self {
        Self {
            root,
            mods,
            open: [None; 13],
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
        let language = if matches!(locale.id, "ko_KR" | "en_US") && library.is_empty() {
            locale.screen()
        } else {
            Tongue::leak(locale, library)
        };
        self.open[index] = Some(language);
        (language, notices)
    }

    /// The base file, then each mod. Each is the first candidate that is a
    /// regular file, and a broken one is reported and passed over.
    fn read(&self, locale: &Locale, notices: &mut Vec<Notice>) -> Vec<catalog::Catalog> {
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

#[cfg(test)]
mod tests;
