//! When the game calls the entries of BN's Lua data tables: examining, Lua
//! activities, recipes, spells, mutations and the lines of a conversation.
//! Everything is behind `gates::LUA_DATA_TABLES_ACTIONS`. A script error
//! becomes one message and only that callback is lost.

use super::{Subject, World};
use crate::mods::{Called, CraftResultParams, LuaActivity, Session};
use crate::{world::gates, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeSet, VecDeque};

/// Lua activities that one action may run, one after the other.
const MAX_ACTIVITIES: usize = 16;

impl World<'_> {
    fn lua_tables(&mut self) -> Option<&mut Session> {
        if !self.in_wave(gates::LUA_DATA_TABLES_ACTIONS) {
            return None;
        }
        self.lua_session.as_mut()
    }

    /// The `lua:NAME` of an `examine_action`: the furniture, else the terrain.
    fn lua_examine_name(&self, p: Point) -> Option<&str> {
        let cell = self.map.at(p)?;
        cell.furniture
            .and_then(|f| f.site.examine.as_deref())
            .or(cell.terrain.site.examine.as_deref())?
            .strip_prefix("lua:")
    }

    /// Whether a mod of this campaign answers the examination of a square.
    pub fn lua_examinable(&self, p: Point) -> bool {
        self.in_wave(gates::LUA_DATA_TABLES_ACTIONS)
            && self.lua_examine_name(p).is_some_and(|name| {
                self.lua_session
                    .as_ref()
                    .is_some_and(|s| s.has_entry("examine_functions", name))
            })
    }

    /// Whether a square within reach of the survivor can be examined.
    pub fn lua_examinable_nearby(&self) -> bool {
        let near = |d| self.player.neighbor(d);
        std::iter::once(self.player)
            .chain(crate::Direction::ALL.into_iter().filter_map(near))
            .any(|p| self.lua_examinable(p))
    }

    /// BN `iexamine::lua_examine`, and the activities that it assigns.
    pub fn lua_examine_at(&mut self, p: Point) -> Result<()> {
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(
            p == self.player
                || crate::Direction::ALL
                    .into_iter()
                    .any(|d| self.player.neighbor(d) == Some(p)),
            "too far to examine"
        );
        ensure!(self.lua_examinable(p), "nothing here to examine");
        let name = self.lua_examine_name(p).context("checked")?.to_owned();
        let cell = self.map.at(p).context("checked")?;
        let terrain = cell.terrain.id.clone();
        let furniture = cell.furniture.map(|f| f.id.clone());
        let pos = (p.x.into(), p.y.into(), self.elevation().into());
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        let called = next
            .lua_run(Subject::default(), |s, live| {
                s.call_examine(&name, pos, &terrain, furniture.as_deref(), live)
            })
            .flatten();
        next.lua_run_called(called);
        next.observe();
        *self = next;
        Ok(())
    }

    /// Run what a callback assigned. A failure becomes one message.
    fn lua_run_called(&mut self, called: Option<Called>) {
        let Some(called) = called else {
            return;
        };
        if called.activities.is_empty() {
            return;
        }
        if let Err(e) = self.lua_run_activities(called.activities.into()) {
            if let Some(session) = &mut self.lua_session {
                session.report_error(e);
            }
        }
    }

    /// Spend the time of each activity turn by turn, with `on_turn` after
    /// each and `on_finish` at the end. Danger stops an interruptable one.
    fn lua_run_activities(&mut self, mut queue: VecDeque<LuaActivity>) -> Result<()> {
        for _ in 0..MAX_ACTIVITIES {
            let Some(act) = queue.pop_front() else {
                return Ok(());
            };
            let tick = MOVES_PER_TURN;
            let mut left = self.elapsed_cost(act.turns.saturating_mul(tick));
            let mut harm = (self.damage_taken, self.blocked_damage);
            let mut stopped = false;
            self.damage_taken = 0;
            self.blocked_damage = 0;
            while left > 0 && self.hp > 0 && !stopped {
                let step = left.min(tick);
                let calm = self.advance_guided_activity(step, |_| true)?;
                harm.0 = harm.0.saturating_add(self.damage_taken);
                harm.1 = harm.1.saturating_add(self.blocked_damage);
                self.damage_taken = 0;
                self.blocked_damage = 0;
                left -= step;
                if !act.on_turn.is_empty() && self.hp > 0 {
                    let turns = left.div_ceil(tick);
                    if let Some(Some(c)) = self.lua_run(Subject::default(), |s, live| {
                        s.call_activity(&act.on_turn, &act, turns, live)
                    }) {
                        queue.extend(c.activities);
                    }
                }
                stopped = !calm && left > 0 && act.interruptable;
            }
            (self.damage_taken, self.blocked_damage) = harm;
            if self.hp == 0 {
                return Ok(());
            }
            let Some(session) = &mut self.lua_session else {
                return Ok(());
            };
            if stopped {
                session.notice("활동이 중단되었습니다. / The activity was interrupted.".into());
                return Ok(());
            }
            if !act.on_finish.is_empty() {
                if let Some(Some(c)) = self.lua_run(Subject::default(), |s, live| {
                    s.call_activity(&act.on_finish, &act, 0, live)
                }) {
                    queue.extend(c.activities);
                }
            }
        }
        ensure!(queue.is_empty(), "too many Lua activities in a row");
        Ok(())
    }

    /// BN `game.recipe_functions[id].on_craft`, after `on_craft_result`.
    pub(in crate::world) fn lua_recipe_crafted(&mut self, data: CraftResultParams<'_>) {
        if !self.in_wave(gates::LUA_DATA_TABLES_ACTIONS) {
            return;
        }
        let called = self
            .lua_run(Subject::default(), |s, live| s.call_recipe(data, live))
            .flatten();
        self.lua_run_called(called);
    }

    /// BN `on_try_cast`: a result that is false in Lua stops the cast.
    pub(in crate::world) fn lua_spell_try(&mut self, id: &str) -> bool {
        if !self.in_wave(gates::LUA_DATA_TABLES_ACTIONS) {
            return true;
        }
        self.lua_run(Subject::default(), |s, live| s.call_spell(id, None, live))
            .flatten()
            .map_or(true, |c| !c.falsy)
    }

    /// BN `on_cast`, after the spell took effect.
    pub(in crate::world) fn lua_spell_cast(&mut self, id: &str, target: Point) {
        if !self.in_wave(gates::LUA_DATA_TABLES_ACTIONS) {
            return;
        }
        let at = (target.x.into(), target.y.into(), self.elevation().into());
        let called = self
            .lua_run(Subject::default(), |s, live| {
                s.call_spell(id, Some(at), live)
            })
            .flatten();
        self.lua_run_called(called);
    }

    /// The traits held and, of those, the powers that are on.
    fn lua_trait_state(&self) -> (BTreeSet<String>, BTreeSet<String>) {
        let held: BTreeSet<String> = self.mutations().map(|m| m.id.clone()).collect();
        let on = held
            .iter()
            .filter(|id| self.mutation_powered(id))
            .cloned()
            .collect();
        (held, on)
    }

    /// Remember the traits, so that only later changes are told to the mods.
    pub(super) fn lua_trait_baseline(&mut self) {
        if !self
            .lua_tables()
            .is_some_and(|s| s.has_table("mutation_functions"))
        {
            return;
        }
        let state = self.lua_trait_state();
        if let Some(session) = &mut self.lua_session {
            session.traits = Some(state);
        }
    }

    /// BN gives the traits of a new character with `set_mutation`, which calls
    /// `on_gain`. A save from BN already had those calls.
    pub(super) fn lua_gain_starting_traits(&mut self) {
        if let Some(session) = &mut self.lua_session {
            if let Some((held, _)) = &mut session.traits {
                held.clear();
            }
        }
        self.lua_sync_mutations();
    }

    /// BN `game.mutation_functions`: `on_gain`, `on_loss`, `on_activate` and
    /// `on_deactivate`, for every change since the last look.
    pub(in crate::world) fn lua_sync_mutations(&mut self) {
        let Some(old) = self.lua_session.as_ref().and_then(|s| s.traits.as_ref()) else {
            return;
        };
        // Zero-allocation fast check covering active traits, mission rewards,
        // cancellation, body swaps, and powered toggles.
        let mut count = 0_usize;
        let same_held = self.mutations().all(|m| {
            count += 1;
            old.0.contains(&m.id)
        }) && count == old.0.len();
        let same_on = same_held
            && old
                .0
                .iter()
                .filter(|id| self.mutation_powered(id))
                .eq(old.1.iter());
        if same_on {
            return;
        }
        let now = self.lua_trait_state();
        let Some(session) = &mut self.lua_session else {
            return;
        };
        let Some(old_ref) = session.traits.as_mut() else {
            return;
        };
        let (old_held, old_on) = std::mem::replace(old_ref, now);
        let Some((now_held, now_on)) = self.lua_session.as_ref().and_then(|s| s.traits.as_ref())
        else {
            return;
        };
        let now_held = now_held.clone();
        let now_on = now_on.clone();
        let mut activities = VecDeque::new();
        for (field, ids) in [
            ("on_deactivate", old_on.difference(&now_on)),
            ("on_loss", old_held.difference(&now_held)),
            ("on_gain", now_held.difference(&old_held)),
            ("on_activate", now_on.difference(&old_on)),
        ] {
            for id in ids {
                if let Some(Some(c)) = self.lua_run(Subject::default(), |s, live| {
                    s.call_mutation(id, field, live)
                }) {
                    activities.extend(c.activities);
                }
            }
        }
        self.lua_run_called(Some(Called {
            activities: activities.into(),
            ..Called::default()
        }));
    }

    /// The use of a power. A toggle is told by the change of its state; any
    /// other power is activated each time it is used.
    pub(in crate::world) fn lua_mutation_used(&mut self, id: &str, toggle: bool) {
        if !toggle && self.in_wave(gates::LUA_DATA_TABLES_ACTIONS) {
            let called = self
                .lua_run(Subject::default(), |s, live| {
                    s.call_mutation(id, "on_activate", live)
                })
                .flatten();
            self.lua_run_called(called);
        }
        self.lua_sync_mutations();
    }

    /// BN `game.dialogue_functions`, keyed by the topic that the chosen line
    /// leads to. A returned string names the topic to go to instead.
    pub(in crate::world) fn lua_dialogue_next(&mut self, npc: u32, topic: &str) -> Option<String> {
        if !self.in_wave(gates::LUA_DATA_TABLES_ACTIONS) {
            return None;
        }
        let name = self.npc(npc)?.name.clone();
        let called = self
            .lua_run(Subject::npc(npc), |s, live| {
                s.call_dialogue(topic, &name, live)
            })
            .flatten();
        let redirect = called.as_ref().and_then(|c| c.text.clone());
        self.lua_run_called(called);
        redirect.filter(|r| !r.is_empty() && r != topic)
    }

    /// A script named a topic that no one has. The talk goes on as written.
    pub(in crate::world) fn lua_dialogue_unknown(&mut self, topic: &str) {
        if let Some(session) = &mut self.lua_session {
            session.report_error(anyhow::anyhow!("unsupported Lua dialogue topic {topic}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        mods::{Calls, Session},
        MapSpec, Point, Survivor, Wave, World,
    };

    /// What: a lost trait reaches `on_loss`. How: give a trait, take away the
    /// whole mutation state and let the mods look again.
    #[test]
    fn a_lost_trait_reaches_on_loss() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = &crate::Catalog::load_for_mission(&root).unwrap();
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_mutations(&["QUICK"]).unwrap();
        let script = "game.mutation_functions.QUICK = { on_loss = function(p) \
                      gdebug.log_info('lost ' .. p.trait_id:str()) end }";
        w.lua_session = Session::for_test("t", script, Calls::new(true, |_| true));
        w.lua_trait_baseline();
        w.mutations = None;
        w.lua_sync_mutations();
        let said: Vec<_> = w.lua_messages().collect();
        assert_eq!(said, ["t: lost QUICK"]);
    }
}
