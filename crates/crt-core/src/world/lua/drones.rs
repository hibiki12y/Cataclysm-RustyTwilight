//! Debug remote spawns have a reproducible source slot, independent loot
//! seed and physical controller. The saved actor still uses normal checks.
use super::World;
use crate::{
    fingerprint::Fingerprint,
    mods::{DroneBirth, DroneOrder, LuaMenu, Session, Storage},
    Direction, Monster, Point, SpawnKind, ZombieKind,
};
use anyhow::{ensure, Context, Result};
const DRONE: &str = "mon_lua_ai_debug";
impl<'a> World<'a> {
    fn debug_template(&self, zone: &str, birth: &DroneBirth) -> Result<Monster<'a>> {
        let data = self.map.catalog();
        let def = data.monster_definition(DRONE).context("missing drone")?;
        ensure!(
            data.spawn_enabled(SpawnKind::Monster, DRONE)
                && self.map.at(birth.at).is_some()
                && def.hp > 0,
            "invalid drone source"
        );
        let mut seed = Fingerprint::new();
        seed.record(&(zone, birth))?;
        Ok(Monster {
            spawn_index: birth.slot,
            timers: Default::default(),
            native: None,
            deployed: None,
            held: Vec::new(),
            summon: None,
            mission_pet: None,
            hub_turret: false,
            rescue_dog: false,
            spell_effects: vec![],
            kind: ZombieKind::Dynamic(&def.id),
            definition: Some(def),
            loot: data.monster_loot(DRONE, seed.finish())?,
            position: birth.at,
            hp: def.hp,
            bleeding: 0,
            bleed_seconds: 0,
            stats: def.stats(),
            credit: 0,
            last_seen: None,
        })
    }
    pub(in crate::world) fn rebuild_drones(
        &self,
        mut initial: Self,
        zone: &str,
        storage: Option<&Storage>,
        last: u64,
    ) -> Result<Self> {
        let Some(storage) = storage else {
            return Ok(initial);
        };
        for birth in storage.drone_births(zone)? {
            ensure!(
                self.lua_session.as_ref().is_some_and(Session::has_drones)
                    && self.lifecycle_enabled()
                    && birth.slot == initial.zombies.len()
                    && birth.remote > 0
                    && birth.remote <= last
                    && birth.time < self.elapsed_moves,
                "unexpected drone origin"
            );
            let actor = initial.debug_template(zone, &birth)?;
            initial.zombies.push(actor);
        }
        Ok(initial)
    }
    pub(in crate::world) fn validate_drone_history(&self, storage: &Storage) -> Result<()> {
        for zone in storage.drone_zones() {
            ensure!(self.zone_map(zone).is_some(), "unknown drone zone");
            let (actors, paused_at) = self
                .zones
                .parked
                .get(zone)
                .map_or((&self.zombies, self.elapsed_moves), |z| {
                    (&z.monsters, z.paused_at)
                });
            for birth in storage.drone_births(zone)? {
                ensure!(birth.time < paused_at, "drone born after zone closed");
                if let Some(actor) = actors.iter().find(|m| m.spawn_index == birth.slot) {
                    ensure!(
                        actor.kind.id() == DRONE && actor.lua_value("lua_ai_mode").is_some(),
                        "missing drone command"
                    );
                }
                let valid = self.instance(birth.remote).map(|it| it.kind).or_else(|| {
                    self.zones
                        .parked
                        .values()
                        .find_map(|z| z.ground.parked_kind(birth.remote))
                });
                ensure!(
                    valid.map_or(true, |k| self.item_id(k) == "lua_ai_debug_remote"),
                    "invalid drone remote"
                );
            }
        }
        Ok(())
    }
    pub(super) fn lua_drone_use(
        &mut self,
        id: u64,
        action: &str,
        choices: &[i32],
    ) -> Result<Option<LuaMenu>> {
        ensure!(
            self.lifecycle_enabled(),
            "drone controller requires a campaign with monster lifecycle"
        );
        let open = Direction::ALL
            .into_iter()
            .filter_map(|d| self.player.neighbor(d))
            .find(|&p| {
                self.map.standing_cost(p).is_some()
                    && self.npc_at(p).is_none()
                    && self.vehicle_at(p).is_none()
                    && self.zombies.iter().all(|m| m.position != p)
            });
        let mut next = self.clone();
        let edit = next
            .lua_session
            .as_mut()
            .context("Lua disabled")?
            .drone_use(self, action, choices, open.is_some())?;
        if edit.menu.is_some() {
            return Ok(edit.menu);
        }
        for (idx, state) in edit.nearby {
            next.zombies[idx].timers.lua = Some(Box::new(state));
        }
        if let Some(state) = edit.spawn {
            let zone = next.active_zone().to_owned();
            let birth = DroneBirth {
                slot: next.next_monster_slot(),
                time: self.elapsed_moves,
                remote: id,
                at: open.context("blocked drone spawn")?,
            };
            let mut actor = next.debug_template(&zone, &birth)?;
            actor.timers.lua = Some(Box::new(state));
            next.lua_session
                .as_mut()
                .expect("approved remote")
                .record_drone(&zone, birth)?;
            next.lua_actor_event(crate::mods::Event::Monster(DRONE, false))?;
            let index = next
                .zombies
                .partition_point(|m| m.spawn_index < actor.spawn_index);
            next.zombies.insert(index, actor);
        }
        next.running = false;
        next.reset_aim();
        next.advance_activity(next.elapsed_cost(100))?;
        *self = next;
        Ok(None)
    }
    fn free_drone_tile(&self, i: usize, p: Point) -> bool {
        self.map.standing_cost(p).is_some()
            && self.npc_at(p).is_none()
            && self.vehicle_at(p).is_none()
            && p != self.player
            && self.zombies.iter().all(|m| m.position != p)
            && self.zombies[i]
                .position
                .x
                .abs_diff(p.x)
                .max(self.zombies[i].position.y.abs_diff(p.y))
                == 1
    }
    pub(super) fn lua_drone_turn(&mut self, i: usize, now: u64) -> bool {
        let slot = self.zombies[i].spawn_index;
        while self
            .zombies
            .get(i)
            .is_some_and(|m| m.spawn_index == slot && m.credit >= 10_000)
        {
            let mut session = self.lua_session.take().expect("approved drones");
            let state = self.zombies[i]
                .timers
                .lua
                .as_deref()
                .cloned()
                .unwrap_or_default();
            let result = session.drone_turn(self, i, now, state);
            self.lua_session = Some(session);
            let (order, state) = match result {
                Ok(v) => v,
                Err(e) => {
                    self.lua_session
                        .as_mut()
                        .expect("approved drones")
                        .report_error(e);
                    self.zombies[i].credit = 0;
                    return true;
                }
            };
            self.zombies[i].timers.lua = Some(Box::new(state));
            if order == DroneOrder::Normal {
                return false;
            }
            self.zombies[i].spend(100);
            match order {
                DroneOrder::Move(p) if self.free_drone_tile(i, p) => {
                    self.zombies[i].position = p;
                    self.enter_monster_web(i);
                }
                DroneOrder::Attack => {
                    if self.combat_enabled() {
                        self.monster_strike(i, now, None);
                    } else {
                        self.take_hit(self.zombies[i].stats)
                    }
                    if self.hp == 0 {
                        return true;
                    }
                }
                _ => (),
            }
        }
        true
    }
}
