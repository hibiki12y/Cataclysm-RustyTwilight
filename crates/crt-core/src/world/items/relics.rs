//! Relics that act: BN `relic.cpp` recharge, and the legacy artifacts of an
//! imported world with `iuse::artifact`, `game::process_artifact` and the
//! passive effects of `artifact.h`.
//!
//! CRT never makes a new artifact. The types come from `artifacts.gsav`.
use std::collections::BTreeSet;

use crate::{
    catalog::{
        ArtifactActive as Active, ArtifactPassive as Passive, ChargeReq, ChargeType, Recharge,
        RechargeReq, RechargeType,
    },
    character::{MoraleGain, MoraleSubject},
    overmap::{OterMatch, TerrainTarget},
    random::Random,
    world::{
        death::KillCredit,
        gates,
        items::uses::Used,
        lifecycle::{BirthCause, Newborn, Side},
        suffer::Suffering,
        timed_events, World,
    },
    CoverPart, FieldKind, Item, Point, UseDenial, UseReport, MOVES_PER_TURN,
};

/// A friendly creature raised by an artifact (`Snakes` or `Bugs`).
pub(in crate::world) static ARTIFACT_SUMMON: BirthCause = BirthCause {
    name: "artifact_summon",
    wave: gates::ITEMS_RELIC_ACTIVE,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none()
            && birth.side == Side::Friendly
            && matches!(
                birth.kind.as_str(),
                "mon_shadow_snake" | "mon_fly" | "mon_bee" | "mon_wasp"
            )
    },
    shape: |actor, _| {
        if let Some(origin) = &mut actor.offspring {
            origin.pet = true;
        }
    },
};

/// A wild shadow conjured by an artifact (`Active::Shadows`).
pub(in crate::world) static ARTIFACT_SHADOW: BirthCause = BirthCause {
    name: "artifact_shadow",
    wave: gates::ITEMS_RELIC_ACTIVE,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none() && birth.side == Side::Wild && birth.kind == "mon_shadow"
    },
    shape: |_, _| {},
};

const SECOND: u64 = MOVES_PER_TURN as u64;
/// One salt for the dice of an activation.
const ACTIVATION: u64 = 0x6172_7469_6661_6374;

/// A sentence of an artifact or a relic. `{}` takes the name of the item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArtifactNote {
    pub ko: &'static str,
    pub en: &'static str,
    pub item: Option<Item>,
}

const fn note(ko: &'static str, en: &'static str) -> ArtifactNote {
    ArtifactNote { ko, en, item: None }
}

/// The squares of side `2 * radius + 1` around a point that have coordinates.
fn around(center: Point, radius: i32) -> impl Iterator<Item = Point> {
    (-radius..=radius)
        .flat_map(move |dy| (-radius..=radius).filter_map(move |dx| step(center, dx, dy)))
}

fn step(from: Point, dx: i32, dy: i32) -> Option<Point> {
    Some(Point {
        x: u16::try_from(i32::from(from.x) + dx).ok()?,
        y: u16::try_from(i32::from(from.y) + dy).ok()?,
    })
}

fn range(rolls: &mut Random, low: u64, high: u64) -> u64 {
    low + rolls.below(high - low + 1)
}

pub(in crate::world) const SUFFERING: Suffering = Suffering {
    name: "relics",
    wave: gates::ITEMS_RELIC_ACTIVE,
    applies: |w| w.has_active_relic_tick(),
    act: |w, second, rolls| w.relic_second(second, rolls),
};

impl<'a> World<'a> {
    /// True when any carried artifact or active-zone recharging relic can act
    /// inside [`Self::relic_second`].
    pub(in crate::world) fn has_active_relic_tick(&self) -> bool {
        if !self.in_wave(gates::ITEMS_RELIC_ACTIVE) {
            return false;
        }
        let data = self.map.catalog();
        let artifacts = data.has_artifacts();
        let recharges = data.has_recharges();
        if !artifacts && !recharges {
            return false;
        }
        // Each second asks this, so look at types instead of items.
        let recharging = |kind| {
            recharges
                && !data.recharges(kind).is_empty()
                && !data
                    .definition_for_item(kind)
                    .is_some_and(|d| d.self_charge.is_some() && d.battery.is_some())
        };
        self.items
            .carries_kind(|kind| artifacts && data.artifact(kind).is_some() || recharging(kind))
            || self.items.ground_kinds().any(recharging)
    }

    fn artifacts_act(&self) -> bool {
        self.in_wave(gates::ITEMS_RELIC_ACTIVE) && self.map.catalog().has_artifacts()
    }

    /// The effects that the carried artifacts have now, one for each item and
    /// list that names it. BN `game::process_artifact`.
    fn artifact_passives(&self) -> Vec<(Passive, u64, Item)> {
        let mut found = Vec::new();
        if !self.artifacts_act() {
            return found;
        }
        let data = self.map.catalog();
        let artifacts = |kind| data.artifact(kind).is_some();
        for (first, batch) in self.items.carried_of(artifacts) {
            let Some(art) = data.artifact(batch.kind) else {
                continue;
            };
            for id in (0..batch.units()).map(|n| first + u64::from(n)) {
                let mut add = |list: &[Passive]| {
                    found.extend(list.iter().map(|&effect| (effect, id, batch.kind)));
                };
                add(&art.carried);
                if self.weapon_instance() == Some(id) {
                    add(&art.wielded);
                }
                if self.worn_armor_ids().any(|worn| worn == id) {
                    add(&art.worn);
                }
            }
        }
        found
    }

    /// BN `has_artifact_with`: copies of one effect do not add up.
    pub(in crate::world) fn has_artifact_effect(&self, effect: Passive) -> bool {
        if !self.artifacts_act() {
            return false;
        }
        let data = self.map.catalog();
        let weapon = self.weapon_instance();
        let artifacts = |kind| data.artifact(kind).is_some();
        self.items.carried_of(artifacts).any(|(first, batch)| {
            let Some(art) = data.artifact(batch.kind) else {
                return false;
            };
            let units = batch.units();
            if units == 0 {
                return false;
            }
            if art.carried.contains(&effect) {
                return true;
            }
            let check_wielded = art.wielded.contains(&effect);
            let check_worn = art.worn.contains(&effect);
            if !check_wielded && !check_worn {
                return false;
            }
            (0..units).any(|n| {
                let id = first + u64::from(n);
                (check_wielded && weapon == Some(id))
                    || (check_worn && self.worn_armor_ids().any(|worn| worn == id))
            })
        })
    }

    pub(in crate::world) fn artifact_invisible(&self) -> bool {
        self.has_artifact_effect(Passive::Invisible)
    }

    /// `AEP_GLOW` lights at least this much around the survivor.
    pub(in crate::world) fn artifact_light(&self) -> u16 {
        if self.has_artifact_effect(Passive::Glow) {
            25
        } else {
            0
        }
    }

    /// The noise of a step. None: the artifact keeps it quiet. A rattling one
    /// sounds on one step in twenty.
    pub(in crate::world) fn artifact_step(&mut self, volume: u8, now: u64) -> Option<u8> {
        if !self.artifacts_act() {
            return Some(volume);
        }
        if self.has_artifact_effect(Passive::Stealth) {
            return None;
        }
        let mut dice = Random(now ^ 0x7261_7474_6c65);
        if self.has_artifact_effect(Passive::MovementNoise) && dice.next() % 20 == 0 {
            return Some(volume.max(80));
        }
        Some(volume)
    }

    /// BN `melee.cpp`: a blow of five or more damage heals a little.
    pub(in crate::world) fn artifact_sap_life(&mut self, dealt: u32) {
        if dealt >= 5 && self.injuries.is_some() && self.has_artifact_effect(Passive::SapLife) {
            let mut dice = Random(self.elapsed_moves ^ 0x0073_6170 ^ u64::from(dealt));
            let heal = range(&mut dice, u64::from(dealt / 10), u64::from(dealt / 5));
            self.heal_parts(heal.min(u64::from(u16::MAX)) as u16, false);
        }
    }

    /// BN `Character::on_hit`: a blow of six or more raises shadow snakes.
    pub(in crate::world) fn artifact_snakes(&mut self, dealt: u32) {
        if dealt < 6 || !self.has_artifact_effect(Passive::Snakes) {
            return;
        }
        let mut dice = Random(self.elapsed_moves ^ 0x736e_616b_6573 ^ u64::from(dealt));
        let mut spawned = 0;
        for _ in 0..dealt / 6 {
            if self.artifact_summon("mon_shadow_snake", self.player, &mut dice) {
                spawned += 1;
            }
        }
        if spawned == 1 {
            self.artifact_tell(note(
                "몸에서 뱀이 자라나기 시작합니다!",
                "A snake sprouts from your body!",
            ));
        } else if spawned > 1 {
            self.artifact_tell(note(
                "뱀 몇마리가 몸에서 자라나기 시작합니다!",
                "Some snakes sprout from your body!",
            ));
        }
    }

    /// The stat bonus of the carried artifacts. These do add up.
    pub(in crate::world) fn artifact_stat(&self, id: &str) -> i32 {
        self.artifact_passives()
            .iter()
            .map(|&(effect, ..)| {
                let up = match id {
                    "STRENGTH" => Passive::StrUp,
                    "DEXTERITY" => Passive::DexUp,
                    "PERCEPTION" => Passive::PerUp,
                    "INTELLIGENCE" => Passive::IntUp,
                    _ => return 0,
                };
                let down = match up {
                    Passive::StrUp => Passive::StrDown,
                    Passive::DexUp => Passive::DexDown,
                    Passive::PerUp => Passive::PerDown,
                    _ => Passive::IntDown,
                };
                match effect {
                    e if e == up => 4,
                    Passive::AllUp => 2,
                    e if e == down => -3,
                    Passive::AllDown => -2,
                    _ => 0,
                }
            })
            .sum()
    }

    /// BN adds 20 to the speed bonus, once for each effect of each item.
    pub(in crate::world) fn artifact_speed(&self) -> i32 {
        self.artifact_passives()
            .iter()
            .map(|p| match p.0 {
                Passive::SpeedUp => 20,
                Passive::SpeedDown => -20,
                _ => 0,
            })
            .sum()
    }

    /// Whether the activation of this item asks for a square.
    pub fn artifact_needs_square(&self, id: u64) -> bool {
        self.artifacts_act()
            && self
                .instance(id)
                .and_then(|i| self.map.catalog().artifact(i.kind))
                .is_some_and(|art| {
                    art.activated
                        .iter()
                        .any(|a| matches!(a, Active::Fireball | Active::Acidball))
                })
    }

    /// BN `units_sufficient`.
    pub(in crate::world::items) fn artifact_denial(&self, id: u64) -> Option<UseDenial> {
        let kind = self.instance(id)?.kind;
        let need = self.item_definition(kind)?.charges_per_use;
        (self.tool_charges(id).unwrap_or(0) < need).then_some(UseDenial::NeedsCharges(need))
    }

    /// Activate an artifact. `square` is the target of the fire and the acid;
    /// without it BN's player left the look mode, and they do nothing.
    pub(in crate::world::items) fn activate_artifact(
        &self,
        id: u64,
        square: Option<Point>,
    ) -> Option<Result<Used<'a>, UseDenial>> {
        if !self.artifacts_act() {
            return None;
        }
        let kind = self.instance(id)?.kind;
        let art = self.map.catalog().artifact(kind)?;
        if art.armor || art.activated.is_empty() {
            return None;
        }
        if let Some(denial) = self.artifact_denial(id) {
            return Some(Err(denial));
        }
        let per_use = self.item_definition(kind)?.charges_per_use;
        let mut world = self.clone();
        let charges = u64::from(world.tool_charges(id).unwrap_or(0));
        let mut rolls =
            Random(world.elapsed_moves ^ id.rotate_left(32) ^ charges.rotate_left(16) ^ ACTIVATION);
        rolls.0 = rolls.next();
        if per_use > 0 {
            world.spend_tool_charges(id, per_use);
        }
        let mut left = art.activated.clone();
        let size = left.len() as u64;
        let mut count = range(&mut rolls, 1, size);
        if count < size {
            count += range(&mut rolls, 1, size - count);
        }
        let mut moves = 0;
        for _ in 0..count {
            if left.is_empty() || world.hp == 0 {
                break;
            }
            let effect = left.swap_remove(rolls.below(left.len() as u64) as usize);
            moves += world.artifact_effect(effect, kind, square, &mut rolls);
        }
        Some(Ok(Used {
            world,
            report: UseReport {
                before: kind,
                after: kind,
                moves,
                care: None,
            },
        }))
    }

    fn artifact_tell(&mut self, note: ArtifactNote) {
        let note = crate::DoseNote::Artifact(note);
        if !self.dose_notes().contains(&note) {
            self.push_dose_note(note);
        }
    }

    fn artifact_tell_of(&mut self, item: Item, ko: &'static str, en: &'static str) {
        self.artifact_tell(ArtifactNote {
            ko,
            en,
            item: Some(item),
        });
    }

    /// Lay a field on every square that can hold it.
    fn sow_artifact_field(
        &mut self,
        squares: &[Point],
        kind: FieldKind,
        mut level: impl FnMut() -> u8,
    ) {
        if self.environment.is_none() {
            return;
        }
        for &p in squares {
            let level = level();
            if level > 0 && self.map.at(p).is_some() {
                // A square that refuses a field stays as it is.
                let _ = self.lay_field(p, kind, level);
            }
        }
    }

    /// Put a friendly artifact creature on a free square around `center`.
    fn artifact_summon(&mut self, id: &str, center: Point, rolls: &mut Random) -> bool {
        let mut free: Vec<_> = around(center, 1).filter(|&p| p != self.player).collect();
        while !free.is_empty() {
            let p = free.swap_remove(rolls.below(free.len() as u64) as usize);
            let young = Newborn {
                kind: id,
                maker: None,
                side: Side::Friendly,
                position: p,
            };
            if self.give_birth(&ARTIFACT_SUMMON, young).is_ok() {
                return true;
            }
        }
        false
    }

    fn befriend(&mut self, index: usize) {
        const MAX_CHARM_SECONDS: u64 = 24 * 3600;
        self.zombies[index].timers.friendly_until = Some(
            self.elapsed_moves
                .saturating_add(MAX_CHARM_SECONDS * SECOND),
        );
    }

    /// The monsters within `radius`, as BN `points_in_radius`.
    fn slots_within(&self, radius: u16) -> Vec<usize> {
        self.zombies
            .iter()
            .filter(|m| {
                m.hp > 0
                    && m.position
                        .x
                        .abs_diff(self.player.x)
                        .max(m.position.y.abs_diff(self.player.y))
                        <= radius
            })
            .map(|m| m.spawn_index)
            .collect()
    }

    fn drain_stamina(&mut self, keep_one_in: u32) {
        if let Some(stamina) = self.survivor.map(|s| s.stamina) {
            self.change_stamina(-((stamina - stamina / keep_one_in) as i32));
        }
    }

    fn charge(&mut self, hunger: i32, thirst: i32, fatigue: i32) {
        if let Some(needs) = &mut self.needs {
            needs.charge_needs(hunger, thirst, fatigue);
        }
    }

    fn artifact_morale(&mut self, kind: &'static str, bonus: i32, lasts: i32, fades: i32) {
        // A game without a mood keeps none.
        let _ = self.add_morale(&MoraleGain {
            kind,
            subject: MoraleSubject::None,
            bonus,
            max: 0,
            lasts,
            fades,
            capped: false,
        });
    }

    /// One effect of `iuse::artifact`. Returns the moves that it takes.
    fn artifact_effect(
        &mut self,
        effect: Active,
        item: Item,
        square: Option<Point>,
        rolls: &mut Random,
    ) -> u32 {
        let here = self.player;
        let now = self.elapsed_moves;
        match effect {
            Active::Storm => {
                self.artifact_tell(note("콰-앙!", "Ka-BOOM!"));
                self.noise(here, 160, now);
                for _ in 0..range(rolls, 2, 4) {
                    let (mut dx, mut dy) = (0, 0);
                    while dx == 0 && dy == 0 {
                        dx = rolls.below(3) as i32 - 1;
                        dy = rolls.below(3) as i32 - 1;
                    }
                    let mut bolt = here;
                    let mut path = Vec::new();
                    for _ in 0..range(rolls, 4, 12) {
                        let Some(next) = step(bolt, dx, dy) else {
                            break;
                        };
                        bolt = next;
                        path.push(bolt);
                        if rolls.below(4) == 0 {
                            dx = if dx == 0 {
                                rolls.below(2) as i32 * 2 - 1
                            } else {
                                0
                            };
                        }
                        if rolls.below(4) == 0 {
                            dy = if dy == 0 {
                                rolls.below(2) as i32 * 2 - 1
                            } else {
                                0
                            };
                        }
                    }
                    self.sow_artifact_field(&path, FieldKind::Electricity, || {
                        2 + rolls.below(2) as u8
                    });
                }
            }
            Active::Fireball => {
                if let Some(at) = square {
                    self.fire_blast(at, 180., 0.5, now);
                }
            }
            Active::Acidball => {
                if let Some(at) = square {
                    let squares: Vec<_> = around(at, 1).collect();
                    self.sow_artifact_field(&squares, FieldKind::Acid, || 2 + rolls.below(2) as u8);
                }
            }
            Active::Adrenaline => {
                self.artifact_tell(note(
                    "전신에서 힘이 솟구칩니다!",
                    "You're filled with a roaring energy!",
                ));
                self.apply_timed("adrenaline", range(rolls, 120, 180) as u32, 1);
            }
            Active::Map => {
                let all = TerrainTarget {
                    name: String::new(),
                    matching: OterMatch::Contains,
                };
                if self.reveal_terrain(self.atlas_position(), 20, &[all]) {
                    self.artifact_tell(note(
                        "주변 지형이 한눈에 들어옵니다...",
                        "You have a vision of the surrounding area…",
                    ));
                    return MOVES_PER_TURN;
                }
            }
            Active::Blood => {
                let squares: Vec<_> = around(here, 4).collect();
                self.artifact_tell(note(
                    "벽과 땅에서 피가 배어나옵니다.",
                    "Blood soaks out of the ground and walls.",
                ));
                self.sow_artifact_field(&squares, FieldKind::Blood, || {
                    u8::from(rolls.below(4) != 0) * 3
                });
            }
            Active::Fatigue => {
                self.artifact_tell(note(
                    "공간의 막이 부패하는 것 같아보입니다.",
                    "The fabric of space seems to decay.",
                ));
                let (dx, dy) = (rolls.below(7) as i32 - 3, rolls.below(7) as i32 - 3);
                if let Some(at) = step(here, dx, dy) {
                    self.sow_artifact_field(&[at], FieldKind::Fatigue, || 1 + rolls.below(2) as u8);
                }
            }
            Active::Pulse => {
                self.artifact_tell(note("땅이 흔들립니다!", "The earth shakes!"));
                self.noise(here, 80, now);
                let squares: Vec<_> = around(here, 2).collect();
                self.shake(&squares, 40, rolls);
            }
            Active::Heal => {
                self.artifact_tell(note("상처가 낫는 것이 느껴집니다.", "You feel healed."));
                if self.injuries.is_some() {
                    self.heal_parts(2, false);
                }
            }
            Active::Confused => {
                if self.advanced_tactics_enabled() {
                    for slot in self.slots_within(8) {
                        let until = now + range(rolls, 5, 15) * SECOND;
                        if let Some(index) = self.monster_index(slot) {
                            let actor = &mut self.zombies[index];
                            if !actor
                                .definition
                                .is_some_and(|d| d.flags.contains("STUN_IMMUNE"))
                            {
                                actor.timers.stunned_until = actor.timers.stunned_until.max(until);
                            }
                        }
                    }
                }
            }
            Active::Entrance => {
                if self.in_wave(gates::SM_SPELL_BODY) {
                    for slot in self.slots_within(8) {
                        if let Some(index) = self.monster_index(slot) {
                            let actor = &self.zombies[index];
                            let eligible = actor.timers.friendly_until.is_none()
                                && !actor.bn_friendly()
                                && !actor.tamed_by_feeding()
                                && actor.summon.is_none()
                                && actor.mission_pet.is_none()
                                && actor.hallucination.is_none()
                                && !actor.has_monster_flag("ELECTRONIC")
                                && actor
                                    .native
                                    .as_ref()
                                    .and_then(|m| m.temporary_friendship)
                                    .is_none()
                                && actor.offspring.and_then(|o| o.truce()).is_none();
                            if eligible && rolls.below(601) > u64::from(actor.hp) {
                                self.befriend(index);
                            }
                        }
                    }
                }
            }
            Active::Bugs => {
                let (bug, count, ko, en) = match range(rolls, 1, 10) {
                    1..=4 => (
                        None,
                        0,
                        "파리가 주위를 날아다닙니다.",
                        "Flies buzz around you.",
                    ),
                    5..=7 => (
                        Some("mon_fly"),
                        range(rolls, 2, 4),
                        "거대 파리 떼가 나타났습니다!",
                        "Giant flies appear!",
                    ),
                    8..=9 => (
                        Some("mon_bee"),
                        range(rolls, 1, 3),
                        "거대한 벌들이 나타났습니다!",
                        "Giant bees appear!",
                    ),
                    _ => (
                        Some("mon_wasp"),
                        range(rolls, 1, 2),
                        "거대한 말벌들이 나타났습니다!",
                        "Giant wasps appear!",
                    ),
                };
                self.artifact_tell(note(ko, en));
                if let Some(bug) = bug {
                    for _ in 0..count {
                        self.artifact_summon(bug, here, rolls);
                    }
                }
            }
            Active::Teleport => self.field_teleport(rolls, now / SECOND),
            Active::Light => {
                self.artifact_tell_of(item, "{}: 환하게 빛납니다!", "The {} glows brightly!");
                // A game without timed events stays dark.
                let _ = self.schedule_event(timed_events::TimedEventKind::ArtifactLight, 180);
            }
            Active::Growth => self.grow_plants(here, "mon_triffid", false, rolls),
            Active::Hurtall => {
                let slots: Vec<_> = self.zombies.iter().map(|m| m.spawn_index).collect();
                for slot in slots {
                    let damage = rolls.below(6) as u32;
                    if let Some(index) = self.monster_index(slot) {
                        if damage > 0 && self.zombies[index].hp > 0 {
                            self.apply_monster_hit(index, damage, KillCredit::Other);
                        }
                    }
                }
            }
            Active::Fun => {
                self.artifact_tell(note(
                    "압도적인 행복감으로 충만해집니다!",
                    "You're filled with euphoria!",
                ));
                let bonus = range(rolls, 20, 50) as i32;
                self.artifact_morale("morale_feeling_good", bonus, 300, 5);
            }
            Active::Radiation => {
                self.artifact_tell(note(
                    "지독한 가스가 방출됩니다!",
                    "Horrible gases are emitted!",
                ));
                let squares: Vec<_> = around(here, 1).collect();
                self.sow_artifact_field(&squares, FieldKind::NuclearGas, || {
                    2 + rolls.below(2) as u8
                });
            }
            Active::Pain => {
                self.artifact_tell(note("고통에 짓눌립니다!", "You're wracked with pain!"));
                self.add_pain(range(rolls, 5, 15) as u16);
            }
            Active::Mutate => {
                if rolls.below(3) != 0 {
                    self.mutate_by_spell(Some("ANY"), None, false);
                }
            }
            Active::Paralyze => {
                self.artifact_tell(note("마비되었습니다!", "You're paralyzed!"));
                return range(rolls, 50, 200) as u32;
            }
            Active::Firestorm => {
                self.artifact_tell(note(
                    "당신 주변에 불타는 비가 내리기 시작합니다!",
                    "Fire rains down around you!",
                ));
                let squares: Vec<_> = around(here, 3).collect();
                self.sow_artifact_field(&squares, FieldKind::Fire, || {
                    if rolls.below(3) == 0 {
                        0
                    } else {
                        1 + (rolls.below(2) * rolls.below(2)) as u8
                    }
                });
            }
            Active::Attention => {
                self.artifact_tell(note(
                    "당신의 행동이 무언가의 주의를 끌었습니다.",
                    "You feel like your action has attracted attention.",
                ));
                self.apply_timed("attention", range(rolls, 3600, 10800) as u32, 1);
            }
            Active::Teleglow => {
                self.artifact_tell(note("기분이 기묘합니다.", "You feel unhinged."));
                self.apply_timed("teleglow", range(rolls, 1800, 7200) as u32, 1);
            }
            Active::Noise => {
                self.artifact_tell_of(
                    item,
                    "{}에서 귀가 먹먹한 굉음이 납니다.",
                    "A deafening boom comes from your {}.",
                );
                self.noise(here, 135, now);
            }
            Active::Scream => {
                self.artifact_tell_of(
                    item,
                    "{}에서 소름 끼치는 비명이 들립니다.",
                    "A disturbing scream comes from your {}.",
                );
                self.noise(here, 100, now);
                if !self.is_deaf() {
                    self.artifact_morale("morale_scream", -10, 1800, 60);
                }
            }
            Active::Dim => {
                self.artifact_tell(note("하늘이 어둠에 잠깁니다.", "The sky starts to dim."));
                let _ = self.schedule_event(timed_events::TimedEventKind::Dim, 300);
            }
            Active::Flash => {
                self.artifact_tell_of(item, "{}: 눈부시게 번쩍입니다!", "The {} flashes brightly!");
                self.flashbang(
                    here,
                    crate::Flash {
                        spares_survivor: false,
                    },
                    rolls.next(),
                    now,
                );
            }
            Active::Vomit => {
                self.artifact_tell(note(
                    "참을 수 없는 구역질이 솟구칩니다!",
                    "A wave of nausea passes through you!",
                ));
                if let Some(needs) = &mut self.needs {
                    needs.vomit();
                }
            }
            Active::Shadows => {
                let mut spawned = 0;
                for _ in 0..range(rolls, 4, 8) {
                    for _ in 0..10 {
                        let along = rolls.below(11) as i32 - 5;
                        let side = if rolls.below(2) == 0 { -5 } else { 5 };
                        let (dx, dy) = if rolls.below(2) == 0 {
                            (along, side)
                        } else {
                            (side, along)
                        };
                        let Some(at) = step(here, dx, dy) else {
                            continue;
                        };
                        let young = Newborn {
                            kind: "mon_shadow",
                            maker: None,
                            side: Side::Wild,
                            position: at,
                        };
                        if self.map.at(at).is_some()
                            && self.sees(at, here)
                            && self.give_birth(&ARTIFACT_SHADOW, young).is_ok()
                        {
                            spawned += 1;
                            break;
                        }
                    }
                }
                if spawned > 1 {
                    self.artifact_tell(note(
                        "주변에서 그림자가 빚어집니다.",
                        "Shadows form around you.",
                    ));
                } else if spawned == 1 {
                    self.artifact_tell(note(
                        "가까운 곳에서 그림자가 생겨난다.",
                        "A shadow forms nearby.",
                    ));
                }
            }
            Active::StaminaEmpty => {
                self.artifact_tell(note(
                    "몸이 젤리가 된 기분입니다.",
                    "Your body feels like jelly.",
                ));
                self.drain_stamina(range(rolls, 3, 8) as u32);
            }
            // BN leaves both without an effect.
            Active::Null | Active::Split => {}
        }
        0
    }

    /// One calendar second of the carried artifacts and the recharging relics.
    fn relic_second(&mut self, second: u64, mut rolls: Random) {
        let at = self.companion_calendar().seconds(second * SECOND);
        self.artifact_second(at, &mut rolls);
        self.recharge_artifacts(at, &mut rolls);
        self.recharge_relics(at, second, &mut rolls);
    }

    fn artifact_second(&mut self, at: u64, rolls: &mut Random) {
        let passives = self.artifact_passives();
        let mut once = BTreeSet::new();
        for (effect, id, item) in passives {
            match effect {
                Passive::Pblue => self.reduce_radiation(1),
                Passive::Radioactive => {
                    if rolls.below(4) == 0 {
                        self.expose_to_radiation(1);
                    }
                }
                Passive::Smoke => {
                    if rolls.below(10) == 0 {
                        let (dx, dy) = (rolls.below(3) as i32 - 1, rolls.below(3) as i32 - 1);
                        let level = 1 + rolls.below(3) as u8;
                        if let Some(p) = step(self.player, dx, dy) {
                            self.sow_artifact_field(&[p], FieldKind::Smoke, || level);
                        }
                    }
                }
                Passive::Fun => {
                    let bonus = (range(rolls, 1, 2) * range(rolls, 2, 3)) as i32;
                    self.artifact_morale("morale_feeling_good", bonus, 3, 0);
                }
                Passive::Hunger => {
                    if rolls.below(100) == 0 {
                        self.charge(10, 0, 0);
                    }
                }
                Passive::Thirst => {
                    if rolls.below(120) == 0 {
                        self.charge(0, 1, 0);
                    }
                }
                Passive::Evil => {
                    if rolls.below(150) == 0 {
                        self.apply_timed("evil", 1800, 1);
                        let armor = self.map.catalog().artifact(item).is_some_and(|a| a.armor);
                        if armor && !self.worn_armor_ids().any(|worn| worn == id) {
                            self.artifact_tell_of(
                                item,
                                "{}을(를) 입고 싶은 충동이 듭니다.",
                                "You have an urge to wear the {}.",
                            );
                        } else if !armor && self.weapon_instance() != Some(id) {
                            self.artifact_tell_of(
                                item,
                                "{}을(를) 쥐고 싶은 충동이 듭니다.",
                                "You have an urge to wield the {}.",
                            );
                        }
                    }
                }
                // The others count once, however many items have them.
                other => {
                    once.insert(other);
                }
            }
        }
        for effect in once {
            match effect {
                Passive::Attention => self.apply_timed("attention", 3, 1),
                Passive::Mutagenic => {
                    if rolls.below(48 * 3600) == 0 {
                        self.mutate_by_spell(Some("ANY"), None, false);
                    }
                }
                Passive::ForceTeleport if rolls.below(3600) == 0 => {
                    self.field_teleport(rolls, at);
                }
                _ => {}
            }
        }
    }

    /// BN `game::process_artifact`: a carried artifact tool looks once a
    /// minute whether it gains a charge.
    fn recharge_artifacts(&mut self, at: u64, rolls: &mut Random) {
        if at % 60 != 0 || !self.artifacts_act() {
            return;
        }
        let data = self.map.catalog();
        let tools: Vec<_> = self
            .items
            .carried_of(|kind| data.artifact(kind).is_some_and(|a| !a.armor))
            .filter_map(|(id, b)| Some((id, data.artifact(b.kind)?)))
            .collect();
        for (id, art) in tools {
            let room = self
                .tool_charges(id)
                .is_some_and(|n| n < self.tool_capacity(id));
            if !room || !self.artifact_requirement(id, art.charge_req) {
                continue;
            }
            let gains = match art.charge_type {
                ChargeType::Null => false,
                ChargeType::Time => at % 3600 == 0,
                ChargeType::Solar => at % 600 == 0 && self.in_sunlight(self.player),
                ChargeType::Pain => {
                    self.artifact_tell(note(
                        "아무 이유 없이 갑자기 날카로운 고통이 느껴집니다.",
                        "You suddenly feel sharp pain for no reason.",
                    ));
                    self.add_pain(3 * range(rolls, 1, 3) as u16);
                    true
                }
                ChargeType::Hp => {
                    self.artifact_tell(note(
                        "몸이 점점 썩어가는 것이 느껴진다.",
                        "You feel your body decaying.",
                    ));
                    if self.injuries.is_some() {
                        self.hurt_all(1);
                    }
                    true
                }
                ChargeType::Fatigue => {
                    self.artifact_tell(note(
                        "피로가 몸에 스며드는게 느껴집니다.",
                        "You feel fatigue seeping into your body.",
                    ));
                    self.charge(0, 0, 3 * range(rolls, 1, 3) as i32);
                    let drain = range(rolls, 1, 3) * range(rolls, 1, 3) * range(rolls, 2, 3);
                    self.change_stamina(-90 * drain as i32);
                    true
                }
                ChargeType::Portal => {
                    let mut used = false;
                    let squares: Vec<_> = around(self.player, 1).collect();
                    for p in squares {
                        if self.map.at(p).is_none() {
                            continue;
                        }
                        if self.field_at(p, FieldKind::Fatigue) > 0 {
                            self.clear_field(p, FieldKind::Fatigue);
                        }
                        if self.active_trap(p).is_some_and(|t| t.id == "tr_portal") {
                            self.artifact_tell(note(
                                "포탈이 무너져내립니다!",
                                "The portal collapses!",
                            ));
                            self.take_trap(p);
                            used = true;
                        }
                    }
                    used
                }
            };
            if gains
                && self
                    .tool_charges(id)
                    .is_some_and(|n| n < self.tool_capacity(id))
            {
                let charges = self.tool_charges(id).unwrap_or(0);
                self.items.isolate(id).stored_charges = Some(charges + 1);
            }
        }
    }

    /// BN `check_art_charge_req`.
    fn artifact_requirement(&self, id: u64, req: ChargeReq) -> bool {
        let armor = self
            .instance(id)
            .and_then(|i| self.map.catalog().artifact(i.kind))
            .is_some_and(|a| a.armor);
        let worn = self.worn_armor_ids().any(|worn| worn == id);
        let equipped = worn || self.weapon_instance() == Some(id) && !armor;
        match req {
            ChargeReq::Null => true,
            ChargeReq::Equip => equipped,
            ChargeReq::Skin => equipped && self.against_skin(id),
            ChargeReq::Sleep => self.asleep(),
            ChargeReq::Rad => self.in_radiation(Some(self.player), true),
            ChargeReq::Wet => self.soaked(Some(self.player), true),
            ChargeReq::Sky => self.elevation() > 0,
        }
    }

    fn in_radiation(&self, at: Option<Point>, carried: bool) -> bool {
        at.and_then(|p| self.radiation_at(p)).unwrap_or(0) > 0
            || carried && self.exposure().is_some_and(|e| e.radiation > 0)
    }

    fn soaked(&self, at: Option<Point>, carried: bool) -> bool {
        carried && self.exposure().is_some_and(|e| e.wetness > 0)
            || self.weather().is_some_and(|w| w.rain && !w.acidic)
                && at.is_some_and(|p| self.map.outdoors(p))
    }

    /// Nothing covers the item from the skin: BN `ACR_SKIN` and
    /// `close_to_skin`. The worn list goes from the skin outwards.
    fn against_skin(&self, id: u64) -> bool {
        let parts = |id: u64| -> Vec<CoverPart> {
            let Some(kind) = self.instance(id).map(|i| i.kind) else {
                return Vec::new();
            };
            let Some(armor) = self.armor_stats(kind) else {
                return Vec::new();
            };
            CoverPart::ALL
                .into_iter()
                .filter(|&part| self.covers_part(kind, armor, part))
                .collect()
        };
        let inner: Vec<_> = self.worn_armor_ids().take_while(|&w| w != id).collect();
        let worn = self.worn_armor_ids().any(|w| w == id);
        let covered: Vec<_> = inner.iter().flat_map(|&w| parts(w)).collect();
        if worn {
            parts(id).iter().any(|part| !covered.contains(part))
        } else {
            let hands = self.worn_armor_ids().flat_map(parts).collect::<Vec<_>>();
            [crate::Side::Left, crate::Side::Right]
                .into_iter()
                .any(|side| !hands.contains(&CoverPart::Hand(side)))
        }
    }

    /// BN `relic_funcs::process_recharge` for the tools and cells that carry a
    /// `recharge_scheme`. Plain timed cells keep their rule in `batteries.rs`.
    fn recharge_relics(&mut self, at: u64, second: u64, rolls: &mut Random) {
        let data = self.map.catalog();
        if !data.has_recharges() {
            return;
        }
        let relics: Vec<_> = self
            .items
            .batches()
            .filter(|(_, batch)| {
                !data.recharges(batch.kind).is_empty()
                    && !data
                        .definition_for_item(batch.kind)
                        .is_some_and(|d| d.self_charge.is_some() && d.battery.is_some())
            })
            .flat_map(|(first, batch)| {
                (0..batch.units()).map(move |n| (first + u64::from(n), batch.kind, batch.position))
            })
            .collect();
        for (id, kind, position) in relics {
            for rule in data.recharges(kind) {
                self.recharge_relic(id, position, rule, at, second, rolls);
            }
        }
    }

    fn recharge_relic(
        &mut self,
        id: u64,
        position: Option<Point>,
        rule: &Recharge,
        at: u64,
        second: u64,
        rolls: &mut Random,
    ) {
        let cell = self.battery(id);
        let (level, capacity) = match cell {
            Some(cell) => (cell.charges, cell.capacity),
            None => match self.tool_charges(id) {
                Some(level) => (level, self.tool_capacity(id)),
                None => return,
            },
        };
        if level >= capacity {
            return;
        }
        let carried = position.is_none();
        let mut turn = self.items.batch(id).and_then(|(_, b)| b.relic_turn);
        if carried && turn.is_none() {
            self.items.isolate(id).relic_turn = Some(0);
            turn = Some(0);
        }
        if at % rule.interval != 0 {
            return;
        }
        let place = position.unwrap_or(self.player);
        let met = match rule.req {
            RechargeReq::None => true,
            RechargeReq::Equipped => carried && self.items.equipped(id),
            RechargeReq::CloseToSkin => carried && self.items.equipped(id) && self.against_skin(id),
            RechargeReq::Sleep => carried && self.asleep(),
            RechargeReq::Rad => self.in_radiation(Some(place), carried),
            RechargeReq::Wet => self.soaked(Some(place), carried),
            RechargeReq::Sky => self.elevation() > 0,
        };
        if !met {
            return;
        }
        let amount = |rolls: &mut Random| {
            range(rolls, rule.intensity.0.into(), rule.intensity.1.into()) as i32
        };
        match rule.kind {
            RechargeType::Time => {}
            RechargeType::Solar => {
                if !self.in_sunlight(place) {
                    return;
                }
            }
            RechargeType::Pain | RechargeType::Hp | RechargeType::Fatigue if !carried => return,
            RechargeType::Pain => {
                self.artifact_tell(note(
                    "아무 이유 없이 갑자기 날카로운 고통이 느껴집니다.",
                    "You suddenly feel sharp pain for no reason.",
                ));
                let pain = amount(rolls);
                self.add_pain(pain.clamp(0, i32::from(u16::MAX)) as u16);
            }
            RechargeType::Hp => {
                self.artifact_tell(note(
                    "몸이 점점 썩어가는 것이 느껴진다.",
                    "You feel your body decaying.",
                ));
                let damage = amount(rolls);
                if self.injuries.is_some() {
                    self.hurt_all(damage);
                }
            }
            RechargeType::Fatigue => {
                self.artifact_tell(note(
                    "피로가 몸에 스며드는게 느껴집니다.",
                    "You feel fatigue seeping into your body.",
                ));
                let fatigue = amount(rolls);
                self.charge(0, 0, fatigue);
                let stamina = amount(rolls);
                self.change_stamina(stamina.saturating_mul(-100));
            }
            RechargeType::Field => {
                let Some(&field) = FieldKind::ALL.iter().find(|f| f.id() == rule.target) else {
                    return;
                };
                let eaten = around(place, 1).find(|&p| {
                    self.map.at(p).is_some() && {
                        let level = u32::from(self.field_at(p, field));
                        level > 0 && (rule.intensity.0..=rule.intensity.1).contains(&level)
                    }
                });
                let Some(p) = eaten else {
                    return;
                };
                self.clear_field(p, field);
            }
            RechargeType::Trap => {
                let squares: Vec<_> = around(place, 1)
                    .filter(|&p| {
                        self.map.at(p).is_some()
                            && self.active_trap(p).is_some_and(|t| t.id == rule.target)
                    })
                    .collect();
                if squares.is_empty() {
                    return;
                }
                for p in squares {
                    self.take_trap(p);
                }
            }
        }
        let mut multiplier = 1;
        if matches!(rule.kind, RechargeType::Time | RechargeType::Solar) {
            // As `Batch::recharge` for a cell: an item that was carried and has
            // not been processed yet gets one interval, not all of history.
            let ticks = match turn {
                Some(0) => 1,
                last => at.saturating_sub(last.unwrap_or(0)) / rule.interval,
            };
            if ticks > 0 {
                multiplier = ticks;
                if rule.kind == RechargeType::Solar {
                    multiplier /= 2;
                }
            }
            self.items.isolate(id).relic_turn = Some(at.max(second.min(1)));
        }
        let added = u64::from(rule.rate).saturating_mul(multiplier);
        let total = u64::from(level)
            .saturating_add(added)
            .min(u64::from(capacity)) as u32;
        if total != level {
            self.items.isolate(id).stored_charges = Some(total);
            if let (Some(_), true) = (&rule.message, carried) {
                if let Some(kind) = self.instance(id).map(|i| i.kind) {
                    self.artifact_tell_of(kind, "{}이(가) 충전됩니다.", "Your {} recharges.");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;

    /// Checks: a `trap` recharge scheme consumes an adjacent matching trap and
    /// adds charges, while leaving non-matching squares untouched.
    /// Why: verifies `RechargeType::Trap` parity with `src/relic.cpp:450-462`.
    /// How: place a `tr_bubblewrap` beside the survivor and invoke
    /// `recharge_relic` directly.
    #[test]
    fn trap_recharge_eats_adjacent_trap() {
        let data = Catalog::from_json(
            &serde_json::to_string(&json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"trap","id":"tr_bubblewrap","name":"bubble wrap","symbol":"=","color":"light_cyan",
                    "visibility":0,"avoidance":0,"difficulty":0,"action":"none"},
                {"type":"TOOL","id":"t_trap","name":"trap eater","symbol":"*","max_charges":10,"initial_charges":0,
                    "relic_data":{"recharge_scheme":[{"type":"trap","req":"none","interval":"60 s","rate":2,"trap":"tr_bubblewrap"}]}}
            ]))
            .unwrap(),
        )
        .unwrap();
        let map: MapSpec = serde_json::from_value(json!({
            "rows": ["...", "...", "..."],
            "fill_ter": "t_floor",
            "terrain": {".": "t_floor"}
        }))
        .unwrap();
        let mut w = World::new(map.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_traps(42).unwrap();
        let kind = data.item_kind("t_trap").unwrap();
        let id = w.give_starting_item(kind).unwrap();
        let trap_pos = Point { x: 1, y: 0 };
        w.put_trap(trap_pos, "tr_bubblewrap");
        let rule = data.recharges(kind)[0].clone();
        let mut rolls = Random(42);
        w.recharge_relic(id, None, &rule, 60, 60, &mut rolls);
        assert_eq!(w.tool_charges(id), Some(2));
        assert!(w.active_trap(trap_pos).is_none());
    }
}
