//! Special attacks by the name that BN gives them. One line in `NAMED` of
//! `named/table.rs` is one attack. The choice between ready attacks, the cooldown, the cost, the
//! save and the notice for the player then need no further code.
//!
//! To add an attack, write a [`NamedAttack`] in a file of its own beside this
//! one and add its row to the table:
//!
//! - `prepare` looks and `perform` acts. Only `perform` can roll dice, with
//!   `World::combat_state().rolls`. Damage goes through the functions in
//!   `combat/targets.rs`.
//! - What an attack must remember about its monster goes in a type with
//!   [`Memory`]. Read it with [`Monster::recall`] and write it with
//!   [`World::set_attack_memory`]. State of another monster, such as a buff, takes a
//!   slot in `actor_state.rs` instead.
//! - The clock starts by itself. `World::set_attack_wait` shortens it and
//!   `World::switch_off_attack` ends an attack for good, for a rule with
//!   [`NamedAttack::switches_off`]. A used attack waits one second at least,
//!   also where BN declares no cooldown.
//!
//! The table is empty and nothing in play calls [`World::try_named_attack`]
//! until combat-attack-registry connects it.
#![cfg_attr(not(test), allow(dead_code))]

mod table;

use super::{Monster, World, SECOND};
use crate::{
    catalog::AttackDeclaration,
    world::{actor_state::Slot, combat::Target},
    Catalog, Map, MonsterDefinition, Point, SpecialAttack,
};
use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{borrow::Cow, collections::BTreeMap};
use table::NAMED;

/// The rule of one special attack.
pub(in crate::world) struct NamedAttack {
    pub(in crate::world) handles: Handles,
    /// The gate of the package in `world::gates`.
    pub(in crate::world) wave: u16,
    /// Shown to the player. It stands here, not in the client, so that an
    /// attack is complete in one place.
    pub(in crate::world) name: AttackText,
    /// Whether the settings of this species can be played, for example only
    /// a spell whose effect has a rule. A refused one counts as unsupported.
    pub(in crate::world) accepts: fn(&Catalog, &MonsterDefinition, &AttackDeclaration) -> bool,
    /// The longest wait after a use, in seconds. [`declared`] suits most.
    /// Less than one second counts as one.
    pub(in crate::world) cooldown: fn(&AttackDeclaration) -> u32,
    /// Decide whether the attack is possible now, at what and for how many
    /// moves. It is asked in every turn of a monster while the clock allows
    /// it, for friends and without a target too, so check the side here.
    pub(in crate::world) prepare: fn(&World<'_>, &Turn<'_>) -> Option<Plan>,
    /// Carry out the plan at once. The monster may die or change species.
    pub(in crate::world) perform: fn(&mut World<'_>, &Turn<'_>, &Plan) -> Performed,
    /// Whether `perform` ever calls `World::switch_off_attack`. A save
    /// cannot switch off another attack.
    pub(in crate::world) switches_off: bool,
    /// [`remembers`] of the type that the attack keeps in the save.
    pub(in crate::world) memory: Option<CheckMemory>,
}

/// Which declarations a rule is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Handles {
    /// One BN id, such as KAMIKAZE.
    Id(&'static str),
    /// Every attack of a data type, such as `spell`, whatever its id is.
    Actor(&'static str),
}

/// The moment of an attack.
#[derive(Clone, Copy)]
pub(in crate::world) struct Turn<'t> {
    /// Spawn slot of the monster, see `World::monster_index`.
    pub(in crate::world) slot: usize,
    pub(in crate::world) now: u64,
    /// Whom the monster fights and sees now, like BN's attack_target.
    pub(in crate::world) foe: Option<Target>,
    pub(in crate::world) attack: &'t AttackDeclaration,
}

/// What `prepare` found.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::world) struct Plan {
    /// Moves of the monster. They are paid only when the attack happens.
    pub(in crate::world) cost: u32,
    pub(in crate::world) target: Option<Target>,
    pub(in crate::world) square: Option<Point>,
}

/// What came of a plan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::world) enum Performed {
    /// Nothing happened: no moves, no cooldown and no notice, and another
    /// ready attack gets its chance. BN's functions return false for it,
    /// but also after a death, which is a `Yes` here.
    No,
    /// The player is told the name of the attack if the monster is in sight.
    Yes,
    /// As before, with a line about it. Words are heard from out of sight.
    Saying(AttackText),
}

/// What a monster did with its turn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum NamedTurn {
    /// It has no attack that is possible now.
    Idle,
    /// It keeps its moves for an attack that costs more than it has.
    Saving,
    Acted,
}

/// A text in both languages of the client.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttackText {
    pub ko: Cow<'static, str>,
    pub en: Cow<'static, str>,
}

impl AttackText {
    pub(in crate::world) const fn new(ko: &'static str, en: &'static str) -> Self {
        Self {
            ko: Cow::Borrowed(ko),
            en: Cow::Borrowed(en),
        }
    }
}

/// An attack of the last action that the survivor noticed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AttackNotice<'w> {
    /// Species of the attacker.
    pub attacker: &'w str,
    pub attack: &'w str,
    pub name: &'static AttackText,
    pub line: Option<&'w AttackText>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct SavedNotice {
    attacker: String,
    attack: String,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    line: Option<AttackText>,
}

/// A long wait keeps only the newest ones.
const NOTICES: usize = 8;

/// What one attack remembers about its monster. It is lost when the monster
/// changes species and goes along to another map, so it may not name squares
/// or spawn slots. A monster with a memory does not return to a horde.
pub(in crate::world) trait Memory: Serialize + DeserializeOwned {
    /// Refuse a state that play cannot reach. `now` is the clock of the
    /// monster's own map, which stands still while the player is elsewhere.
    fn validate(
        &self,
        world: &World<'_>,
        map: &Map<'_>,
        actor: &Monster<'_>,
        now: u64,
    ) -> Result<()>;
}

type CheckMemory = fn(&Value, &World<'_>, &Map<'_>, &Monster<'_>, u64) -> Result<()>;

/// For [`NamedAttack::memory`].
pub(in crate::world) fn remembers<T: Memory>(
    saved: &Value,
    world: &World<'_>,
    map: &Map<'_>,
    actor: &Monster<'_>,
    now: u64,
) -> Result<()> {
    T::deserialize(saved)
        .context("unknown attack memory")?
        .validate(world, map, actor, now)
}

/// For [`NamedAttack::cooldown`].
pub(in crate::world) fn declared(attack: &AttackDeclaration) -> u32 {
    attack.cooldown
}

/// In seconds. With no wait at all, an attack without a cost would be ready
/// again at the moment of its use.
fn longest_wait(rule: &NamedAttack, attack: &AttackDeclaration) -> u32 {
    (rule.cooldown)(attack).max(1)
}

/// For [`NamedAttack::accepts`].
pub(in crate::world) fn always(_: &Catalog, _: &MonsterDefinition, _: &AttackDeclaration) -> bool {
    true
}

/// The rule for an attack of this species, whatever the wave of the game is.
/// None means that CRT does not support it.
pub(in crate::world) fn rule(
    data: &Catalog,
    def: &MonsterDefinition,
    attack: &AttackDeclaration,
) -> Option<&'static NamedAttack> {
    NAMED.iter().copied().find(|rule| {
        let fits = match rule.handles {
            Handles::Id(id) => attack.id == id,
            Handles::Actor(actor) => attack.actor.as_deref() == Some(actor),
        };
        fits && (rule.accepts)(data, def, attack)
    })
}

/// The slot of one monster in `actor_state.rs`, by attack id.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(in crate::world) struct AttackStates(BTreeMap<String, AttackState>);

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct AttackState {
    #[serde(skip_serializing_if = "super::zero")]
    ready_at: u64,
    #[serde(skip_serializing_if = "super::unset")]
    off: bool,
    #[serde(
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    memory: Option<Value>,
}

impl Slot for AttackStates {
    /// Each attack has its own wave, which `validate` asks for.
    fn wave(&self) -> u16 {
        0
    }

    fn validate(
        &self,
        world: &World<'_>,
        map: &Map<'_>,
        actor: &Monster<'_>,
        now: u64,
    ) -> Result<()> {
        let def = world
            .monster_definition(actor.kind)
            .context("unknown attacker")?;
        ensure!(!self.0.is_empty(), "empty attack state");
        for (id, state) in &self.0 {
            let (rule, attack) = world.named_rule(def, id).context("unknown named attack")?;
            // Only a rule that can switch itself off has `off` in play.
            ensure!(
                !state.off || rule.switches_off,
                "attack that cannot be switched off"
            );
            let longest = u64::from(longest_wait(rule, attack)) * SECOND;
            ensure!(
                *state != AttackState::default() && state.ready_at <= now.saturating_add(longest),
                "invalid clock of a named attack"
            );
            if let Some(memory) = &state.memory {
                let check = rule.memory.context("attack without a memory")?;
                check(memory, world, map, actor, now)?;
            }
        }
        Ok(())
    }

    /// monster::poly forgets all special attacks.
    fn survives(&self, _: &MonsterDefinition) -> bool {
        false
    }

    fn travels(&self) -> bool {
        true
    }

    fn settled(&self, now: u64) -> bool {
        self.0
            .values()
            .all(|state| state.ready_at <= now && !state.off && state.memory.is_none())
    }
}

impl Monster<'_> {
    fn attack_state(&self, id: &str) -> Option<&AttackState> {
        self.timers.state.attacks.as_ref()?.0.get(id)
    }

    /// The memory of an attack. A monster that just died still has it.
    pub(in crate::world) fn recall<T: Memory>(&self, id: &str) -> Option<T> {
        let memory = self.attack_state(id)?.memory.as_ref()?;
        Some(T::deserialize(memory).expect("checked attack memory"))
    }

    fn edit_attack(&mut self, id: &str, edit: impl FnOnce(&mut AttackState)) {
        let slot = &mut self.timers.state.attacks;
        let states = &mut slot.get_or_insert_with(Default::default).0;
        edit(states.entry(id.to_owned()).or_default());
        states.retain(|_, state| *state != AttackState::default());
        if states.is_empty() {
            *slot = None;
        }
    }
}

impl<'a> World<'a> {
    /// The attack of this species that the rules of this game know.
    fn named_rule(
        &self,
        def: &'a MonsterDefinition,
        id: &str,
    ) -> Option<(&'static NamedAttack, &'a AttackDeclaration)> {
        let attack = def.tactics.declared.get(id)?;
        let rule = rule(self.map.catalog(), def, attack)?;
        self.in_wave(rule.wave).then_some((rule, attack))
    }

    /// The monster, if it is alive and has this attack.
    fn attacker(&self, slot: usize, id: &str) -> Option<(usize, &'static NamedAttack, u32)> {
        let index = self.monster_index(slot)?;
        let def = self.monster_definition(self.zombies[index].kind)?;
        let (rule, attack) = self.named_rule(def, id)?;
        Some((index, rule, longest_wait(rule, attack)))
    }

    /// Replace the memory of an attack. None clears it. A monster without
    /// the attack, for example after a change of species, stays as it is.
    pub(in crate::world) fn set_attack_memory<T: Memory>(
        &mut self,
        slot: usize,
        id: &str,
        memory: Option<&T>,
    ) {
        if let Some((index, rule, _)) = self.attacker(slot, id) {
            debug_assert!(rule.memory.is_some(), "{id} has no memory in its rule");
            let memory = memory.map(|m| serde_json::to_value(m).expect("plain attack memory"));
            self.zombies[index].edit_attack(id, |state| state.memory = memory);
        }
    }

    /// Let an attack wait from now on, at most as long as after a use. The
    /// id can also be one of [`SpecialAttack`], such as BITE.
    pub(in crate::world) fn set_attack_wait(
        &mut self,
        slot: usize,
        id: &str,
        now: u64,
        seconds: u32,
    ) {
        let until = |longest: u32| now.saturating_add(u64::from(seconds.min(longest)) * SECOND);
        if let Some((index, _, longest)) = self.attacker(slot, id) {
            self.zombies[index].edit_attack(id, |state| state.ready_at = until(longest));
            return;
        }
        let (advanced, effects) = (
            self.advanced_tactics_enabled(),
            self.combat_effects_enabled(),
        );
        let known = SpecialAttack::from_bn_id(id).zip(self.monster_index(slot));
        if let Some((kind, index)) = known {
            let def = self.monster_definition(self.zombies[index].kind);
            let timing = def.and_then(|def| def.tactics.timing(kind, advanced, effects));
            if let Some(timing) = timing {
                let ready = &mut self.zombies[index].timers.ready;
                ready.insert(kind, until(timing.cooldown));
            }
        }
    }

    /// The monster never uses this attack again, for example without ammo.
    pub(in crate::world) fn switch_off_attack(&mut self, slot: usize, id: &str) {
        if let Some((index, rule, _)) = self.attacker(slot, id) {
            debug_assert!(rule.switches_off, "{id} never switches off in its rule");
            self.zombies[index].edit_attack(id, |state| state.off = true);
        }
    }

    /// Use one of the attacks that are ready. BN tries them in random order
    /// until one happens. With several ready, the order takes dice, also when
    /// none of them happens.
    pub(in crate::world) fn try_named_attack(
        &mut self,
        slot: usize,
        now: u64,
        foe: Option<Target>,
    ) -> NamedTurn {
        let Some(index) = self.monster_index(slot) else {
            return NamedTurn::Idle;
        };
        let actor = &self.zombies[index];
        let Some(def) = self.monster_definition(actor.kind) else {
            return NamedTurn::Idle;
        };
        let mut ready: Vec<_> = def
            .tactics
            .declared
            .keys()
            .filter(|id| {
                let state = actor.attack_state(id);
                state.map_or(true, |state| state.ready_at <= now && !state.off)
            })
            .filter_map(|id| self.named_rule(def, id))
            .collect();
        while !ready.is_empty() {
            let pick = if ready.len() == 1 {
                0
            } else {
                self.combat_state().rolls.below(ready.len() as u64) as usize
            };
            let (rule, attack) = ready.remove(pick);
            let turn = Turn {
                slot,
                now,
                foe,
                attack,
            };
            let Some(plan) = (rule.prepare)(self, &turn) else {
                continue;
            };
            let actor = &mut self.zombies[index];
            let (from, before) = (actor.position, actor.credit);
            if !actor.spend(plan.cost) {
                return NamedTurn::Saving;
            }
            let paid = before - actor.credit;
            let waited = actor.attack_state(&attack.id).map_or(0, |s| s.ready_at);
            let in_sight = self.can_see(from);
            // Start the clock first, so that the attack itself can change it.
            self.set_attack_wait(slot, &attack.id, now, u32::MAX);
            let line = match (rule.perform)(self, &turn, &plan) {
                Performed::No => {
                    let index = self.monster_index(slot).expect("nothing happened");
                    let actor = &mut self.zombies[index];
                    actor.credit += paid;
                    actor.edit_attack(&attack.id, |state| state.ready_at = waited);
                    continue;
                }
                Performed::Yes => None,
                Performed::Saying(line) => Some(line),
            };
            if in_sight || line.is_some() {
                self.notice(SavedNotice {
                    attacker: def.id.clone(),
                    attack: attack.id.clone(),
                    line,
                });
            }
            return NamedTurn::Acted;
        }
        NamedTurn::Idle
    }

    fn notice(&mut self, notice: SavedNotice) {
        if let Some(state) = &mut self.tactics {
            if state.notices.len() == NOTICES {
                state.notices.remove(0);
            }
            state.notices.push(notice);
        }
    }

    fn read_notice<'w>(&self, saved: &'w SavedNotice) -> Option<AttackNotice<'w>> {
        let def = self.map.catalog().monster_definition(&saved.attacker)?;
        let (rule, _) = self.named_rule(def, &saved.attack)?;
        Some(AttackNotice {
            attacker: &saved.attacker,
            attack: &saved.attack,
            name: &rule.name,
            line: saved.line.as_ref(),
        })
    }

    /// The named attacks that the survivor noticed in the last action,
    /// oldest first.
    pub fn attack_notices(&self) -> impl Iterator<Item = AttackNotice<'_>> {
        let saved = self.tactics.iter().flat_map(|state| &state.notices);
        saved.filter_map(|notice| self.read_notice(notice))
    }

    pub(super) fn check_notices(&self, saved: &[SavedNotice]) -> Result<()> {
        ensure!(
            saved.len() <= NOTICES && saved.iter().all(|n| self.read_notice(n).is_some()),
            "invalid notice of an attack"
        );
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{MapSpec, Survivor, Wave, WorldSnapshot};
    use serde_json::json;

    /// An example of a whole attack. The first use lights a fuse, the next
    /// one burns it down with a bang and leaves the monster without a bomb.
    pub(super) const FUSE: NamedAttack = NamedAttack {
        handles: Handles::Id("TEST_FUSE"),
        wave: 1,
        name: AttackText::new("시험 도화선", "Test fuse"),
        accepts: |_, _, attack| attack.read::<Settings>().is_ok(),
        cooldown: declared,
        switches_off: true,
        prepare: |world, turn| {
            let actor = &world.zombies[world.monster_index(turn.slot)?];
            let target = turn.foe?;
            let reach = turn.attack.read::<Settings>().ok()?.reach;
            let near = world.distance_to(actor.position, world.target_square(target)?) <= reach;
            near.then_some(Plan {
                cost: 40,
                target: Some(target),
                square: None,
            })
        },
        perform: |world, turn, plan| {
            assert_eq!(plan.target, Some(Target::Player));
            let id = &turn.attack.id;
            let index = world.monster_index(turn.slot).unwrap();
            if world.zombies[index].recall::<Fuse>(id).is_some() {
                world.set_attack_memory::<Fuse>(turn.slot, id, None);
                world.switch_off_attack(turn.slot, id);
                return Performed::Saying(AttackText::new("쾅!", "Bang!"));
            }
            let lit = Fuse { lit_at: turn.now };
            world.set_attack_memory(turn.slot, id, Some(&lit));
            Performed::Yes
        },
        memory: Some(remembers::<Fuse>),
    };

    /// Every attack of one data type. It fails in the first second.
    pub(super) const HICCUP: NamedAttack = NamedAttack {
        handles: Handles::Actor("test_hiccup"),
        wave: 1,
        name: AttackText::new("시험 딸꾹질", "Test hiccup"),
        accepts: always,
        cooldown: declared,
        switches_off: false,
        prepare: |_, turn| {
            let cost = turn.attack.read::<Hiccup>().ok()?.cost;
            Some(Plan {
                cost,
                ..Plan::default()
            })
        },
        perform: |_, turn, _| match turn.now {
            0..=99 => Performed::No,
            _ => Performed::Yes,
        },
        memory: None,
    };

    #[derive(Deserialize)]
    struct Settings {
        reach: u16,
    }

    #[derive(Deserialize)]
    struct Hiccup {
        #[serde(default = "ten")]
        cost: u32,
    }

    fn ten() -> u32 {
        10
    }

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fuse {
        lit_at: u64,
    }

    impl Memory for Fuse {
        fn validate(&self, _: &World<'_>, _: &Map<'_>, _: &Monster<'_>, now: u64) -> Result<()> {
            ensure!(self.lit_at <= now, "a fuse from the future");
            Ok(())
        }
    }

    fn data() -> &'static Catalog {
        static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
        DATA.get_or_init(|| {
            let rows = json!([
                {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
                {"type":"MONSTER","id":"bomber","hp":8,"speed":0},
                {"type":"MONSTER","id":"drunk","hp":8,"speed":0},
                {"type":"MONSTER","id":"walker","hp":8,"speed":0},
                {"type":"MONSTER","id":"choir","hp":8,"speed":0},
                {"type":"MONSTER","id":"eager","hp":8,"speed":0}
            ]);
            let mut data = Catalog::from_json(&rows.to_string()).unwrap();
            let hiccup = Some("test_hiccup");
            for (monster, id, actor, cooldown, cost) in [
                ("bomber", "TEST_FUSE", None, 5, None),
                ("bomber", "UNKNOWN", None, 5, None),
                ("drunk", "loud_hiccup", hiccup, 5, None),
                ("choir", "alto", hiccup, 5, None),
                ("choir", "bass", hiccup, 5, None),
                ("choir", "tenor", hiccup, 5, None),
                ("eager", "free_hiccup", hiccup, 0, Some(0)),
            ] {
                let mut settings = json!({"id":id,"reach":2});
                if let Some(cost) = cost {
                    settings["cost"] = json!(cost);
                }
                let attack = AttackDeclaration {
                    id: id.into(),
                    actor: actor.map(str::to_owned),
                    cooldown,
                    settings,
                };
                data.declare_attack(monster, attack);
            }
            data
        })
    }

    /// The survivor stands two squares from a monster with 100 moves.
    fn yard(wave: Option<Wave>) -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["......"],"fill_ter":"t_dirt"})).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.spawn_monster(Point { x: 3, y: 0 }, "bomber").unwrap();
        w.zombies[0].credit = 100 * SECOND;
        w
    }

    fn save(w: &World<'_>) -> Value {
        serde_json::to_value(w.snapshot().unwrap()).unwrap()
    }

    fn load(wave: Option<Wave>, saved: Value) -> Result<World<'static>> {
        restore(yard(wave), saved)
    }

    fn restore(mut fresh: World<'static>, saved: Value) -> Result<World<'static>> {
        let saved: WorldSnapshot = serde_json::from_value(saved)?;
        fresh.restore_snapshot(&saved, |_| unreachable!())?;
        Ok(fresh)
    }

    fn attack(w: &mut World<'_>, now: u64) -> NamedTurn {
        w.try_named_attack(0, now, Some(Target::Player))
    }

    fn heard(w: &World<'_>) -> Vec<(String, Option<String>)> {
        let notices = w.attack_notices();
        notices
            .map(|n| (n.name.en.to_string(), n.line.map(|l| l.en.to_string())))
            .collect()
    }

    /// Two rules for one attack would hide each other, and a rule of a wave
    /// that is not open could never be used.
    #[test]
    fn every_rule_is_unique_and_open() {
        for (i, rule) in NAMED.iter().enumerate() {
            assert!(NAMED[i + 1..].iter().all(|r| r.handles != rule.handles));
            assert!(Wave::CURRENT.reaches(rule.wave), "{:?}", rule.handles);
            if let Handles::Id(id) = rule.handles {
                assert_eq!(SpecialAttack::from_bn_id(id), None, "{id} has two rules");
            }
        }
    }

    /// Play the example from the first use to the last. In between, save it
    /// and go on with the copy: cost, clock, memory and notice must be the
    /// same. The attack without a rule never has a turn.
    #[test]
    fn one_line_makes_a_whole_attack() {
        let wave = Some(Wave::CURRENT);
        let mut w = yard(wave);
        let untouched = save(&w);
        assert_eq!(w.try_named_attack(0, 0, None), NamedTurn::Idle);
        assert_eq!(save(&w), untouched);
        assert_eq!(attack(&mut w, 0), NamedTurn::Acted);
        assert_eq!(w.zombies[0].credit, 60 * SECOND);
        assert_eq!(heard(&w), [("Test fuse".to_owned(), None)]);
        let saved = save(&w);
        assert_eq!(
            saved["zones"][0]["monsters"][0]["timers"]["state"],
            json!({"attacks":{"TEST_FUSE":{"ready_at":500,"memory":{"lit_at":0}}}})
        );
        let mut copy = load(wave, saved).unwrap();
        for w in [&mut w, &mut copy] {
            assert_eq!(attack(w, 499), NamedTurn::Idle);
            assert!(!w.zombies[0].timers.can_rejoin_horde(500));
            w.zombies[0].credit = 0;
            assert_eq!(attack(w, 500), NamedTurn::Saving);
            w.zombies[0].credit = 40 * SECOND;
            assert_eq!(attack(w, 500), NamedTurn::Acted);
            assert!(w.zombies[0].recall::<Fuse>("TEST_FUSE").is_none());
            assert_eq!(attack(w, 9000), NamedTurn::Idle);
            let bang = ("Test fuse".to_owned(), Some("Bang!".to_owned()));
            assert_eq!(heard(w)[1], bang);
        }
        assert_eq!(copy.monsters(), w.monsters());
        w.clear_action_feedback();
        assert!(heard(&w).is_empty());
        w.zombies[0].transform(data().monster_definition("walker").unwrap());
        assert!(w.zombies[0].timers.state.empty());
    }

    /// A rule for a data type finds an attack with an id of its own. While
    /// the attack fails, it costs nothing and leaves no trace.
    #[test]
    fn a_failed_attack_leaves_no_trace() {
        let mut w = yard(Some(Wave::CURRENT));
        w.spawn_monster(Point { x: 5, y: 0 }, "drunk").unwrap();
        w.zombies[1].credit = 100 * SECOND;
        let untouched = save(&w);
        assert_eq!(w.try_named_attack(1, 99, None), NamedTurn::Idle);
        assert_eq!(save(&w), untouched);
        assert_eq!(w.try_named_attack(1, 100, None), NamedTurn::Acted);
        assert_eq!(w.zombies[1].credit, 90 * SECOND);
        let notice = w.attack_notices().next().unwrap();
        assert_eq!((notice.attacker, notice.attack), ("drunk", "loud_hiccup"));
        assert_eq!(notice.name, &HICCUP.name);
        w.set_attack_wait(1, "loud_hiccup", 100, 2);
        assert_eq!(w.try_named_attack(1, 299, None), NamedTurn::Idle);
        assert_eq!(w.try_named_attack(1, 300, None), NamedTurn::Acted);
    }

    fn with_species(species: &str) -> World<'static> {
        let mut w = yard(Some(Wave::CURRENT));
        w.spawn_monster(Point { x: 5, y: 0 }, species).unwrap();
        w.zombies[1].credit = 100 * SECOND;
        w
    }

    /// Three attacks are ready at once. Each call uses one that still is,
    /// in an order from the combat dice, so a loaded copy takes the same one.
    #[test]
    fn one_of_several_ready_attacks_is_chosen() {
        let used = |w: &World<'_>| {
            let notices = w.attack_notices();
            notices.map(|n| n.attack.to_owned()).collect::<Vec<_>>()
        };
        let mut w = with_species("choir");
        let mut copy = restore(with_species("choir"), save(&w)).unwrap();
        for w in [&mut w, &mut copy] {
            for _ in 0..3 {
                assert_eq!(w.try_named_attack(1, 100, None), NamedTurn::Acted);
            }
            assert_eq!(w.try_named_attack(1, 100, None), NamedTurn::Idle);
        }
        assert_eq!(used(&w), used(&copy));
        let mut all = used(&w);
        all.sort();
        assert_eq!(all, ["alto", "bass", "tenor"]);
        assert_eq!(w.zombies[1].credit, 70 * SECOND);
    }

    /// BN declares some attacks without a cooldown. One that costs nothing
    /// would then be used again and again at one moment, so it waits a second.
    #[test]
    fn a_free_attack_without_a_cooldown_is_not_ready_at_once() {
        let mut w = with_species("eager");
        assert_eq!(w.try_named_attack(1, 100, None), NamedTurn::Acted);
        assert_eq!(w.try_named_attack(1, 100, None), NamedTurn::Idle);
        w.advance_time(100).unwrap();
        assert!(restore(with_species("eager"), save(&w)).is_ok());
        assert_eq!(w.try_named_attack(1, 100 + SECOND, None), NamedTurn::Acted);
    }

    /// Branches that add a rule add a row at the same time. Git keeps the
    /// lines of both only for a table with `merge=union`, and each row must be
    /// one whole line.
    #[test]
    fn rows_of_two_rules_merge() {
        let attributes = include_str!("../../../../../.gitattributes");
        let rule = "crates/crt-core/src/world/tactics/named/table.rs merge=union";
        assert!(attributes.lines().any(|line| line == rule));
        let source = include_str!("named/table.rs");
        let (head, rest) = source.split_once("&[&NamedAttack] = &[\n").unwrap();
        assert!(head.contains("\n#[rustfmt::skip]\n"));
        let (rows, _) = rest.split_once("\n];\n").unwrap();
        for row in rows.lines().map(str::trim) {
            let whole = row.ends_with(',') && row.matches('&').count() == 1;
            assert!(whole || row.starts_with("//"), "{row}");
        }
    }

    /// Edit a save in ways that play cannot produce. A game from before the
    /// wave of the attack neither uses it nor accepts its state.
    #[test]
    fn older_games_and_impossible_states_have_no_attack() {
        let start = |wave, state: Value| {
            let mut saved = save(&yard(wave));
            saved["zones"][0]["monsters"][0]["timers"] =
                json!({"ready":{},"holding_until":0,"state":{"attacks":state}});
            load(wave, saved)
                .map(drop)
                .map_err(|e| e.root_cause().to_string())
        };
        let now = Some(Wave::CURRENT);
        let first = Wave::of_release("0.207.0");
        let fuse = |state: Value| json!({"TEST_FUSE":state});
        assert_eq!(start(now, fuse(json!({"off":true}))), Ok(()));
        for (wave, state, error) in [
            (now, json!({}), "empty attack state"),
            (now, json!({"UNKNOWN":{"off":true}}), "unknown named attack"),
            (first, fuse(json!({"off":true})), "unknown named attack"),
            (
                None,
                fuse(json!({"off":true})),
                "monster state without its rules",
            ),
            (
                now,
                fuse(json!({"ready_at":501})),
                "invalid clock of a named attack",
            ),
            (now, fuse(json!({})), "invalid clock of a named attack"),
            (
                now,
                fuse(json!({"memory":{"lit_at":1}})),
                "a fuse from the future",
            ),
        ] {
            assert_eq!(start(wave, state), Err(error.to_owned()));
        }
        for wave in [None, first] {
            assert_eq!(attack(&mut yard(wave), 0), NamedTurn::Idle);
        }
        // The rule of the hiccup never switches it off.
        let mut saved = save(&with_species("drunk"));
        saved["zones"][0]["monsters"][1]["timers"] = json!({"ready":{},"holding_until":0,
            "state":{"attacks":{"loud_hiccup":{"off":true}}}});
        let error = restore(with_species("drunk"), saved).map(drop).unwrap_err();
        let cause = error.root_cause().to_string();
        assert_eq!(cause, "attack that cannot be switched off");
        let mut saved = save(&yard(now));
        saved["tactics"]["notices"] = json!([{"attacker":"walker","attack":"TEST_FUSE"}]);
        assert!(load(now, saved).is_err());
    }
}
