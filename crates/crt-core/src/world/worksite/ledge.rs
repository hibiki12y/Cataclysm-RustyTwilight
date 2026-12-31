//! Leaping a one square gap or a low obstacle, and going down and up a ledge
//! (`iexamine::jump_over_tile`, `iexamine::ledge`, climbing in
//! `game::vertical_move`). A hung rope or a stepladder stays furniture of the
//! lower floor, so nothing here is saved on its own.

use anyhow::{Context, Result};

use super::pry::only;
use crate::{
    overmap::{LevelCoord, Vertical},
    world::{
        gates,
        work::{Choice, Finish, Interruption, Job, Order, Plan, Target, Words, Work, Worker},
        World,
    },
    BodyPart, DamageType, DamageUnit, Definition, InjuryKind, Item, MapLibrary, Point,
};

/// BN `jump_over_tile_base_move_cost`.
const LEAP_MOVES: u32 = 200;
/// BN `jump_over_tile_min_strength`.
const LEAP_STRENGTH: u8 = 4;
/// BN `jump_over_tile_stamina_burn_ratio`, a percentage.
const LEAP_BURN: u64 = 14;

const GRAPNEL: &str = "grapnel";
const ROPE: &str = "rope_30";

fn words(ko: &str, en: &str) -> Words {
    Words::new(ko, en)
}

fn square(target: &Target) -> Option<Point> {
    match *target {
        Target::Square(p) => Some(p),
        _ => None,
    }
}

fn adjacent(a: Point, b: Point) -> bool {
    a != b && a.x.abs_diff(b.x) <= 1 && a.y.abs_diff(b.y) <= 1
}

/// The first floor below a ledge.
struct Footing {
    zone: String,
    storeys: u8,
}

impl World<'_> {
    fn ledge_active(&self, worker: Worker) -> bool {
        worker == Worker::Survivor
            && self.in_wave(gates::W_LEDGES)
            && self.settlement_enabled()
            && self.survivor.is_some()
    }

    /// Air with no floor under it. On the ground level BN keeps it solid.
    fn open_air(&self, zone: &str, p: Point) -> bool {
        // BN: a square with any part of an upper deck lets nobody fall.
        !self.deck_holds(zone, p)
            && self.zone_map(zone).is_some_and(|m| {
                LevelCoord::on_map(zone, m).map_or(m.elevation(), |c| c.z) != 0
                    && m.at(p)
                        .is_some_and(|c| c.terrain.flags.contains("NO_FLOOR"))
            })
    }

    /// Draw unvisited lower floors beneath a ledge (and beneath an open-air
    /// leap landing) so `footing` and `leap_path` can inspect them without
    /// walking down stairs first.
    pub fn prepare_ledge_below(&mut self, maps: &MapLibrary, p: Point) -> Result<()> {
        if !self.in_wave(gates::W_LEDGE_UNVISITED)
            || !self.ledge_active(Worker::Survivor)
            || self.map.native.is_none()
            || self.unsaved.is_none()
        {
            return Ok(());
        }
        let mut need = Vec::new();
        let active = self.active_zone();
        if self.open_air(active, p) {
            need.push(p);
        }
        if self.leap_offered(p) {
            let far = |from: u16, by: u16| u16::try_from(i32::from(by) * 2 - i32::from(from)).ok();
            if let Some(to) = far(self.player.x, p.x)
                .zip(far(self.player.y, p.y))
                .map(|(x, y)| Point { x, y })
                .filter(|&to| to != p && self.map.at(to).is_some() && self.open_air(active, to))
            {
                need.push(to);
            }
        }
        if need.is_empty() {
            return Ok(());
        }
        let mut next = self.clone();
        let mut zone = next.active_zone().to_owned();
        for _ in 0..10 {
            need.retain(|&sq| next.open_air(&zone, sq));
            if need.is_empty() {
                break;
            }
            let below = match next.floor_past_ledge(&zone, Vertical::Down) {
                Some(id) => id,
                None => match next.draw_ledge_floor_below(maps, &zone) {
                    Ok(Some(id)) => {
                        next.register_drawn(&id);
                        id
                    }
                    Ok(None) | Err(_) => break,
                },
            };
            zone = below;
        }
        *self = next;
        Ok(())
    }

    fn footing(&self, p: Point) -> Result<Footing, Words> {
        let unknown = || {
            words(
                "아래층을 아직 가 본 적이 없거나 이 층과 맞물리지 않아, 어디에 떨어질지 알 수 없습니다.",
                "You have never seen the floor below, or it does not line up with this one.",
            )
        };
        let mut zone = self.active_zone().to_owned();
        for storeys in 1..=10 {
            zone = self
                .floor_past_ledge(&zone, Vertical::Down)
                .ok_or_else(unknown)?;
            if !self.open_air(&zone, p) {
                return Ok(Footing { zone, storeys });
            }
        }
        Err(unknown())
    }

    /// Whether a body fits onto this square of a visited floor.
    fn footing_free(&self, zone: &str, p: Point) -> bool {
        let active = zone == self.active_zone();
        let creature = if active {
            self.zombies.iter().any(|m| m.position == p)
        } else {
            self.zones
                .parked
                .get(zone)
                .is_some_and(|z| z.monsters.iter().any(|m| m.position == p))
        };
        !creature
            && self.npc_in_zone(zone, p).is_none()
            && self.vehicle_in_zone(zone, p).is_none()
            && self.zone_map(zone).and_then(|m| m.at(p)).is_some_and(|c| {
                c.move_cost().is_some()
                    && !c.terrain.flags.contains("DEEP_WATER")
                    && !c.terrain.flags.contains("LAVA")
            })
    }

    /// `map_funcs::climbing_cost` over `map::climb_difficulty`: the moves of a
    /// climb from this square to the floor above, if it can be climbed at all.
    pub(crate) fn climbing_moves(&self, zone: &str, from: Point) -> Option<u32> {
        let map = self.zone_map(zone)?;
        let flagged = |p: Point, flag: &str| {
            map.at(p).is_some_and(|c| {
                c.terrain.flags.contains(flag)
                    || c.furniture.is_some_and(|f| f.flags.contains(flag))
            })
        };
        if flagged(from, "LADDER") {
            return Some(150);
        }
        let ramp = ["RAMP", "RAMP_UP", "RAMP_DOWN"];
        let mut best = if ramp.iter().any(|f| flagged(from, f)) {
            7
        } else {
            i32::MAX
        };
        let mut blocked = 0;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let at = from
                    .x
                    .checked_add_signed(dx)
                    .zip(from.y.checked_add_signed(dy))
                    .map(|(x, y)| Point { x, y });
                let cell = at.and_then(|p| map.at(p));
                if cell.map_or(true, |c| c.move_cost().is_none()) {
                    best = best.min(10);
                    blocked += 1;
                } else if at.is_some_and(|p| self.vehicle_in_zone(zone, p).is_some()) {
                    best = best.min(7);
                }
                if best > 5 && at.is_some_and(|p| flagged(p, "CLIMBABLE")) {
                    best = 5;
                }
            }
        }
        let difficulty = best.saturating_sub(blocked).max(0);
        (difficulty <= 5).then(|| 50 + difficulty as u32 * 100)
    }

    fn carried_item(&self, id: &str) -> Option<u64> {
        self.items
            .batches()
            .filter(|(_, b)| b.position.is_none() && self.item_id(b.kind) == id)
            .map(|(first, _)| first)
            .min()
    }

    fn can_leap_from_here(&self) -> Result<(), Words> {
        let s = self
            .survivor
            .ok_or_else(|| words("뛸 수 없습니다.", "You cannot jump."))?;
        if s.strength < LEAP_STRENGTH {
            return Err(words(
                "장애물을 뛰어넘기엔 너무 약합니다.",
                "You are too weak to jump over an obstacle.",
            ));
        }
        if s.stamina < self.leap_stamina() {
            return Err(words(
                "너무 지쳐 뛰어넘을 수 없습니다.",
                "You are too exhausted to jump over an obstacle.",
            ));
        }
        if self.injuries.as_ref().is_some_and(|i| !i.can_run()) {
            return Err(words(
                "멀쩡한 다리가 둘 있어야 뛰어오를 수 있습니다.",
                "You need two functional legs to jump.",
            ));
        }
        if self.is_riding() || self.boarded_vehicle().is_some() {
            return Err(words("탈것에서 내려야 합니다.", "Get off your ride first."));
        }
        if self.swimming() {
            return Err(words(
                "물에서 뛰어오를 수 없습니다.",
                "You cannot jump from water.",
            ));
        }
        if self.grabbed() || self.webbed() > 0 || self.mutation_powered("SHELL2") {
            return Err(words(
                "지금 상태로는 뛸 수 없습니다.",
                "You can't jump in your current state!",
            ));
        }
        if self.posture() == crate::Posture::Prone || self.downed_at(self.elapsed_moves) {
            return Err(words(
                "뛰어오르려면 우선 일어서야 합니다!",
                "You need to stand up in order to jump!",
            ));
        }
        Ok(())
    }

    fn leap_cost(&self) -> u32 {
        self.movement_cost(LEAP_MOVES, false, false)
    }

    /// `jump_over_tile_stamina_cost`: more for a heavier load.
    fn leap_stamina(&self) -> u32 {
        let rules = self.map.catalog().stamina_rules();
        let base =
            (u64::from(rules.walk_burn) * u64::from(self.leap_cost()) * LEAP_BURN).div_ceil(100);
        let load = self.load();
        let carried = (load.weight_mg.saturating_mul(100) / load.capacity_mg.max(1)).min(100);
        u32::try_from((base * (100 + carried)).div_ceil(100)).unwrap_or(u32::MAX)
    }

    /// The square and the landing of a leap, or why it cannot be made.
    fn window_bashable(&self, over: Point) -> bool {
        let Some(cell) = self.map.at(over) else {
            return false;
        };
        if cell.move_cost().is_some() || !cell.terrain.flags.contains("WINDOW") {
            return false;
        }
        let Some(bash) = cell.terrain.site.bash.as_ref() else {
            return false;
        };
        let Some(next_id) = bash.terrain.as_deref().filter(|&id| id != "t_null") else {
            return false;
        };
        let Some(next) = self.map.catalog().terrain(next_id) else {
            return false;
        };
        let passable = next.cost > 0
            || next.flags.contains("THIN_OBSTACLE")
            || next.flags.contains("SMALL_PASSAGE");
        let strength = u16::from(self.survivor.map_or(8, |s| s.strength));
        passable && strength >= bash.min
    }

    fn leap_path(&self, over: Point) -> Result<(Point, Option<Footing>), Words> {
        self.can_leap_from_here()?;
        let zone = self.active_zone();
        let blocked = || words("착지할 곳이 막혀 있습니다.", "The landing is blocked.");
        let far = |from: u16, by: u16| u16::try_from(i32::from(by) * 2 - i32::from(from)).ok();
        let to = far(self.player.x, over.x)
            .zip(far(self.player.y, over.y))
            .map(|(x, y)| Point { x, y })
            .filter(|&p| self.map.at(p).is_some())
            .ok_or_else(blocked)?;
        let cell = self.map.at(over).ok_or_else(blocked)?;
        let simple = cell.terrain.flags.contains("CLIMB_SIMPLE")
            || cell
                .furniture
                .is_some_and(|f| f.flags.contains("CLIMB_SIMPLE"));
        let creature =
            self.zombies.iter().any(|m| m.position == over) || self.npc_at(over).is_some();
        if creature
            || self.vehicle_at(over).is_some()
            || cell.move_cost().is_none() && !simple && !self.window_bashable(over)
        {
            return Err(words(
                "그 너머로는 뛸 수 없습니다.",
                "You cannot jump over that.",
            ));
        }
        if self.open_air(zone, to) {
            let below = self.footing(to)?;
            if !self.footing_free(&below.zone, to) {
                return Err(blocked());
            }
            return Ok((to, Some(below)));
        }
        if !self.footing_free(zone, to) {
            return Err(blocked());
        }
        Ok((to, None))
    }

    fn leap_offered(&self, over: Point) -> bool {
        adjacent(self.player, over)
            && self.map.at(over).is_some_and(|c| {
                let flag = |name: &str| {
                    c.terrain.flags.contains(name)
                        || c.furniture.is_some_and(|f| f.flags.contains(name))
                };
                self.open_air(self.active_zone(), over)
                    || flag("CLIMB_SIMPLE")
                    || flag("SHARP")
                    || flag("WINDOW") && c.move_cost().is_some()
                    || self.window_bashable(over)
            })
    }

    fn hurt(&mut self, part: BodyPart, kind: DamageType, amount: u64) {
        let mut damage = DamageUnit {
            kind,
            amount: amount as u16,
            penetration: 0,
        };
        if self.combat_enabled() {
            self.protect(part, &mut damage, None, 100);
        }
        let injury = if kind == DamageType::Cut {
            InjuryKind::Cut
        } else {
            InjuryKind::Bash
        };
        self.receive_damage(part, damage.amount, injury);
    }

    fn leap(&mut self, over: Point, work: &mut Work) -> Result<Vec<Words>> {
        let (to, below) = self.leap_path(over)?;
        let moves = self.leap_cost();
        let stamina = self.leap_stamina();
        let elapsed = self.elapsed_cost(moves);
        let cell = self.map.at(over).context("outside the map")?;
        let flag = |name: &str| {
            cell.terrain.flags.contains(name)
                || cell.furniture.is_some_and(|f| f.flags.contains(name))
        };
        let bashes_window = self.window_bashable(over);
        let (sharp, tripping) = (
            flag("SHARP"),
            bashes_window || flag("WINDOW") || cell.furniture.is_some(),
        );
        let dexterity = u64::from(self.survivor.context("missing survivor")?.dexterity);
        let freerun = self.mutation_effects().movecost_obstacle_modifier;
        let mut dice = |n: u64| work.rolls.below(n.max(1));
        let stumbled = tripping && !self.has_mutation("PARKOUR") && {
            let mut climb = dexterity;
            if self.has_mutation("BADKNEES") {
                climb /= 2;
            }
            if freerun != 0.0 {
                climb = (climb as f32 / freerun) as u64;
            }
            dice(climb) == 0
        };
        let exposed: Vec<BodyPart> = if bashes_window {
            [
                BodyPart::ArmL,
                BodyPart::ArmR,
                BodyPart::LegL,
                BodyPart::LegR,
                BodyPart::Torso,
            ]
            .into_iter()
            .filter(|&part| {
                !self.worn_armor_ids().any(|id| {
                    self.instance(id)
                        .and_then(|it| self.armor_stats(it.kind))
                        .is_some_and(|stats| stats.covers(part))
                })
            })
            .collect()
        } else {
            Vec::new()
        };
        let mut cut_skip = || {
            dice(3) == 0
                || dice(40) < 1 + dexterity / 2
                || freerun <= 0.5 && dice(4) != 0
                || self.has_mutation("THICKSKIN") && dice(8) == 0
        };
        let cut = if bashes_window {
            (!exposed.is_empty() && !cut_skip()).then(|| {
                let part = exposed[dice(exposed.len() as u64) as usize];
                (part, 1 + dice(10))
            })
        } else {
            (sharp && !cut_skip()).then(|| {
                let part = BodyPart::MAIN[dice(BodyPart::MAIN.len() as u64) as usize];
                (part, 1 + dice(10))
            })
        };
        let trip = [
            BodyPart::ArmL,
            BodyPart::ArmR,
            BodyPart::LegL,
            BodyPart::LegR,
        ]
        .map(|part| (part, 1 + dice(2)));
        let downed = 2 + dice(2) as u16;

        let strength = u16::from(self.survivor.context("missing survivor")?.strength).max(1);
        if let Some(s) = self.survivor.as_mut() {
            s.stamina = s.stamina.saturating_sub(stamina);
        }
        self.clear_action_feedback();
        self.reset_aim();
        self.running = false;
        if bashes_window {
            let broken = self.bash_with_force(over, strength).unwrap_or(false)
                && self.map.at(over).is_some_and(|c| c.move_cost().is_some());
            if !broken {
                self.advance_travel(elapsed)?;
                return Ok(vec![words(
                    "창문을 깨고 뛰는 데 실패했습니다.",
                    "You fail to crash through the window.",
                )]);
            }
        }
        let mut said = vec![if bashes_window {
            words("창문을 깨고 뛰어듭니다.", "You crash through the window.")
        } else {
            words("펄쩍 뛰어넘습니다.", "You leap across.")
        }];
        if let Some((part, amount)) = cut {
            self.hurt(part, DamageType::Cut, amount);
            said.push(if bashes_window {
                words(
                    "창문을 깨다 유리 조각에 베였습니다.",
                    "You smash through the window and cut yourself on the broken glass!",
                )
            } else {
                words(
                    "뛰어넘다가 날카로운 것에 베였습니다.",
                    "You cut yourself as you leap over it!",
                )
            });
        }
        match &below {
            None => {
                self.arrive(to);
                self.advance_travel(elapsed)?;
            }
            Some(below) => {
                said.push(words("그대로 아래로 떨어집니다!", "You fall!"));
                let hauled = self.abandon_haul();
                self.enter_zone_at(&below.zone, None, to)?;
                self.advance_travel(elapsed)?;
                self.land_from_ledge(below.storeys)?;
                if hauled {
                    self.tell_haul_stopped();
                }
            }
        }
        if stumbled && self.hp > 0 {
            for (part, amount) in trip {
                self.hurt(part, DamageType::Bash, amount);
            }
            self.inflict_if_active(crate::CombatCondition::Downed, self.elapsed_moves, downed);
            said.push(words(
                "거리를 잘못 재 바닥에 나동그라졌습니다.",
                "You misjudge the leap and crash to the ground.",
            ));
        }
        Ok(said)
    }

    /// The square of a ledge next to the survivor.
    fn ledge_at(&self, target: &Target) -> Option<Point> {
        square(target).filter(|&p| adjacent(self.player, p) && self.open_air(self.active_zone(), p))
    }

    /// The landing of a climb down, or why there is none. `pick` names the rope.
    fn descent(&self, p: Point, pick: &str) -> Result<Footing, Words> {
        if self.is_riding() || self.boarded_vehicle().is_some() {
            return Err(words("탈것에서 내려야 합니다.", "Get off your ride first."));
        }
        if self.grabbed() || self.webbed() > 0 || self.mutation_powered("SHELL2") {
            return Err(words(
                "지금은 내려갈 수 없습니다.",
                "You cannot climb down now.",
            ));
        }
        let below = self.footing(p)?;
        if !self.footing_free(&below.zone, p) {
            return Err(words(
                "그곳으로 내려갈 수 없습니다.",
                "You can't climb down there.",
            ));
        }
        if !pick.is_empty() {
            if self.carried_item(pick).is_none() {
                return Err(words("걸 밧줄이 없습니다.", "You have no rope."));
            }
            let occupied = self
                .zone_map(&below.zone)
                .and_then(|m| m.at(p))
                .map_or(true, |c| c.furniture.is_some());
            if below.storeys != 1 || occupied {
                return Err(words(
                    "여기에는 밧줄을 걸 수 없습니다.",
                    "You cannot hang a rope here.",
                ));
            }
        }
        Ok(below)
    }

    /// Whether BN would open the menu of a ledge here.
    pub(in crate::world) fn is_ledge(&self, p: Point) -> bool {
        self.ledge_active(Worker::Survivor) && self.ledge_at(&Target::Square(p)).is_some()
    }

    /// What BN climbs down with: a carried hook, if the ground is one storey
    /// below and takes it. Otherwise the hands, which have no name.
    pub fn ledge_pick(&self, p: Point) -> &'static str {
        let hooks = self.carried_item(GRAPNEL).is_some()
            && self
                .descent(p, GRAPNEL)
                .is_ok_and(|below| below.storeys == 1);
        if hooks {
            GRAPNEL
        } else {
            ""
        }
    }

    /// The question of `iexamine::ledge` before a climb down that has no way
    /// back or is a fall. None if BN climbs without asking.
    pub fn ledge_question(&self, p: Point) -> Option<Words> {
        let below = self.descent(p, self.ledge_pick(p)).ok()?;
        if below.storeys > 1 {
            let n = below.storeys;
            return Some(Words::new(
                format!("{n}층쯤 되어보입니다. 정말 뛰어내립니까?"),
                format!("Looks like {n} stories.  Jump down?"),
            ));
        }
        if !self.ledge_pick(p).is_empty() || self.climbing_moves(&below.zone, p).is_some() {
            return None;
        }
        Some(if self.fall_modifier() > 0.8 {
            words(
                "다시 올라오지 못할 수도 있으며, 뛰어내리면 다칠지도 모릅니다. 정말 뛰어내립니까?",
                "You probably won't be able to get up and jumping down may hurt.  Jump?",
            )
        } else {
            words(
                "다시 올라오지 못할지도 모릅니다. 정말 내려갑니까?",
                "You probably won't be able to get back up.  Climb down?",
            )
        })
    }

    /// The hung furniture that can be pulled up from this ledge.
    pub fn ledge_rope(&self, p: Point) -> Option<&Definition> {
        self.hung_below(p)?;
        let zone = self.floor_past_ledge(self.active_zone(), Vertical::Down)?;
        self.zone_map(&zone)?.at(p)?.furniture
    }

    /// What BN asks or says before the climb, so that the player knows whether
    /// there is a way back.
    fn descent_warning(&self, p: Point, pick: &str, below: &Footing) -> Words {
        if pick == ROPE {
            return words(
                "밧줄은 그 자리에 남고, 타고 다시 오를 수 있습니다.",
                "The rope stays there, and you can climb back up.",
            );
        }
        if !pick.is_empty() {
            return words(
                "갈고리를 걸고 내려갑니다. 다시 오를 수 있고 위에서 거둘 수 있습니다.",
                "You hang the hook. You can climb back up and pull it up from above.",
            );
        }
        if below.storeys > 1 {
            let n = below.storeys;
            return Words::new(
                format!("{n}층 높이입니다. 뛰어내리면 다칩니다."),
                format!("Looks like {n} stories. Jumping down will hurt."),
            );
        }
        match self.climbing_moves(&below.zone, p) {
            Some(cost) if cost < 200 => words(
                "다시 오를 수 있습니다.",
                "You will be able to climb back up.",
            ),
            Some(_) => words(
                "내려갈 수는 있지만 다시 오르기는 쉽지 않겠습니다.",
                "You feel that it won't be easy to climb back up.",
            ),
            None if self.fall_modifier() > 0.8 => words(
                "다시 오르지 못할 것 같고, 뛰어내리면 다칠 수 있습니다.",
                "You probably won't be able to get up and jumping down may hurt.",
            ),
            None => words(
                "다시 오르지는 못할 것 같습니다.",
                "You probably won't be able to get back up.",
            ),
        }
    }

    fn climb_down(&mut self, p: Point, pick: &str) -> Result<Vec<Words>> {
        let below = self.descent(p, pick)?;
        let climbable = !pick.is_empty() || self.climbing_moves(&below.zone, p).is_some();
        let rope = if pick.is_empty() {
            None
        } else {
            self.carried_item(pick)
        };
        let hauled = self.abandon_haul();
        self.enter_zone_at(&below.zone, None, p)?;
        if let Some(id) = rope {
            let data = self.map.catalog();
            let mut cell = self.map.at(p).context("outside the map")?;
            // BN leaves a rope terrain for both. A hook is furniture here, so
            // that it can be pulled up again.
            if pick == GRAPNEL {
                cell.furniture = Some(data.furniture("f_rope_up").context("missing rope")?);
            } else {
                cell.terrain = data.terrain("t_rope_up").context("missing rope")?;
            }
            self.dismiss_item(id);
            self.edit_site(p, cell);
        }
        self.climb_off_ledge(below.storeys, climbable)?;
        if hauled {
            self.tell_haul_stopped();
        }
        Ok(vec![words("기어내려옵니다.", "You climb down.")])
    }

    /// The squares of the floor above that a climb from here can end on.
    fn climb_target(&self, p: Point) -> Result<String, Words> {
        if self.is_riding() || self.boarded_vehicle().is_some() {
            return Err(words("탈것에서 내려야 합니다.", "Get off your ride first."));
        }
        if self.grabbed() || self.webbed() > 0 || self.mutation_powered("SHELL2") {
            return Err(words("지금은 오를 수 없습니다.", "You cannot climb now."));
        }
        let above = self
            .floor_past_ledge(self.active_zone(), Vertical::Up)
            .ok_or_else(|| {
                words(
                    "위층을 아직 본 적이 없어 어디로 오를지 알 수 없습니다.",
                    "You have never seen the floor above.",
                )
            })?;
        if !self.open_air(&above, self.player) {
            return Err(words(
                "올라갈 수가 없습니다 - 머리 위에 천장이 있습니다.",
                "You can't climb here - there's a ceiling above your head.",
            ));
        }
        if self
            .climbing_moves(self.active_zone(), self.player)
            .is_none()
        {
            return Err(words(
                "벽이나 가구로 몸을 지탱할 수 있어야 오를 수 있습니다.",
                "You need walls and/or furniture to brace against.",
            ));
        }
        if self.open_air(&above, p) || !self.footing_free(&above, p) {
            return Err(words(
                "그 위에는 디딜 곳이 없습니다.",
                "There is nothing up there that would support your weight.",
            ));
        }
        Ok(above)
    }

    /// The offer of a climb: a visible floor above, or a rope or ladder below
    /// open air that has not been visited.
    fn climb_offered(&self, p: Point) -> bool {
        if !adjacent(self.player, p) {
            return false;
        }
        let Some(above) = self.floor_past_ledge(self.active_zone(), Vertical::Up) else {
            return false;
        };
        self.open_air(&above, self.player)
            && !self.open_air(&above, p)
            && self
                .zone_map(&above)
                .and_then(|m| m.at(p))
                .is_some_and(|c| c.move_cost().is_some())
    }

    fn climb_up(&mut self, p: Point, work: &mut Work) -> Result<Vec<Words>> {
        let above = self.climb_target(p)?;
        let cost = self
            .climbing_moves(self.active_zone(), self.player)
            .context("cannot climb here")?;
        // BN: only a climb with a failure risk tires and can slip.
        if cost > 150 {
            let s = self.survivor.context("missing survivor")?;
            if s.stamina < cost * 3 {
                return Err(words(
                    "기어오르기에는 너무 피곤합니다.",
                    "You are too exhausted to climb.",
                )
                .into());
            }
            let mut climb = f32::from(s.dexterity);
            let freerun = self.mutation_effects().movecost_obstacle_modifier;
            if freerun != 0.0 {
                climb /= freerun;
            }
            let slip = work.rolls.below((climb as u64).max(1)) == 0;
            let spent = if slip {
                (1 + work.rolls.below(u64::from(cost)) as u32).max(100)
            } else {
                cost
            };
            if let Some(s) = self.survivor.as_mut() {
                s.stamina = s.stamina.saturating_sub(spent * 3);
            }
            if slip {
                self.advance_travel(self.elapsed_cost(spent))?;
                return Ok(vec![words(
                    "미끄러져서 떨어졌습니다.",
                    "You slip while climbing and fall down again.",
                )]);
            }
        }
        let elapsed = self.elapsed_cost(cost);
        let hauled = self.abandon_haul();
        self.enter_zone_at(&above, None, p)?;
        self.advance_travel(elapsed)?;
        if hauled {
            self.tell_haul_stopped();
        }
        Ok(vec![words("위로 올라왔습니다.", "You climb up.")])
    }

    /// The hung thing on the floor just below, which can be taken from above.
    fn hung_below(&self, p: Point) -> Option<(String, Item)> {
        let zone = self.floor_past_ledge(self.active_zone(), Vertical::Down)?;
        let furniture = self.zone_map(&zone)?.at(p)?.furniture?;
        if !furniture.flags.contains("REMOVE_FROM_ABOVE") {
            return None;
        }
        let item = furniture.site.deployed_item.as_deref()?;
        let kind = self.map.catalog().item_kind(item)?;
        Some((zone, kind))
    }

    fn pull_up(&mut self, p: Point) -> Result<Vec<Words>> {
        let (zone, kind) = self.hung_below(p).context("nothing to pull up")?;
        let mut cell = self
            .zone_map(&zone)
            .and_then(|m| m.at(p))
            .context("outside the map")?;
        cell.furniture = None;
        self.set_floor_tile(&zone, p, cell)?;
        self.place_ground_stack(self.player, kind, 1)?;
        Ok(vec![words(
            "밧줄을 끌어올렸습니다.",
            "You pull up the rope.",
        )])
    }
}

/// Leap the neighbouring gap or low obstacle, to the square beyond.
pub(super) const LEAP: Job = Job {
    id: "leap",
    wave: gates::W_LEDGES,
    name: ("뛰어넘기", "Jump over"),
    interruption: Interruption::Restart,
    choices: |w, worker, target| {
        only(w.ledge_active(worker) && square(target).is_some_and(|p| w.leap_offered(p)))
    },
    plan: |w, order: &Order| {
        let p =
            square(&order.target).ok_or_else(|| words("뛸 곳이 없습니다.", "Nowhere to jump."))?;
        let (_, below) = w.leap_path(p)?;
        let note = below
            .map(|_| {
                words(
                    "착지할 바닥이 없어 떨어집니다.",
                    "There is no floor to land on. You will fall.",
                )
            })
            .or_else(|| {
                w.window_bashable(p)
                    .then(|| words("창문을 깨고 뛰어들까요?", "Crash through the window?"))
            });
        Ok(Plan { moves: 0, note })
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let p = square(&work.order.target).context("nowhere to jump")?;
        Ok(Finish {
            said: w.leap(p, work)?,
            next: None,
        })
    },
    check: |_, _| Ok(()),
    ..Job::PLAIN
};

/// Climb down a ledge, bare handed or on a hung rope.
pub(super) const CLIMB_DOWN: Job = Job {
    id: "climb_down",
    wave: gates::W_LEDGES,
    name: ("난간 아래로 내려가기", "Climb down"),
    interruption: Interruption::Restart,
    choices: |w, worker, target| {
        if !w.ledge_active(worker) || w.ledge_at(target).is_none() {
            return Vec::new();
        }
        let ropes = [
            (GRAPNEL, words("갈고리를 걸고", "with the grappling hook")),
            (ROPE, words("긴 밧줄을 묶고", "with the long rope")),
        ];
        let mut choices = vec![Choice::default()];
        choices.extend(
            ropes
                .into_iter()
                .filter(|(id, _)| w.carried_item(id).is_some())
                .map(|(id, label)| Choice {
                    pick: id.into(),
                    label: Some(label),
                    ..Choice::default()
                }),
        );
        choices
    },
    plan: |w, order: &Order| {
        let p = w
            .ledge_at(&order.target)
            .ok_or_else(|| words("난간이 없습니다.", "There is no ledge."))?;
        let below = w.descent(p, &order.pick)?;
        Ok(Plan {
            moves: 0,
            note: Some(w.descent_warning(p, &order.pick, &below)),
        })
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let p = w
            .ledge_at(&work.order.target)
            .context("there is no ledge")?;
        Ok(Finish {
            said: w.climb_down(p, &work.order.pick)?,
            next: None,
        })
    },
    check: |_, _| Ok(()),
    ..Job::PLAIN
};

/// Climb from under open air to a square of the floor above. The target names
/// the square by its place on this floor.
pub(super) const CLIMB_UP: Job = Job {
    id: "climb_up",
    wave: gates::W_LEDGES,
    name: ("위층으로 오르기", "Climb up"),
    interruption: Interruption::Restart,
    choices: |w, worker, target| {
        only(w.ledge_active(worker) && square(target).is_some_and(|p| w.climb_offered(p)))
    },
    plan: |w, order: &Order| {
        let p = square(&order.target)
            .ok_or_else(|| words("오를 곳이 없습니다.", "Nowhere to climb."))?;
        w.climb_target(p)?;
        Ok(Plan::default())
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let p = square(&work.order.target).context("nowhere to climb")?;
        Ok(Finish {
            said: w.climb_up(p, work)?,
            next: None,
        })
    },
    check: |_, _| Ok(()),
    ..Job::PLAIN
};

/// Take back a grappling hook that hangs under a ledge.
pub(super) const PULL_UP: Job = Job {
    id: "pull_up_rope",
    wave: gates::W_LEDGES,
    name: ("밧줄 끌어올리기", "Pull up the rope"),
    interruption: Interruption::Restart,
    choices: |w, worker, target| {
        only(
            w.ledge_active(worker)
                && w.ledge_at(target)
                    .is_some_and(|p| w.hung_below(p).is_some()),
        )
    },
    plan: |w, order: &Order| {
        w.ledge_at(&order.target)
            .filter(|&p| w.hung_below(p).is_some())
            .ok_or_else(|| words("거둘 밧줄이 없습니다.", "There is no rope to pull up."))?;
        Ok(Plan::default())
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let p = w
            .ledge_at(&work.order.target)
            .context("there is no ledge")?;
        Ok(Finish {
            said: w.pull_up(p)?,
            next: None,
        })
    },
    check: |_, _| Ok(()),
    ..Job::PLAIN
};

#[cfg(test)]
mod tests;
