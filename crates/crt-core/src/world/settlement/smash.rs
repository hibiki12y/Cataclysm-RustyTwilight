//! Breaking terrain and furniture, whoever strikes it, and what comes down
//! afterwards. Every blow goes through [`World::smash`].
//!
//! Until rule wave 2 a tile without a result of its own could not break, and
//! nothing else moved. From that wave on such a tile leaves the roof of the
//! floor below or plain ground, and a tile that carried a roof takes its
//! surroundings along with the odds of BN `map::collapse_check`. The tiles
//! that changed are ordinary edits of their floor. What lost its support is
//! kept in [`super::overhead`] for a storey that is visited later.

mod clearing;

use std::collections::BTreeSet;
use std::sync::Arc;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{index, overhead::Overhead, World};
use crate::world::worksite::alien::Nerves;
use crate::{
    character::StartingItem,
    overmap::{LevelCoord, Vertical},
    random::Random,
    world::ranged::BlastQueue,
    world::{death::KillCredit, items::has_flag, senses::square, Monster},
    Bash, BodyPart, Catalog, Cell, DamageType, DamageUnit, Definition, Direction, ExplosionStats,
    InjuryKind, ItemSource, Point, MOVES_PER_TURN,
};

/// The rule wave that lets a broken support bring down what it carried.
pub(super) const WAVE: u16 = 2;
/// BN `map::destroy` gives up when tiles keep turning into one another.
const LAYERS: usize = 26;
/// BN `OVERMAP_DEPTH`. The rock below the deepest floor has no end.
const DEPTH: i8 = 10;
/// BN `bash` without a `sound_vol`: 20 + strength, at most 140.
const BREAK_VOLUME: u8 = 140;
/// BN's noise of glass that shatters and of a blow on a vehicle.
const CRASH_VOLUME: u8 = 70;
/// BN's noise of a blow that breaks nothing: without a `sound_fail_vol`, the
/// most of one, and on a solid tile that cannot be bashed.
const FAIL_VOLUME: u8 = 70;
const MOST_FAIL_VOLUME: u8 = 120;
const SOLID_VOLUME: u8 = 80;

/// What came down during the last action.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Collapse {
    /// The debris came down on the survivor.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub buried: bool,
    /// It hit a vehicle.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vehicle: bool,
}

/// What the survivor's last blow on a tile sounded like.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Struck {
    /// BN's words in the source language. Empty when nothing was heard.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sound: String,
    /// Where the sound came from, when the square itself was out of sight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unseen: Option<Direction>,
    /// The id of a tile that this strength can never break.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unharmed: Option<String>,
    /// What a smashed Mi-Go nerve cluster set off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nerves: Option<Nerves>,
}

impl Struck {
    /// The longest text that a save may hold. A mod can write what it likes.
    const LETTERS: usize = 200;

    pub(in crate::world) fn valid(&self, data: &Catalog) -> bool {
        self.sound.chars().count() <= Self::LETTERS
            && self.unharmed.as_deref().map_or(true, |id| {
                data.terrain(id).is_some() || data.furniture(id).is_some()
            })
    }
}

/// One layer of a square.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Layer {
    Furniture,
    Terrain,
}

/// What hits a tile.
#[derive(Clone, Copy)]
enum Blow {
    /// Muscle or a body, against a resistance drawn for every blow.
    Force(u16),
    /// The force of a shot. What finds no room is lost, as in BN.
    Shot(u16),
    /// A blast, which only has to reach the lowest resistance.
    Pressure(u16),
    /// A shot that breaks one layer without a resistance roll.
    Certain(Layer),
    /// One pass of a blast, at a place between the lowest and the highest
    /// resistance that its distance gives (BN `map::bash_ter_furn`).
    Wave { force: u16, factor: f64 },
    /// A falling weight. It hits like `Force`, but debris that finds no
    /// room, as under the survivor, is no error.
    Fall(u16),
}

/// One square of one visited floor.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) struct Spot {
    pub(super) zone: String,
    pub(super) at: Point,
}

enum Victim {
    Survivor,
    Resident(u32),
    Monster(usize),
    Vehicle(Point),
    /// A broken tile with `bash.explosive`; the damage is its strength.
    Charge(Point),
}

/// Drawn while tiles fall and dealt when they have come to rest, because a
/// death can roll dice and break tiles of its own.
pub(in crate::world) struct Hurt {
    zone: String,
    victim: Victim,
    damage: u16,
}

#[derive(Default)]
struct Wreck {
    broken: bool,
    hurts: Vec<Hurt>,
}

/// A square that no longer carries anything, while its neighbors are tested.
struct Gap {
    spot: Spot,
    above: Option<String>,
    squares: Vec<Point>,
    next: usize,
    /// One round of tests for each support lost here, the current one last.
    /// The value tells whether a wall above can follow.
    rounds: Vec<bool>,
}

/// What breaking a floor down to the ground did.
#[derive(Default)]
struct Razed {
    /// How often the tile stopped carrying a roof.
    lost: usize,
    /// The hole in the storey below, if the floor broke through.
    below: Option<Gap>,
}

/// Roll what remains of a broken tile before the tile itself changes.
fn debris<'b>(bash: &'b Bash, rolls: &mut Random) -> Vec<(&'b str, u16)> {
    bash.debris
        .iter()
        .filter_map(|d| {
            if rolls.below(100) >= u64::from(d.probability) {
                return None;
            }
            let count = d.min + rolls.below(1 + u64::from(d.max - d.min)) as u16;
            (count > 0).then_some((d.item.as_str(), count))
        })
        .collect()
}

/// BN `explosion( p, nullptr, bash.explosive, 0.8 )`: pressure alone, with
/// nobody to blame.
fn bash_blast(strength: u16) -> ExplosionStats {
    ExplosionStats::from_power(f64::from(strength), 0.8, false)
}

fn supports(terrain: &Definition) -> bool {
    terrain.flags.contains("SUPPORTS_ROOF")
}

fn same_furniture(a: Cell<'_>, b: Cell<'_>) -> bool {
    a.furniture.map(|f| &f.id) == b.furniture.map(|f| &f.id)
}

fn stairs(cell: Cell<'_>) -> bool {
    has_flag(cell, "GOES_UP") || has_flag(cell, "GOES_DOWN")
}

/// Tenths of the force with which a fall hits a creature of this size.
fn fall_scale(size_penalty: Option<i16>) -> u32 {
    match size_penalty {
        Some(30) => 2,
        Some(15) => 6,
        Some(-10) => 14,
        Some(-20) => 20,
        _ => 10,
    }
}

impl<'a> World<'a> {
    /// The force of the survivor's blow against a tile.
    pub(in crate::world) fn smash_force(&self) -> u16 {
        self.strength().saturating_add(
            self.weapon_instance()
                .and_then(|id| self.weapon_condition(id))
                .map_or(0, |w| w.bashing),
        )
    }

    /// One strike spends time even when the strength roll fails. Debris
    /// placement and the permanent tile update commit together.
    pub fn bash_at(&mut self, p: Point) -> Result<bool> {
        self.work_square(p)?;
        // What falls on the survivor must stay in the news of this action.
        self.clear_action_feedback();
        let success = self.smash_blow(p)?;
        // BN prices the blow before the lesson that it gives.
        let cost = self.attack_cost();
        self.practice_smash();
        self.shatter_on_terrain();
        if self.hp == 0 {
            // No time passes for the dead, so nothing else settles the others.
            self.settle_residents();
            return Ok(success);
        }
        self.noise(p, 95, self.elapsed_moves);
        self.work_on(self.elapsed_cost(cost))?;
        Ok(success)
    }

    /// The blow itself, without its time and its lesson.
    pub(in crate::world) fn smash_blow(&mut self, p: Point) -> Result<bool> {
        let force = self.smash_force();
        let heard = self.in_wave(super::gates::SMASH_SOUNDS);
        let toward = Direction::ALL
            .into_iter()
            .find(|&dir| self.player.neighbor(dir) == Some(p));
        let rule = self.bash_result(p, false).ok().map(|(_, bash)| bash);
        // BN `map::bash_ter_furn`: a tile that nothing can break still thuds
        // under the blow when it is solid. The blow takes its time.
        let solid = self.map.at(p).is_some_and(|c| c.move_cost().is_none());
        let (success, sound) = match rule {
            None if heard && solid => {
                self.alarm_bashed(p);
                (false, "thump!")
            }
            _ => {
                let success = self.bash_with_force(p, force)?;
                let bash = rule.context("nothing to bash")?;
                let words = if success {
                    &bash.sound
                } else {
                    &bash.fail_sound
                };
                // A break without words is silent, a failure without them not.
                let noise = words.is_empty() && !success;
                (success, if noise { "a noise" } else { words.as_str() })
            }
        };
        if heard {
            let cell = self.map.at(p).context("outside the map")?;
            let lowest = rule.map_or(0, |bash| self.resistance(p, bash)[0]);
            // One time in ten, by the next die, which stays unspent.
            let told = !success && force < lowest && {
                let mut peek = self.settlement.as_ref().context("no settlement")?.rolls;
                peek.below(10) == 0
            };
            let nerves = self.struck.take().and_then(|s| s.nerves);
            let hard = cell
                .furniture
                .filter(|f| self.bash_rule(&f.site).is_some())
                .unwrap_or(cell.terrain);
            self.struck = Some(Struck {
                sound: if self.deafened() {
                    String::new()
                } else {
                    sound.chars().take(Struck::LETTERS).collect()
                },
                unseen: toward.filter(|_| !self.can_see(p)),
                unharmed: told.then(|| hard.id.clone()),
                nerves,
            });
        }
        Ok(success)
    }

    /// Hit a tile with the survivor's bashing rolls. A blow that cannot be
    /// resolved leaves the world and the rolls alone.
    pub(in crate::world) fn bash_with_force(&mut self, p: Point, force: u16) -> Result<bool> {
        let mut next = self.clone();
        let mut rolls = next.settlement.as_ref().context("no settlement")?.rolls;
        let wreck = next.smash(p, Blow::Force(force), &mut rolls)?;
        next.settlement.as_mut().expect("settlement").rolls = rolls;
        next.deal(wreck.hurts);
        *self = next;
        Ok(wreck.broken)
    }

    /// BN's earthquake of an artifact: every square takes `force` three times.
    pub(in crate::world) fn shake(&mut self, squares: &[Point], force: u16, rolls: &mut Random) {
        for &p in squares {
            for _ in 0..3 {
                // A square that cannot break simply stands.
                if let Ok(wreck) = self.smash(p, Blow::Force(force), rolls) {
                    self.deal(wreck.hurts);
                }
            }
        }
    }

    /// A vehicle comes down on the ground, which may give way. Whether it did.
    pub(in crate::world) fn press_ground(
        &mut self,
        p: Point,
        force: u16,
        rolls: &mut Random,
    ) -> bool {
        let Ok(wreck) = self.smash(p, Blow::Fall(force), rolls) else {
            return false;
        };
        self.deal(wreck.hurts);
        wreck.broken
    }

    /// Pressure tests only solid cover, once per wave. Apply the minimum
    /// breaking force and scatter the debris with the rolls of the blast,
    /// without spending the survivor's bashing rolls.
    pub(in crate::world) fn breach_cover(&mut self, p: Point, pressure: u16, rolls: &mut Random) {
        let solid = |c: Cell<'_>| c.move_cost().is_none();
        if !self.map.resident(p).is_some_and(solid) {
            return;
        }
        // Cover that cannot break simply stands.
        if let Ok(wreck) = self.smash(p, Blow::Pressure(pressure), rolls) {
            self.deal(wreck.hurts);
        }
    }

    /// Break at most one layer of any tile of the active floor. The caller
    /// deals the falls with [`World::deal_in`].
    pub(in crate::world) fn batter(
        &mut self,
        p: Point,
        force: u16,
        factor: f64,
        rolls: &mut Random,
    ) -> Vec<Hurt> {
        // A tile without a result simply stands.
        self.smash(p, Blow::Wave { force, factor }, rolls)
            .map_or_else(|_| Vec::new(), |w| w.hurts)
    }

    /// The falls of a blast. A monster that dies of them joins the queue of
    /// this blast, and a passenger leaves the seat.
    pub(in crate::world) fn deal_in(&mut self, hurts: Vec<Hurt>, blasts: &mut BlastQueue) {
        for hurt in hurts {
            match hurt.victim {
                Victim::Charge(at) => blasts.push_trap(at, bash_blast(hurt.damage)),
                Victim::Monster(slot) if hurt.zone == self.active_zone() && hurt.damage > 0 => {
                    if let Some(i) = self.monster_index(slot) {
                        self.hit_in(i, u32::from(hurt.damage), KillCredit::Other, blasts);
                    }
                }
                _ => self.deal(vec![hurt]),
            }
        }
        self.release_dead_riders();
    }

    /// BN `map::batter`: up to `tries` blows on one square, while each one
    /// succeeds. A blow removes a web, breaks glass that lies there, and hits
    /// one part of a vehicle, else the tile. A web spares the tile.
    pub(in crate::world) fn batter_down(
        &mut self,
        p: Point,
        force: u16,
        tries: u8,
        rolls: &mut Random,
    ) {
        for _ in 0..tries {
            let sealed = self.map.at(p).is_some_and(|c| has_flag(c, "SEALED"));
            let web = self.tear_web(p) > 0;
            if !sealed {
                self.shatter_under(p, rolls);
            }
            let vehicle = self.batter_vehicle(p, force, rolls);
            let mut broke = false;
            // Spells can hit a map without a settlement journal. Loose
            // items and vehicles still take the blow on those maps.
            if self.settlement_enabled() && (sealed || !web && !vehicle) {
                // An error means that there is nothing to break, before any change.
                match self.smash(p, Blow::Fall(force), rolls) {
                    Ok(wreck) if wreck.broken => {
                        broke = true;
                        self.deal(wreck.hurts);
                        self.noise(p, BREAK_VOLUME, self.elapsed_moves);
                    }
                    Ok(_) => {
                        let bash = self.bash_result(p, false).ok();
                        let volume = bash.and_then(|(_, bash)| bash.fail_volume);
                        let volume = volume.unwrap_or(FAIL_VOLUME);
                        self.noise(p, volume.min(MOST_FAIL_VOLUME), self.elapsed_moves);
                    }
                    Err(_) => {
                        if self.map.at(p).is_some_and(|c| c.move_cost().is_none()) {
                            self.noise(p, SOLID_VOLUME, self.elapsed_moves);
                        }
                    }
                }
            }
            if !broke && !vehicle {
                break;
            }
        }
    }

    /// BN `map::bash_items` for a falling weight: each glass item on the square shatters in half of
    /// the cases, and what it held stays.
    fn shatter_under(&mut self, p: Point, rolls: &mut Random) {
        let mut shattered = false;
        for id in self.glass_at(p) {
            if rolls.below(2) == 0 {
                self.shatter(id, p);
                shattered = true;
            }
        }
        if shattered {
            self.noise(p, CRASH_VOLUME, self.elapsed_moves);
        }
    }

    /// The items on `p` that a blow can shatter, BN `item::can_shatter`.
    fn glass_at(&self, p: Point) -> Vec<u64> {
        self.instances()
            .filter(|it| it.position == Some(p) && !it.equipped)
            .filter(|it| {
                self.item_definition(it.kind).is_some_and(|d| {
                    d.flags.contains("SHATTERS")
                        || d.materials.len() == 1 && d.materials.contains("glass")
                })
            })
            .map(|it| it.id)
            .collect()
    }

    /// BN `map::bash_vehicle`: the blow lands on one part of the square, drawn
    /// from all of them, against its armor and resistance. From
    /// `MONSTER_SHIPBOARD`, underbody/flotation/floor parts are spared while a
    /// working blocking superstructure part (or any non-hull part) stands.
    pub(in crate::world) fn batter_vehicle(
        &mut self,
        p: Point,
        force: u16,
        rolls: &mut Random,
    ) -> bool {
        let Some(vehicle) = self.vehicle_at(p) else {
            return false;
        };
        let id = vehicle.id;
        let parts: Vec<usize> = if self.in_wave(super::gates::MONSTER_SHIPBOARD) {
            self.vehicle_bash_parts(id, p, false)
        } else {
            (0..vehicle.parts.len())
                .filter(|&i| vehicle.position(vehicle.parts[i].offset) == Some(p))
                .collect()
        };
        if parts.is_empty() {
            return false;
        }
        let part = parts[rolls.below(parts.len() as u64) as usize];
        self.damage_vehicle_part(id, part, DamageType::Bash, force)
            .expect("a part of a vehicle on the square");
        self.noise(p, CRASH_VOLUME, self.elapsed_moves);
        true
    }

    /// Change the terrain of a square and leave its furniture. Nothing falls.
    pub(in crate::world) fn lay_terrain(&mut self, p: Point, id: &str) -> Result<()> {
        let mut cell = self.map.at(p).context("outside the map")?;
        cell.terrain = self.map.catalog().terrain(id).context("unknown terrain")?;
        let i = index(&self.map, p);
        self.site_mut().break_crop(i, true);
        self.edit_site(p, cell);
        Ok(())
    }

    /// BN `map::collapse_at` for a square that carried something until now:
    /// what is over it may come down.
    pub(in crate::world) fn lose_support(&mut self, p: Point, rolls: &mut Random) {
        if self.map.at(p).map_or(true, |c| supports(c.terrain)) {
            return;
        }
        let zone = self.active_zone().to_owned();
        let mut hurts = Vec::new();
        self.collapse(Spot { zone, at: p }, rolls, &mut hurts);
        self.refresh_senses();
        self.deal(hurts);
    }

    /// Break one tile of the active floor. The dice come in the order
    /// resistance, debris, collapse.
    fn smash(&mut self, p: Point, blow: Blow, rolls: &mut Random) -> Result<Wreck> {
        self.alarm_bashed(p);
        let pressure = matches!(blow, Blow::Pressure(_) | Blow::Wave { .. });
        // A full stack is lost in a blast or a shot.
        let lossy = !matches!(blow, Blow::Force(_));
        let (cell, bash) = match blow {
            Blow::Certain(Layer::Terrain) => {
                let mut bare = self.map.at(p).context("outside the map")?;
                let furniture = bare.furniture.take();
                let (mut cell, bash) = self.wreckage(self.active_zone(), p, bare, false)?;
                cell.furniture = furniture;
                (cell, bash)
            }
            _ => self.bash_result(p, pressure)?,
        };
        let [low, high] = self.resistance(p, bash);
        let broken = match blow {
            Blow::Certain(_) => true,
            Blow::Force(n) | Blow::Shot(n) | Blow::Fall(n) => {
                n >= low + rolls.below(1 + u64::from(high - low)) as u16
            }
            Blow::Pressure(n) => n >= low,
            Blow::Wave { force, factor } => force >= low + (factor * f64::from(high - low)) as u16,
        };
        if !broken {
            return Ok(Wreck::default());
        }
        let before = self.map.at(p).context("outside the map")?;
        let carried = supports(before.terrain);
        // From the cover rules on a tile drops its whole item group.
        let grouped = self.in_wave(super::gates::COMBAT_COVER_DAMAGE);
        let pieces = if grouped {
            let layer = match blow {
                Blow::Certain(layer) => layer,
                _ if before
                    .furniture
                    .is_some_and(|f| self.bash_rule(&f.site).is_some()) =>
                {
                    Layer::Furniture
                }
                _ => Layer::Terrain,
            };
            let def = match layer {
                Layer::Furniture => before.furniture.context("no furniture")?,
                Layer::Terrain => before.terrain,
            };
            self.tile_drops(def, rolls)?
        } else {
            Vec::new()
        };
        let drops = if grouped {
            Vec::new()
        } else {
            debris(bash, rolls)
        };
        let i = index(&self.map, p);
        let stands = self.map.at(p).is_some_and(|old| same_furniture(old, cell));
        self.site_mut().break_crop(i, stands);
        self.edit_site(p, cell);
        let zone = self.active_zone().to_owned();
        self.held_furniture_smashed(&zone, p, cell.furniture);
        if !stands {
            self.clear_sign(&zone, p);
            // BN `map::bash_furn_success`, whoever broke it.
            let nervous = before
                .furniture
                .is_some_and(|f| f.flags.contains("MIGO_NERVE"));
            if nervous && self.in_wave(crate::world::gates::W_NERVE_CLUSTER) {
                let nerves = self.wake_nerves(p, true, rolls);
                self.struck.get_or_insert_with(Struck::default).nerves = Some(nerves);
            }
        }
        if cell.terrain.cost > 0 && matches!(blow, Blow::Fall(_)) {
            let zone = self.active_zone().to_owned();
            for (name, count) in drops {
                self.scatter(
                    &Spot {
                        zone: zone.clone(),
                        at: p,
                    },
                    name,
                    count,
                );
            }
        } else if cell.terrain.cost > 0 {
            for (name, count) in drops {
                if self.map.catalog().item_kind(name).is_some() {
                    let placed = self.place_item_by_id(p, name, u32::from(count));
                    // A full stack is lost in a blast.
                    if !pressure {
                        placed?;
                    }
                }
            }
        }
        for item in pieces {
            let placed = self.place_overflowing(p, std::slice::from_ref(&item), true);
            if !lossy {
                placed?;
            }
        }
        let mut hurts = Vec::new();
        if self.in_wave(WAVE) && carried && !supports(cell.terrain) {
            let zone = self.active_zone().to_owned();
            self.collapse(Spot { zone, at: p }, rolls, &mut hurts);
            self.refresh_senses();
        }
        // BN bursts an explosive tile after what it carried has come down.
        self.bash_charge(self.active_zone(), p, bash, &mut hurts);
        Ok(Wreck { broken, hurts })
    }

    /// Queue the blast of a tile with `bash.explosive` that has just broken.
    /// A tile of another floor keeps quiet: blasts play on the active one.
    fn bash_charge(&self, zone: &str, at: Point, bash: &Bash, hurts: &mut Vec<Hurt>) {
        if bash.explosive > 0 && zone == self.active_zone() && self.in_wave(super::gates::W_COOKOFF)
        {
            hurts.push(Hurt {
                zone: zone.to_owned(),
                victim: Victim::Charge(at),
                damage: bash.explosive,
            });
        }
    }

    /// The items that a broken tile leaves, drawn from its item group.
    fn tile_drops(&self, def: &Definition, rolls: &mut Random) -> Result<Vec<StartingItem>> {
        let Some(group) = def.site.whole.drops.as_ref() else {
            return Ok(Vec::new());
        };
        let catalog = self.map.catalog();
        Ok(ItemSource::try_from(group.clone())?
            .pieces(catalog, rolls, usize::MAX)?
            .into_iter()
            .filter(|piece| {
                catalog.item_kind(&piece.id).is_some()
                    && catalog.spawn_enabled(crate::SpawnKind::Item, &piece.id)
            })
            .map(|piece| {
                // Only a stack takes the charges. Without any it is full.
                let stack = catalog
                    .item_definition(&piece.id)
                    .is_some_and(|d| d.count_by_charges);
                StartingItem {
                    charges: piece.charges.filter(|_| stack).map(|n| n.max(1)),
                    count: 1,
                    id: piece.id,
                    ..Default::default()
                }
            })
            .collect())
    }

    /// The layer breaks for certain, as a shot breaks cover. True if it
    /// broke. An error means that it cannot break, for example under stairs.
    pub(in crate::world) fn shatter_layer(
        &mut self,
        p: Point,
        layer: Layer,
        rolls: &mut Random,
    ) -> Result<bool> {
        if self.settlement.is_none() {
            return Ok(false);
        }
        let cell = self.map.at(p).context("outside the map")?;
        let def = match layer {
            Layer::Furniture => cell.furniture.context("no furniture")?,
            Layer::Terrain => cell.terrain,
        };
        let max = self.bash_rule(&def.site).context("nothing to bash")?.max;
        let wreck = self.smash(p, Blow::Certain(layer), rolls)?;
        self.deal(wreck.hurts);
        if let Some(volume) = def.site.whole.noise(max).filter(|_| wreck.broken) {
            self.noise(p, volume, self.elapsed_moves);
        }
        Ok(wreck.broken)
    }

    /// BN `bash( p, force )` as a shot gives it, with the dice of the shot.
    /// True if a tile broke.
    pub(in crate::world) fn shot_bash(&mut self, p: Point, force: u16, rolls: &mut Random) -> bool {
        let Some(cell) = self.map.resident(p) else {
            return false;
        };
        // A sealed tile is hit first and keeps its contents.
        let sealed = has_flag(cell, "SEALED");
        let mut broke = sealed && self.ordinary_blow(p, force, rolls);
        let mut solid = self.tear_web(p) > 0;
        // The glass rule of blasts goes here.
        if self.vehicle_at(p).is_some() {
            self.shoot_vehicle(p, force, DamageType::Bash, true, rolls);
            self.noise(p, 70, self.elapsed_moves);
            solid = true;
        }
        if !sealed && !solid {
            broke = self.ordinary_blow(p, force, rolls);
        }
        broke
    }

    fn ordinary_blow(&mut self, p: Point, force: u16, rolls: &mut Random) -> bool {
        let (Some(cell), true) = (self.map.resident(p), self.settlement.is_some()) else {
            return false;
        };
        let def = cell
            .furniture
            .filter(|f| self.bash_rule(&f.site).is_some())
            .unwrap_or(cell.terrain);
        let at = self.elapsed_moves;
        match self.smash(p, Blow::Shot(force), rolls) {
            Ok(wreck) if wreck.broken => {
                self.deal(wreck.hurts);
                if let Some(volume) = def.site.whole.noise(force) {
                    self.noise(p, volume, at);
                }
                true
            }
            Ok(_) => {
                let volume = def.site.whole.fail_volume.unwrap_or(70).min(120);
                self.noise(p, volume, at);
                self.turn_over(p, force, rolls);
                false
            }
            Err(_) => {
                if self.shot_solid(p) {
                    self.noise(p, 80, at);
                }
                false
            }
        }
    }

    /// BN BASH_TRANSFORM: furniture that holds can turn into another one.
    fn turn_over(&mut self, p: Point, force: u16, rolls: &mut Random) {
        let Some(mut cell) = self.map.resident(p) else {
            return;
        };
        let Some(furniture) = cell
            .furniture
            .filter(|f| f.flags.contains("BASH_TRANSFORM"))
        else {
            return;
        };
        let max = u64::from(self.bash_rule(&furniture.site).map_or(0, |b| b.max)).max(1);
        if rolls.below(100) + 1 > u64::from(force) * 100 / max {
            return;
        }
        let next = furniture.site.transforms_into.as_deref();
        if let Some(next) = next.and_then(|id| self.map.catalog().furniture(id)) {
            cell.furniture = Some(next);
            self.edit_site(p, cell);
        }
    }

    /// Fire consumes a tile: BN sets the new terrain or furniture directly,
    /// without debris, collapse or damage. Stairs hold, and without a
    /// settlement record nothing can be edited.
    pub(in crate::world) fn burn_tile(&mut self, p: Point, cell: Cell<'a>) {
        if self.settlement.is_none()
            || self
                .map
                .at(p)
                .map_or(true, |old| stairs(old) && old.terrain.id != cell.terrain.id)
        {
            return;
        }
        let i = index(&self.map, p);
        self.site_mut().crops.remove(&i);
        self.edit_site(p, cell);
    }

    /// Resolve a data-defined transition before changing the map or rolling
    /// any dice. Before wave 2 only pressure turns a wall into bare floor.
    pub(in crate::world) fn bash_result(
        &self,
        p: Point,
        collapse: bool,
    ) -> Result<(Cell<'a>, &'a Bash)> {
        let mut cell = self.map.at(p).context("outside the map")?;
        if self.in_wave(WAVE) {
            return self.wreckage(self.active_zone(), p, cell, false);
        }
        let target = cell.furniture.unwrap_or(cell.terrain);
        let bash = target.site.bash.as_ref().context("nothing to bash")?;
        if cell.furniture.is_some() {
            cell.furniture = self.broken_furniture(bash)?;
        } else {
            let id = match bash.terrain.as_deref() {
                Some("t_null") if collapse && cell.terrain.flags.contains("WALL") => {
                    "t_rock_floor_no_roof"
                }
                Some("t_null") | None => anyhow::bail!("unsupported terrain collapse"),
                Some(id) => id,
            };
            cell.terrain = self
                .map
                .catalog()
                .terrain(id)
                .context("unknown bash result")?;
        }
        Ok((cell, bash))
    }

    fn broken_furniture(&self, bash: &Bash) -> Result<Option<&'a Definition>> {
        let data = self.map.catalog();
        bash.furniture
            .as_deref()
            .map(|id| data.furniture(id).context("missing debris furniture"))
            .transpose()
    }

    /// The next state of a tile that breaks. Furniture that cannot break does
    /// not shield the terrain. Only a collapse, not a blow, digs up a floor.
    fn wreckage(
        &self,
        zone: &str,
        p: Point,
        mut cell: Cell<'a>,
        collapse: bool,
    ) -> Result<(Cell<'a>, &'a Bash)> {
        if let Some(bash) = cell.furniture.and_then(|f| self.bash_rule(&f.site)) {
            cell.furniture = self.broken_furniture(bash)?;
            return Ok((cell, bash));
        }
        let rule = self.bash_rule(&cell.terrain.site);
        let bash = rule.context("nothing to bash")?;
        ensure!(collapse || !bash.below, "nothing to bash");
        cell.terrain = match bash.terrain.as_deref().filter(|&id| id != "t_null") {
            Some(id) => self
                .map
                .catalog()
                .terrain(id)
                .context("unknown bash result")?,
            None => {
                ensure!(!stairs(cell), "stairs hold");
                self.floor_over(zone, p)?
            }
        };
        Ok((cell, bash))
    }

    /// BN `map::get_roof` for the floor below. Solid ground is assumed below
    /// a floor nobody has visited, and another storey below an upper one.
    pub(super) fn floor_over(&self, zone: &str, p: Point) -> Result<&'a Definition> {
        let z = self.level_of(zone);
        let below = self
            .floor_beside(zone, Vertical::Down)
            .and_then(|id| self.zone_map(&id)?.resident(p));
        let id = match below {
            _ if z <= 1 - DEPTH => "t_rock_floor",
            None if z > 0 => "t_flat_roof",
            None => "t_rock_floor_no_roof",
            Some(c) => match c.terrain.roof.as_deref() {
                None if z <= 0 => "t_rock_floor_no_roof",
                None | Some("t_null") => "t_dirt",
                Some("t_rock_floor") if z == 0 => "t_dirt",
                Some(id) => id,
            },
        };
        let data = self.map.catalog();
        data.terrain(id)
            .or_else(|| data.terrain("t_dirt"))
            .context("unknown bash result")
    }

    /// Lowest and highest force that can break this tile here. From wave 2 a
    /// door blocked by furniture and a floor on firm ground have their own.
    fn resistance(&self, p: Point, bash: &Bash) -> [u16; 2] {
        let mut range = [bash.min, bash.max];
        if self.in_wave(WAVE) {
            let blocked = crate::Direction::ALL.into_iter().any(|dir| {
                p.neighbor(dir)
                    .filter(|q| q.x == p.x || q.y == p.y)
                    .and_then(|q| self.map.at(q)?.furniture)
                    .is_some_and(|f| f.flags.contains("BLOCKSDOOR"))
            });
            let zone = self.active_zone();
            let firm = || {
                self.floor_beside(zone, Vertical::Down)
                    .and_then(|id| self.zone_map(&id)?.resident(p))
                    .map_or(true, |c| supports(c.terrain))
            };
            for (applies, rule) in [
                (blocked, bash.blocked),
                (bash.supported != [None; 2] && firm(), bash.supported),
            ] {
                if applies {
                    range = [0, 1].map(|i| rule[i].unwrap_or(range[i]));
                }
            }
            range.sort_unstable();
        }
        range
    }

    pub(in crate::world) fn level_of(&self, zone: &str) -> i8 {
        let Some(map) = self.zone_map(zone) else {
            return 0;
        };
        LevelCoord::on_map(zone, map).map_or(map.elevation(), |c| c.z)
    }

    /// The visited floor whose squares lie exactly above or below this one.
    /// Joined buildings and the valley place their floors differently.
    pub(in crate::world) fn floor_beside(&self, zone: &str, dir: Vertical) -> Option<String> {
        let map = self.zone_map(zone)?;
        let up = dir == Vertical::Up;
        let other = if let Some(native) = &map.native {
            let [x, y, z] = native.origin;
            let origin = [x, y, if up { z + 1 } else { z - 1 }];
            self.visited_zones()
                .find(|id| {
                    self.zone_map(id)
                        .and_then(|m| m.native.as_ref())
                        .is_some_and(|n| n.origin == origin)
                })?
                .to_owned()
        } else {
            LevelCoord::from_zone_id(zone)?.neighbor(dir)?.zone_id()
        };
        let next = self.zone_map(&other)?;
        let aligned = next.width() == map.width()
            && next.height() == map.height()
            && next.native.is_some() == map.native.is_some()
            // The sections of a drawn area line up with those above it.
            && (map.native.is_some() && self.in_wave(super::gates::V_FLIGHT)
                || next.floor_sections.is_empty() && map.floor_sections.is_empty())
            && self
                .settlement
                .as_ref()
                .is_some_and(|s| s.zones.contains_key(&other));
        aligned.then_some(other)
    }

    /// The visited floor above or below a ledge. The areas of a world generated by BN's
    /// rules keep the sections of their buildings, which `floor_beside` takes
    /// for another layout. Their origins in the world tell that they line up.
    pub(in crate::world) fn floor_past_ledge(&self, zone: &str, dir: Vertical) -> Option<String> {
        self.floor_beside(zone, dir).or_else(|| {
            let [x, y, z] = self.zone_map(zone)?.native.as_ref()?.origin;
            let next = z + if dir == Vertical::Up { 1 } else { -1 };
            let parked = &self.settlement.as_ref()?.zones;
            let mut visited = self.visited_zones().filter(|&id| parked.contains_key(id));
            let native = |id: &str| Some(self.zone_map(id)?.native.as_ref()?.origin);
            let found = visited.find(|&id| native(id) == Some([x, y, next]))?;
            Some(found.to_owned())
        })
    }

    pub(super) fn cell_at(&self, spot: &Spot) -> Option<Cell<'a>> {
        self.zone_map(&spot.zone)?.resident(spot.at)
    }

    /// The tile over a square. The roof of the square itself stands for a
    /// floor that has not been visited.
    fn tile_over(&self, zone: &str, above: Option<&str>, p: Point) -> Option<&'a Definition> {
        if let Some(cell) = above.and_then(|id| self.zone_map(id)?.resident(p)) {
            return Some(cell.terrain);
        }
        let map = self.zone_map(zone)?;
        let roof = map.at(p)?.terrain.roof.as_deref();
        map.overhead_at(p)
            .map(|c| c.terrain)
            .or_else(|| self.map.catalog().terrain(roof?))
    }

    /// BN `map::collapse_check` for the tile above a square: it stays with
    /// one chance less than one in this number, and always falls up to one.
    fn hold(&self, zone: &str, above: Option<&str>, p: Point) -> i64 {
        let Some(map) = self.zone_map(zone) else {
            return 0;
        };
        let mut hold = -5;
        if let Some(under) = map.at(p).map(|c| c.terrain).filter(|t| supports(t)) {
            hold += if under.flags.contains("WALL") { 29 } else { 11 };
        }
        let Some(tile) = self.tile_over(zone, above, p) else {
            return hold * 17 / 10;
        };
        let (falls, carries) = (tile.flags.contains("COLLAPSES"), supports(tile));
        for q in square(map, p, 1).filter(|&q| q != p) {
            let Some(side) = self.tile_over(zone, above, q) else {
                continue;
            };
            let loose = side.flags.contains("COLLAPSES");
            hold += match (falls, carries) {
                (true, _) if loose => 1,
                (true, _) if supports(side) => 2,
                (false, true) if supports(side) && side.flags.contains("WALL") => 4,
                (false, true) if supports(side) && !loose => 3,
                _ => 0,
            };
        }
        hold * 17 / 10
    }

    /// BN `map::collapse_at` for a support that has just been broken. A list
    /// of open squares replaces its recursion, which could get very deep.
    fn collapse(&mut self, first: Spot, rolls: &mut Random, hurts: &mut Vec<Hurt>) {
        let mut fallen = BTreeSet::from([first.clone()]);
        let mut gaps = vec![self.gap(first, vec![true])];
        while let Some(gap) = gaps.last_mut() {
            let Some(&t) = gap.squares.get(gap.next) else {
                gap.next = 0;
                gap.rounds.pop();
                let spot = gap.spot.clone();
                if gap.rounds.is_empty() {
                    gaps.pop();
                }
                self.open_above(&spot, rolls, hurts);
                continue;
            };
            gap.next += 1;
            let Gap { spot, above, .. } = &*gap;
            let odds = self.hold(&spot.zone, above.as_deref(), t);
            if odds > 1 && rolls.below(odds as u64) != 0 {
                continue;
            }
            let next = if t == spot.at {
                // A wall that stood on the broken one follows it down.
                let wall = gap.rounds.last() == Some(&true);
                above.clone().filter(|_| wall).map(|zone| (zone, "WALL"))
            } else {
                Some((spot.zone.clone(), "COLLAPSES"))
            };
            let Some((zone, flag)) = next else { continue };
            let next = Spot { zone, at: t };
            let falls = self.cell_at(&next).is_some_and(|c| {
                c.terrain.flags.contains(flag) && (t == spot.at || supports(c.terrain))
            });
            if falls && fallen.insert(next.clone()) {
                self.cave_in(next, rolls, hurts, &mut gaps);
            }
        }
    }

    fn gap(&self, spot: Spot, rounds: Vec<bool>) -> Gap {
        let map = self.zone_map(&spot.zone).expect("visited floor");
        Gap {
            above: self.floor_beside(&spot.zone, Vertical::Up),
            squares: square(map, spot.at, 1).collect(),
            next: 0,
            rounds,
            spot,
        }
    }

    /// Break a tile down to rubble. It opens a gap if it carried something.
    /// BN tests the neighbors once for the tile that breaks and once for the
    /// place, so both rounds count. A hole in the storey below comes first.
    fn cave_in(
        &mut self,
        spot: Spot,
        rolls: &mut Random,
        hurts: &mut Vec<Hurt>,
        gaps: &mut Vec<Gap>,
    ) {
        let Some(before) = self.cell_at(&spot).map(|c| c.terrain) else {
            return;
        };
        let Razed { lost, below } = self.raze(&spot, rolls, hurts);
        self.collapsed();
        self.crush(&spot, rolls, hurts);
        self.cover_with_rubble(&spot);
        let gone = !self.cell_at(&spot).is_some_and(|c| supports(c.terrain));
        let mut rounds = Vec::new();
        if supports(before) && gone {
            rounds.push(before.flags.contains("WALL"));
        }
        rounds.extend(vec![true; lost]);
        if !rounds.is_empty() {
            gaps.push(self.gap(spot, rounds));
        }
        gaps.extend(below);
    }

    /// BN `map::destroy` of one square of the active floor.
    pub(in crate::world) fn raze_square(&mut self, at: Point, rolls: &mut Random) {
        let zone = self.active_zone().to_owned();
        let mut hurts = Vec::new();
        self.raze(&Spot { zone, at }, rolls, &mut hurts);
        self.deal(hurts);
        self.refresh_senses();
    }

    /// BN `map::destroy`.
    fn raze(&mut self, spot: &Spot, rolls: &mut Random, hurts: &mut Vec<Hurt>) -> Razed {
        let solid = self.cell_at(spot).is_some_and(|c| c.move_cost().is_none());
        let mut razed = Razed::default();
        for _ in 0..LAYERS {
            let Some(cell) = self.cell_at(spot) else {
                break;
            };
            let Ok((mut next, bash)) = self.wreckage(&spot.zone, spot.at, cell, true) else {
                break;
            };
            let id = |c: Cell<'_>| (c.terrain.id.clone(), c.furniture.map(|f| f.id.clone()));
            if id(next) == id(cell) {
                break;
            }
            if spot.zone == self.active_zone() {
                self.alarm_bashed(spot.at);
            }
            if bash.below && matches!(bash.terrain.as_deref(), None | Some("t_null")) {
                razed.below = self.break_through(spot, rolls, hurts);
                if razed.below.is_some() {
                    // The tile shows what is left below until it opens.
                    next.terrain = self.floor_over(&spot.zone, spot.at).unwrap_or(next.terrain);
                }
            }
            razed.lost += usize::from(supports(cell.terrain) && !supports(next.terrain));
            self.replace(spot, next, debris(bash, rolls));
            self.bash_charge(&spot.zone, spot.at, bash, hurts);
            if razed.below.is_some() || solid && next.move_cost().is_some() {
                break;
            }
        }
        razed
    }

    fn replace(&mut self, spot: &Spot, cell: Cell<'a>, drops: Vec<(&str, u16)>) {
        self.clear_away(spot, cell);
        if cell.terrain.cost > 0 {
            for (name, count) in drops {
                self.scatter(spot, name, count);
            }
        }
    }

    /// BN `map::bash_ter_success` for a floor marked `bash_below`: whatever
    /// had a roof below it breaks too, until nothing holds the floor up. A
    /// storey nobody has visited counts as solid ground, stairs hold, and the
    /// surface never falls into a cellar.
    fn break_through(
        &mut self,
        spot: &Spot,
        rolls: &mut Random,
        hurts: &mut Vec<Hurt>,
    ) -> Option<Gap> {
        if self.level_of(&spot.zone) == 0 {
            return None;
        }
        let lower = Spot {
            zone: self.floor_beside(&spot.zone, Vertical::Down)?,
            at: spot.at,
        };
        let holds = |c: Cell<'_>| c.terrain.roof.is_some() || c.terrain.cost <= 0;
        let old = self.cell_at(&lower)?;
        if stairs(old) || old.terrain.roof.is_none() {
            return None;
        }
        let mut rounds = Vec::new();
        for _ in 0..LAYERS {
            let cell = self.cell_at(&lower).filter(|&c| holds(c));
            let Some(cell) = cell else { break };
            // Only the terrain breaks. Furniture sinks with it.
            let bare = Cell {
                furniture: None,
                ..cell
            };
            let Ok((next, bash)) = self.wreckage(&lower.zone, lower.at, bare, true) else {
                break;
            };
            if next.terrain.id == cell.terrain.id {
                break;
            }
            if supports(cell.terrain) && !supports(next.terrain) {
                rounds.push(true);
            }
            let next = Cell {
                furniture: cell.furniture,
                ..next
            };
            self.replace(&lower, next, debris(bash, rolls));
            self.bash_charge(&lower.zone, lower.at, bash, hurts);
        }
        if !rounds.is_empty() {
            return Some(self.gap(lower, rounds));
        }
        // Without a support there is no neighbor to test, only the hole.
        let through = !self.cell_at(&lower).is_some_and(holds);
        through.then(|| Gap {
            squares: Vec::new(),
            ..self.gap(lower, rounds)
        })
    }

    fn cover_with_rubble(&mut self, spot: &Spot) {
        let Some(mut cell) = self.cell_at(spot) else {
            return;
        };
        cell.furniture = None;
        if cell.move_cost().is_none() {
            let Ok(floor) = self.floor_over(&spot.zone, spot.at) else {
                return;
            };
            cell.terrain = floor;
        }
        cell.furniture = self.map.catalog().furniture("f_rubble");
        self.clear_away(spot, cell);
    }

    /// Debris that finds no room is lost under the rubble.
    fn scatter(&mut self, spot: &Spot, name: &str, count: u16) {
        let Some(kind) = self.map.catalog().item_kind(name) else {
            return;
        };
        if spot.zone == self.active_zone() && spot.at != self.player {
            let _ = self.place_item(spot.at, kind, count);
        } else {
            self.place_remains(&spot.zone, spot.at, kind, count, 0);
        }
    }

    pub(super) fn clear_away(&mut self, spot: &Spot, cell: Cell<'a>) {
        let stands = self
            .cell_at(spot)
            .is_some_and(|old| same_furniture(old, cell));
        self.edit_floor(&spot.zone, spot.at, cell)
            .expect("visited floor");
        self.held_furniture_smashed(&spot.zone, spot.at, cell.furniture);
        let i = index(&self.map, spot.at);
        {
            let sites = &mut self.settlement.as_mut().expect("settlement").zones;
            let site = sites.get_mut(&spot.zone).expect("visited floor");
            site.break_crop(i, stands);
        }
        if !stands {
            self.clear_sign(&spot.zone, spot.at);
        }
    }

    fn clear_sign(&mut self, zone: &str, at: Point) {
        if self.in_wave(super::gates::W_INTERIOR) {
            self.forget_sign(zone, at);
        }
        if self.takedowns_open() {
            let (map, site) = self.floor_parts(zone).expect("visited floor");
            if map.erase_sign(at) {
                site.erased.insert(index(map, at));
            }
        }
    }

    /// BN `map::crush`. Draw only for those who are there.
    fn crush(&mut self, spot: &Spot, rolls: &mut Random, hurts: &mut Vec<Hurt>) {
        let active = spot.zone == self.active_zone();
        let mut hurt = |victim, damage| {
            hurts.push(Hurt {
                zone: spot.zone.clone(),
                victim,
                damage,
            });
        };
        let occupied = active && self.zones.edge.is_none() && spot.at == self.player;
        let buried = occupied && !self.inside_vehicle();
        if occupied {
            if buried {
                hurt(Victim::Survivor, rolls.below(41) as u16);
            }
        } else if let Some(n) = self.npc_in_zone(&spot.zone, spot.at) {
            hurt(Victim::Resident(n.id), rolls.below(41) as u16);
        }
        if let Some(m) = self
            .actors(&spot.zone)
            .iter()
            .find(|m| m.position == spot.at)
        {
            let armor = self
                .monster_defenses(m)
                .map_or(0, |d| d.resistance(DamageType::Bash));
            let damage = (rolls.below(26) as u32).saturating_sub(armor);
            hurt(Victim::Monster(m.spawn_index), damage as u16);
        }
        let vehicle = active && self.vehicle_at(spot.at).is_some();
        if vehicle {
            hurt(Victim::Vehicle(spot.at), 100 + rolls.below(901) as u16);
        }
        let news = self.collapsed();
        news.buried |= buried;
        news.vehicle |= vehicle;
    }

    /// The news of a collapse in this action.
    fn collapsed(&mut self) -> &mut Collapse {
        self.collapse.get_or_insert_with(Default::default)
    }

    /// What the survivor's last blow on a tile sounded like.
    pub fn struck(&self) -> Option<&Struck> {
        self.struck.as_ref()
    }

    /// What the last action brought down.
    pub fn last_collapse(&self) -> Option<Collapse> {
        self.collapse
    }

    pub(super) fn actors(&self, zone: &str) -> &[Monster<'a>] {
        if zone == self.active_zone() {
            &self.zombies
        } else {
            self.zones.parked.get(zone).map_or(&[], |z| &z.monsters)
        }
    }

    /// Nothing is left to carry the tile above, so what lay on it falls.
    /// The surface itself stays: the floor under a street is not modelled as
    /// a ledge.
    fn open_above(&mut self, lower: &Spot, rolls: &mut Random, hurts: &mut Vec<Hurt>) {
        if self.level_of(&lower.zone) == -1 {
            return;
        }
        self.record_overhead(&lower.zone, lower.at, Overhead::Open);
        let Some(zone) = self.floor_beside(&lower.zone, Vertical::Up) else {
            return;
        };
        let upper = Spot { zone, at: lower.at };
        let air = self.map.catalog().terrain("t_open_air");
        let (Some(cell), Some(air)) = (self.cell_at(&upper), air) else {
            return;
        };
        let open = cell.terrain.flags.contains("NO_FLOOR") && cell.furniture.is_none();
        if open {
            return;
        }
        let (landing, storeys) = self.footing_below(lower);
        if self.held(&upper, &landing) {
            return;
        }
        let falling = self
            .actors(&upper.zone)
            .iter()
            .position(|m| m.position == upper.at);
        if let Some(i) = falling {
            self.drop_monster(i, &upper, (&landing, storeys), rolls, hurts);
        }
        self.clear_away(
            &upper,
            Cell {
                terrain: air,
                furniture: None,
            },
        );
        let (from, to) = ((&*upper.zone, upper.at), (&*landing.zone, landing.at));
        self.drop_ground(from, to);
        self.drop_bodies(from, to);
    }

    /// Things that came to lie over a hole of the active map fall to the
    /// first visited floor under it. They stay if nobody has been there.
    pub(super) fn drop_through(&mut self, at: Point) {
        let zone = self.active_zone().to_owned();
        let Some(below) = self.floor_beside(&zone, Vertical::Down) else {
            return;
        };
        let (landing, _) = self.footing_below(&Spot { zone: below, at });
        let (from, to) = ((&*zone, at), (&*landing.zone, at));
        self.drop_ground(from, to);
        if self.bodies_can_fall(&zone, at) {
            self.drop_bodies(from, to);
        }
    }

    /// The first floor on the way down from a hole over this square, and how
    /// many storeys that is, as in BN `map::drop_items`.
    pub(super) fn footing_below(&self, lower: &Spot) -> (Spot, u32) {
        let (mut spot, mut storeys) = (lower.clone(), 1);
        while self.level_of(&spot.zone) != 0
            && !self.deck_floor_at(&spot.zone, spot.at)
            && self
                .cell_at(&spot)
                .is_some_and(|c| c.terrain.flags.contains("NO_FLOOR"))
        {
            let Some(zone) = self.floor_beside(&spot.zone, Vertical::Down) else {
                break;
            };
            spot.zone = zone;
            storeys += 1;
        }
        (spot, storeys)
    }

    /// The last move that a floor was active.
    fn clock(&self, zone: &str) -> u64 {
        let parked = self.zones.parked.get(zone);
        parked.map_or(self.elapsed_moves, |z| z.paused_at)
    }

    /// Whether something keeps its floor: a stairway, the survivor or the
    /// place where the survivor left, people, their camp and vehicles, and
    /// creatures and bodies that cannot go below. The tile opens once they
    /// are gone.
    fn held(&self, upper: &Spot, landing: &Spot) -> bool {
        let (zone, at) = (upper.zone.as_str(), upper.at);
        let parked = self.zones.parked.get(zone);
        self.cell_at(upper).is_some_and(stairs)
            || parked.map_or(self.player, |z| z.player) == at
            || self.npc_in_zone(zone, at).is_some()
            || self.vehicle_in_zone(zone, at).is_some()
            || self.camps().any(|c| c.zone == zone && c.position == at)
            || !self.bodies_can_fall(zone, at)
            || self
                .actors(zone)
                .iter()
                .any(|m| m.position == at && !(parked.is_some() && self.can_drop(m, zone, landing)))
    }

    /// A creature that falls moves to the other map like one on the stairs.
    /// Mission creatures and those about to follow the survivor stay. So does
    /// one that has lived on after the floor below came to a halt, because
    /// its timers would lie in the future there.
    pub(super) fn can_drop(&self, m: &Monster<'_>, zone: &str, landing: &Spot) -> bool {
        self.advanced_tactics_enabled()
            && self.lifecycle.is_some()
            && !self.has_pursuits()
            && !m.is_passing()
            && m.mission_pet.is_none()
            && !["FLIES", "IMMOBILE", "STATIONARY"]
                .into_iter()
                .any(|flag| m.has_monster_flag(flag))
            && self.zone_map(zone).is_some_and(|z| z.assignment.is_none())
            && self.can_enter_passage(&landing.zone, landing.at, m)
            && self.clock(zone) <= self.clock(&landing.zone)
    }

    /// BN `monster::impact` after a fall.
    pub(super) fn drop_monster(
        &mut self,
        i: usize,
        upper: &Spot,
        (lower, storeys): (&Spot, u32),
        rolls: &mut Random,
        hurts: &mut Vec<Hurt>,
    ) -> Option<()> {
        let now = self.clock(&lower.zone);
        let actor = self.zones.parked.get(&upper.zone)?.monsters.get(i)?;
        let defense = self.monster_defenses(actor);
        let armor = defense
            .as_ref()
            .map_or(0, |d| d.resistance(DamageType::Bash));
        let scale = fall_scale(defense.as_ref().map(|d| d.size_penalty));
        let turns = rolls.below(u64::from(3 * scale / 10 + 2));
        let prior = actor.spawn_index;
        self.collapsed();
        let slot = self.rehouse_monster(&upper.zone, prior, (&lower.zone, lower.at))?;
        let actor = self
            .actors_mut(&lower.zone)?
            .iter_mut()
            .find(|m| m.spawn_index == slot)?;
        actor.credit = 0;
        let down = &mut actor.timers.down_until;
        *down = (*down).max(now + turns * u64::from(MOVES_PER_TURN));
        // What already struck the creature follows it down.
        for hurt in hurts.iter_mut() {
            if hurt.zone == upper.zone
                && matches!(hurt.victim, Victim::Monster(old) if old == prior)
            {
                hurt.zone.clone_from(&lower.zone);
                hurt.victim = Victim::Monster(slot);
            }
        }
        hurts.push(Hurt {
            zone: lower.zone.clone(),
            victim: Victim::Monster(slot),
            damage: (6 * scale * storeys).saturating_sub(armor / 2) as u16,
        });
        Some(())
    }

    pub(in crate::world) fn actors_mut(&mut self, zone: &str) -> Option<&mut Vec<Monster<'a>>> {
        if zone == self.active_zone() {
            return Some(&mut self.zombies);
        }
        let floor = self.zones.parked.get_mut(zone)?;
        Some(&mut Arc::make_mut(floor).monsters)
    }

    /// Put a creature on another visited floor. It keeps its origin and its
    /// clocks, and gets the slot of a visitor there.
    pub(in crate::world) fn rehouse_monster(
        &mut self,
        from: &str,
        prior: usize,
        (to, at): (&str, Point),
    ) -> Option<usize> {
        self.lifecycle.as_ref()?;
        self.zone_map(to)?;
        self.count_population(to);
        let source = self.actors_mut(from)?;
        let i = source.iter().position(|m| m.spawn_index == prior)?;
        let mut actor = source.remove(i);
        let life = self.lifecycle.as_mut().expect("checked above");
        life.migrate(from, to, &mut actor);
        let slot = actor.spawn_index;
        self.follow_sampled_body((from, prior), (to, slot));
        self.move_drop_state(from, prior, to, slot);
        actor.position = at;
        let floor = self.actors_mut(to).expect("checked above");
        floor.insert(floor.partition_point(|m| m.spawn_index < slot), actor);
        Some(slot)
    }

    pub(super) fn deal(&mut self, hurts: Vec<Hurt>) {
        let mut charges = BlastQueue::default();
        for Hurt {
            zone,
            victim,
            damage,
        } in hurts
        {
            if damage == 0 {
                continue;
            }
            match victim {
                Victim::Charge(at) => charges.push_trap(at, bash_blast(damage)),
                Victim::Survivor => self.bury_survivor(damage),
                Victim::Resident(id) => {
                    if self.npcs().any(|n| n.id == id && n.alive()) {
                        self.hurt_npc(id, damage);
                    }
                }
                Victim::Vehicle(at) => {
                    self.gate_impact(at, damage);
                }
                Victim::Monster(slot) if zone == self.active_zone() => {
                    if let Some(i) = self.monster_index(slot) {
                        self.apply_monster_hit(i, u32::from(damage), KillCredit::Other);
                    }
                }
                // Deaths need the floor the survivor is on. Elsewhere the
                // creature keeps its last point of health.
                Victim::Monster(slot) => {
                    let parked = self.zones.parked.get_mut(&zone);
                    let actors = parked.map(|z| &mut Arc::make_mut(z).monsters);
                    if let Some(m) = actors.into_iter().flatten().find(|m| m.spawn_index == slot) {
                        m.hp = m.hp.saturating_sub(damage).max(1);
                    }
                }
            }
        }
        charges.resolve(self);
    }

    /// Head and torso take most of a falling roof.
    fn bury_survivor(&mut self, damage: u16) {
        use BodyPart::*;
        for (part, percent) in [
            (Head, 25),
            (Torso, 45),
            (LegL, 10),
            (LegR, 10),
            (ArmL, 5),
            (ArmR, 5),
        ] {
            let mut unit = DamageUnit {
                kind: DamageType::Bash,
                amount: damage * percent / 100,
                penetration: 0,
            };
            if self.hp == 0 || unit.amount == 0 {
                continue;
            }
            if self.combat_enabled() {
                let worn = self.protect(part, &mut unit, None, 100);
                if self.natural_body() {
                    let left = self.passive_protect(part.into(), part, &unit, worn.left, 100);
                    unit.amount = left as u16;
                }
            }
            self.receive_damage(part, unit.amount, InjuryKind::Bash);
        }
    }

    /// Open a tile whose support broke while nobody was on its floor.
    /// Creatures on the survivor's own floor hold their tiles, so nothing
    /// there is hurt or rolls dice.
    pub(super) fn open_left_behind(&mut self, below: &str, at: Point) {
        let mut rolls = self.settlement.as_ref().expect("settlement").rolls;
        let zone = below.to_owned();
        self.open_above(&Spot { zone, at }, &mut rolls, &mut Vec::new());
    }
}

#[cfg(test)]
mod tests;
