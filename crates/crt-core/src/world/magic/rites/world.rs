//! Spell effects that act on the terrain, the map, vehicles and the world
//! (BN `src/magic/magic_spell_effect.cpp`: `explosion`, `bash`, `map_area`,
//! `timed_event`, `spawn_summoned_vehicle` and `translocate`).
//!
//! All of them are gated on `gates::SM_SPELL_WORLD`.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{Point, Spell, SpellPreview, SpellReport, World};
use crate::{
    catalog::Rite, gates, world::features::subsystem::Subsystem, Direction, ExplosionStats,
    SpellShape, TimedEventKind, TranslocatorLocation, MOVES_PER_TURN,
};

/// BN's `magic` vehicles. A conjured vehicle cannot be worked on, and it
/// leaves when its time is over.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Conjured {
    /// Vehicle id to the moves that are left. A permanent one has `null`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    active: BTreeMap<u32, Option<u64>>,
    /// Ids of the vehicles that have left. Ids are positions, so the record
    /// of such a vehicle stays and belongs to nothing.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    gone: BTreeSet<u32>,
    /// The clock of the last step.
    seen: u64,
    /// The clock and name of the last one that left in sight, for the news.
    #[serde(skip)]
    vanished: Option<(u64, String)>,
}

/// No BN spell lasts longer than this, with room for a mod.
const MAX_LEFT: u64 = u32::MAX as u64;

impl Subsystem for Conjured {
    fn wave() -> u16 {
        gates::SM_SPELL_WORLD
    }

    /// BN counts the time down only while the vehicle is on the loaded map.
    fn pass(world: &mut World<'_>, start: u64) {
        let now = world.elapsed_moves;
        let Some(state) = world.features.conjured.as_deref() else {
            return;
        };
        let spent = now.saturating_sub(start);
        let zone = world.active_zone();
        let here: Vec<u32> = state
            .active
            .keys()
            .copied()
            .filter(|&id| world.vehicle(id).is_some_and(|v| v.zone == zone))
            .collect();
        let state = world.features.conjured.as_deref_mut().expect("present");
        state.seen = now;
        let mut over = Vec::new();
        for id in here {
            if let Some(Some(left)) = state.active.get_mut(&id) {
                *left = left.saturating_sub(spent);
                if *left == 0 {
                    over.push(id);
                }
            }
        }
        for id in over {
            state_of(world).active.remove(&id);
            state_of(world).gone.insert(id);
            let seen = world.vehicle(id).and_then(|v| {
                let mut squares = v.parts.iter().filter_map(|p| v.position(p.offset));
                let in_sight = squares.any(|p| world.can_see(p));
                in_sight.then(|| v.prototype.clone())
            });
            if let Some(name) = seen {
                state_of(world).vanished = Some((now, name));
            }
            world.dismiss_vehicle(id);
        }
    }

    fn due(&self) -> Option<u64> {
        let left = self.active.values().filter_map(|left| *left).min()?;
        Some(self.seen.saturating_add(left))
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(
            !self.active.is_empty() || !self.gone.is_empty(),
            "empty list of conjured vehicles"
        );
        ensure!(self.seen <= world.elapsed_moves, "a step from the future");
        for (&id, &left) in &self.active {
            ensure!(
                world.vehicle(id).is_some_and(|v| v.folded_item.is_none())
                    && !self.gone.contains(&id)
                    && left.map_or(true, |left| (1..=MAX_LEFT).contains(&left)),
                "invalid conjured vehicle {id}"
            );
        }
        for &id in &self.gone {
            ensure!(
                world.vehicle(id).is_some_and(|v| v.folded_item.is_some()),
                "conjured vehicle {id} is still there"
            );
        }
        Ok(())
    }
}

fn state_of<'w>(world: &'w mut World<'_>) -> &'w mut Conjured {
    world.features.conjured.get_or_insert_with(Box::default)
}

/// BN `spell::terrain_damage`, in percent of the spell damage.
fn terrain_share(kind: Option<&str>) -> u32 {
    match kind.map(str::to_ascii_lowercase).as_deref() {
        Some("cut" | "stab") => 80,
        Some("heat" | "fire" | "cold" | "acid") => 75,
        Some("light" | "dark" | "electric") => 50,
        Some("psi" | "biological" | "bio") => 10,
        _ => 100,
    }
}

/// BN's event names. `help` and `amigara` have nothing to play in CRT.
fn event_kind(name: &str) -> Option<TimedEventKind> {
    use TimedEventKind::*;
    Some(match name {
        "wanted" => Wanted,
        "robot_attack" => RobotAttack,
        "spawn_wyrms" => SpawnWyrms,
        "roots_die" => RootsDie,
        "temple_open" => TempleOpen,
        "temple_flood" => TempleFlood,
        "temple_spawn" => TempleSpawn,
        "dim" => Dim,
        "artifact_light" => ArtifactLight,
        _ => return None,
    })
}

impl<'a> World<'a> {
    /// Whether the noise of the current effect is switched off.
    pub(in crate::world) fn silenced(&self) -> bool {
        self.magic.as_ref().is_some_and(|m| m.quiet)
    }

    /// Whether a vehicle came from a spell, and so cannot be worked on.
    pub(in crate::world) fn conjured_vehicle(&self, id: u32) -> bool {
        self.features
            .conjured
            .as_deref()
            .is_some_and(|c| c.active.contains_key(&id))
    }

    /// Whether the record belongs to a conjured vehicle that has left.
    pub(in crate::world) fn dismissed_vehicle(&self, id: u32) -> bool {
        self.features
            .conjured
            .as_deref()
            .is_some_and(|c| c.gone.contains(&id))
    }

    /// The moves that a conjured vehicle has left, if it has a limit.
    pub fn conjured_moves_left(&self, id: u32) -> Option<u64> {
        *self.features.conjured.as_deref()?.active.get(&id)?
    }

    /// The type of a conjured vehicle that left in sight since `start`.
    pub fn vanished_vehicle_since(&self, start: u64) -> Option<&str> {
        let (at, name) = self.features.conjured.as_deref()?.vanished.as_ref()?;
        (*at > start).then_some(name.as_str())
    }

    /// The known spells that travel to a translocator gate.
    pub fn translocation_spells(&self) -> impl Iterator<Item = &'a Spell> + '_ {
        self.known_spells()
            .map(|(spell, _)| spell)
            .filter(|spell| spell.rite == Some(Rite::Translocate))
    }

    /// Cast a translocation spell and travel to a registered gate. Nothing is
    /// spent if the trip cannot be made.
    pub fn cast_translocation(
        &mut self,
        id: &str,
        gate: &TranslocatorLocation,
    ) -> Result<SpellReport> {
        ensure!(
            self.spell(id)
                .is_some_and(|s| s.rite == Some(Rite::Translocate)),
            "not a translocation spell"
        );
        ensure!(
            self.knows_translocator(&gate.zone, gate.position),
            "translocator gate is not registered"
        );
        let mut next = self.clone();
        next.magic.as_mut().context("no magic")?.gate = Some(gate.clone());
        let report = next.cast_spell(id, next.player)?;
        next.magic.as_mut().context("no magic")?.gate = None;
        *self = next;
        Ok(report)
    }

    /// Play a world rite if `rite` belongs to `sm-spell-world`. Returns
    /// `Ok(false)` when another module owns it.
    pub(super) fn perform_world_rite(
        &mut self,
        rite: &Rite,
        spell: &'a Spell,
        cast: SpellPreview,
        power: i32,
    ) -> Result<bool> {
        if !self.in_wave(gates::SM_SPELL_WORLD) {
            return Ok(false);
        }
        match rite {
            Rite::Explosion => {
                // BN takes the area as the legacy distance factor, which
                // must stay below 1.
                let factor = (f64::from(cast.radius) / 10.).min(0.99);
                let blast = ExplosionStats::from_power(f64::from(power.max(0)), factor, false);
                self.fired_blast(cast.target, blast, true);
            }
            Rite::Bash => self.bash_spell(spell, cast, power),
            Rite::Map => self.map_spell(cast),
            Rite::Event(name) => {
                self.spell_noise(spell, power);
                if let Some(kind) = event_kind(name) {
                    let turns = spell.duration_moves(cast.level) / u64::from(MOVES_PER_TURN);
                    self.schedule_event(kind, turns.clamp(1, 86_400) as u32)?;
                }
            }
            Rite::Vehicle(prototype) => self.conjure_vehicle(prototype, spell, cast),
            Rite::Translocate => {
                let Some(gate) = self.magic.as_mut().context("no magic")?.gate.take() else {
                    bail!("choose a registered translocator gate");
                };
                self.translocate_to(&gate.zone, gate.position)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// BN `spell::make_sound`.
    fn spell_noise(&mut self, spell: &Spell, power: i32) {
        if spell.flags.contains("SILENT") {
            return;
        }
        let amount = power.unsigned_abs();
        let mut loudness = spell.row()["sound_volume"]
            .as_u64()
            .map_or(40 + amount / 3, |n| n.min(150) as u32);
        if spell.flags.contains("LOUD") && spell.row()["sound_volume"].is_null() {
            loudness += 20 + amount / 2;
        }
        self.noise(self.player, loudness.min(150) as u8, self.elapsed_moves);
    }

    /// Every square of the blast, walls or not, gets one BN `map::bash`.
    fn bash_spell(&mut self, spell: &Spell, cast: SpellPreview, power: i32) {
        let area = SpellPreview {
            impact: cast.target,
            ..cast
        };
        let mut cells = self.shape_cells(SpellShape::Blast, area, true);
        cells.retain(|&p| self.spell_accepts(spell, p));
        let scale = self
            .spell_survivor()
            .map_or(0., |s| self.spell_scale(spell, s));
        self.bash_spell_cells(spell, cast, power, &cells, scale);
    }

    pub(super) fn bash_spell_cells(
        &mut self,
        spell: &Spell,
        cast: SpellPreview,
        power: i32,
        cells: &[crate::Point],
        scale: f64,
    ) {
        let share = terrain_share(spell.row()["damage_type"].as_str());
        let mut roll = Some(power);
        let mut rolls = self.magic.as_ref().expect("caster").rolls;
        self.magic.as_mut().expect("caster").quiet = spell.flags.contains("SILENT");
        for &p in cells {
            // BN rolls a random amount again for every square.
            let damage = roll.take().unwrap_or_else(|| {
                let (lo, hi) = cast.power;
                let span = (i64::from(hi) - i64::from(lo)).unsigned_abs();
                (i64::from(lo.min(hi)) + rolls.below(span + 1) as i64) as i32
            });
            let damage = (f64::from(damage) * (1. + scale).max(0.)).round() as i64;
            let force = (damage * i64::from(share) / 100).clamp(0, i64::from(u16::MAX));
            if force > 0 {
                self.batter_down(p, force as u16, 1, &mut rolls);
            }
        }
        let state = self.magic.as_mut().expect("caster");
        state.rolls = rolls;
        state.quiet = false;
        self.refresh_senses();
    }

    /// BN reveals `aoe` overmap squares around the avatar on their floor. CRT
    /// has no unseen overmap, so the squares of the map are remembered.
    fn map_spell(&mut self, cast: SpellPreview) {
        let radius = cast.radius.saturating_mul(24);
        let (width, height) = (self.map.width(), self.map.height());
        for y in 0..height {
            for x in 0..width {
                let p = Point { x, y };
                if self.distance_to(self.player, p) <= radius {
                    self.reveal_tile(p);
                }
            }
        }
    }

    /// BN puts the vehicle down facing north with full tanks. A square that
    /// already has a vehicle, or has no room, gets nothing.
    fn conjure_vehicle(&mut self, prototype: &str, spell: &Spell, cast: SpellPreview) {
        if self.vehicle_at(cast.target).is_some() {
            return;
        }
        let Ok(id) = self.spawn_vehicle(prototype, cast.target, Direction::North, 100) else {
            return;
        };
        let turns = spell.duration_moves(cast.level) / u64::from(MOVES_PER_TURN);
        // The casting time passes after this, and must not count.
        let left = (!spell.flags.contains("PERMANENT")).then(|| {
            (turns.max(1) * u64::from(MOVES_PER_TURN) + u64::from(cast.moves)).min(MAX_LEFT)
        });
        let now = self.elapsed_moves;
        let state = state_of(self);
        state.active.insert(id, left);
        state.seen = now;
    }
}
