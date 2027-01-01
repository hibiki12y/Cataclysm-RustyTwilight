//! Which spells join the list after the extended pack, and from which wave.
//!
//! The spells of the pack keep their definitions and their fingerprint, so an
//! older campaign never notices this roster. A spell that needs a later rule
//! is resolved here a second time, next to its old and unplayable entry.
mod items;

use super::{progression::Expansion, Catalog, Scale, Spell, SpellEffect};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

type Spells = BTreeMap<String, Spell>;

/// The wave of WONDER lists, spell accuracy and corroding acid.
const RULES: u16 = 1;

/// An effect that acts on the body, the mind or the surroundings instead of
/// hitting a target. The amount, area and duration stay on the spell.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Rite {
    /// Choose one of the gates the caster has found.
    Translocate,
    Vomit,
    /// Something happens in the world after the duration.
    Event(String),
    Explosion,
    Flashbang {
        spares_caster: bool,
    },
    /// Give or take moves at once.
    Moves,
    /// Reveal the overmap around the caster.
    Map,
    Morale(String),
    /// The amount is a chance in 10,000.
    Mutate(RiteMutation),
    /// Befriend a monster that has no more health than the amount.
    Charm,
    /// Smash furniture and terrain.
    Bash,
    /// A vehicle that lasts for the duration.
    Vehicle(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RiteMutation {
    Random,
    Trait(String),
    Category { id: String, threshold: bool },
}

/// The names that BN gives to its timed events.
const EVENTS: [&str; 11] = [
    "help",
    "wanted",
    "robot_attack",
    "spawn_wyrms",
    "amigara",
    "roots_die",
    "temple_open",
    "temple_flood",
    "temple_spawn",
    "dim",
    "artifact_light",
];

impl Rite {
    /// The first wave whose campaigns can cast this effect. Until a rule in
    /// `world/magic/rites` plays it, the spell stays off the list.
    pub fn since(&self) -> Option<u16> {
        match self {
            // The caster and other creatures.
            Self::Vomit
            | Self::Moves
            | Self::Morale(_)
            | Self::Mutate(_)
            | Self::Flashbang { .. }
            | Self::Charm => Some(crate::world::gates::SM_SPELL_BODY),
            // The map, the overmap and vehicles.
            Self::Translocate
            | Self::Event(_)
            | Self::Explosion
            | Self::Map
            | Self::Bash
            | Self::Vehicle(_) => Some(crate::world::gates::SM_SPELL_WORLD),
        }
    }

    /// `None` means that the spell has another kind of effect.
    fn read(data: &Catalog, spell: &Spell, item: bool) -> Result<Option<Self>> {
        let row = &spell.original;
        let subject = row["effect_str"].as_str().unwrap_or("");
        let own = spell.targets.contains("self");
        let powers = [spell.power.base, spell.power.limit];
        let named = || {
            ensure!(
                !subject.is_empty()
                    && subject
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                "effect_str must name one id"
            );
            Ok(subject.to_owned())
        };
        let lasting = || -> Result<()> {
            let time = Scale::read(row, "min_duration", "max_duration", "duration_increment")?;
            ensure!(
                time.base >= 100 && time.limit >= 100,
                "the effect needs a duration of a second or more"
            );
            Ok(())
        };
        let rite = match row["effect"].as_str().unwrap_or("") {
            "translocate" => {
                ensure!(own, "only the caster can use a gate");
                Self::Translocate
            }
            "vomit" => Self::Vomit,
            "timed_event" => {
                ensure!(EVENTS.contains(&subject), "unknown event {subject:?}");
                lasting()?;
                Self::Event(subject.to_owned())
            }
            "explosion" => {
                ensure!(powers.iter().all(|&n| n > 0), "an explosion needs power");
                Self::Explosion
            }
            "flashbang" => Self::Flashbang {
                spares_caster: !own,
            },
            "mod_moves" => {
                ensure!(powers.iter().any(|&n| n != 0), "no moves to give or take");
                Self::Moves
            }
            "map" => {
                ensure!(
                    spell.radius.base > 0 && spell.radius.limit > 0,
                    "a map needs a radius"
                );
                Self::Map
            }
            "morale" => {
                ensure!(powers.iter().any(|&n| n != 0), "no morale to give or take");
                lasting()?;
                Self::Morale(named()?)
            }
            "mutate" => {
                ensure!(
                    // Some Arcana items exceed the die. BN compares the roll to the raw power.
                    powers.iter().all(|n| *n > 0 && (item || *n <= 10_000)),
                    "the chance to mutate is 1 to 10000"
                );
                Self::Mutate(if subject.is_empty() {
                    RiteMutation::Random
                } else if spell.flags.contains("MUTATE_TRAIT") {
                    data.mutation(subject).context("unknown mutation")?;
                    RiteMutation::Trait(subject.to_owned())
                } else {
                    ensure!(
                        data.mutation_categories.contains_key(subject),
                        "unknown mutation category"
                    );
                    RiteMutation::Category {
                        id: subject.to_owned(),
                        threshold: spell.flags.contains("MUTATE_THRESH"),
                    }
                })
            }
            "charm_monster" => {
                ensure!(powers.iter().all(|&n| n >= 0), "negative health limit");
                lasting()?;
                Self::Charm
            }
            "bash" => {
                ensure!(powers.iter().all(|&n| n > 0), "a bash needs power");
                Self::Bash
            }
            "summon_vehicle" => {
                if !spell.flags.contains("PERMANENT") {
                    lasting()?;
                }
                Self::Vehicle(named()?)
            }
            _ => return Ok(None),
        };
        Ok(Some(rite))
    }
}

#[derive(Debug)]
struct Later {
    since: u16,
    /// A spell that only a WONDER list casts cannot be learned.
    learnable: bool,
    spell: Spell,
}

/// Everything here is derived from the pack, so none of it is saved.
#[derive(Debug, Default)]
pub(super) struct Roster {
    devices: bool,
    spells: BTreeMap<String, Later>,
    rites: BTreeMap<String, Rite>,
    faults: BTreeMap<String, String>,
}

/// BN's default limit is 100, not the starting value.
fn accuracy(row: &Value) -> Result<Option<Scale>> {
    if row.get("min_accuracy").map_or(true, |n| *n == -1) {
        return Ok(None);
    }
    let mut scale = Scale::read(row, "min_accuracy", "max_accuracy", "accuracy_increment")?;
    if row.get("max_accuracy").is_none() {
        scale.limit = 100;
    }
    ensure!(
        [scale.base, scale.limit]
            .iter()
            .all(|n| (0..=100).contains(n)),
        "accuracy is a percentage"
    );
    Ok(Some(scale))
}

fn resolve(spell: &Spell, pack: &Expansion<'_>, rite: Option<Rite>) -> Result<Spell> {
    let mut later = Spell::read(&spell.original)?;
    later.accuracy = accuracy(&spell.original)?;
    later.rite = rite;
    later.expand(pack)?;
    ensure!(later.supported(), "the spell needs a rule that CRT lacks");
    Ok(later)
}

impl Roster {
    /// `spells` are the finished definitions of the extended pack.
    pub(super) fn new(data: &Catalog, spells: &Spells, pack: &Expansion<'_>) -> Self {
        let mut roster = Self::default();
        for (id, spell) in spells {
            let result = Rite::read(data, spell, false).and_then(|rite| match rite {
                Some(rite) => roster.add_rite(spell, pack, rite),
                None => roster.add_spell(spells, spell, pack),
            });
            if let Err(e) = result {
                roster.faults.insert(id.clone(), format!("{e:#}"));
            }
        }
        roster
    }

    fn add_rite(&mut self, spell: &Spell, pack: &Expansion<'_>, rite: Rite) -> Result<()> {
        self.rites.insert(spell.id.clone(), rite.clone());
        if let Some(since) = rite.since() {
            self.insert(since, true, resolve(spell, pack, Some(rite))?);
        }
        Ok(())
    }

    fn add_spell(&mut self, spells: &Spells, spell: &Spell, pack: &Expansion<'_>) -> Result<()> {
        let list = spell.flags.contains("WONDER");
        let exertion = !list
            && spell.original.get("min_accuracy").is_none()
            && spell.original["extra_effects"]
                .as_array()
                .is_some_and(|rows| {
                    rows.iter().any(|r| {
                        r["id"].as_str().is_some_and(|id| {
                            id.starts_with("arcana_aftermath_magic_sign_exertion_")
                        })
                    })
                });
        let evil_mimic = !list
            && !exertion
            && spell.original.get("min_accuracy").is_none()
            && spell.original["effect_str"].as_str() == Some("arcana_evil_mimic");
        if spell.supported()
            || !list && !exertion && !evil_mimic && spell.original.get("min_accuracy").is_none()
        {
            return Ok(());
        }
        let later = match resolve(spell, pack, None) {
            Ok(later) => later,
            Err(_) if exertion || evil_mimic => return Ok(()),
            Err(e) => return Err(e),
        };
        let mut children = Vec::new();
        let mut needs_sign_profs = matches!(
            later.rules.as_ref().expect("resolved").status.as_deref(),
            Some("hardened_senses" | "zapped")
        );
        for step in &later.rules.as_ref().expect("resolved").followups {
            let child = spells
                .get(&step.id)
                .with_context(|| format!("unknown extra spell {}", step.id))?;
            let mut effect = child.effect;
            let mut child_rite = None;
            if effect.is_none() {
                if let Some(rite @ Rite::Moves) = self.rites.get(&step.id).filter(|_| exertion) {
                    let child = resolve(child, pack, Some(rite.clone()))?;
                    effect = child.effect;
                    child_rite = Some(rite.clone());
                    needs_sign_profs = true;
                    children.push(child);
                } else {
                    let child = match resolve(child, pack, None) {
                        Ok(child) => child,
                        Err(_) if exertion => return Ok(()),
                        Err(e) => {
                            return Err(e).with_context(|| format!("extra spell {}", step.id))
                        }
                    };
                    let rules = child.rules.as_ref().expect("resolved");
                    ensure!(
                        rules.followups.is_empty(),
                        "extra spell {} is a list",
                        step.id
                    );
                    if exertion
                        && matches!(rules.status.as_deref(), Some("hardened_senses" | "zapped"))
                    {
                        needs_sign_profs = true;
                    }
                    effect = child.effect;
                    children.push(child);
                }
            }
            let known = match effect.expect("resolved") {
                SpellEffect::Attack(_)
                | SpellEffect::Heal
                | SpellEffect::Recover(_)
                | SpellEffect::Enchant
                | SpellEffect::Create
                | SpellEffect::Noise => true,
                SpellEffect::Summon => list,
                SpellEffect::Rite => exertion && matches!(child_rite, Some(Rite::Moves)),
                _ => false,
            };
            if exertion && !known {
                return Ok(());
            }
            ensure!(known, "extra spell {} cannot be cast", step.id);
        }
        let since = if evil_mimic {
            crate::world::gates::MAGIC_ARCANA_EVIL_MIMIC
        } else if exertion && needs_sign_profs {
            crate::world::gates::MAGIC_ARCANA_SIGN_PROFS
        } else if exertion {
            crate::world::gates::MAGIC_ARCANA_EXERTION
        } else {
            RULES
        };
        for child in children {
            if !self.spells.contains_key(&child.id) {
                self.insert(since, false, child);
            }
        }
        self.insert(since, !evil_mimic, later);
        Ok(())
    }

    fn insert(&mut self, since: u16, learnable: bool, spell: Spell) {
        let entry = Later {
            since,
            learnable,
            spell,
        };
        self.spells.insert(entry.spell.id.clone(), entry);
    }
}

impl Catalog {
    /// What the spell will do once a wave plays its effect.
    pub fn spell_rite(&self, id: &str) -> Option<&Rite> {
        self.magic.later.rites.get(id)
    }

    /// Why a spell with a known effect or a later rule was left out.
    pub fn spell_fault(&self, id: &str) -> Option<&str> {
        self.magic.later.faults.get(id).map(String::as_str)
    }

    /// The later definition of a spell, also of one that cannot be learned.
    pub(crate) fn later_spell(&self, id: &str, open: impl Fn(u16) -> bool) -> Option<&Spell> {
        let later = self.magic.later.spells.get(id)?;
        open(later.since).then_some(&later.spell)
    }

    /// The definition of a spell that a character can know in the open waves.
    pub(crate) fn playable_spell(&self, id: &str, open: impl Fn(u16) -> bool) -> Option<&Spell> {
        let early = self.spell(id).filter(|spell| spell.supported());
        early.or_else(|| {
            let later = self.magic.later.spells.get(id)?;
            (later.learnable && open(later.since)).then_some(&later.spell)
        })
    }

    /// The spells of the open waves, and whether each can be learned.
    pub(crate) fn later_spells(
        &self,
        open: impl Fn(u16) -> bool,
    ) -> impl Iterator<Item = (&Spell, bool)> {
        self.magic
            .later
            .spells
            .values()
            .filter(move |later| open(later.since))
            .map(|later| (&later.spell, later.learnable))
    }

    /// The rules behind an effect that a world has already accepted.
    pub(crate) fn effect_rules(&self, id: &str) -> Option<&super::SpellRules> {
        let early = self.magic.spells.get(id).and_then(|s| s.rules.as_ref());
        early.or_else(|| self.magic.later.spells.get(id)?.spell.rules.as_ref())
    }

    /// Status effect id applied by a timed spell, if any (#536).
    pub fn spell_effect_status(&self, id: &str) -> Option<&str> {
        self.effect_rules(id)?.status.as_deref()
    }
}
