//! What a player reads about mods and imports outside of the game screen.
use std::{fmt, path::Path};

use anyhow::anyhow;
use crt_core::{
    mods::{BrokenFile, Misfit, MissingMod, ModPlan, ScriptsChanged},
    setup::Bilingual,
    Ability, AbilityOutOfRange, ImportLimit, LimitExceeded, OptionFault, OptionMisfit, SaveFault,
    TakedownBlock, Wanted,
};

use super::world_mods::CORE;
use crate::view::Language;

/// A line for the player, in both languages. Where the language is not known,
/// it can be an error, and `translate` finds it again.
#[derive(Debug, PartialEq, Eq)]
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

impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.en)
    }
}

impl std::error::Error for Notice {}

/// A construction that BN has and CRT cannot run yet.
pub(crate) fn excluded_text(id: &str, language: Language) -> String {
    if language.korean() {
        format!("아직 지원하지 않는 건설입니다: {id}")
    } else {
        format!("Not supported yet: {id}")
    }
}

/// Explain an error that stops the program in the language of the player.
/// Causes that only a mod author can use stay below it as they are.
pub(crate) fn translate(error: anyhow::Error, language: Language) -> anyhow::Error {
    if !language.korean() {
        return error;
    }
    if let Some(block) = error.downcast_ref::<TakedownBlock>() {
        return anyhow!(crate::view::takedown_block_text(*block, language));
    }
    if let Some(misfit) = error.downcast_ref::<OptionMisfit>() {
        return anyhow!(unusable_option(misfit));
    }
    if let Some(refused) = error.downcast_ref::<AbilityOutOfRange>() {
        return reworded::<AbilityOutOfRange>(&error, ability_out_of_range(refused));
    }
    if let Some(fault) = error.downcast_ref::<SaveFault>() {
        return reworded::<SaveFault>(&error, save_fault(fault));
    }
    if let Some(refused) = error.downcast_ref::<LimitExceeded>() {
        // The reason alone: the title screen shows only the outermost text.
        let text = import_limit(refused);
        return error.context(text);
    }
    let text = if let Some(broken) = error.downcast_ref::<BrokenFile>() {
        let (id, file) = (&broken.mod_id, broken.file.display());
        format!("모드 {id}의 {file}을(를) 읽을 수 없습니다")
    } else if error.is::<ScriptsChanged>() {
        "저장한 뒤에 모드의 스크립트가 바뀌었습니다. 저장할 때와 같은 모드 파일이 필요합니다".into()
    } else if let Some(notice) = error.downcast_ref::<Notice>() {
        notice.ko.clone()
    } else if let Some(refusal) = error.downcast_ref::<Bilingual>() {
        refusal.ko.clone()
    } else {
        return error;
    };
    if error.is::<Notice>() && error.chain().count() == 1 {
        anyhow!(text)
    } else {
        error.context(text)
    }
}

/// Put `text` in place of the cause of type `E`. The file that was read stays
/// in front of it, and what led to it stays below.
fn reworded<E>(error: &anyhow::Error, text: String) -> anyhow::Error
where
    E: std::error::Error + Send + Sync + 'static,
{
    let mut causes = error.chain();
    let mut line = String::new();
    for cause in causes.by_ref().take_while(|cause| !cause.is::<E>()) {
        line = format!("{line}{cause}: ");
    }
    line.push_str(&text);
    let below = causes.map(ToString::to_string).collect::<Vec<_>>();
    if below.is_empty() {
        anyhow!(line)
    } else {
        anyhow!(below.join(": ")).context(line)
    }
}

/// The Korean text for a damaged save or BN world.
fn save_fault(fault: &SaveFault) -> String {
    let text = match fault {
        SaveFault::TileVarsTwice => "BN 타일 변수가 중복됩니다",
        SaveFault::TileVarsTruncated => "BN 타일 변수가 중간에 끊겼습니다",
        SaveFault::TileVarsMisplaced => "BN 타일 변수가 잘못되었거나 중복됩니다",
        SaveFault::TileVarPosition(_) => "BN 타일 변수의 위치가 올바르지 않습니다",
        SaveFault::TileVarValue(_) => "BN 타일 변수가 올바르지 않습니다",
        SaveFault::OutsideSubmap => "BN 위치가 서브맵을 벗어났습니다",
        SaveFault::VehicleGrab => "BN 차량을 잡은 상태가 올바르지 않습니다",
        SaveFault::Conversation(name) => {
            return format!("{name}과(와)의 대화 상태가 올바르지 않습니다")
        }
        SaveFault::TalkMemory => "대화 기억이 올바르지 않습니다",
        SaveFault::TalkVariables => "대화 변수가 올바르지 않습니다",
        SaveFault::EffectDose(id) => {
            return format!("BN 효과 {id}의 지속 시간이나 강도가 올바르지 않습니다")
        }
    };
    text.into()
}

/// The Korean text for an import that is larger than a cap of CRT.
fn import_limit(refused: &LimitExceeded) -> String {
    use ImportLimit::*;
    let (n, mib) = (refused.max, refused.max >> 20);
    match refused.limit {
        SaveBytes => format!("BN 저장 파일이 {mib} MiB보다 큽니다"),
        RecordBytes => format!("BN 월드 기록 하나가 {mib} MiB보다 큽니다"),
        TotalBytes => format!("연결된 BN 월드가 {mib} MiB보다 큽니다"),
        RecordValues => format!("BN 기록 하나에 JSON 값이 {n}개보다 많습니다"),
        TileText => format!("BN 칸 변수가 {mib} MiB보다 큽니다"),
        ItemState => format!("BN 물품 변수가 {mib} MiB보다 큽니다"),
        WorldItems => format!("BN 월드의 물품이 {n}개보다 많습니다"),
        ReadRecords => {
            format!("읽은 BN 구역의 물품·차량 부품·출현 지점이 {n}개보다 많습니다")
        }
        CarriedItems => format!("BN 생존자의 소지품이 {n}개보다 많습니다"),
        Objects => format!("BN 월드의 물품 묶음이 {n}개보다 많습니다"),
        Vehicles => format!("BN 월드의 차량이 {n}대보다 많습니다"),
        Residents => format!("BN 월드의 주민이 {n}명보다 많습니다"),
        Monsters => format!("BN 월드의 몬스터가 {n}마리보다 많습니다"),
    }
}

/// The Korean text for an ability that no survivor can have.
fn ability_out_of_range(refused: &AbilityOutOfRange) -> String {
    let name = match refused.ability {
        Ability::Strength => "힘",
        Ability::Dexterity => "민첩",
        Ability::Intelligence => "지능",
        Ability::Perception => "지각",
    };
    let AbilityOutOfRange {
        value, min, max, ..
    } = refused;
    format!("{name}은 {min}부터 {max}까지여야 합니다. 주어진 값: {value}")
}

/// The Korean text for an option that stops the load.
fn unusable_option(misfit: &OptionMisfit) -> String {
    let source = match &misfit.mod_id {
        Some(id) => format!("모드 {id}"),
        None => "BN 데이터".into(),
    };
    let reason = match misfit.fault {
        OptionFault::Twice => "같은 모드에 두 번 있습니다. 하나만 남기세요".into(),
        OptionFault::Stype(stype) => format!("stype이 맞지 않습니다. 필요한 stype: {stype}"),
        OptionFault::Value(wanted) => {
            let wanted = match wanted {
                Wanted::Bool => "true 또는 false".into(),
                Wanted::Whole { min: None, max } => format!("{max} 이하의 정수"),
                Wanted::Whole {
                    min: Some(min),
                    max,
                } => format!("{min}부터 {max}까지의 정수"),
                Wanted::AtLeastZero => "0 이상의 수".into(),
                Wanted::AboveZero => "0보다 큰 수".into(),
            };
            format!("값을 쓸 수 없습니다. 필요한 값: {wanted}")
        }
    };
    let (name, file, entry) = (&misfit.name, misfit.file.display(), misfit.entry);
    format!("{source}의 옵션 {name}: {reason} ({file}, {entry}번째 항목)")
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

#[cfg(test)]
mod tests {
    use super::*;

    /// What: every import limit has a Korean text with its number. Why: the
    /// title screen shows only this text. How: translate each limit; English
    /// keeps the text of the core.
    #[test]
    fn every_import_limit_has_a_korean_text() {
        use ImportLimit::*;
        for (limit, max, number) in [
            (SaveBytes, 32 << 20, "32 MiB"),
            (RecordBytes, 8 << 20, "8 MiB"),
            (TotalBytes, 256 << 20, "256 MiB"),
            (RecordValues, 1 << 23, "8388608"),
            (TileText, 16 << 20, "16 MiB"),
            (ItemState, 4 << 20, "4 MiB"),
            (WorldItems, 1 << 18, "262144"),
            (ReadRecords, 1 << 19, "524288"),
            (CarriedItems, 1 << 15, "32768"),
            (Objects, 1 << 19, "524288"),
            (Vehicles, 2048, "2048"),
            (Residents, 2048, "2048"),
            (Monsters, 1 << 15, "32768"),
        ] {
            let refused = LimitExceeded { limit, max };
            let english = refused.to_string();
            let korean = translate(refused.clone().into(), Language::Ko).to_string();
            assert!(
                korean.contains(number) && !korean.ends_with('.'),
                "{korean}"
            );
            assert!(korean.contains("BN"), "{korean}");
            let same = translate(refused.into(), Language::En).to_string();
            assert_eq!(same, english);
        }
    }
}
