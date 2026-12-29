//! Law-enforcement and heavy robot special attacks (`A01:law`): `COPBOT`,
//! `RIOTBOT`, `MULTI_ROBOT`, `FLAMETHROWER`, and `SEARCHLIGHT`.
//!
//! Each rule is registered in `named/table.rs` and gated strictly on
//! `gates::ROBOT_LAW`. Friendly robots never target the player.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{
    distance,
    named::{
        always, declared, remembers, AttackText, Handles, Memory, NamedAttack, Performed, Plan,
        Turn,
    },
    Monster, World, SECOND,
};
use crate::{
    world::{combat::Target, gates},
    AttackReport, BodyPart, Combatant, DamageType, DamageUnit, FieldKind, Map, Point,
};

/// Saved state for `SEARCHLIGHT` sweep and power status.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct SearchlightState {
    pub powered: bool,
    pub spot_x: i16,
    pub spot_y: i16,
}

impl Memory for SearchlightState {
    fn validate(
        &self,
        _world: &World<'_>,
        _map: &Map<'_>,
        _actor: &Monster<'_>,
        _now: u64,
    ) -> Result<()> {
        ensure!(
            (-30..=30).contains(&self.spot_x) && (-30..=30).contains(&self.spot_y),
            "invalid searchlight sweep coordinate"
        );
        Ok(())
    }
}

/// Saved warning/arrest stage for `COPBOT` and `RIOTBOT`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct LawState {
    pub warnings: u8,
    pub cuffed: bool,
    /// A riot robot has ordered the survivor to be cuffed and waits.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
    /// Feigning death is among the answers to that order.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub feign: bool,
    /// A feigned fit holds the robot off until this time.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub calm_until: u64,
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

/// The answers to the order of a riot robot (BN `mattack::riotbot`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArrestAnswer {
    Allow,
    Resist,
    FeignDeath,
}

/// What came of an answer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArrestOutcome {
    Cuffed,
    SlippedOut,
    Gassed,
    /// The robot took the fit for a real one and backed off.
    Fooled,
    /// The fit fooled nobody, and the robot sprayed tear gas.
    SeenThrough,
}

impl World<'_> {
    /// The riot robot that waits for an answer, by its slot, and whether
    /// feigning death is one of the answers.
    fn arresting_robot(&self) -> Option<(usize, LawState)> {
        self.zombies.iter().find_map(|actor| {
            let state = actor.recall::<LawState>("RIOTBOT")?;
            state.asked.then_some((actor.spawn_index, state))
        })
    }

    /// Whether a riot robot waits for an answer. The value tells whether
    /// feigning death is offered.
    pub fn arrest_question(&self) -> Option<bool> {
        if self.hp == 0 {
            return None;
        }
        self.arresting_robot().map(|(_, state)| state.feign)
    }

    /// Answer the order to be cuffed. BN asks it in a menu that cannot be
    /// closed, during the turn of the robot.
    pub fn answer_arrest(&mut self, answer: ArrestAnswer) -> Result<ArrestOutcome> {
        ensure!(
            self.hp > 0 && self.combat_enabled(),
            "cannot answer arrest right now"
        );
        let (slot, mut state) = self.arresting_robot().context("no robot asks")?;
        ensure!(
            answer != ArrestAnswer::FeignDeath || state.feign,
            "no such answer"
        );
        state.asked = false;
        state.feign = false;
        let mut outcome = ArrestOutcome::Gassed;
        let mut moves = 0;
        match answer {
            ArrestAnswer::Allow => {
                outcome = self.put_on_cuffs()?;
                if outcome == ArrestOutcome::Cuffed {
                    state.cuffed = true;
                    moves = 300;
                }
            }
            ArrestAnswer::FeignDeath => {
                let base = self.training().map_or(8, |t| t.stats.intelligence);
                let wits = i32::from(self.effective_intelligence(base)) - 10;
                if wits > 1 && self.combat_state().rolls.below(wits as u64) != 0 {
                    outcome = ArrestOutcome::Fooled;
                    // BN leaves anger of -0 to -50, which creeps back.
                    let calm = 20 + self.combat_state().rolls.below(51);
                    state.calm_until = self.elapsed_moves + calm * SECOND;
                } else {
                    outcome = ArrestOutcome::SeenThrough;
                    moves = 100;
                }
            }
            ArrestAnswer::Resist => {}
        }
        if matches!(outcome, ArrestOutcome::Gassed | ArrestOutcome::SeenThrough) {
            self.spray_tear_gas(slot);
        }
        self.set_attack_memory(slot, "RIOTBOT", Some(&state));
        if moves > 0 {
            self.work(self.elapsed_cost(moves))?;
        }
        Ok(outcome)
    }

    /// Cuffs into the hands, unless quick hands or the uncanny dodge slip out.
    fn put_on_cuffs(&mut self) -> Result<ArrestOutcome> {
        let kind = self
            .map
            .catalog()
            .item_kind("e_handcuffs")
            .context("no handcuffs in this data")?;
        let cuffs = self.insert_items(kind, 1, None)?;
        let now = self.elapsed_moves;
        let uncanny = self.uncanny_evade(now);
        // BN: a dexterity above 13, and one chance in (dex - 11) to fail.
        let dexterity = self.survivor.map_or(8, |s| u64::from(s.dexterity));
        let deft = dexterity > 13 && self.combat_state().rolls.below(dexterity - 11) != 0;
        if uncanny || deft {
            return Ok(ArrestOutcome::SlippedOut);
        }
        let held = self.weapon_instance();
        self.items.equip_weapon(Some(cuffs));
        if let Some(old) = held {
            self.put_away_drink(old);
        }
        let charge = self.tool_capacity(cuffs);
        // Without the rules of the combat tools the cuffs are inert.
        let _ = self.activate_ehandcuffs(cuffs, charge);
        Ok(ArrestOutcome::Cuffed)
    }

    fn spray_tear_gas(&mut self, slot: usize) {
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        let pos = self.zombies[index].position;
        for dy in -2..=2_i32 {
            for dx in -2..=2_i32 {
                let x = u16::try_from(i32::from(pos.x) + dx);
                let y = u16::try_from(i32::from(pos.y) + dy);
                let (Ok(x), Ok(y)) = (x, y) else { continue };
                let dest = Point { x, y };
                if self.map.standing_cost(dest).is_some() && self.sees(pos, dest) {
                    let intensity = 1 + self.combat_state().rolls.below(3) as u8;
                    let _ = self.place_field(dest, "fd_tear_gas", intensity);
                }
            }
        }
    }
}

impl Memory for LawState {
    fn validate(
        &self,
        world: &World<'_>,
        _map: &Map<'_>,
        actor: &Monster<'_>,
        now: u64,
    ) -> Result<()> {
        if self.asked || self.feign || self.calm_until != 0 {
            ensure!(
                world.in_wave(gates::MISC_SURFACE_TOOLS),
                "riotbot arrest state requires misc-surface-tools wave"
            );
            ensure!(
                actor
                    .definition
                    .is_some_and(|def| def.tactics.declared.contains_key("RIOTBOT")),
                "arrest state belongs only to RIOTBOT"
            );
            ensure!(
                !self.feign || self.asked,
                "feign flag requires pending arrest question"
            );
            ensure!(
                self.calm_until <= now.saturating_add(70 * SECOND),
                "invalid riotbot calm_until timestamp"
            );
        }
        Ok(())
    }
}

/// `mattack::copbot`: warns unarmed/armed targets and tazes adjacent foes.
pub(in crate::world) const COPBOT: NamedAttack = NamedAttack {
    handles: Handles::Id("COPBOT"),
    wave: gates::ROBOT_LAW,
    name: AttackText::new("경찰 로봇 경고", "Copbot warning"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: Some(remembers::<LawState>),
    prepare: prepare_copbot,
    perform: perform_copbot,
};

/// `mattack::riotbot`: releases relax gas, scans, and arrests/cuffs unarmed foes.
pub(in crate::world) const RIOTBOT: NamedAttack = NamedAttack {
    handles: Handles::Id("RIOTBOT"),
    wave: gates::ROBOT_LAW,
    name: AttackText::new("진압 로봇 진압", "Riotbot arrest"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: Some(remembers::<LawState>),
    prepare: prepare_riotbot,
    perform: perform_riotbot,
};

/// `mattack::multi_robot`: range-banded fire against hostile targets.
pub(in crate::world) const MULTI_ROBOT: NamedAttack = NamedAttack {
    handles: Handles::Id("MULTI_ROBOT"),
    wave: gates::ROBOT_LAW,
    name: AttackText::new("다목적 로봇 사격", "Multi-robot barrage"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: prepare_multi_robot,
    perform: perform_multi_robot,
};

/// `mattack::flamethrower`: leaves burning tiles along its path toward the foe.
pub(in crate::world) const FLAMETHROWER: NamedAttack = NamedAttack {
    handles: Handles::Id("FLAMETHROWER"),
    wave: gates::ROBOT_LAW,
    name: AttackText::new("화염 방사", "Flamethrower"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: prepare_flamethrower,
    perform: perform_flamethrower,
};

/// `mattack::searchlight`: tracks sweep coordinates and turns off without power.
pub(in crate::world) const SEARCHLIGHT: NamedAttack = NamedAttack {
    handles: Handles::Id("SEARCHLIGHT"),
    wave: gates::ROBOT_LAW,
    name: AttackText::new("탐조등 조사", "Searchlight sweep"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: Some(remembers::<SearchlightState>),
    prepare: prepare_searchlight,
    perform: perform_searchlight,
};

fn player_cuffed(world: &World<'_>) -> bool {
    world
        .weapon_instance()
        .and_then(|id| world.instance(id))
        .is_some_and(|it| world.item_id(it.kind) == "e_handcuffs")
}

fn player_armed(world: &World<'_>) -> bool {
    world
        .weapon_instance()
        .and_then(|id| world.instance(id))
        .is_some_and(|it| world.item_id(it.kind) != "e_handcuffs")
}

fn robot_hit_player(world: &mut World<'_>, attacker_id: &str, kind: DamageType, amount: u16) {
    let report = AttackReport::new(
        Combatant::Monster(attacker_id.to_owned()),
        Combatant::Player,
        12,
        0,
    );
    world.resolve_incoming(
        report,
        BodyPart::Torso,
        vec![DamageUnit {
            kind,
            amount,
            penetration: 0,
        }],
        false,
        None,
        crate::world::martial::Guard::default(),
    );
}

fn is_friendly(actor: &Monster<'_>) -> bool {
    actor.mood().friendly || actor.timers.friendly_until.is_some()
}

fn prepare_copbot(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let actor = &world.zombies[world.monster_index(turn.slot)?];
    if is_friendly(actor)
        || (turn.foe.is_none() && !world.sees(actor.position, world.player))
        || distance(actor.position, world.player) > 20
    {
        return None;
    }
    Some(Plan {
        cost: 100,
        target: Some(Target::Player),
        square: Some(actor.position),
    })
}

fn perform_copbot(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[index].position;
    let id = world.zombies[index].kind.id().to_owned();
    let cuffed = player_cuffed(world);
    let mut state = world.zombies[index]
        .recall::<LawState>("COPBOT")
        .unwrap_or_default();
    state.cuffed = cuffed;
    if !cuffed && distance(pos, world.player) <= 1 {
        let dmg = 4 + world.combat_state().rolls.below(7) as u16;
        robot_hit_player(world, &id, DamageType::Electric, dmg);
        world.noise(pos, 40, turn.now);
        world.set_attack_memory(turn.slot, "COPBOT", Some(&state));
        return Performed::Saying(AttackText::new("테이저 발사!", "Taser zap!"));
    }
    let dist = distance(pos, world.player);
    let sees = world.sees(pos, world.player);
    if dist > 2 || !sees || !cuffed {
        state.warnings = state.warnings.saturating_add(1);
        world.set_attack_memory(turn.slot, "COPBOT", Some(&state));
        if world.combat_state().rolls.below(3) == 0 {
            world.noise(pos, 80, turn.now);
            let msg = if sees && !player_armed(world) {
                AttackText::new("시민, 정지하십시오!", "Citizen, Halt!")
            } else if sees && !cuffed {
                AttackText::new("무기를 내려놓으십시오.", "Please put down your weapon.")
            } else {
                AttackText::new("손을 들고 나오십시오!", "Come out with your hands up!")
            };
            return Performed::Saying(msg);
        }
        world.noise(pos, 100, turn.now);
        return Performed::Saying(AttackText::new("경찰 사이렌!", "Police siren!"));
    }
    Performed::Yes
}

fn prepare_riotbot(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let actor = &world.zombies[world.monster_index(turn.slot)?];
    if is_friendly(actor)
        || (turn.foe.is_none() && !world.sees(actor.position, world.player))
        || distance(actor.position, world.player) > 20
    {
        return None;
    }
    Some(Plan {
        cost: 100,
        target: Some(Target::Player),
        square: Some(actor.position),
    })
}

fn perform_riotbot(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[index].position;
    let cuffed = player_cuffed(world);
    let mut state = world.zombies[index]
        .recall::<LawState>("RIOTBOT")
        .unwrap_or_default();
    state.cuffed = cuffed;
    // Uncuffed and unanswered or fooled, the robot does nothing more.
    if state.asked || turn.now < state.calm_until {
        world.set_attack_memory(turn.slot, "RIOTBOT", Some(&state));
        return Performed::Yes;
    }
    if turn.now % (60 * SECOND) == 0 && world.environment.is_some() {
        let w = i32::from(world.map.width());
        let h = i32::from(world.map.height());
        let mut cells = Vec::new();
        for dy in -4..=4 {
            for dx in -4..=4 {
                let x = i32::from(pos.x) + dx;
                let y = i32::from(pos.y) + dy;
                if x < 0 || y < 0 || x >= w || y >= h {
                    continue;
                }
                let dest = Point {
                    x: x as u16,
                    y: y as u16,
                };
                if world.map.standing_cost(dest).is_some() {
                    let intensity = 1 + world.combat_state().rolls.below(3) as u8;
                    cells.push((dest, intensity));
                }
            }
        }
        let _ = world.add_field_area(FieldKind::RelaxGas, cells);
    }
    if cuffed {
        world.set_attack_memory(turn.slot, "RIOTBOT", Some(&state));
        if turn.now % (25 * SECOND) == 0 {
            world.noise(pos, 70, turn.now);
            return Performed::Saying(AttackText::new(
                "체포에 응하십시오, 시민!",
                "Halt and submit to arrest, citizen!",
            ));
        }
        return Performed::Yes;
    }
    if !player_armed(world) && distance(pos, world.player) <= 1 {
        state.warnings = state.warnings.saturating_add(1);
        world.noise(pos, 70, turn.now);
        // BN 1-in-10 arrest check after scanning.
        if world.combat_state().rolls.below(10) == 0 {
            if world.in_wave(gates::MISC_SURFACE_TOOLS) {
                let base = world.training().map_or(8, |t| t.stats.intelligence);
                let int = u64::from(world.effective_intelligence(base));
                // BN offers the trick above 12, at 11 and 12 by chance.
                state.feign =
                    int > 12 || int > 10 && world.combat_state().rolls.below(int - 8) != 0;
                state.asked = true;
                world.set_attack_memory(turn.slot, "RIOTBOT", Some(&state));
                return Performed::Saying(AttackText::new(
                    "손을 내밀어 수갑을 받으십시오.",
                    "Present your hands and be cuffed.",
                ));
            }
            if let Some(kind) = world.map.catalog().item_kind("e_handcuffs") {
                if let Ok(cuffs) = world.insert_items(kind, 1, None) {
                    let held = world.weapon_instance();
                    world.items.equip_weapon(Some(cuffs));
                    if let Some(old) = held {
                        world.put_away_drink(old);
                    }
                    let charge = world.tool_capacity(cuffs);
                    // Without the rules of the combat tools the cuffs are
                    // inert, as older saves recorded them.
                    let _ = world.activate_ehandcuffs(cuffs, charge);
                    state.cuffed = true;
                }
            }
            world.set_attack_memory(turn.slot, "RIOTBOT", Some(&state));
            return Performed::Saying(AttackText::new(
                "수갑이 채워졌습니다.",
                "You have been handcuffed.",
            ));
        }
        world.set_attack_memory(turn.slot, "RIOTBOT", Some(&state));
        return Performed::Saying(AttackText::new(
            "로봇이 당신의 신원을 확인합니다.",
            "The robot carefully scans you.",
        ));
    }
    world.set_attack_memory(turn.slot, "RIOTBOT", Some(&state));
    Performed::Yes
}

fn prepare_multi_robot(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let actor = &world.zombies[world.monster_index(turn.slot)?];
    if is_friendly(actor) || actor.disarmed() {
        return None;
    }
    let dist = distance(actor.position, world.player);
    if dist >= 50
        || (dist > 30 && world.boarded_vehicle().is_none())
        || !world.sees(actor.position, world.player)
    {
        return None;
    }
    Some(Plan {
        cost: 100,
        target: Some(Target::Player),
        square: Some(world.player),
    })
}

fn perform_multi_robot(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[index].position;
    let id = world.zombies[index].kind.id().to_owned();
    let dist = distance(pos, world.player);
    if dist >= 50 {
        return Performed::No;
    }
    let (dmg_base, dmg_span, volume) = if dist <= 15 {
        (10, 11, 80)
    } else if dist <= 30 {
        (15, 16, 100)
    } else if world.boarded_vehicle().is_some() {
        (30, 21, 130)
    } else {
        return Performed::No;
    };
    let dmg = dmg_base + world.combat_state().rolls.below(dmg_span) as u16;
    world.noise(pos, volume, turn.now);
    robot_hit_player(world, &id, DamageType::Bullet, dmg);
    Performed::Yes
}

fn prepare_flamethrower(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let actor = &world.zombies[world.monster_index(turn.slot)?];
    if is_friendly(actor) || actor.disarmed() {
        return None;
    }
    let dist = distance(actor.position, world.player);
    if dist > 5 || !world.sees(actor.position, world.player) {
        return None;
    }
    Some(Plan {
        cost: 500,
        target: Some(Target::Player),
        square: Some(world.player),
    })
}

pub(super) fn trace_line(from: Point, to: Point) -> Vec<Point> {
    let mut points = Vec::new();
    let (mut x0, mut y0) = (i32::from(from.x), i32::from(from.y));
    let (x1, y1) = (i32::from(to.x), i32::from(to.y));
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        if (x0, y0) != (i32::from(from.x), i32::from(from.y)) {
            points.push(Point {
                x: x0 as u16,
                y: y0 as u16,
            });
        }
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
    points
}

fn perform_flamethrower(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[index].position;
    let id = world.zombies[index].kind.id().to_owned();
    let target = world.player;
    let path = trace_line(pos, target);
    let mut reached_target = false;
    let mut fire = Vec::new();
    for step in path {
        if world.map.standing_cost(step).is_none() {
            break;
        }
        if world.environment.is_some() {
            fire.push((step, 1));
        }
        if step == target {
            reached_target = true;
        }
    }
    let _ = world.add_field_area(FieldKind::Fire, fire);
    if reached_target {
        let dmg = 10 + world.combat_state().rolls.below(11) as u16;
        robot_hit_player(world, &id, DamageType::Heat, dmg);
    }
    Performed::Yes
}

fn prepare_searchlight(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let actor = &world.zombies[world.monster_index(turn.slot)?];
    let state = actor
        .recall::<SearchlightState>("SEARCHLIGHT")
        .unwrap_or(SearchlightState {
            powered: true,
            spot_x: 0,
            spot_y: 0,
        });
    state.powered.then_some(Plan {
        cost: 100,
        target: None,
        square: Some(actor.position),
    })
}

fn perform_searchlight(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let mut state = world.zombies[index]
        .recall::<SearchlightState>("SEARCHLIGHT")
        .unwrap_or(SearchlightState {
            powered: true,
            spot_x: 0,
            spot_y: 0,
        });
    if !state.powered || world.zombies[index].hp == 0 {
        state.powered = false;
        world.set_attack_memory(turn.slot, "SEARCHLIGHT", Some(&state));
        return Performed::No;
    }
    // Sweep step clockwise within [-10, 10].
    state.spot_x = if state.spot_x >= 10 {
        -10
    } else {
        state.spot_x + 1
    };
    world.set_attack_memory(turn.slot, "SEARCHLIGHT", Some(&state));
    Performed::Yes
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::OnceLock};

    use serde_json::{json, Value};

    use super::*;
    use crate::{Calendar, Catalog, FieldKind, MapSpec, Survivor, Wave};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    fn bare(at: Point, spawns: &[(&str, Point)]) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["............"; 12],
            "fill_ter": "t_pavement",
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), at).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        for &(id, p) in spawns {
            w.spawn_monster(p, id).unwrap();
        }
        w
    }

    fn start(at: Point, spawns: &[(&str, Point)]) -> World<'static> {
        let mut w = bare(at, spawns);
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w
    }

    /// Friendly robots must never prepare attacks against the player, and all
    /// five attacks expose Korean and English names.
    #[test]
    fn attack_names_are_bilingual_and_hostile_only() {
        for rule in [COPBOT, RIOTBOT, MULTI_ROBOT, FLAMETHROWER, SEARCHLIGHT] {
            assert!(!rule.name.ko.is_empty());
            assert!(!rule.name.en.is_empty());
        }
        let spawns = [("mon_tripod", Point { x: 2, y: 2 })];
        let mut w = start(Point { x: 0, y: 2 }, &spawns);
        w.zombies[0].timers.friendly_until = Some(u64::MAX);
        let slot = w.zombies[0].spawn_index;
        let decl = w.zombies[0]
            .definition
            .unwrap()
            .tactics
            .declared
            .get("FLAMETHROWER")
            .unwrap()
            .clone();
        let turn = Turn {
            slot,
            now: 0,
            foe: Some(Target::Player),
            attack: &decl,
        };
        assert!(prepare_flamethrower(&w, &turn).is_none());
    }

    /// `COPBOT` tazes adjacent uncuffed players and emits speech/siren warnings
    /// from afar.
    #[test]
    fn copbot_warns_at_range_and_tazes_adjacent() {
        let spawns = [("mon_copbot", Point { x: 1, y: 2 })];
        let mut w = start(Point { x: 0, y: 2 }, &spawns);
        let before_hp = w.hp;
        let slot = w.zombies[0].spawn_index;
        let decl = w.zombies[0]
            .definition
            .unwrap()
            .tactics
            .declared
            .get("COPBOT")
            .unwrap()
            .clone();
        let turn = Turn {
            slot,
            now: 0,
            foe: Some(Target::Player),
            attack: &decl,
        };
        let plan = prepare_copbot(&w, &turn).expect("plan");
        assert!(matches!(
            perform_copbot(&mut w, &turn, &plan),
            Performed::Saying(_)
        ));
        assert!(w.hp < before_hp);
    }

    /// `FLAMETHROWER` ignites traversed tiles with `FieldKind::Fire` and hits
    /// the player at range <= 5.
    #[test]
    fn flamethrower_lights_fire_along_path() {
        let spawns = [("mon_tripod", Point { x: 4, y: 2 })];
        let mut w = start(Point { x: 0, y: 2 }, &spawns);
        let before_hp = w.hp;
        let slot = w.zombies[0].spawn_index;
        let decl = w.zombies[0]
            .definition
            .unwrap()
            .tactics
            .declared
            .get("FLAMETHROWER")
            .unwrap()
            .clone();
        let turn = Turn {
            slot,
            now: 0,
            foe: Some(Target::Player),
            attack: &decl,
        };
        let plan = prepare_flamethrower(&w, &turn).expect("plan");
        assert_eq!(perform_flamethrower(&mut w, &turn, &plan), Performed::Yes);
        assert!(w.field_at(Point { x: 2, y: 2 }, FieldKind::Fire) > 0);
        assert!(w.hp < before_hp);
    }

    /// `SEARCHLIGHT` advances its saved sweep state and stops when unpowered.
    #[test]
    fn searchlight_sweeps_and_stops_without_power() {
        let spawns = [("mon_turret_searchlight", Point { x: 5, y: 5 })];
        let mut w = start(Point { x: 0, y: 0 }, &spawns);
        let slot = w.zombies[0].spawn_index;
        let decl = w.zombies[0]
            .definition
            .unwrap()
            .tactics
            .declared
            .get("SEARCHLIGHT")
            .unwrap()
            .clone();
        let turn = Turn {
            slot,
            now: 0,
            foe: None,
            attack: &decl,
        };
        let plan = prepare_searchlight(&w, &turn).expect("powered");
        assert_eq!(perform_searchlight(&mut w, &turn, &plan), Performed::Yes);
        let state = w.zombies[0]
            .recall::<SearchlightState>("SEARCHLIGHT")
            .expect("saved");
        assert_eq!(state.spot_x, 1);
        let saved: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let mut into = start(Point { x: 0, y: 0 }, &spawns);
        into.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| {
            Ok(bare(Point { x: 0, y: 0 }, &spawns))
        })
        .unwrap();
        let restored = into.zombies[0]
            .recall::<SearchlightState>("SEARCHLIGHT")
            .expect("restored");
        assert_eq!(restored.spot_x, 1);
        let unpowered = SearchlightState {
            powered: false,
            spot_x: 1,
            spot_y: 0,
        };
        w.set_attack_memory(slot, "SEARCHLIGHT", Some(&unpowered));
        assert!(prepare_searchlight(&w, &turn).is_none());
    }

    /// Regression (#728): `RIOTBOT` emits `fd_relax_gas` and handcuffs the
    /// player mid-game (`elapsed_moves > 0`) via `insert_items`.
    #[test]
    fn riotbot_emits_relax_gas_and_handcuffs_mid_game() {
        let spawns = [("mon_riotbot", Point { x: 1, y: 2 })];
        let mut w = start(Point { x: 0, y: 2 }, &spawns);
        w.elapsed_moves = 60 * SECOND;
        let slot = w.zombies[0].spawn_index;
        let decl = w.zombies[0]
            .definition
            .unwrap()
            .tactics
            .declared
            .get("RIOTBOT")
            .unwrap()
            .clone();
        let turn = Turn {
            slot,
            now: 60 * SECOND,
            foe: Some(Target::Player),
            attack: &decl,
        };
        let mut cuffed = false;
        for _ in 0..40 {
            let plan = prepare_riotbot(&w, &turn).expect("plan");
            perform_riotbot(&mut w, &turn, &plan);
            if w.arrest_question().is_some() {
                w.answer_arrest(ArrestAnswer::Allow).unwrap();
            }
            if player_cuffed(&w) {
                cuffed = true;
                break;
            }
        }
        assert!(
            w.field_at(Point { x: 1, y: 2 }, FieldKind::RelaxGas) > 0,
            "expected fd_relax_gas"
        );
        assert!(cuffed, "expected riotbot to equip e_handcuffs mid-game");
    }

    /// Regression (#728): `MULTI_ROBOT` prepares shots inside `<= 30` and
    /// refuses `31..50` without a boarded vehicle.
    #[test]
    fn multi_robot_respects_range_bands_and_vehicle_rule() {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["........................................"; 5],
            "fill_ter": "t_pavement",
        }))
        .unwrap();
        let make = |rx: u16| {
            let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 2 }).unwrap();
            w.set_survivor(Survivor::new(data())).unwrap();
            w.spawn_monster(Point { x: rx, y: 2 }, "mon_tankbot")
                .unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_environment(Calendar::default(), 42).unwrap();
            w.enable_senses(Calendar::default()).unwrap();
            w
        };
        for (rx, allowed) in [(10, true), (25, true), (35, false)] {
            let w = make(rx);
            let slot = w.zombies[0].spawn_index;
            let decl = w.zombies[0]
                .definition
                .unwrap()
                .tactics
                .declared
                .get("MULTI_ROBOT")
                .unwrap()
                .clone();
            let turn = Turn {
                slot,
                now: 0,
                foe: Some(Target::Player),
                attack: &decl,
            };
            assert_eq!(prepare_multi_robot(&w, &turn).is_some(), allowed, "rx={rx}");
        }
    }

    /// `FLAMETHROWER` batches `fd_fire` along the line of sight and stops at walls.
    #[test]
    fn flamethrower_places_fire_along_line_up_to_wall() {
        let data = data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [
                ".......",
                ".......",
                "....#..",
                ".......",
                "......."
            ],
            "fill_ter": "t_pavement",
            "terrain": {"#": "t_wall"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 6, y: 2 }).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.spawn_monster(Point { x: 1, y: 2 }, "mon_tripod").unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(42);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        let slot = w.zombies[0].spawn_index;
        let decl = w.zombies[0]
            .definition
            .unwrap()
            .tactics
            .declared
            .get("FLAMETHROWER")
            .unwrap()
            .clone();
        let turn = Turn {
            slot,
            now: 0,
            foe: Some(Target::Player),
            attack: &decl,
        };
        let plan = Plan {
            cost: 500,
            target: Some(Target::Player),
            square: Some(Point { x: 6, y: 2 }),
        };
        assert_eq!(perform_flamethrower(&mut w, &turn, &plan), Performed::Yes);
        assert!(w.field_at(Point { x: 2, y: 2 }, FieldKind::Fire) > 0);
        assert!(w.field_at(Point { x: 3, y: 2 }, FieldKind::Fire) > 0);
        assert_eq!(w.field_at(Point { x: 4, y: 2 }, FieldKind::Fire), 0);
        assert_eq!(w.field_at(Point { x: 5, y: 2 }, FieldKind::Fire), 0);
        assert_eq!(w.field_at(Point { x: 6, y: 2 }, FieldKind::Fire), 0);
    }

    /// Regression (#728): earlier campaigns (`0.209.0`) keep `ROBOT_LAW` off.
    #[test]
    fn earlier_wave_leaves_robot_law_disabled() {
        let w = bare(Point { x: 0, y: 0 }, &[]);
        assert!(!Wave::of_release("0.209.0")
            .unwrap()
            .reaches(gates::ROBOT_LAW));
        let _ = w;
    }

    /// What: `answer_arrest` rejects dead/uninitialized callers and clears both
    /// `asked` and `feign`, while `LawState::validate` rejects closed-gate,
    /// non-`RIOTBOT`, dangling-`feign`, and overlong `calm_until` records. Why:
    /// stale or tampered arrest memory must not survive restore. How: answer a
    /// pending question, then mutate saved `memory` fields and restore.
    #[test]
    fn law_state_validates_arrest_flags_and_clears_feign() {
        let riot_spawns = [("mon_riotbot", Point { x: 1, y: 2 })];
        let mut w = start(Point { x: 0, y: 2 }, &riot_spawns);
        let slot = w.zombies[0].spawn_index;
        let pending = LawState {
            warnings: 1,
            cuffed: false,
            asked: true,
            feign: true,
            calm_until: 0,
        };
        w.set_attack_memory(slot, "RIOTBOT", Some(&pending));
        let mut dead = w.clone();
        dead.hp = 0;
        assert!(dead.answer_arrest(ArrestAnswer::Resist).is_err());

        assert_eq!(
            w.answer_arrest(ArrestAnswer::Resist).unwrap(),
            ArrestOutcome::Gassed
        );
        let after = w.zombies[0].recall::<LawState>("RIOTBOT").unwrap();
        assert!(!after.asked && !after.feign);

        let restore_mut = |base: &World<'static>,
                           spawns: &[(&str, Point)],
                           wave: Wave,
                           mem: &str,
                           state: Value| {
            let mut snap: Value = serde_json::to_value(base.snapshot().unwrap()).unwrap();
            snap["wave"] = serde_json::to_value(wave).unwrap();
            snap["zones"][0]["monsters"][0]["timers"] = json!({
                "ready": {},
                "holding_until": 0,
                "state": { "attacks": { mem: { "ready_at": 0, "memory": state } } }
            });
            let mut into = bare(Point { x: 0, y: 2 }, spawns);
            into.enable_wave(wave).unwrap();
            into.enable_injuries().unwrap();
            into.enable_combat().unwrap();
            into.enable_environment(Calendar::default(), 42).unwrap();
            into.enable_senses(Calendar::default()).unwrap();
            into.restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| {
                Ok(bare(Point { x: 0, y: 2 }, spawns))
            })
        };

        // Valid current-wave calm_until at the exact 70s cap restores cleanly.
        assert!(restore_mut(
            &w,
            &riot_spawns,
            Wave::CURRENT,
            "RIOTBOT",
            json!({"warnings": 1, "cuffed": false, "calm_until": 70 * SECOND}),
        )
        .is_ok());

        // Overlong calm_until (> now + 70s) is rejected.
        assert!(restore_mut(
            &w,
            &riot_spawns,
            Wave::CURRENT,
            "RIOTBOT",
            json!({"warnings": 1, "cuffed": false, "calm_until": 70 * SECOND + 1}),
        )
        .is_err());

        // Dangling feign without asked is rejected.
        assert!(restore_mut(
            &w,
            &riot_spawns,
            Wave::CURRENT,
            "RIOTBOT",
            json!({"warnings": 1, "cuffed": false, "asked": false, "feign": true}),
        )
        .is_err());

        // Closed-gate save rejects arrest fields.
        assert!(restore_mut(
            &w,
            &riot_spawns,
            Wave::of_release("0.209.0").unwrap(),
            "RIOTBOT",
            json!({"warnings": 1, "cuffed": false, "asked": true}),
        )
        .is_err());

        // COPBOT shares LawState but must reject RIOTBOT arrest fields.
        let cop_spawns = [("mon_copbot", Point { x: 1, y: 2 })];
        let cop = start(Point { x: 0, y: 2 }, &cop_spawns);
        assert!(restore_mut(
            &cop,
            &cop_spawns,
            Wave::CURRENT,
            "COPBOT",
            json!({"warnings": 1, "cuffed": false, "asked": true}),
        )
        .is_err());
    }
}
