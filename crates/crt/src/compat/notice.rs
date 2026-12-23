//! What a player reads about mods and imports outside of the game screen.
use std::path::Path;

use anyhow::anyhow;
use crt_core::mods::{Misfit, MissingMod, ModPlan};

use super::world_mods::CORE;
use crate::view::Language;

/// A line about the mods, in both languages.
pub(crate) struct Notice {
    pub ko: String,
    pub en: String,
}

impl Notice {
    pub fn new(ko: impl Into<String>, en: impl Into<String>) -> Self {
        Self {
            ko: ko.into(),
            en: en.into(),
        }
    }

    pub fn text(&self, language: Language) -> &str {
        language.text(&self.ko, &self.en)
    }

    /// Refuse the mods with this text.
    pub fn refusal(&self, language: Language) -> anyhow::Error {
        anyhow!("{}", self.text(language))
    }

    fn then(self, next: &Self) -> Self {
        Self {
            ko: format!("{}. {}", self.ko, next.ko),
            en: format!("{}. {}", self.en, next.en),
        }
    }
}

/// Scripts stay off until the player names their mods in --lua-mods. The core
/// counts only when the player did not choose the list.
pub(super) fn silent_scripts(plan: &ModPlan, approved: &[String], chosen: bool) -> Option<Notice> {
    let list = plan
        .mods()
        .iter()
        .filter(|m| m.lua_api_version.is_some() && !(chosen && m.core))
        .map(|m| m.id.as_str())
        .filter(|id| !approved.iter().any(|a| a == id))
        .collect::<Vec<_>>()
        .join(", ");
    (!list.is_empty()).then(|| Notice {
        ko: format!(
            "스크립트가 꺼진 모드: {list}. --features lua 빌드에서 --lua-mods로 허용하세요"
        ),
        en: format!("scripts stay off in: {list}. Allow them with --lua-mods in a build with --features lua"),
    })
}

/// Where a list of mods comes from. It decides what the player can do when
/// the list does not work.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    Chosen,
    World,
    Save,
}

/// The directory that was searched for mods.
#[derive(Clone, Copy)]
pub(super) struct Searched<'a> {
    pub directory: &'a Path,
    /// Whether --mods-dir named it.
    pub named: bool,
    pub origin: Origin,
}

impl Searched<'_> {
    /// What a directory for --mods-dir has to hold. It replaces the standard
    /// one, so a directory with only the missing mod would lack the core, and
    /// the core finds its data beside the directory.
    fn complete(self) -> Notice {
        let path = self.directory.display();
        Notice {
            ko: format!("--mods-dir는 기본 모드 디렉터리를 대신합니다. {path}은(는) BN JSON 디렉터리 옆에 있어야 하고 {CORE}을 포함한 모든 모드가 들어 있어야 합니다"),
            en: format!("--mods-dir replaces the standard mod directory. {path} must lie beside the BN JSON directory and hold every mod, also {CORE}"),
        }
    }

    fn advice(self) -> Notice {
        let path = self.directory.display();
        let mut advice = if self.named {
            self.complete()
        } else {
            Notice {
                ko: format!("없는 모드를 {path}에 넣으세요. BN JSON 디렉터리 옆에 있고 {CORE}을 포함한 모든 모드가 든 다른 디렉터리를 --mods-dir로 지정할 수도 있습니다"),
                en: format!("Put the missing mods in {path}. Or use --mods-dir to name another directory beside the BN JSON directory that holds every mod, also {CORE}"),
            }
        };
        match self.origin {
            Origin::Chosen => {}
            Origin::World => {
                advice = advice.then(&Notice::new(
                    "--mods로 다른 모드를 고를 수도 있습니다",
                    "Or choose other mods with --mods",
                ));
            }
            Origin::Save => {
                advice = advice.then(&Notice::new(
                    "저장할 때 --mods-dir를 썼다면 같은 디렉터리를 다시 지정하세요",
                    "If the game was started with --mods-dir, name the same directory again",
                ));
            }
        }
        advice
    }

    /// Name every missing mod at once, first those that the list itself names.
    fn missing(self, mods: &[MissingMod]) -> Notice {
        let listed = mods.iter().filter(|m| m.needed_by.is_none());
        let listed = listed.map(|m| m.id.as_str()).collect::<Vec<_>>();
        let list = listed.join(", ");
        let named = match listed.len() {
            0 => None,
            _ if self.origin == Origin::World => Some(Notice {
                ko: format!("BN 월드가 쓰는 모드가 설치되어 있지 않습니다: {list}"),
                en: format!("the BN world uses mods that are not installed: {list}"),
            }),
            n => Some(Notice {
                ko: format!("모드 {list}이(가) 설치되어 있지 않습니다"),
                en: match n {
                    1 => format!("mod {list} is not installed"),
                    _ => format!("mods {list} are not installed"),
                },
            }),
        };
        let needed = mods.iter().filter_map(|m| {
            let (id, by) = (&m.id, m.needed_by.as_ref()?);
            Some(Notice {
                ko: format!("모드 {by}에 필요한 {id}이(가) 설치되어 있지 않습니다"),
                en: format!("mod {by} needs {id}, which is not installed"),
            })
        });
        let parts = named.into_iter().chain(needed);
        parts
            .reduce(|all, next| all.then(&next))
            .expect("a missing mod")
    }

    /// The directory itself cannot be read, for example because its core does
    /// not find its data.
    pub fn unreadable(self) -> Notice {
        let path = self.directory.display();
        let failed = Notice {
            ko: format!("모드 디렉터리 {path}을(를) 읽을 수 없습니다"),
            en: format!("cannot read the mods in {path}"),
        };
        if self.named {
            failed.then(&self.complete())
        } else {
            failed
        }
    }

    /// Explain why a list of mods cannot be used and what to do about it.
    pub fn explain(self, misfit: &Misfit) -> Notice {
        let ko = match misfit {
            Misfit::Missing(mods) => {
                return self.missing(mods).then(&self.advice());
            }
            Misfit::Obsolete { id } => {
                format!("모드 {id}은(는) 새 게임에서 숨긴 모드입니다")
            }
            Misfit::Cycle { id } => format!("모드 {id}의 의존 관계가 순환합니다"),
            Misfit::Core => "기본 모드 하나를 맨 먼저 불러와야 합니다".into(),
            Misfit::Conflict { id, other } => {
                format!("모드 {id}과(와) {other}은(는) 함께 쓸 수 없습니다")
            }
        };
        let reason = Notice {
            ko,
            en: misfit.to_string(),
        };
        match (misfit, self.origin) {
            (Misfit::Obsolete { .. }, _) => reason.then(&Notice::new(
                "쓰려면 --include-obsolete를 추가하세요",
                "Add --include-obsolete to use it",
            )),
            (_, Origin::World) => Notice {
                ko: format!("BN 월드의 모드를 함께 쓸 수 없습니다: {}", reason.ko),
                en: format!(
                    "the mods of the BN world do not fit together: {}",
                    reason.en
                ),
            }
            .then(&Notice::new(
                "--mods로 다른 모드를 고르세요",
                "Choose other mods with --mods",
            )),
            _ => reason,
        }
    }
}
