//! A trap belongs to a map square. Terrain supplies built-in traps dynamically.
//! The survivor remembers discoveries on each floor and owns a separate RNG.
mod anomalies;
mod deployment;
mod effects;
#[cfg(feature = "lua")]
mod scripted;
mod temple;
pub(in crate::world) use temple::temple_rock;
mod utilities;
pub use deployment::{TrapBlock, TrapChoice};
mod save;
mod wheels;
pub(super) use anomalies::{Reshaped, SHADOW, SHADOW_SNAKE};
pub use wheels::WheelHit;
#[cfg(test)]
mod tests;

use super::settlement::{index, point};
use crate::{random::Random, Direction, Map, Point, Trap, World, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrapOutcome {
    Spotted,
    Avoided,
    Triggered,
    Disarmed,
    Failed,
    Misfire,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrapEvent {
    /// Omitted by older saves and by events on the survivor's own floor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    /// The survivor can be pulled away while spending the disarm turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attempted_from: Option<Point>,
    pub position: Point,
    pub id: String,
    pub outcome: TrapOutcome,
    pub monster: Option<String>,
    pub recovered: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<TrapEffect>,
}

/// Triggers are localized by the view. The original script's transient log
/// must not be the only way to distinguish an empty grid from a lethal hit.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum TrapEffect {
    Teleported,
    Anchored,
    NoLanding,
    Released,
    NoRoom,
    Shock,
    NoPower,
    Spray { acid: bool, charges: u16 },
    Flooding,
    RockShift,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Area {
    layout: u64,
    // Use sorted sequences so the decoder can reject duplicate positions.
    known: Vec<(u32, String)>,
    removed: Vec<u32>,
    // A mechanical shotgun can leave one barrel armed. Store its original
    // map key and successor id, including after the second shot is spent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    replaced: Vec<(u32, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    installed: Vec<deployment::Installation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    defenders: Vec<(usize, Point, u64)>,
    /// Firewood and practice-target markers placed by special constructions.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    markers: BTreeMap<u32, String>,
    #[serde(skip)]
    placed: BTreeMap<u32, String>,
}

impl Area {
    fn active<'a>(&self, map: &Map<'a>, p: Point) -> Option<&'a Trap> {
        let cell = map.at(p)?;
        let key = index(map, p);
        let id = cell.terrain.trap.as_deref().or_else(|| {
            if let Some(marker) = self.markers.get(&key) {
                return Some(marker.as_str());
            }
            if self.removed.binary_search(&key).is_ok() {
                return None;
            }
            self.placed.get(&key).map(String::as_str)
        })?;
        map.catalog().trap(id)
    }

    /// A plank suppresses a pit until it is lifted. Only the exact trap
    /// underneath can survive in memory without being active on the square.
    fn remembered<'a>(&self, map: &Map<'a>, p: Point, id: &str) -> Option<&'a Trap> {
        let trap = self
            .active(map, p)
            .filter(|trap| trap.id == id)
            .or_else(|| {
                let terrain = map.at(p)?.terrain;
                if terrain.site.examine.as_deref() != Some("pit_covered") {
                    return None;
                }
                let open = map
                    .catalog()
                    .terrain(terrain.id.strip_suffix("_covered")?)?;
                map.catalog().trap(open.trap.as_deref()?)
            })?;
        (trap.id == id && !trap.always_invisible).then_some(trap)
    }

    fn knows(&self, key: u32, trap: &Trap) -> bool {
        self.known
            .binary_search_by_key(&key, |t| t.0)
            .is_ok_and(|i| self.known[i].1 == trap.id)
    }

    /// Obvious traps need current sight. Others need a prior discovery of
    /// this exact trap, even if the square is in another visible area.
    fn known_at<'a>(
        &self,
        map: &Map<'a>,
        p: Point,
        visible: impl FnOnce() -> bool,
    ) -> Option<&'a Trap> {
        let trap = self.active(map, p)?;
        (!trap.always_invisible
            && (self.knows(index(map, p), trap) || trap.visibility < 0 && visible()))
        .then_some(trap)
    }

    fn remember(&mut self, key: u32, trap: &Trap) {
        if trap.always_invisible {
            return;
        }
        match self.known.binary_search_by_key(&key, |t| t.0) {
            Ok(i) => self.known[i].1.clone_from(&trap.id),
            Err(i) => self.known.insert(i, (key, trap.id.clone())),
        }
    }

    fn remove(&mut self, key: u32) {
        if self.placed.contains_key(&key) {
            if let Err(i) = self.removed.binary_search(&key) {
                self.removed.insert(i, key);
            }
            if let Ok(i) = self.known.binary_search_by_key(&key, |t| t.0) {
                self.known.remove(i);
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    rules: u64,
    rolls: Random,
    #[serde(with = "crate::world::arc_map")]
    areas: BTreeMap<String, std::sync::Arc<Area>>,
    last: Option<TrapEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wheels: Option<wheels::WheelState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    utilities: Option<utilities::Effects>,
    /// All traps newly spotted during the most recent `search_traps` scan (#388).
    #[serde(skip)]
    spotted: Vec<TrapEvent>,
    // Derived once from the same recipe catalog used for this campaign.
    #[serde(skip)]
    shovels: Option<std::sync::Arc<std::collections::BTreeSet<crate::Item>>>,
    #[serde(skip)]
    preview: bool,
}

impl State {
    #[cfg(test)]
    pub(super) fn area_ptr(&self, zone: &str) -> usize {
        std::sync::Arc::as_ptr(&self.areas[zone]) as usize
    }
    #[cfg(test)]
    pub(super) fn is_preview(&self) -> bool {
        self.preview
    }
    pub(super) fn preview(&mut self) {
        self.preview = true;
    }
    pub(super) fn clear(&mut self) {
        self.last = None;
        self.spotted.clear();
        if let Some(w) = &mut self.wheels {
            w.last = None;
        }
    }
}

/// The trap that BN puts on a construction without another one.
pub(super) const MARKER: &str = "tr_unfinished_construction";

fn removable(t: &Trap) -> bool {
    t.difficulty < 99
        && (effects::active(t) || t.avoidance == 0 && t.difficulty == 0 || t.action == "none")
}

impl<'a> World<'a> {
    /// Use the same survivor armor, wound and explosion machinery as combat.
    pub fn enable_traps(&mut self, seed: u64) -> Result<()> {
        self.prepare_traps(seed)?;
        self.search_traps();
        Ok(())
    }

    /// A start with intermediate floors waits for finish_start_observation
    /// before spending detection rolls or awarding practice.
    pub fn prepare_traps(&mut self, seed: u64) -> Result<()> {
        ensure!(
            self.traps.is_none() && self.ranged_enabled() && self.elapsed_moves == 0 && self.hp > 0,
            "traps require a new ranged combat world"
        );
        let rules = save::rules(self.map.catalog(), seed)?;
        self.traps = Some(State {
            rules,
            rolls: Random(seed ^ 0x7472_6170_735f_7274),
            // Import can preload adjacent floors before the initial survey.
            // Remember all layouts without spotting hazards on other floors.
            areas: self
                .visited_zones()
                .map(|id| {
                    (
                        id.to_owned(),
                        std::sync::Arc::new(Area::new(self.zone_map(id).expect("visited floor"))),
                    )
                })
                .collect(),
            last: None,
            wheels: None,
            utilities: None,
            spotted: Vec::new(),
            shovels: None,
            preview: false,
        });
        self.settle_imported_traps();
        Ok(())
    }

    /// The traps that an import knew from BN. A trap that is no longer on
    /// its square, or is another one, is not known.
    pub(super) fn settle_imported_traps(&mut self) {
        if self.traps.is_none() {
            return;
        }
        let found = self
            .take_imported_traps()
            .into_iter()
            .filter_map(|(zone, p, id)| {
                let map = self.zone_map(&zone)?;
                let area = self.traps.as_ref()?.areas.get(&zone)?;
                let trap = area.remembered(map, p, &id)?;
                (trap.visibility >= 0).then(|| (zone, index(map, p), trap))
            })
            .collect::<Vec<_>>();
        for (zone, key, trap) in found {
            if let Some(area) = self.traps.as_mut().and_then(|s| s.areas.get_mut(&zone)) {
                std::sync::Arc::make_mut(area).remember(key, trap);
            }
        }
    }

    pub fn traps_enabled(&self) -> bool {
        self.traps.is_some()
    }
    /// Bind trap-aware checkpoints to the catalog without changing older map hashes.
    pub fn trap_rules_hash(&self) -> Option<u64> {
        self.traps.as_ref().map(|state| state.rules)
    }

    pub fn trap_event(&self) -> Option<&TrapEvent> {
        self.traps.as_ref()?.last.as_ref()
    }

    /// All traps spotted during the latest `search_traps` scan (#388).
    pub fn spotted_traps(&self) -> &[TrapEvent] {
        self.traps.as_ref().map_or(&[], |s| &s.spotted)
    }

    pub(super) fn trap_comfort_at(&self, at: Point) -> Option<i16> {
        Some(self.trap_area()?.active(&self.map, at)?.comfort)
    }

    /// Place a firewood or practice-target marker on an empty trap tile.
    pub(in crate::world) fn mark_trap(&mut self, p: Point, trap_id: &str) -> Result<()> {
        ensure!(
            self.in_wave(super::gates::ITEMS_CONSTRUCTION_SPECIAL),
            "construction markers require items-construction-special rules"
        );
        ensure!(
            matches!(trap_id, "tr_firewood_source" | "tr_practice_target"),
            "unsupported construction marker {trap_id}"
        );
        ensure!(self.traps_enabled(), "traps disabled");
        ensure!(self.map.at(p).is_some(), "marker outside map");
        ensure!(
            self.traps_on(p).next().is_none(),
            "trap already on this tile"
        );
        let trap = self
            .map
            .catalog()
            .trap(trap_id)
            .with_context(|| format!("unknown trap {trap_id}"))?;
        let key = index(&self.map, p);
        let area = self.trap_area_mut();
        area.markers.insert(key, trap.id.clone());
        area.remember(key, trap);
        Ok(())
    }

    /// A portal or goo pit that a resonance cascade leaves. Nobody has seen
    /// it, and a square with a trap keeps it.
    pub(in crate::world) fn lay_anomaly(&mut self, p: Point, id: &str) {
        let known = self.map.catalog().trap(id).is_some();
        if !known || !self.traps_enabled() || self.traps_on(p).next().is_some() {
            return;
        }
        let key = index(&self.map, p);
        self.trap_area_mut().markers.insert(key, id.into());
    }

    fn trap_area(&self) -> Option<&Area> {
        self.traps
            .as_ref()?
            .areas
            .get(self.active_zone())
            .map(std::sync::Arc::as_ref)
    }
    fn trap_area_mut(&mut self) -> &mut Area {
        self.bump_topology_epoch();
        let id = self.zones.active.as_deref().unwrap_or("valley");
        std::sync::Arc::make_mut(
            self.traps
                .as_mut()
                .expect("enabled")
                .areas
                .get_mut(id)
                .expect("loaded floor"),
        )
    }

    /// An artifact or a relic eats the trap.
    pub(in crate::world) fn take_trap(&mut self, p: Point) {
        let key = index(&self.map, p);
        self.trap_area_mut().remove(key);
    }

    #[cfg(test)]
    pub(in crate::world) fn put_trap(&mut self, p: Point, trap_id: &str) {
        let trap = self.map.catalog().trap(trap_id).unwrap();
        let key = index(&self.map, p);
        let area = self.trap_area_mut();
        area.placed.insert(key, trap.id.clone());
        area.remember(key, trap);
    }

    /// A report can install a camp on a previously explored floor. Keep
    /// existing removals and player deployments when adding its fixtures.
    pub(super) fn update_factory_traps(&mut self, zone: &str) {
        if !self.traps_enabled() {
            return;
        }
        let fresh = Area::new(self.zone_map(zone).expect("visited factory"));
        if let Some(current) = self.traps.as_mut().and_then(|s| s.areas.get_mut(zone)) {
            let current = std::sync::Arc::make_mut(current);
            current.layout = fresh.layout;
            for (key, id) in fresh.placed {
                current.placed.entry(key).or_insert(id);
            }
        }
    }

    /// Removing a trap for construction does not award disarm loot or practice.
    pub(super) fn clear_mission_trap(&mut self, p: Point) {
        if self.traps_enabled() {
            let key = index(&self.map, p);
            self.trap_area_mut().remove(key);
        }
    }

    pub(in crate::world) fn register_bare_traps(&mut self, id: &str, map: &Map<'_>) {
        if let Some(state) = &mut self.traps {
            state
                .areas
                .entry(id.to_owned())
                .or_insert_with(|| std::sync::Arc::new(Area::new(map)));
        }
    }

    /// Whether nobody has found, sprung or set a trap in this zone.
    pub(in crate::world) fn traps_untouched(&self, id: &str) -> bool {
        let area = self.traps.as_ref().and_then(|t| t.areas.get(id));
        area.map_or(true, |a| {
            a.known.is_empty()
                && a.removed.is_empty()
                && a.replaced.is_empty()
                && a.installed.is_empty()
                && a.defenders.is_empty()
                && a.markers.is_empty()
        })
    }

    pub(in crate::world) fn forget_traps(&mut self, id: &str) {
        if let Some(state) = &mut self.traps {
            state.areas.remove(id);
        }
    }

    pub(super) fn enter_traps(&mut self) {
        let Some(state) = &mut self.traps else { return };
        let id = self.zones.active.as_deref().unwrap_or("valley");
        state
            .areas
            .entry(id.into())
            .or_insert_with(|| std::sync::Arc::new(Area::new(&self.map)));
    }

    /// Only present what the player has discovered on this floor.
    pub fn known_trap(&self, p: Point) -> Option<&'a Trap> {
        self.trap_area()?.known_at(&self.map, p, || self.can_see(p))
    }

    /// Same check as [`Self::known_trap`], reusing a precomputed [`super::senses::SightPass`].
    pub(in crate::world) fn known_trap_with(
        &self,
        pass: &super::senses::SightPass,
        p: Point,
    ) -> Option<&'a Trap> {
        self.trap_area()?
            .known_at(&self.map, p, || self.can_see_with(pass, p))
    }

    /// For visible squares only. Resolve the area once, without searching
    /// for hidden traps or spending a detection roll.
    pub(in crate::world) fn parked_trap_pass<'w>(
        &'w self,
        id: &str,
        map: &'w Map<'a>,
    ) -> Option<impl Fn(Point) -> Option<&'a Trap> + 'w> {
        let area = self.traps.as_ref()?.areas.get(id)?;
        Some(move |p| area.known_at(map, p, || true))
    }

    pub fn known_traps(&self) -> impl Iterator<Item = (Point, &'a Trap)> + '_ {
        self.trap_area().into_iter().flat_map(|area| {
            area.known.iter().filter_map(|(key, id)| {
                let p = point(&self.map, *key);
                let trap = area.active(&self.map, p)?;
                (trap.id == *id).then_some((p, trap))
            })
        })
    }

    /// A forced landing must not conceal an active trap, even on an
    /// unseen floor. Include both deployed traps and native terrain.
    pub(super) fn unsafe_stair_trap(&self, id: &str, map: &Map<'_>, p: Point) -> bool {
        let trap = if let Some(area) = self.traps.as_ref().and_then(|s| s.areas.get(id)) {
            area.active(map, p)
        } else {
            map.at(p)
                .and_then(|c| c.terrain.trap.as_deref())
                .or_else(|| {
                    map.initial_traps()
                        .iter()
                        .find(|t| t.position == p)
                        .map(|t| t.id)
                })
                .and_then(|id| map.catalog().trap(id))
        };
        trap.is_some_and(|t| !t.benign && t.action != "none")
    }

    /// BN get_pf_special_from_tile sets PF_TRAP when the tile's own trap
    /// or its terrain trap is not benign. Removed and hidden traps count
    /// as BN's map sees them.
    pub(super) fn hostile_trap(&self, p: Point) -> bool {
        self.traps_on(p).any(|t| !t.benign)
    }

    /// Every trap on a square, hidden and benign ones too, also while the
    /// trap rules are off.
    pub(super) fn traps_on(&self, p: Point) -> impl Iterator<Item = &Trap> {
        self.traps_at(self.trap_area(), &self.map, p)
    }

    /// Whether anything of the kind lies on a square of any visited area.
    pub(super) fn trap_lies(&self, zone: &str, map: &Map<'_>, p: Point) -> bool {
        let area = self.traps.as_ref().and_then(|s| s.areas.get(zone));
        let mut traps = self.traps_at(area.map(std::sync::Arc::as_ref), map, p);
        traps.next().is_some()
    }

    fn traps_at<'s>(
        &'s self,
        area: Option<&'s Area>,
        map: &'s Map<'_>,
        p: Point,
    ) -> impl Iterator<Item = &'s Trap> {
        let cell = map.at(p);
        let placed = if let Some(area) = area {
            let key = index(map, p);
            area.markers.get(&key).map(String::as_str).or_else(|| {
                area.removed
                    .binary_search(&key)
                    .is_err()
                    .then(|| area.placed.get(&key).map(String::as_str))
                    .flatten()
            })
        } else {
            map.initial_traps()
                .iter()
                .find(|t| t.position == p)
                .map(|t| t.id)
        };
        let terrain = cell.and_then(|c| c.terrain.trap.as_deref());
        terrain
            .into_iter()
            .chain(placed.filter(|_| cell.is_some()))
            .filter_map(|id| self.map.catalog().trap(id))
    }

    pub fn dangerous_trap(&self, p: Point) -> bool {
        self.known_trap(p)
            .is_some_and(|t| !t.benign && t.action != "none")
    }

    /// Same check as [`Self::dangerous_trap`], reusing a precomputed [`super::senses::SightPass`].
    pub(in crate::world) fn dangerous_trap_with(
        &self,
        pass: &super::senses::SightPass,
        p: Point,
    ) -> bool {
        self.known_trap_with(pass, p)
            .is_some_and(|t| !t.benign && t.action != "none")
    }

    /// Whether a walk has to keep off a known trap here. None goes off under
    /// somebody in a vehicle.
    pub fn trap_on_the_way(&self, p: Point) -> bool {
        self.dangerous_trap(p)
            && !(self.in_wave(super::gates::VEH_ACCESS_DOORS)
                && !self.is_riding()
                && self.vehicle_mount_flag(p, "BOARDABLE"))
    }

    pub fn trap_alert(&self) -> bool {
        self.trap_event().is_some_and(|event| {
            event.outcome != TrapOutcome::Disarmed
                && self
                    .map
                    .catalog()
                    .trap(&event.id)
                    .is_some_and(|t| !t.benign && t.action != "none")
        })
    }

    fn roll_trap(&mut self, lo: u32, hi: u32) -> u32 {
        if lo >= hi {
            return lo;
        }
        lo + self
            .traps
            .as_mut()
            .expect("enabled")
            .rolls
            .below(u64::from(hi - lo) + 1) as u32
    }

    fn trap_dice(&mut self, n: u32, sides: u32) -> u32 {
        if sides == 0 {
            return 0;
        }
        (0..n).map(|_| self.roll_trap(1, sides)).sum()
    }

    fn trap_note(
        &mut self,
        position: Point,
        trap: &Trap,
        outcome: TrapOutcome,
        monster: Option<String>,
        recovered: u16,
        effect: Option<TrapEffect>,
    ) {
        // A disarming attempt can meet such a trap under a construction.
        if trap.always_invisible {
            return;
        }
        let state = self.traps.as_mut().expect("enabled");
        if (outcome == TrapOutcome::Spotted || monster.is_some())
            && state
                .last
                .as_ref()
                .is_some_and(|e| e.outcome != TrapOutcome::Spotted)
        {
            return;
        }
        let event = TrapEvent {
            zone: None,
            attempted_from: None,
            position,
            id: trap.id.clone(),
            outcome,
            monster,
            recovered,
            effect,
        };
        if outcome == TrapOutcome::Spotted {
            state.spotted.push(event.clone());
        }
        state.last = Some(event);
    }

    /// character_funcs::search_surroundings and trap::detect_trap scan
    /// nearby visible squares after moving or waiting, excluding the feet.
    pub(super) fn search_traps(&mut self) {
        if !self.traps.as_ref().is_some_and(|s| !s.preview) {
            return;
        }
        self.traps.as_mut().expect("enabled").spotted.clear();
        if self.hp == 0 || self.boarded_vehicle().is_some() {
            return;
        }
        let mut pass = None;
        let candidates = super::senses::square(&self.map, self.player, 5)
            .filter_map(|p| {
                if p == self.player {
                    return None;
                }
                let area = self.trap_area()?;
                let trap = area.active(&self.map, p)?;
                if trap.always_invisible || area.knows(index(&self.map, p), trap) {
                    return None;
                }
                let pass = pass.get_or_insert_with(|| self.sight_pass());
                self.can_see_with(pass, p).then_some((p, trap))
            })
            .collect::<Vec<_>>();
        for (p, trap) in candidates {
            let mut score = i32::from(self.perception()) + 2 * i32::from(self.skill("traps"))
                - i32::from(self.distance_to(self.player, p))
                - self.eye_trap_penalty();
            if trap.visibility >= 0 {
                score += self.roll_trap(0, 8) as i32 - 4;
                if self.sleep_rules()
                    && self.native_modifier_active_at(
                        "lack_sleep",
                        self.elapsed_moves / u64::from(crate::MOVES_PER_TURN),
                    )
                {
                    score -= self.roll_trap(1, 5) as i32;
                }
                if score <= trap.visibility {
                    continue;
                }
            }
            let key = index(&self.map, p);
            self.trap_area_mut().remember(key, trap);
            if trap.visibility > 0 {
                self.practice("traps", trap.visibility as u32, 10);
            }
            // BN tells nothing about the air around a deck or a roof.
            let air = trap.action == "ledge" && self.in_wave(super::gates::VEH_DECKS);
            if !trap.benign && trap.action != "none" && !air {
                self.trap_note(p, trap, TrapOutcome::Spotted, None, 0, None);
            }
        }
    }

    pub(super) fn on_player_trap(&mut self) {
        // BN's movement-only field pass handles slipping. Web contact
        // occurs after traps, on the square where the survivor ended up.
        if let Some(i) = self
            .ridden_index()
            .filter(|_| self.mounted_travel_enabled())
        {
            // game::place_player puts the mount on the trap. A telepad
            // can move the animal away, in which case the rider stays here.
            self.resolve_monster_trap(i, self.elapsed_moves);
            if self
                .ridden_animal()
                .is_some_and(|m| m.position != self.player)
            {
                self.release_mount();
            }
        } else {
            self.resolve_player_trap();
        }
        if self.hp > 0 {
            self.enter_player_web();
        }
    }

    fn resolve_player_trap(&mut self) {
        if !self.traps.as_ref().is_some_and(|s| !s.preview) || self.in_vehicle() {
            return;
        }
        let p = self.player;
        let Some(trap) = self.trap_area().and_then(|area| area.active(&self.map, p)) else {
            return;
        };
        if trap.benign || !self.trap_active(trap) || temple::from_temple(trap) && self.is_riding() {
            return;
        }
        let dex = self.survivor.map_or(8, |s| s.dexterity);
        let sides = u32::from(dex) + 3 * u32::from(self.skill("dodge")) / 2;
        let known = self.known_trap(p).is_some();
        if self.trap_dice(3, sides) >= self.trap_dice(if known { 3 } else { 6 }, trap.avoidance) {
            if known {
                self.trap_note(p, trap, TrapOutcome::Avoided, None, 0, None);
            }
            return;
        }
        self.trigger_trap(p, trap, None, false, self.elapsed_moves);
    }

    pub(super) fn on_monster_trap(&mut self, i: usize, now: u64) {
        let slot = self.zombies[i].spawn_index;
        self.resolve_monster_trap(i, now);
        // A blast can remove the victim or shift its index. Apply contact
        // only to the original actor, including after a successful teleport.
        if let Ok(index) = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
            self.drop_monster_trail(index, now);
        }
        if self.web_fields_enabled() {
            if let Ok(index) = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
                self.enter_monster_web(index);
            }
        }
    }

    fn resolve_monster_trap(&mut self, i: usize, now: u64) {
        if !self.traps.as_ref().is_some_and(|s| !s.preview) {
            return;
        }
        let actor = &self.zombies[i];
        let p = actor.position;
        let Some(trap) = self.trap_area().and_then(|area| area.active(&self.map, p)) else {
            return;
        };
        if !self.trap_active(trap) || temple::from_temple(trap) {
            return;
        }
        let def = actor
            .definition
            .or_else(|| self.monster_definition(actor.kind));
        if def.is_some_and(|m| {
            m.flags.contains("FLIES")
                || m.flags.contains("DIGS")
                || m.combat.size_penalty == 30
                    && !matches!(trap.action.as_str(), "blade" | "boobytrap" | "lava")
        }) {
            return;
        }
        let dodge = def.map_or(1, |m| {
            (actor.trained_dodge(m.combat.dodge) as u32).saturating_add(1)
        });
        if self.trap_dice(3, dodge) < self.trap_dice(3, trap.avoidance) {
            self.trigger_trap(p, trap, Some(i), false, now);
        }
    }

    pub fn can_disarm_trap(&self, p: Point) -> bool {
        self.hp > 0
            && self.boarded_vehicle().is_none()
            && self.can_see(p)
            && (self.player.x.abs_diff(p.x).max(self.player.y.abs_diff(p.y)) == 1
                || self.trap_deployment_enabled() && p == self.player)
            && self.map.at(p).is_some_and(|c| c.terrain.trap.is_none())
            && self.known_trap(p).is_some_and(|t| self.trap_removable(t))
            && self.npc_at(p).is_none()
            && self.vehicle_at(p).is_none()
            && !self.zombies.iter().any(|m| m.position == p)
            // Its materials would be lost. Take the construction down instead.
            && self.build_site(p).is_none()
    }

    /// map::disarm_trap distinguishes a near miss from setting off the trap.
    /// Roll on a trial state so failed validation cannot mint partial rewards.
    pub fn disarm_trap(&mut self, p: Point) -> Result<TrapOutcome> {
        ensure!(self.can_disarm_trap(p), "no removable visible trap");
        let trap = self.known_trap(p).context("unknown trap")?;
        self.disarm_at(None, p, trap)
    }

    /// A disarm can remove only this square. A misfire must also be able to
    /// resolve against the survivor's real position on the other map.
    fn edge_disarm_supported(&self, trap: &Trap) -> bool {
        trap.trap_radius == 0
            && self.trap_removable(trap)
            && (trap.difficulty == 0
                || matches!(
                    trap.action.as_str(),
                    "none"
                        | "bubble"
                        | "glass"
                        | "cot"
                        | "beartrap"
                        | "board"
                        | "caltrops"
                        | "caltrops_glass"
                        | "tripwire"
                        | "crossbow"
                        | "shotgun"
                        | "blade"
                        | "dissector"
                )
                || trap.action == "spell" && effects::single_square_spell(self, trap))
    }

    fn edge_disarm(&self, dir: Direction) -> Option<(String, Point, &'a Trap)> {
        if !self.in_wave(super::gates::B_SCENARIO_NEIGHBORS)
            || self.hp == 0
            || self.is_riding()
            || self.boarded_vehicle().is_some()
            || self.mutation_powered("SHELL2")
            || self.bionic_active("bio_blindfold")
            || self.blinded()
            || self.peeked().is_some()
            || self.peeked_edge().is_some()
        {
            return None;
        }
        let (id, at) = self.scenario_neighbor(dir)?;
        let zone = self.zones.parked.get(&id)?;
        let map = &zone.map;
        if map.at(at)?.terrain.trap.is_some()
            || self.npc_in_zone(&id, at).is_some()
            || self.vehicle_in_zone(&id, at).is_some()
            || zone.monsters.iter().any(|m| m.position == at)
            || self.has_live_site(&id, at)
            || !self.combat_edge_sight(&id)?.get(at.x, at.y)
        {
            return None;
        }
        let area = self.traps.as_ref()?.areas.get(&id)?;
        let trap = area.known_at(map, at, || true)?;
        (area.placed.get(&index(map, at)) == Some(&trap.id) && self.edge_disarm_supported(trap))
            .then_some((id, at, trap))
    }

    /// Never generate a map or discover a trap while opening an examine menu.
    pub fn neighbor_disarm_target(&self, dir: Direction) -> Option<&'a Trap> {
        self.edge_disarm(dir).map(|(_, _, trap)| trap)
    }

    pub fn disarm_neighbor_trap(&mut self, dir: Direction) -> Result<TrapOutcome> {
        let (zone, p, trap) = self.edge_disarm(dir).context("no removable visible trap")?;
        self.disarm_at(Some(&zone), p, trap)
    }

    fn disarm_at(&mut self, zone: Option<&str>, p: Point, trap: &'a Trap) -> Result<TrapOutcome> {
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        next.running = false;
        let easy = trap.difficulty == 0 && trap.avoidance == 0;
        let result = if let Some(zone) = zone {
            let outcome = next
                .with_edge_combat(zone, |w| w.attempt_disarm(p, trap))
                .context("missing neighboring trap map")??;
            if let Some(event) = next.traps.as_mut().and_then(|state| state.last.as_mut()) {
                event.zone = Some(zone.to_owned());
                event.attempted_from = Some(self.player);
            }
            next.touch_parked_area(zone);
            outcome
        } else {
            next.attempt_disarm(p, trap)?
        };
        if !easy {
            let cost = self.elapsed_cost(MOVES_PER_TURN);
            next.advance_clock(super::Outcome::Waited, 0, cost, self.load());
        }
        *self = next;
        Ok(result)
    }

    /// The rolls, loot, morale and practice of one disarming attempt, without
    /// the checks and the time of [`Self::disarm_trap`].
    pub(super) fn attempt_disarm(&mut self, p: Point, trap: &'a Trap) -> Result<TrapOutcome> {
        let skill = u32::from(self.skill("traps"));
        let diff = u32::from(trap.difficulty);
        let easy = diff == 0 && trap.avoidance == 0;
        let mut roll = if easy {
            0
        } else {
            self.roll_trap(skill, 4 * skill)
        };
        let dex = u32::from(self.survivor.map_or(8, |s| s.dexterity));
        while !easy
            && roll < 50
            && (self.roll_trap(5, 20) < u32::from(self.perception()) || self.roll_trap(1, 20) < dex)
        {
            roll += 1;
        }
        let result = if roll >= diff {
            let recovered = self.trap_drops(p, &trap.drops)?;
            for at in super::senses::square(&self.map, p, u16::from(trap.trap_radius)) {
                let key = index(&self.map, at);
                self.trap_area_mut().remove(key);
            }
            self.trap_note(p, trap, TrapOutcome::Disarmed, None, recovered, None);
            TrapOutcome::Disarmed
        } else if 5 * roll >= 4 * diff {
            self.trap_note(p, trap, TrapOutcome::Failed, None, 0, None);
            TrapOutcome::Failed
        } else {
            self.trigger_trap(p, trap, None, true, self.elapsed_moves);
            TrapOutcome::Misfire
        };
        if !easy {
            let morale = match result {
                TrapOutcome::Disarmed => {
                    (trap.avoidance * 2 / 5 + diff + self.roll_trap(0, 4)).min(40) as i16
                }
                TrapOutcome::Failed => -(self.roll_trap(6, 18) as i16),
                _ => -(self.roll_trap(12, 24) as i16),
            };
            self.adjust_morale(morale);
            let reward = diff + trap.avoidance;
            let practice = match result {
                TrapOutcome::Misfire => reward / 4,
                _ if 4 * diff <= 5 * skill => 0,
                TrapOutcome::Failed => reward / 2,
                _ => reward,
            };
            if practice > 0 {
                self.practice("traps", practice, 10);
            }
        }
        Ok(result)
    }

    /// Remove the marker that BN leaves on a construction without another
    /// trap. A trap of the terrain stays.
    pub(super) fn clear_site_marker(&mut self, p: Point) {
        if self.has_site_marker(p) {
            self.clear_mission_trap(p);
        }
    }

    pub(super) fn has_site_marker(&self, p: Point) -> bool {
        self.active_trap(p).is_some_and(|t| t.id == MARKER)
    }

    /// The trap on a square of the active floor, seen or not.
    pub(super) fn active_trap(&self, p: Point) -> Option<&'a Trap> {
        self.trap_area()?.active(&self.map, p)
    }
}
