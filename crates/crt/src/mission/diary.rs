//! The player's diary: dated pages that snapshot character progression
//! (stats, skills, mutations, kills) and hold free-form UTF-8 text.
//! Long pages are built across several `Step::Text` entries, each within the
//! history record's 2048-byte limit.
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Calendar, Catalog, World, MOVES_PER_TURN};
use serde::{Deserialize, Serialize};

use crate::view::Language;

/// Seconds per in-game day.
const DAY_SECONDS: u64 = 24 * 60 * 60;
/// File name written inside the launcher-supplied export directory.
pub(crate) const EXPORT_FILE: &str = "diary.txt";

/// One entry in the player's diary.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DiaryPage {
    pub id: u64,
    pub moves: u64,
    pub strength: u8,
    pub dexterity: u8,
    pub intelligence: u8,
    pub perception: u8,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skills: BTreeMap<String, u8>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub mutations: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub kills: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub total_kills: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A difference between one diary page and the page before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DiaryChange {
    Stat {
        label: (&'static str, &'static str),
        from: u8,
        to: u8,
    },
    Skill {
        id: String,
        from: u8,
        to: u8,
    },
    MutationAdded(String),
    MutationRemoved(String),
    Kill {
        monster: String,
        delta: u64,
    },
    TotalKills {
        delta: u32,
    },
}

/// The full diary stored on a `Mission`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Diary {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pages: Vec<DiaryPage>,
}

impl Diary {
    pub(crate) fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    pub(crate) fn pages(&self) -> &[DiaryPage] {
        &self.pages
    }

    pub(crate) fn page(&self, id: u64) -> Option<&DiaryPage> {
        self.pages.iter().find(|p| p.id == id)
    }

    fn page_mut(&mut self, id: u64) -> Option<&mut DiaryPage> {
        self.pages.iter_mut().find(|p| p.id == id)
    }

    /// Add a new page recording the survivor's current stats, skills,
    /// mutations, and kills. Returns the new page id.
    pub(crate) fn new_page(
        &mut self,
        world: &World<'_>,
        profile: Option<&crt_core::character::CharacterProfile>,
    ) -> u64 {
        let id = self.pages.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        let (strength, dexterity, intelligence, perception) = if let Some(p) = profile {
            (
                p.stats.strength,
                p.stats.dexterity,
                p.stats.intelligence,
                p.stats.perception,
            )
        } else if let Some(s) = world.survivor() {
            (s.strength, s.dexterity, 8, 8)
        } else {
            (8, 8, 8, 8)
        };
        let mut skills = BTreeMap::new();
        if let Some(training) = world.training() {
            for (skill_id, &level) in &training.skills {
                if level > 0 {
                    skills.insert(skill_id.clone(), level);
                }
            }
        } else if let Some(s) = world.survivor() {
            if s.melee > 0 {
                skills.insert("melee".to_owned(), s.melee);
            }
        }
        let mutations = world
            .mutations()
            .map(|m| m.id.clone())
            .collect::<BTreeSet<_>>();
        let mut kills = BTreeMap::new();
        if let Some(stats) = world.statistics() {
            for (monster, count) in stats.kills() {
                if count > 0 {
                    kills.insert(monster.to_owned(), count);
                }
            }
        }
        let total_kills = u32::try_from(world.survivor_kills()).unwrap_or(u32::MAX);
        self.pages.push(DiaryPage {
            id,
            moves: world.elapsed_moves(),
            strength,
            dexterity,
            intelligence,
            perception,
            skills,
            mutations,
            kills,
            total_kills,
            text: String::new(),
        });
        id
    }

    /// Replace the free text of a page.
    pub(crate) fn set_text(&mut self, id: u64, text: String) -> Result<()> {
        let page = self.page_mut(id).context("no such diary page")?;
        page.text = text;
        Ok(())
    }

    /// Append a chunk of free text to a page, allowing pages longer than the
    /// single-record 2048-byte limit.
    pub(crate) fn append_text(&mut self, id: u64, chunk: &str) -> Result<()> {
        let page = self.page_mut(id).context("no such diary page")?;
        page.text.push_str(chunk);
        Ok(())
    }

    /// Delete a page by id.
    pub(crate) fn delete_page(&mut self, id: u64) -> Result<()> {
        let pos = self
            .pages
            .iter()
            .position(|p| p.id == id)
            .context("no such diary page")?;
        self.pages.remove(pos);
        Ok(())
    }

    /// Compute progression changes on page `id` relative to the previous page.
    /// For the very first page, skills, mutations, and kills are compared
    /// against an empty baseline while base stats are omitted.
    pub(crate) fn changes(&self, id: u64) -> Vec<DiaryChange> {
        let Some(idx) = self.pages.iter().position(|p| p.id == id) else {
            return Vec::new();
        };
        let cur = &self.pages[idx];
        let prev = idx.checked_sub(1).map(|i| &self.pages[i]);
        let mut out = Vec::new();
        if let Some(prev) = prev {
            for (label, from, to) in [
                (("힘", "STR"), prev.strength, cur.strength),
                (("민첩", "DEX"), prev.dexterity, cur.dexterity),
                (("지능", "INT"), prev.intelligence, cur.intelligence),
                (("지각", "PER"), prev.perception, cur.perception),
            ] {
                if from != to {
                    out.push(DiaryChange::Stat { label, from, to });
                }
            }
        }
        let mut skill_ids = BTreeSet::new();
        skill_ids.extend(cur.skills.keys().map(String::as_str));
        if let Some(prev) = prev {
            skill_ids.extend(prev.skills.keys().map(String::as_str));
        }
        for skill in skill_ids {
            let from = prev.and_then(|p| p.skills.get(skill)).copied().unwrap_or(0);
            let to = cur.skills.get(skill).copied().unwrap_or(0);
            if from != to {
                out.push(DiaryChange::Skill {
                    id: skill.to_owned(),
                    from,
                    to,
                });
            }
        }
        for m in &cur.mutations {
            if !prev.is_some_and(|p| p.mutations.contains(m)) {
                out.push(DiaryChange::MutationAdded(m.clone()));
            }
        }
        if let Some(prev) = prev {
            for m in &prev.mutations {
                if !cur.mutations.contains(m) {
                    out.push(DiaryChange::MutationRemoved(m.clone()));
                }
            }
        }
        let mut logged_kills = 0u64;
        for (monster, &count) in &cur.kills {
            let before = prev
                .and_then(|p| p.kills.get(monster))
                .copied()
                .unwrap_or(0);
            if count > before {
                let delta = count - before;
                logged_kills = logged_kills.saturating_add(delta);
                out.push(DiaryChange::Kill {
                    monster: monster.clone(),
                    delta,
                });
            }
        }
        if logged_kills == 0 {
            let before = prev.map_or(0, |p| p.total_kills);
            if cur.total_kills > before {
                out.push(DiaryChange::TotalKills {
                    delta: cur.total_kills - before,
                });
            }
        }
        out
    }

    /// Format the diary as a plain UTF-8 text document.
    fn export_text(&self, calendar: Option<Calendar>, lang: Language, data: &Catalog) -> String {
        let tr = |ko, en| lang.text(ko, en);
        let mut out = String::new();
        out.push_str(tr("# 일지\n", "# Diary\n"));
        for page in &self.pages {
            out.push_str(&format!(
                "\n## {} ({})\n",
                page.id,
                format_date(page.moves, calendar, lang)
            ));
            let changes = self.changes(page.id);
            if !changes.is_empty() {
                for change in &changes {
                    out.push_str("- ");
                    out.push_str(&format_change(change, lang, data));
                    out.push('\n');
                }
            }
            if !page.text.is_empty() {
                if !changes.is_empty() {
                    out.push('\n');
                }
                out.push_str(&page.text);
                if !page.text.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
        out
    }

    /// Write `diary.txt` inside the launcher-supplied directory next to the
    /// save. Refuses empty or non-directory paths so cwd/HOME are never used.
    pub(crate) fn export_to_dir(
        &self,
        dir: &Path,
        calendar: Option<Calendar>,
        lang: Language,
        data: &Catalog,
    ) -> Result<()> {
        if dir.as_os_str().is_empty() || !dir.is_dir() {
            bail!("diary export directory is unavailable");
        }
        let target = dir.join(EXPORT_FILE);
        ensure!(target.parent() == Some(dir), "invalid diary export path");
        std::fs::write(&target, self.export_text(calendar, lang, data))
            .context("could not write diary export")?;
        Ok(())
    }

    /// Validate a restored diary snapshot.
    pub(crate) fn validate(&self) -> Result<()> {
        let mut last = 0u64;
        for page in &self.pages {
            ensure!(page.id > last, "duplicate or unordered diary page id");
            last = page.id;
        }
        Ok(())
    }
}

/// The date and time of a page. A game without a calendar counts the days
/// since its start.
pub(crate) fn format_date(moves: u64, calendar: Option<Calendar>, lang: Language) -> String {
    calendar.map_or_else(
        || format_time(moves, lang),
        |calendar| lang.full_date(calendar, moves),
    )
}

/// The time since the start of the game.
pub(crate) fn format_time(moves: u64, lang: Language) -> String {
    let seconds = moves / u64::from(MOVES_PER_TURN);
    let day = seconds / DAY_SECONDS + 1;
    let hour = (seconds % DAY_SECONDS) / 3600;
    let minute = (seconds % 3600) / 60;
    if lang.korean() {
        format!("{day}일 {hour:02}:{minute:02}")
    } else {
        format!("Day {day} {hour:02}:{minute:02}")
    }
}

pub(crate) fn format_change(change: &DiaryChange, lang: Language, data: &Catalog) -> String {
    let tr = |ko, en| lang.text(ko, en);
    match change {
        DiaryChange::Stat { label, from, to } => {
            format!("{} {from}->{to}", tr(label.0, label.1))
        }
        DiaryChange::Skill { id, from, to } => format!("{} {from}->{to}", lang.skill(id)),
        DiaryChange::MutationAdded(id) => format!("+{}", lang.mutation_name(data, id)),
        DiaryChange::MutationRemoved(id) => format!("-{}", lang.mutation_name(data, id)),
        DiaryChange::Kill { monster, delta } => {
            format!(
                "{} +{delta} {}",
                lang.monster_name_by_id(data, monster),
                tr("처치", "kill")
            )
        }
        DiaryChange::TotalKills { delta } => format!("+{delta} {}", tr("처치", "kills")),
    }
}
