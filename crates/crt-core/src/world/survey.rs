//! What the survivor can look at: the squares around, the things in view, the
//! peek around a corner and the figures of an item. Looking changes nothing.
//! Only [`World::peek`] takes time.
use anyhow::{bail, ensure, Result};

use super::{community::Npc, items::has_flag, lifecycle::Corpse, vehicles::Vehicle, World};
use crate::{
    DamageType, Direction, FoodStorage, FoodTemperature, Freshness, ItemDefinition, ItemInstance,
    MonsterAttitude, Point, Side, SpecialAttack, Trap,
};

/// BN `g_max_view_distance`: the farthest vehicle part that the list shows.
const LIST_RADIUS: u16 = 60;

/// The moves that a look around a corner costs, `game::peek`.
pub(super) const PEEK_MOVES: u32 = 200;

/// BN `rl_dist` with circular distances.
pub fn distance(from: Point, to: Point) -> u16 {
    offset_distance(from.x.abs_diff(to.x), from.y.abs_diff(to.y))
}

/// The same metric works on offsets outside an unsigned local map.
pub(super) fn offset_distance(dx: u16, dy: u16) -> u16 {
    let (dx, dy) = (u64::from(dx), u64::from(dy));
    let n = dx * dx + dy * dy;
    let mut root = (n as f64).sqrt() as u64;
    while root * root > n {
        root -= 1;
    }
    while (root + 1) * (root + 1) <= n {
        root += 1;
    }
    let up = u64::from(n > root * root + root);
    u16::try_from(root + up).unwrap_or(u16::MAX)
}

/// BN `direction_from` on one floor. None for the same square.
pub fn bearing(from: Point, to: Point) -> Option<Direction> {
    let dx = i64::from(to.x) - i64::from(from.x);
    let dy = i64::from(to.y) - i64::from(from.y);
    offset_bearing(dx, dy)
}

impl World<'_> {
    /// BN's compass direction to a visible mission marker. Vertical travel
    /// is handled separately when both positions have the same x and y.
    pub fn scenario_bearing(&self, id: &str) -> Option<Direction> {
        let [tx, ty, _] = self.scenario_marker(id)?;
        let [x, y] = self.atlas_position();
        offset_bearing(i64::from(tx) - i64::from(x), i64::from(ty) - i64::from(y))
    }
}

/// Shared by unsigned local squares and signed overmap tiles.
pub(super) fn offset_bearing(dx: i64, dy: i64) -> Option<Direction> {
    use Direction::*;
    let (a, b) = (dx.abs(), dy.abs());
    if a == 0 && b == 0 {
        return None;
    }
    let (east, south) = (dx > 0, dy > 0);
    Some(if (a + b) * (a + b) < 2 * a.max(b) * a.max(b) {
        match (a >= b, east, south) {
            (true, true, _) => East,
            (true, false, _) => West,
            (false, _, true) => South,
            (false, _, false) => North,
        }
    } else {
        match (east, south) {
            (true, true) => SouthEast,
            (true, false) => NorthEast,
            (false, true) => SouthWest,
            (false, false) => NorthWest,
        }
    })
}

/// The place of a square in BN `closest_points_first`: the ring and the
/// index in the ring. BN lists items in this order.
fn spiral(from: Point, to: Point) -> (i32, i32) {
    let dx = i32::from(to.x) - i32::from(from.x);
    let dy = i32::from(to.y) - i32::from(from.y);
    let r = dx.abs().max(dy.abs());
    let index = if r == 0 {
        0
    } else if dx == r && dy > -r {
        dy + r - 1
    } else if dy == r {
        2 * r + (r - 1 - dx)
    } else if dx == -r {
        4 * r + (r - 1 - dy)
    } else {
        6 * r + (dx + r - 1)
    };
    (r, index)
}

/// How hurt a monster looks. `Fine` is all that an inattentive survivor sees.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Condition {
    Fine,
    Uninjured,
    Light,
    Moderate,
    Heavy,
    Severe,
    NearlyDead,
}

/// BN `hp_description`. Never `Fine`.
pub fn condition(hp: u16, max: u16) -> Condition {
    let (hp10, max) = (u32::from(hp) * 10, u32::from(max));
    if u32::from(hp) >= max {
        Condition::Uninjured
    } else if hp10 >= max * 8 {
        Condition::Light
    } else if hp10 >= max * 6 {
        Condition::Moderate
    } else if hp10 >= max * 3 {
        Condition::Heavy
    } else if hp10 >= max {
        Condition::Severe
    } else {
        Condition::NearlyDead
    }
}

/// How fast a monster looks beside the survivor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pace {
    Immobile,
    /// The survivor is inattentive.
    Unknown,
    MuchFaster,
    Faster,
    SlightlyFaster,
    Equal,
    SlightlySlower,
    Slower,
    MuchSlower,
    Barely,
}

/// BN `speed_description`, in f32 at every step as BN does, because the
/// limits depend on it. Never `Immobile` or `Unknown`.
pub fn pace(speed: u32, leaps: bool, player_speed: u32, run_cost: u32) -> Pace {
    let mut rating = speed as f32 / 100.0;
    if leaps {
        rating += 0.5;
    }
    let cost = if run_cost == 0 {
        1.0f32
    } else {
        run_cost as f32
    };
    let tiles = player_speed as f32 / cost;
    let ratio = if tiles == 0.0 { 2.0f32 } else { rating / tiles };
    [
        (1.40f32, Pace::MuchFaster),
        (1.15, Pace::Faster),
        (1.05, Pace::SlightlyFaster),
        (0.90, Pace::Equal),
        (0.80, Pace::SlightlySlower),
        (0.60, Pace::Slower),
        (0.30, Pace::MuchSlower),
    ]
    .into_iter()
    .find(|&(limit, _)| ratio >= limit)
    .map_or(Pace::Barely, |(_, pace)| pace)
}

/// The figures that a comparison shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FigureKind {
    Volume,
    Weight,
    Bash,
    Cut,
    Pierce,
    /// Another kind of damage of a special attack.
    Hurt(DamageType),
    MinReach,
    MaxReach,
    ToHit,
    AttackMoves,
    Stamina,
    Storage,
    Coverage,
    Encumbrance,
    Warmth,
    GuardBash,
    GuardCut,
    GuardBullet,
    GuardAcid,
    GuardFire,
    GuardEnvironment,
    ShotGun,
    ShotAmmo,
    ShotTotal,
    ArmorMultGun,
    ArmorMultAmmo,
    ArmorMultTotal,
    Pellets,
    Range,
    PierceGun,
    PierceAmmo,
    PierceTotal,
    FactorGun,
    FactorAmmo,
    FactorTotal,
    DispersionGun,
    DispersionAmmo,
    DispersionTotal,
    SightDispersion,
    Recoil,
    Reload,
    ReloadRound,
    /// A round, loose or in a magazine.
    RoundDamage,
    RoundFactor,
    RoundPierce,
    RoundArmorMult,
    RoundRange,
    RoundDispersion,
    RoundRecoil,
    Calories,
    Quench,
    Enjoyability,
    Healthy,
    Portions,
}

impl FigureKind {
    pub fn lower_is_better(self) -> bool {
        use FigureKind::*;
        matches!(
            self,
            Volume
                | Weight
                | AttackMoves
                | Stamina
                | DispersionGun
                | DispersionAmmo
                | DispersionTotal
                | SightDispersion
                | Recoil
                | Reload
                | ReloadRound
                | ArmorMultGun
                | ArmorMultAmmo
                | ArmorMultTotal
                | RoundArmorMult
                | RoundDispersion
                | RoundRecoil
        )
    }

    /// BN writes these as plain text, which never gets a verdict.
    pub fn plain(self) -> bool {
        use FigureKind::*;
        matches!(self, MinReach | MaxReach | Coverage | Encumbrance)
    }

    /// The name that BN compares by.
    fn named(self) -> Self {
        match self {
            FigureKind::ReloadRound => FigureKind::Reload,
            // BN gives the total factor the name of the total damage.
            FigureKind::FactorTotal => FigureKind::ShotTotal,
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figure {
    pub kind: FigureKind,
    /// BN joins two spaces to the name, so it matches only another such one.
    pub spaced: bool,
    /// In the shown unit: kg, L or moves.
    pub value: f64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verdict {
    Better,
    Worse,
    Equal,
    /// The other item has no such figure.
    Alone,
    Plain,
}

/// BN `format_item_info`: against the first figure of the other item with the
/// same name.
pub fn verdict(figure: &Figure, other: &[Figure]) -> Verdict {
    if figure.kind.plain() {
        return Verdict::Plain;
    }
    let Some(them) = other
        .iter()
        .find(|them| them.kind.named() == figure.kind.named() && them.spaced == figure.spaced)
    else {
        return Verdict::Alone;
    };
    let (a, b) = (figure.value, them.value);
    if a > b - 0.1 && a < b + 0.1 {
        Verdict::Equal
    } else if (a > b) != figure.kind.lower_is_better() {
        Verdict::Better
    } else {
        Verdict::Worse
    }
}

/// What the survivor sees now. After a peek the eyes are at the corner, and
/// only there.
pub struct Gaze<'w, 'a> {
    real: &'w World<'a>,
    pass: super::senses::SightPass,
}

impl<'w, 'a> Gaze<'w, 'a> {
    /// The square of the eyes. Distances and directions start here.
    pub fn from(&self) -> Point {
        self.pass.player
    }

    /// Maximum sight radius from [`Self::from`] when senses are on. A box of
    /// this size holds the round view.
    pub fn max_sight_range(&self) -> u16 {
        self.pass.max_range()
    }

    pub fn sees(&self, p: Point) -> bool {
        self.real.can_see_with(&self.pass, p)
    }

    /// There is too little light on this square to make out its colors.
    pub fn dim(&self, p: Point) -> bool {
        self.real.dim_with(&self.pass, p)
    }

    /// Bile, another cause of blindness or an active blindfold.
    pub fn blind(&self) -> bool {
        self.pass.sight.blinded || self.pass.blindfold
    }

    /// BN `map::could_see_items`: what a container or a sealed cover leaves to
    /// see from the square of the eyes.
    fn open_to_view(&self, p: Point) -> bool {
        let from = self.from();
        self.real.map.at(p).is_some_and(|cell| {
            if !has_flag(cell, "CONTAINER") {
                return true;
            }
            !has_flag(cell, "SEALED") && from.x.abs_diff(p.x) <= 1 && from.y.abs_diff(p.y) <= 1
        })
    }

    /// Whether items/corpses on an already-visible square can be inspected.
    pub fn can_look_into(&self, p: Point) -> bool {
        !self.blind() && self.open_to_view(p)
    }

    /// The floors below that the eyes look down to.
    pub fn openings(&self) -> Vec<crate::Opening<'a>> {
        self.real.openings_at(&self.pass)
    }

    /// Visible terrain and actual memories across a scenario area's border.
    pub fn scenario_edges(&self, maps: &crate::MapLibrary) -> Vec<crate::EdgeSquare<'a>> {
        self.real.scenario_edges_at(&self.pass, maps)
    }

    /// The floors below the open air among `edges`, the squares that
    /// [`Self::scenario_edges`] shows.
    pub fn edge_openings(
        &self,
        maps: &crate::MapLibrary,
        edges: &[crate::EdgeSquare<'a>],
    ) -> Vec<crate::EdgeOpening<'a>> {
        self.real.edge_openings_at(&self.pass, maps, edges)
    }

    pub fn sees_items(&self, p: Point) -> bool {
        !self.blind() && self.sees(p) && self.open_to_view(p)
    }

    /// A blind survivor knows that something lies where items could be seen.
    pub fn senses_items(&self, p: Point) -> bool {
        self.blind()
            && (!self.real.items_at(p).is_empty() || self.real.corpses().any(|c| c.position == p))
            && self.open_to_view(p)
    }

    /// The one place for creatures that hide on a square in sight.
    pub fn sees_creature(&self, m: &crate::Monster<'a>) -> bool {
        self.real.can_see_monster_with(&self.pass, m)
    }

    pub fn known_trap(&self, p: Point) -> Option<&'a Trap> {
        self.real.known_trap_with(&self.pass, p)
    }

    /// The danger mark of a trap that the eyes know.
    pub fn dangerous_trap(&self, p: Point) -> bool {
        self.real.dangerous_trap_with(&self.pass, p)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Rank {
    Hostile,
    Neutral,
    Friendly,
}

impl Rank {
    pub(super) fn monster(attitude: MonsterAttitude) -> Self {
        match attitude {
            MonsterAttitude::Attack => Self::Hostile,
            MonsterAttitude::Friend => Self::Friendly,
            _ => Self::Neutral,
        }
    }
}

pub enum Subject<'w, 'a> {
    Item(ItemInstance),
    /// An item in BN, so it is found as one.
    Body(&'w Corpse),
    Monster(&'w crate::Monster<'a>),
    Npc(&'w Npc),
    Vehicle(&'w Vehicle),
}

/// One thing in view, with where it is from the eyes.
pub struct Sighting<'w, 'a> {
    /// The item, corpse slot, spawn index, resident or vehicle id.
    pub id: u64,
    pub what: Subject<'w, 'a>,
    pub at: Point,
    pub distance: u16,
    pub bearing: Option<Direction>,
    /// None with INATTENTIVE, and for items and vehicles.
    pub rank: Option<Rank>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeekBlock {
    Dead,
    /// The campaign began before this rule.
    Rules,
    Shell,
    Riding,
    Outside,
    NotAdjacent,
    Blocked,
}

pub struct MonsterLook {
    pub condition: Condition,
    pub pace: Pace,
    pub sees_you: bool,
    /// None with INATTENTIVE.
    pub attitude: Option<MonsterAttitude>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Wreckage {
    Perfect,
    LikeNew,
    Dented,
    Battered,
    Wrecked,
    Destroyed,
}

pub struct VehicleLook {
    /// Squares per driving action.
    pub speed: i8,
    pub engine: bool,
    pub wheels: Option<bool>,
    pub state: Wreckage,
    /// Used and whole cargo space.
    pub cargo_ml: Option<(u64, u64)>,
}

/// `map_feature_description` in the order of its data file. All but the
/// first two are flags.
const FEATURES: [&str; 18] = [
    "BASHABLE",
    "DIGGABLE",
    "PLOWABLE",
    "ROUGH",
    "UNSTABLE",
    "SHARP",
    "FLAT",
    "ROOF",
    "EASY_DECONSTRUCT",
    "MOUNTABLE",
    "SUPPORTS_ROOF",
    "COLLAPSES",
    "CLIMBABLE",
    "SEALED",
    "FIRE_CONTAINER",
    "LIQUIDCONT",
    "CAN_SIT",
    "SHORT",
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SquareTraits {
    /// Percent.
    pub concealment: u8,
    /// Percent of stray shots that stop here.
    pub cover: u8,
    pub features: Vec<&'static str>,
}

/// Which items stand beside the carried ones in a comparison.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Beside {
    /// The squares within 1 of the eyes.
    Reach,
    Square(Point),
}

impl<'a> World<'a> {
    /// The square that the survivor looked around the corner at.
    pub fn peeked(&self) -> Option<Point> {
        self.peeked
    }

    /// The same eye position on the signed axes of the extended scenario map.
    pub fn peeked_edge(&self) -> Option<[i16; 2]> {
        let step = Point { x: 1, y: 1 }.neighbor(self.peeked_edge?)?;
        Some([
            self.player.x as i16 + step.x as i16 - 1,
            self.player.y as i16 + step.y as i16 - 1,
        ])
    }

    /// Return the eyes to the survivor without forgetting the terrain seen
    /// from the corner or clearing the other results of the paid action.
    pub fn end_peek(&mut self) {
        self.peeked = None;
        self.peeked_edge = None;
    }

    /// Where the monster with this spawn index stands.
    pub fn monster_position(&self, id: u64) -> Option<Point> {
        self.monsters()
            .iter()
            .find(|m| m.spawn_index as u64 == id && m.hp > 0)
            .map(|m| m.position)
    }

    /// The id of a monster in the rows of a client.
    pub fn monster_row_id(&self, m: &crate::Monster<'_>) -> u64 {
        m.spawn_index as u64
    }

    /// Build this once for a picture or a question, never once per square.
    pub fn gaze(&self) -> Gaze<'_, 'a> {
        let mut pass = self
            .peeked
            .map_or_else(|| self.sight_pass(), |at| self.sight_pass_at(at));
        if let Some(eyes) = self.peeked_edge() {
            pass.neighbor_view = self.neighbor_peek_sight(&pass, eyes).map(Box::new);
        }
        Gaze { real: self, pass }
    }

    fn has_trait(&self, id: &str) -> bool {
        self.has_mutation(id) || self.training().is_some_and(|t| t.has_trait(id))
    }

    /// BN `trait_INATTENTIVE`: no health, speed or attitude of a creature.
    pub fn inattentive(&self) -> bool {
        self.has_trait("INATTENTIVE")
    }

    /// BN `trait_ILLITERATE`: a sign is only marks.
    pub fn illiterate(&self) -> bool {
        self.has_trait("ILLITERATE")
    }

    /// How a creature that watches the survivor stands to them, for the mark
    /// that BN draws over it. None with INATTENTIVE.
    pub fn watching_monster(&self, gaze: &Gaze<'_, '_>, m: &crate::Monster<'_>) -> Option<Rank> {
        let sees = || self.sees_survivor_at(m, gaze.from(), &gaze.pass, self.elapsed_moves);
        (!self.inattentive() && sees())
            .then(|| Rank::monster(self.monster_attitude_from(m, gaze.from())))
    }

    /// The same for a resident.
    pub fn watching_resident(&self, npc: &Npc) -> Option<Rank> {
        (!self.inattentive() && self.resident_sees(npc.id, self.player))
            .then(|| self.resident_rank(npc))
    }

    pub(super) fn resident_rank(&self, npc: &Npc) -> Rank {
        if npc.hostile {
            Rank::Hostile
        } else if self.is_ally(npc) {
            Rank::Friendly
        } else {
            Rank::Neutral
        }
    }

    /// Creatures in view: hostile first, then by distance. With INATTENTIVE by
    /// distance only.
    pub fn creatures_in_view(&self, gaze: &Gaze<'_, 'a>) -> Vec<Sighting<'_, 'a>> {
        let from = gaze.from();
        let ranked = !self.inattentive();
        let sighting = |id, what, at, rank| Sighting {
            id,
            what,
            at,
            distance: distance(from, at),
            bearing: bearing(from, at),
            rank: ranked.then_some(rank),
        };
        let monsters = self
            .monsters()
            .iter()
            .filter(|m| m.hp > 0 && m.position != from && gaze.sees_creature(m))
            .map(|m| {
                let rank = Rank::monster(self.monster_attitude_from(m, from));
                let id = m.spawn_index as u64;
                sighting(id, Subject::Monster(m), m.position, rank)
            });
        let residents = self
            .npcs()
            .filter(|n| n.alive() && n.zone == self.active_zone())
            .filter(|n| n.position != from && gaze.sees(n.position))
            .map(|n| {
                let rank = self.resident_rank(n);
                sighting(u64::from(n.id), Subject::Npc(n), n.position, rank)
            });
        let mut seen: Vec<_> = monsters.chain(residents).collect();
        seen.sort_by_key(|s| (s.rank, s.distance, s.at.y, s.at.x, s.id));
        seen
    }

    /// Items and corpses in view in the order of BN's search around the eyes.
    pub fn items_in_view<'s>(&'s self, gaze: &Gaze<'_, 'a>) -> Vec<Sighting<'s, 'a>> {
        let from = gaze.from();
        let mut shown = std::collections::HashMap::new();
        let mut seen_at = |at| *shown.entry(at).or_insert_with(|| gaze.sees_items(at));
        let sighting = |id, what, at| Sighting {
            id,
            what,
            at,
            distance: distance(from, at),
            bearing: bearing(from, at),
            rank: None,
        };
        let mut seen: Vec<_> = self
            .instances()
            .filter_map(|item| Some((item, item.position?)))
            .filter(|&(_, at)| seen_at(at))
            .map(|(item, at)| sighting(item.id, Subject::Item(item), at))
            .collect();
        seen.extend(
            self.corpses()
                .filter(|c| seen_at(c.position))
                .map(|c| sighting(c.slot as u64, Subject::Body(c), c.position)),
        );
        seen.sort_by_key(|s| (spiral(from, s.at), s.id));
        seen
    }

    /// The vehicles of this map, each at its nearest part in view.
    pub fn vehicles_in_view(&self, gaze: &Gaze<'_, 'a>) -> Vec<Sighting<'_, 'a>> {
        if gaze.blind() {
            return Vec::new();
        }
        let from = gaze.from();
        let mut seen: Vec<_> = self
            .vehicles()
            .filter(|v| v.zone == self.active_zone() && v.folded_item.is_none())
            .filter_map(|v| {
                let at = v
                    .parts
                    .iter()
                    .filter_map(|p| v.position(p.offset))
                    .filter(|&p| distance(from, p) <= LIST_RADIUS && gaze.sees(p))
                    .min_by_key(|&p| (distance(from, p), p.y, p.x))?;
                Some(Sighting {
                    id: u64::from(v.id),
                    what: Subject::Vehicle(v),
                    at,
                    distance: distance(from, at),
                    bearing: bearing(from, at),
                    rank: None,
                })
            })
            .collect();
        let name = |id: u64| {
            u32::try_from(id)
                .ok()
                .and_then(|id| self.vehicle(id))
                .map_or("", |v| v.prototype.as_str())
        };
        seen.sort_by_key(|s| (s.distance, name(s.id), s.id));
        seen
    }

    pub fn monster_look(&self, gaze: &Gaze<'_, 'a>, m: &crate::Monster<'a>) -> MonsterLook {
        let inattentive = self.inattentive();
        let leaps = m
            .definition
            .is_some_and(|d| d.tactics.attacks.contains_key(&SpecialAttack::Leap));
        let pace = if m.has_monster_flag("IMMOBILE") {
            Pace::Immobile
        } else if inattentive {
            Pace::Unknown
        } else {
            let speed = m.active_speed(self.map.catalog(), self.elapsed_moves);
            let run = self.movement_cost(100, false, self.is_running());
            pace(u32::from(speed), leaps, self.speed(), run)
        };
        MonsterLook {
            condition: if inattentive {
                Condition::Fine
            } else {
                condition(m.hp, m.max_hp())
            },
            pace,
            sees_you: self.sees_survivor_at(m, gaze.from(), &gaze.pass, self.elapsed_moves),
            attitude: (!inattentive).then(|| self.monster_attitude_from(m, gaze.from())),
        }
    }

    pub fn vehicle_look(&self, id: u32) -> Option<VehicleLook> {
        let v = self.vehicle(id)?;
        let data = self.map.catalog().vehicle_catalog().ok()?;
        let (mut lost, mut full) = (0u64, 0u64);
        for part in &v.parts {
            let durability = data.parts().get(&part.part)?.durability;
            full += u64::from(durability);
            lost += u64::from(durability.saturating_sub(part.hp));
        }
        let pct = (100 * lost).checked_div(full).unwrap_or(0);
        let state = match pct {
            _ if lost == 0 => Wreckage::Perfect,
            0..=4 => Wreckage::LikeNew,
            5..=32 => Wreckage::Dented,
            33..=65 => Wreckage::Battered,
            66..=99 => Wreckage::Wrecked,
            _ => Wreckage::Destroyed,
        };
        Some(VehicleLook {
            speed: v.speed,
            engine: v.engine_on,
            wheels: self.vehicle_speed_limit(id).map(|limit| limit != 0),
            state,
            cargo_ml: self.vehicle_storage(id).filter(|&(_, total)| total > 0),
        })
    }

    /// What BN lists under the terrain of a looked at square: how well it
    /// hides, how often it stops a stray shot, and `map::features`.
    pub fn square_traits(&self, p: Point) -> Option<SquareTraits> {
        let cell = self.map.at(p)?;
        let concealment = match (cell.furniture, self.vehicle_at(p)) {
            (Some(f), _) => f.coverage,
            (None, Some(_)) if self.vehicle_obstacle(p) => 60,
            (None, Some(v)) if !self.vehicle_aisle(v, p) && !self.mount_has(p, "PROTRUSION") => 45,
            _ => cell.terrain.coverage,
        };
        // BN reads an unset `ranged` here. Leave that number out.
        let cover = cell
            .furniture
            .unwrap_or(cell.terrain)
            .site
            .whole
            .cover
            .as_ref()
            .map_or(0, |cover| cover.block_percent);
        let has = |flag: &str| {
            cell.terrain.flags.contains(flag)
                || cell.furniture.is_some_and(|f| f.flags.contains(flag))
        };
        let smashable = [Some(cell.terrain), cell.furniture]
            .into_iter()
            .flatten()
            .any(|tile| tile.site.whole.bash.is_some())
            || self.vehicle_obstacle(p);
        let features = FEATURES
            .into_iter()
            .filter(|&feature| match feature {
                "BASHABLE" => smashable,
                "DIGGABLE" => cell.terrain.diggable,
                flag => has(flag),
            })
            .collect();
        Some(SquareTraits {
            concealment,
            cover,
            features,
        })
    }

    /// BN `map::move_cost` with fields and vehicles. None is impassable.
    pub fn look_cost(&self, p: Point) -> Option<u16> {
        // `fd_foamcrete` is the one field of the data that is impassable.
        if self
            .fields_at(p)
            .any(|(kind, _)| kind == crate::FieldKind::Foamcrete)
        {
            return None;
        }
        let ground = self.map.at(p)?.move_cost()?;
        Some(match self.vehicle_at(p) {
            Some(v) if self.vehicle_obstacle(p) => {
                let _ = v;
                return None;
            }
            Some(v) if self.vehicle_aisle(v, p) => 2,
            Some(_) => 8,
            None => ground,
        })
    }

    /// BN `vehicle::allows_diagonal`: a turned vehicle can close the corner
    /// between two squares of its own.
    fn turned_edge(&self, a: Point, b: Point) -> bool {
        if a.x == b.x || a.y == b.y {
            return false;
        }
        let zone = self.active_zone();
        self.vehicles()
            .filter(|v| v.zone == zone && (v.occupies(a) || v.occupies(b)))
            .any(|v| {
                let mount = |p: Point| {
                    let dx = p.x.abs_diff(v.origin.x);
                    let dy = p.y.abs_diff(v.origin.y);
                    let r = i16::try_from(dx.max(dy)).ok()?;
                    (-r..=r)
                        .flat_map(|x| (-r..=r).map(move |y| [x, y]))
                        .filter(|[x, y]| x.abs().max(y.abs()) == r)
                        .find(|&offset| v.position(offset) == Some(p))
                };
                let (Some([ax, ay]), Some([bx, by])) = (mount(a), mount(b)) else {
                    return false;
                };
                let (dx, dy) = (bx - ax, by - ay);
                if dx.abs() <= 1 && dy.abs() <= 1 {
                    return false;
                }
                let between = if dx.abs() == 2 {
                    [[ax + dx / 2, ay + dy], [ax + dx / 2, ay]]
                } else {
                    [[ax + dx, ay + dy / 2], [ax, ay + dy / 2]]
                };
                between.into_iter().all(|offset| {
                    v.position(offset)
                        .is_some_and(|p| self.vehicle_obstacle(p) && v.occupies(p))
                })
            })
    }

    /// Why the survivor cannot peek at `to`. None allows it.
    pub fn peek_block(&self, to: Point) -> Option<PeekBlock> {
        let here = self.player;
        let (dx, dy) = (here.x.abs_diff(to.x), here.y.abs_diff(to.y));
        Some(if self.hp == 0 {
            PeekBlock::Dead
        } else if !self.in_wave(super::gates::UI_LOOK) {
            PeekBlock::Rules
        } else if self.mutation_powered("SHELL2") {
            PeekBlock::Shell
        } else if self.is_riding() {
            PeekBlock::Riding
        } else if self.map.at(to).is_none() {
            PeekBlock::Outside
        } else if dx > 1 || dy > 1 || to == here {
            PeekBlock::NotAdjacent
        } else if self.look_cost(to).is_none() || self.turned_edge(here, to) {
            PeekBlock::Blocked
        } else {
            return None;
        })
    }

    /// Look around a corner: 200 moves, and then the eyes are at `to`.
    pub fn peek(&mut self, to: Point) -> Result<()> {
        if let Some(block) = self.peek_block(to) {
            bail!("cannot peek: {block:?}");
        }
        self.peek_through(to)
    }

    /// A peek without the test of the square, for a peephole or a curtain.
    /// The caller checks its door.
    pub(super) fn peek_through(&mut self, to: Point) -> Result<()> {
        ensure!(
            self.hp > 0
                && self.in_wave(super::gates::UI_LOOK)
                && self.map.at(to).is_some()
                && to != self.player
                && self.player.x.abs_diff(to.x) <= 1
                && self.player.y.abs_diff(to.y) <= 1,
            "cannot peek there"
        );
        let mut next = self.clone();
        let here = next.player;
        let zone = next.active_zone().to_owned();
        let start = next.elapsed_moves;
        let cost = next.elapsed_cost(PEEK_MOVES);
        next.reset_aim();
        next.advance_time(cost)?;
        let asleep = next.needs.as_ref().is_some_and(|n| n.sleeping);
        let done = next.hp > 0
            && next.player == here
            && next.active_zone() == zone
            && next.elapsed_moves - start == u64::from(cost)
            && !next.passed_out()
            && !asleep;
        if done {
            next.observe_peek(to);
        }
        *self = next;
        Ok(())
    }

    /// Record the local side of a view from a neighboring window or door. The
    /// normal scenario observation records the other side after the job.
    pub(super) fn observe_neighbor_peek(&mut self, dir: Direction) {
        self.peeked = None;
        self.peeked_edge = Some(dir);
        let shown = self.gaze().pass.neighbor_view;
        if let Some(shown) = shown {
            for p in super::senses::square(&self.map, self.player, super::senses::VIEW + 1) {
                if shown.get(p.x, p.y) {
                    self.remember_tile(p);
                }
            }
        }
    }

    /// Record the view after the peek's moves have been paid, either by the
    /// normal peek action or by work at a curtain or peephole.
    pub(super) fn observe_peek(&mut self, to: Point) {
        self.peeked_edge = None;
        self.peeked = Some(to);
        // `observe` does not know the blindfold.
        if !self.bionic_active("bio_blindfold") {
            let here = self.player;
            self.player = to;
            self.invalidate_visibility();
            self.observe();
            self.player = here;
            self.invalidate_visibility();
            self.observe();
        }
    }

    /// Items that a comparison offers: the carried ones by id, then those on
    /// the squares beside them.
    pub fn comparable_items(&self, gaze: &Gaze<'_, 'a>, beside: Beside) -> Vec<ItemInstance> {
        let from = gaze.from();
        let near = |p: Point| match beside {
            Beside::Reach => p.x.abs_diff(from.x) <= 1 && p.y.abs_diff(from.y) <= 1,
            Beside::Square(at) => p == at,
        };
        let open = |p: Point| {
            self.map
                .at(p)
                .is_some_and(|cell| !has_flag(cell, "SEALED") || has_flag(cell, "LIQUIDCONT"))
        };
        let mut found: Vec<_> = self
            .instances()
            .filter(|item| item.position.is_none())
            .collect();
        found.sort_by_key(|item| item.id);
        let mut ground: Vec<_> = self
            .instances()
            .filter(|item| {
                item.position
                    .is_some_and(|p| near(p) && open(p) && gaze.sees_items(p))
            })
            .collect();
        ground.sort_by_key(|item| item.id);
        found.extend(ground);
        if !gaze.blind() {
            let zone = self.active_zone();
            for v in self.vehicles().filter(|v| v.zone == zone) {
                for (n, &id) in v.cargo.iter().enumerate() {
                    let part = v.cargo_parts.get(n).and_then(|&i| v.parts.get(i));
                    let part = part.or_else(|| {
                        let data = self.map.catalog().vehicle_catalog().ok()?;
                        v.parts.iter().find(|p| {
                            data.parts()
                                .get(&p.part)
                                .is_some_and(|d| d.flags.contains("CARGO"))
                        })
                    });
                    let at = part.and_then(|p| v.position(p.offset));
                    if at.is_some_and(|p| near(p) && gaze.sees(p)) {
                        found.extend(self.cargo_item(id));
                    }
                }
            }
        }
        found
    }

    /// The figures of one physical item, carried, on the ground or in cargo.
    pub fn figures(&self, id: u64) -> Vec<Figure> {
        let Some(item) = self.instance(id).or_else(|| self.cargo_item(id)) else {
            return Vec::new();
        };
        let cargo = self.instance(id).is_none();
        let Some(def) = self.item_definition(item.kind) else {
            return Vec::new();
        };
        let (weight_mg, volume_ml) = match self.cargo_dimensions(id) {
            Some(size) if cargo => size,
            _ => self.dimensions(item),
        };
        let mut figures = Vec::new();
        let mut add = |kind, spaced, value: f64| {
            figures.push(Figure {
                kind,
                spaced,
                value,
            })
        };
        add(FigureKind::Volume, false, volume_ml as f64 / 1000.0);
        add(FigureKind::Weight, false, weight_mg as f64 / 1_000_000.0);
        // BN `item::count`: the charges of what counts by charges.
        let charges = self
            .instance(id)
            .or_else(|| self.cargo_item(id))
            .and_then(|item| self.pack_charges_for(item))
            .map_or(1, |n| u64::from(n).max(1));
        self.food_figures(id, item.kind, charges, &mut add);
        self.round_figures(id, item.kind, &mut add);
        self.melee_figures(id, cargo, def, (weight_mg, volume_ml, charges), &mut add);
        let storage_ml = self.garment_storage_ml(id, def);
        if storage_ml > 0 {
            add(
                FigureKind::Storage,
                false,
                storage_ml.div_ceil(10) as f64 / 100.0,
            );
        }
        if let Some(fitted) = self
            .armor_instance_stats(id)
            .or_else(|| self.cargo_armor_stats(id))
            .or_else(|| self.armor_stats(item.kind))
            .filter(|s| s.coverage > 0 || self.sling_armor(id).is_some())
        {
            add(FigureKind::Coverage, false, f64::from(fitted.coverage));
            add(
                FigureKind::Encumbrance,
                false,
                f64::from(fitted.encumbrance),
            );
            add(
                FigureKind::Warmth,
                false,
                f64::from(self.garment_warmth(id, def)),
            );
            if let Some(profile) = self.armor_instance_profile(id) {
                let damage = if cargo {
                    self.cargo_damage(id)
                } else {
                    self.armor_damage(id)
                }
                .unwrap_or(0);
                for (kind, hit) in [
                    (FigureKind::GuardBash, DamageType::Bash),
                    (FigureKind::GuardCut, DamageType::Cut),
                    (FigureKind::GuardBullet, DamageType::Bullet),
                    (FigureKind::GuardAcid, DamageType::Acid),
                    (FigureKind::GuardFire, DamageType::Heat),
                ] {
                    let base = profile.resistance(hit, damage);
                    let resist = self.modded_resistance(id, hit, base);
                    add(kind, false, f64::from(resist));
                }
                add(
                    FigureKind::GuardEnvironment,
                    false,
                    f64::from(profile.environmental_protection(damage)),
                );
            }
        }
        if !cargo {
            self.gun_figures(id, &mut add);
        }
        figures
    }

    /// BN `item::med_info` for medicine and `item::food_info` for food and
    /// drink. Rot changes the calories and the joy of the item itself.
    fn food_figures(
        &self,
        id: u64,
        kind: crate::Item,
        charges: u64,
        add: &mut impl FnMut(FigureKind, bool, f64),
    ) {
        let Some(food) = self.map.catalog().food_details(kind) else {
            return;
        };
        let medicine = food.category == "MED";
        if !medicine && !matches!(food.category.as_str(), "FOOD" | "DRINK") {
            return;
        }
        let serving = &food.serving;
        // The warmth changes how fast food rots, not how old it is now.
        let kept = FoodTemperature {
            storage: FoodStorage::Ambient,
            temperature_c: 18,
            rot_per_hour: 3600,
        };
        let meal = self.food_for_npc(id).or_else(|| self.cargo_food(id, kept));
        let rotten = meal.is_some_and(|meal| meal.freshness == Freshness::Rotten);
        // BN `compute_default_effective_kcal`, which cuts the fraction once.
        let mut kcal = serving.kcal as f32;
        if serving.raw {
            kcal *= 0.75;
        }
        if rotten && !self.has_trait("SAPROPHAGE") {
            kcal *= 0.5;
        }
        let kcal = kcal as i32;
        // BN `Character::fun_for`.
        let fun = if rotten {
            food.fun.saturating_sub(5).min(-10)
        } else {
            food.fun
        };
        if !medicine && (kcal != 0 || serving.quench != 0) {
            add(FigureKind::Calories, false, f64::from(kcal));
            add(FigureKind::Quench, true, f64::from(serving.quench));
        } else if medicine && serving.quench != 0 {
            add(FigureKind::Quench, false, f64::from(serving.quench));
        }
        if if medicine { food.fun } else { fun } != 0 {
            add(FigureKind::Enjoyability, false, f64::from(fun));
        }
        let spared = serving.healthy < 0 && self.has_trait("PROJUNK2");
        if !medicine && serving.healthy != 0 && !spared {
            add(FigureKind::Healthy, false, f64::from(serving.healthy));
        }
        add(FigureKind::Portions, false, charges as f64);
    }

    /// BN `item::ammo_info`: the round itself, loose or in a magazine.
    fn round_figures(
        &self,
        id: u64,
        kind: crate::Item,
        add: &mut impl FnMut(FigureKind, bool, f64),
    ) {
        let data = self.map.catalog();
        let loaded = self
            .magazine_load(id)
            .map(|(ammo, _)| ammo)
            .or_else(|| self.cargo_magazine_ammo(id));
        let Some(round) = data.ammo_stats(kind).or_else(|| data.ammo_stats(loaded?)) else {
            return;
        };
        let Some(part) = round.round_part() else {
            return;
        };
        use FigureKind::*;
        let flat = part.shot.damage > 0.0;
        // BN `get_ranged_pierce` returns an int.
        let pierce = part.shot.penetration.trunc();
        let scaled = part.shot.factor != 1.0;
        if flat {
            add(RoundDamage, false, f64::from(part.total));
        }
        if scaled {
            add(RoundFactor, false, f64::from(part.shot.factor));
        }
        // BN joins two spaces to the name after a damage figure.
        let spaced = flat || scaled;
        if pierce != 0.0 {
            add(RoundPierce, spaced, f64::from(pierce));
        }
        if part.shot.armor != 1.0 {
            add(RoundArmorMult, spaced, f64::from(part.shot.armor));
        }
        if part.range != 0 {
            add(RoundRange, false, f64::from(part.range));
        }
        if part.dispersion != 0 {
            add(RoundDispersion, true, f64::from(part.dispersion));
        }
        if part.pellets > 1 {
            add(Pellets, true, f64::from(part.pellets));
        }
        if part.recoil != 0 {
            add(RoundRecoil, false, f64::from(part.recoil));
        }
    }

    /// BN `item.cpp`, the melee block: the `DEFAULT` attack alone, or every
    /// attack of an item without one.
    fn melee_figures(
        &self,
        id: u64,
        cargo: bool,
        def: &ItemDefinition,
        (weight_mg, volume_ml, count): (u64, u64, u64),
        add: &mut impl FnMut(FigureKind, bool, f64),
    ) {
        let level = if cargo {
            let max = self
                .cargo_item(id)
                .and_then(|i| self.weapon_durability(i.kind))
                .map(|d| d.max_damage);
            let damage = self.cargo_damage(id).unwrap_or(0);
            max.map_or(0, |max| crate::catalog::damage_level(damage, max))
        } else {
            self.weapon_condition(id).map_or(0, |w| w.level)
        };
        // Both terms are truncated before they are added.
        let volume = u64::try_from(u128::from(volume_ml) * 2 / 125).unwrap_or(u64::MAX);
        let moves = 65 + volume.saturating_add(weight_mg / 60_000) / count;
        let (strength, skill) = self.survivor().map_or((8, 0), |s| (s.strength, s.melee));
        let arms = self.arm_encumbrance(Side::Left) + self.arm_encumbrance(Side::Right);
        let deft = if self.has_trait("DEFT") { 50.0 } else { 0.0 };
        let stamina = (((weight_mg / 16_000) as f32 + 2.0 * arms as f32 - deft + 50.0)
            * ((30.0 - f32::from(skill)) / 30.0).max(0.667)
            * (0.75 + 1.0 / (2.0 + f32::from(strength) * 0.25))) as i64;
        let scaled = |raw: u16| f64::from(u32::from(raw) * u32::from(10 - level.min(4)) / 10);
        let halved = |bash: f64| {
            if def.flags.contains("REDUCED_BASHING") {
                (bash / 2.0).trunc()
            } else {
                bash
            }
        };
        // A gun takes for each kind the most of itself and its bayonet mods.
        let fitted: Vec<_> = self
            .gun_mods(id)
            .filter_map(|(_, kind)| self.item_definition(kind))
            .filter(|part| part.flags.contains("MELEE_GUNMOD"))
            .collect();
        let most = |kind: DamageType, own: f64| {
            fitted.iter().fold(own, |most, part| {
                most.max(f64::from(match kind {
                    DamageType::Bash => u16::try_from(part.bashing).unwrap_or(0),
                    k if k == part.edge_type() => u16::try_from(part.cutting).unwrap_or(0),
                    _ => 0,
                }))
            })
        };
        let default = def.melee_attacks.get("DEFAULT");
        if default.is_some() || def.melee_attacks.is_empty() {
            let amount = |kind: DamageType| match default {
                Some(attack) => scaled(attack.amount(kind, 0)),
                None if kind == DamageType::Bash => scaled(u16::try_from(def.bashing).unwrap_or(0)),
                None if kind == def.edge_type() => scaled(u16::try_from(def.cutting).unwrap_or(0)),
                None => 0.0,
            };
            let bash = halved(most(DamageType::Bash, amount(DamageType::Bash)));
            let cut = most(DamageType::Cut, amount(DamageType::Cut));
            let pierce = most(DamageType::Stab, amount(DamageType::Stab));
            if bash > 0.0 {
                add(FigureKind::Bash, false, bash);
            }
            if cut > 0.0 {
                add(FigureKind::Cut, bash > 0.0, cut);
            }
            if pierce > 0.0 {
                add(FigureKind::Pierce, bash > 0.0 || cut > 0.0, pierce);
            }
            if bash > 0.0 || cut > 0.0 || pierce > 0.0 {
                let to_hit = default.map_or(def.to_hit, |a| a.to_hit);
                add(FigureKind::ToHit, true, f64::from(to_hit));
                add(FigureKind::AttackMoves, false, moves as f64);
                add(FigureKind::Stamina, false, stamina as f64);
            }
            return;
        }
        for attack in def.melee_attacks.values() {
            for unit in &attack.damage {
                let raw = scaled(unit.amount);
                let (kind, value) = match unit.kind {
                    DamageType::Bash => (FigureKind::Bash, halved(raw)),
                    DamageType::Cut => (FigureKind::Cut, raw),
                    DamageType::Stab => (FigureKind::Pierce, raw),
                    other => (FigureKind::Hurt(other), raw),
                };
                if value > 0.0 {
                    add(kind, false, value);
                }
            }
            if attack.min_range != 0 {
                add(FigureKind::MinReach, false, f64::from(attack.min_range));
            }
            if let Some(max) = attack.max_range {
                add(FigureKind::MaxReach, false, f64::from(max));
            }
            add(FigureKind::ToHit, false, f64::from(attack.to_hit));
            add(FigureKind::AttackMoves, false, moves as f64);
            add(FigureKind::Stamina, false, stamina as f64);
        }
    }

    /// BN `item::gun_info`: the default round that the figures of an empty gun
    /// assume. None for a loaded gun.
    pub fn assumed_round(&self, id: u64) -> Option<crate::Item> {
        let empty = self.ranged_weapon(id)?.ammo.is_none();
        let gun = self.fitted_gun_stats(id).filter(|_| empty)?;
        self.default_ammo_for(&gun)
    }

    /// The ranged figures of a gun with its round, or with the default one.
    fn gun_figures(&self, id: u64, add: &mut impl FnMut(FigureKind, bool, f64)) {
        let catalog = self.map.catalog();
        let loaded = self.ranged_weapon(id).and_then(|state| state.ammo);
        let (Some(ammo), Some(gun)) = (
            loaded.or_else(|| self.assumed_round(id)),
            self.fitted_gun_stats(id),
        ) else {
            return;
        };
        let strength = self.survivor().map_or(8, |s| s.strength);
        let (Some(shot), Some(round)) = (
            catalog.configured_shot(&gun, ammo, strength),
            catalog.ammo_stats(ammo),
        ) else {
            return;
        };
        use FigureKind::*;
        let (mut a, b) = (gun.shot_part(), round.shot_part());
        a.damage = gun.worn_damage(a.damage);
        add(ShotGun, false, f64::from(a.damage));
        add(ShotAmmo, false, f64::from(b.damage));
        // BN keeps the sum in an int, but not its two terms.
        add(ShotTotal, false, f64::from((a.damage + b.damage).trunc()));
        if shot.pellets > 1 {
            add(Pellets, false, f64::from(shot.pellets));
        }
        if shot.range > 0 {
            add(Range, false, f64::from(shot.range));
        }
        // BN takes the penetration of the gun type, without its mods.
        let bare = self
            .instance(id)
            .and_then(|item| self.map.catalog().gun_stats(item.kind))
            .map_or(a.penetration, |g| g.shot_part().penetration);
        // BN adds the two penetrations after it cuts each to an int.
        let (bare, round_pierce) = (bare.trunc(), b.penetration.trunc());
        add(PierceGun, false, f64::from(bare));
        add(PierceAmmo, false, f64::from(round_pierce));
        add(PierceTotal, false, f64::from(bare + round_pierce));
        if a.factor != 1.0 || b.factor != 1.0 {
            add(FactorGun, false, f64::from(a.factor));
            add(FactorAmmo, false, f64::from(b.factor));
            add(FactorTotal, false, f64::from(a.factor * b.factor));
        }
        if a.armor != 1.0 || b.armor != 1.0 {
            add(ArmorMultGun, false, f64::from(a.armor));
            add(ArmorMultAmmo, false, f64::from(b.armor));
            add(ArmorMultTotal, false, f64::from(a.armor * b.armor));
        }
        // BN shows the figures before GUN_DISPERSION_DIVIDER.
        let total = gun.raw_dispersion(Some(round));
        add(DispersionGun, false, f64::from(gun.raw_dispersion(None)));
        add(DispersionAmmo, false, f64::from(round.dispersion()));
        add(DispersionTotal, false, f64::from(total));
        add(SightDispersion, false, f64::from(gun.sight_dispersion));
        if shot.recoil != 0 {
            add(Recoil, false, f64::from(shot.recoil));
        }
        let kind = if gun.reload_one { ReloadRound } else { Reload };
        add(kind, false, f64::from(gun.reload_time.max(25)));
    }
}

#[cfg(test)]
mod cargo_tests {
    use super::*;
    use crate::{Action, Catalog, FigureKind, MapSpec, Outcome, Survivor};
    use serde_json::json;

    /// BN shows an item in cargo as it shows it anywhere else: a magazine has
    /// the figures of its round, and a garment keeps its fit. The test loads
    /// a magazine and moves both items into cargo, where the queries of
    /// carried items no longer find them.
    #[test]
    fn cargo_keeps_the_figures_of_the_item() {
        let rows = json!([
            {"type":"terrain","id":"ground","name":"ground","move_cost":2,"symbol":".","flags":["TRANSPARENT","FLAT"]},
            {"type":"ammunition_type","id":"test","name":"test","default":"round"},
            {"type":"AMMO","id":"round","ammo_type":"test","weight":"10 g","volume":"1 ml","count":4,"range":14,"damage":{"damage_type":"bullet","amount":31}},
            {"type":"MAGAZINE","id":"mag","ammo_type":"test","capacity":10,"weight":"100 g","volume":"100 ml"},
            {"type":"GUN","id":"pistol","weight":"1 kg","volume":"1 L","ammo":"test","skill":"pistol","magazines":[["test",["mag"]]],"magazine_well":"1 L","ranged_damage":{"damage_type":"bullet","amount":10}},
            {"type":"ARMOR","id":"shirt","weight":"100 g","volume":"250 ml","covers":["torso"],"coverage":90,"encumbrance":20,"material_thickness":1,"flags":["VARSIZE","FIT"]}
        ]);
        // The tailoring rules read the recipes, which need a data directory.
        let root = std::env::temp_dir().join(format!("crt-look-cargo-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("rows.json"), rows.to_string()).unwrap();
        let data = Catalog::load(&root).unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["....","...."],"fill_ter":"ground"})).unwrap();
        let start = Point { x: 0, y: 0 };
        let mut world = World::new(spec.build(&data).unwrap(), start).unwrap();
        world.set_survivor(Survivor::new(&data)).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_ranged().unwrap();
        world.enable_repair_outcomes(7).unwrap();
        world.enable_tailoring_adjustments().unwrap();
        let kind = |id| data.item_kind(id).unwrap();
        let gun = world.give_starting_item(kind("pistol")).unwrap();
        let mag = world.give_starting_item(kind("mag")).unwrap();
        world.give_starting_item(kind("round")).unwrap();
        let shirt = world.give_starting_item(kind("shirt")).unwrap();
        world.wield_starting_item(gun).unwrap();
        assert_eq!(world.apply(Action::Reload), Outcome::Reloaded);
        assert_eq!(world.apply(Action::Unload), Outcome::Unloaded);
        let carried = (world.figures(mag), world.figures(shirt));
        let fit = carried.1.iter().find(|f| f.kind == FigureKind::Encumbrance);
        assert!(fit.is_some_and(|f| f.value < 20.0), "{:?}", carried.1);
        let has = |list: &[Figure], kind| list.iter().any(|f| f.kind == kind);
        assert!(has(&carried.0, FigureKind::RoundDamage), "{:?}", carried.0);
        world.store_cargo(mag).unwrap();
        world.store_cargo(shirt).unwrap();
        assert_eq!((world.figures(mag), world.figures(shirt)), carried);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
