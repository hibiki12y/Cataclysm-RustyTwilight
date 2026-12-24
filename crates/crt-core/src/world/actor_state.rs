//! What single features remember about one monster. A feature adds one line
//! to the table below and answers the questions of [`Slot`] beside its own
//! rules. Saving, restoring, species changes, map changes and hordes then
//! need no further code. An unused slot is not written, so a monster without
//! any of this state saves as it did before the table existed.

use super::{Monster, World};
use crate::{Map, MonsterDefinition};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

/// The state of one feature on one monster.
pub(super) trait Slot {
    /// The rule wave that brought the feature. Older games refuse the state.
    fn wave(&self) -> u16;
    /// Refuse a state that play cannot reach. `now` is the clock of the
    /// monster's own map, which stands still while the player is elsewhere.
    fn validate(
        &self,
        world: &World<'_>,
        map: &Map<'_>,
        actor: &Monster<'_>,
        now: u64,
    ) -> Result<()>;
    /// Keep the state when the monster turns into another species.
    fn survives(&self, def: &MonsterDefinition) -> bool;
    /// Keep the state on another map. Squares and spawn numbers mean nothing there.
    fn travels(&self) -> bool;
    /// Whether forgetting the state changes nothing any more. A monster that
    /// returns to a roaming horde keeps only its health.
    fn settled(&self, _now: u64) -> bool {
        false
    }
    /// The monster spent `by` moves since `caught` inside a carrier. A state
    /// with an end that was still to come moves it by that time.
    fn postpone(&mut self, _caught: u64, _by: u64) {}
}

fn filled<const N: usize>(slots: [Option<&dyn Slot>; N]) -> impl Iterator<Item = &dyn Slot> {
    slots.into_iter().flatten()
}

macro_rules! slots {
    ($($(#[cfg($cfg:meta)])? $name:ident: $state:ty,)*) => {
        /// Every field is one feature's own state, boxed because most
        /// monsters have none.
        #[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub(super) struct ActorState {
            $($(#[cfg($cfg)])?
            #[serde(
                default,
                deserialize_with = "crate::present",
                skip_serializing_if = "Option::is_none"
            )]
            pub(super) $name: Option<Box<$state>>,)*
        }

        impl ActorState {
            fn slots(&self) -> impl Iterator<Item = &dyn Slot> {
                filled([$($(#[cfg($cfg)])? self.$name.as_deref().map(|s| s as &dyn Slot),)*])
            }

            pub(super) fn postpone(&mut self, caught: u64, by: u64) {
                // Also used while the table is empty.
                let _ = (caught, by);
                $($(#[cfg($cfg)])?
                if let Some(slot) = &mut self.$name {
                    slot.postpone(caught, by);
                })*
            }

            fn retain(&mut self, keep: impl Fn(&dyn Slot) -> bool) {
                // Also used while the table is empty.
                let _ = &keep;
                $($(#[cfg($cfg)])?
                {
                    self.$name = self.$name.take().filter(|s| keep(s.as_ref()));
                })*
            }
        }
    };
}

slots! {
    attacks: super::tactics::AttackStates,
    mood: super::mood::Temperament,
    grudges: super::mood::Grudges,
    conditions: super::conditions::Conditions,
    retreat: super::chase::gait::Retreat,
    shoved: super::chase::gait::Shoved,
    pushed: super::chase::gait::Pushed,
    buried: super::chase::gait::Buried,
    route: super::chase::gait::Route,
    wander: super::bn_save::monsters::pursuit::Wander,
    summon_limit: super::bn_save::monsters::pursuit::SummonLimit,
    drag: super::bn_save::monsters::pursuit::Drag,
    swarm: super::tactics::swarm::SwarmState,
    command_buff: super::tactics::support::CommandBuff,
    fuse_growth: super::tactics::support::FuseGrowth,
    #[cfg(test)] mark: tests::Mark,
    #[cfg(test)] goal: tests::Goal,
}

impl ActorState {
    pub(super) fn empty(&self) -> bool {
        self.slots().next().is_none()
    }

    pub(super) fn settled(&self, now: u64) -> bool {
        self.slots().all(|slot| slot.settled(now))
    }

    pub(super) fn change_species(&mut self, def: &MonsterDefinition) {
        self.retain(|slot| slot.survives(def));
    }

    pub(super) fn leave_map(&mut self) {
        self.retain(|slot| slot.travels());
    }

    pub(super) fn validate(
        &self,
        world: &World<'_>,
        map: &Map<'_>,
        actor: &Monster<'_>,
        now: u64,
    ) -> Result<()> {
        self.slots().try_for_each(|slot| {
            ensure!(
                world.in_wave(slot.wave()),
                "monster state without its rules"
            );
            slot.validate(world, map, actor, now)
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Point, Wave, WorldSnapshot};
    use serde_json::{json, Value};
    use std::sync::OnceLock;

    /// Lasts through every change, until a set time.
    #[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(in crate::world) struct Mark {
        until: u64,
    }

    impl Slot for Mark {
        fn wave(&self) -> u16 {
            1
        }
        fn validate(&self, _: &World<'_>, _: &Map<'_>, _: &Monster<'_>, now: u64) -> Result<()> {
            ensure!(self.until <= now + 1000, "invalid mark");
            Ok(())
        }
        fn survives(&self, _: &MonsterDefinition) -> bool {
            true
        }
        fn travels(&self) -> bool {
            true
        }
        fn settled(&self, now: u64) -> bool {
            self.until <= now
        }
    }

    /// A square of this map that only a walking species can want.
    #[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(in crate::world) struct Goal {
        at: Point,
    }

    impl Slot for Goal {
        fn wave(&self) -> u16 {
            1
        }
        fn validate(&self, _: &World<'_>, map: &Map<'_>, m: &Monster<'_>, _: u64) -> Result<()> {
            ensure!(
                map.at(self.at).is_some() && self.at != m.position,
                "invalid goal"
            );
            Ok(())
        }
        fn survives(&self, def: &MonsterDefinition) -> bool {
            !def.flags.contains("IMMOBILE")
        }
        fn travels(&self) -> bool {
            false
        }
    }

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::from_json(
                &json!([
                    {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
                    {"type":"MONSTER","id":"walker","hp":8,"speed":0},
                    {"type":"MONSTER","id":"post","hp":8,"speed":0,"flags":["IMMOBILE"]}
                ])
                .to_string(),
            )
            .unwrap()
        })
    }

    fn yard(wave: Option<Wave>) -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["......"],"fill_ter":"t_dirt"})).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.spawn_monster(Point { x: 4, y: 0 }, "walker").unwrap();
        w
    }

    fn save(w: &World<'_>) -> Value {
        serde_json::to_value(w.snapshot().unwrap()).unwrap()
    }

    fn load(mut fresh: World<'static>, saved: Value) -> Result<World<'static>> {
        let saved: WorldSnapshot = serde_json::from_value(saved)?;
        fresh.restore_snapshot(&saved, |_| unreachable!())?;
        Ok(fresh)
    }

    fn timers(saved: &mut Value) -> &mut Value {
        &mut saved["zones"][0]["monsters"][0]["timers"]
    }

    /// Give a monster two kinds of state, save while both are running and go
    /// on from the copy. The original and the copy must stay the same. Once
    /// the slots are cleared the save must hold no trace of them.
    #[test]
    fn a_slot_is_saved_only_while_it_is_filled() {
        let mut w = yard(Some(Wave::CURRENT));
        assert!(timers(&mut save(&w)).is_null());
        w.advance_time(100).unwrap();
        let state = &mut w.zombies[0].timers.state;
        state.mark = Some(Box::new(Mark { until: 700 }));
        state.goal = Some(Box::new(Goal {
            at: Point { x: 1, y: 0 },
        }));
        assert_eq!(
            timers(&mut save(&w))["state"],
            json!({"mark":{"until":700},"goal":{"at":{"x":1,"y":0}}})
        );
        let mut copy = load(yard(Some(Wave::CURRENT)), save(&w)).unwrap();
        assert_eq!(copy.monsters(), w.monsters());
        for w in [&mut w, &mut copy] {
            w.advance_time(600).unwrap();
        }
        assert_eq!(save(&copy), save(&w));
        w.zombies[0].timers.state = Default::default();
        assert!(timers(&mut save(&w)).is_null());
    }

    /// Edit a save in ways that play cannot produce. A game from before the
    /// rule wave must refuse the state even when its values are possible.
    #[test]
    fn impossible_state_and_older_games_are_refused() {
        let start = |wave, state: Value| {
            let mut saved = save(&yard(wave));
            *timers(&mut saved) = json!({"ready":{},"holding_until":0,"state":state});
            load(yard(wave), saved)
                .map(drop)
                .map_err(|e| e.root_cause().to_string())
        };
        let now = Some(Wave::CURRENT);
        assert_eq!(start(now, json!({"mark":{"until":1000}})), Ok(()));
        for (wave, state, error) in [
            (now, json!({"mark":{"until":1001}}), "invalid mark"),
            (now, json!({"goal":{"at":{"x":4,"y":0}}}), "invalid goal"),
            (now, json!({"goal":{"at":{"x":9,"y":0}}}), "invalid goal"),
            (
                None,
                json!({"mark":{"until":1}}),
                "monster state without its rules",
            ),
        ] {
            assert_eq!(start(wave, state), Err(error.to_owned()));
        }
        assert!(start(now, json!({"later":{}})).is_err());
        assert!(start(now, json!({"mark":null})).is_err());
    }

    /// Each feature decides what outlives a new species, a new map and a
    /// return to a horde. The mark stays and the goal goes, and the horde
    /// takes the monster only when nothing is left to forget.
    #[test]
    fn every_slot_decides_what_it_outlives() {
        let mut w = yard(Some(Wave::CURRENT));
        let state = &mut w.zombies[0].timers.state;
        state.mark = Some(Box::new(Mark { until: 50 }));
        state.goal = Some(Box::new(Goal {
            at: Point { x: 1, y: 0 },
        }));
        let marked = |m: &Monster<'_>| {
            assert!(m.timers.state.mark.is_some() && m.timers.state.goal.is_none());
        };
        let mut grown = w.zombies[0].clone();
        grown.transform(data().monster_definition("walker").unwrap());
        assert_eq!(grown.timers.state, w.zombies[0].timers.state);
        grown.transform(data().monster_definition("post").unwrap());
        marked(&grown);
        let mut moved = w.zombies[0].clone();
        assert!(!moved.timers.can_rejoin_horde(50));
        moved.clear_pursuit();
        marked(&moved);
        assert!(!moved.timers.can_rejoin_horde(49));
        assert!(moved.timers.can_rejoin_horde(50));
    }
}
