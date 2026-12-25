//! World hook dispatchers gated on `gates::LUA_WORLD_HOOKS`.

use super::{Subject, World};
use crate::mods::{Event, Stop};
use crate::{overmap::Vertical, world::gates, Point};

impl World<'_> {
    pub(in crate::world) fn lua_mission_start(&mut self, mission_id: &str) {
        if !self.in_wave(gates::LUA_WORLD_HOOKS) {
            return;
        }
        self.lua_run(Subject::default(), |session, live| {
            if let Err(e) = session.emit_mission_start(mission_id, live) {
                if let Some(live) = live {
                    live.fail();
                }
                session.report_error(e);
            }
        });
    }

    pub(in crate::world) fn lua_mission_end(&mut self, mission_id: &str, success: bool) {
        if !self.in_wave(gates::LUA_WORLD_HOOKS) {
            return;
        }
        self.lua_run(Subject::default(), |session, live| {
            if let Err(e) = session.emit_mission_end(mission_id, success, live) {
                if let Some(live) = live {
                    live.fail();
                }
                session.report_error(e);
            }
        });
    }

    pub(in crate::world) fn lua_weather_changed(&mut self, weather_id: &str) {
        if !self.in_wave(gates::LUA_WORLD_HOOKS) {
            return;
        }
        self.lua_run(Subject::default(), |session, live| {
            if let Err(e) = session.emit_weather_changed(weather_id, live) {
                if let Some(live) = live {
                    live.fail();
                }
                session.report_error(e);
            }
        });
    }

    pub(in crate::world) fn lua_explosion_start(
        &mut self,
        center: Point,
        damage: i32,
        radius: i32,
        fire: bool,
    ) {
        if !self.in_wave(gates::LUA_WORLD_HOOKS) {
            return;
        }
        let z = self.elevation();
        self.lua_run(Subject::default(), |session, live| {
            if let Err(e) = session.emit_explosion_start(
                (center.x.into(), center.y.into(), z.into()),
                damage,
                radius,
                fire,
                live,
            ) {
                if let Some(live) = live {
                    live.fail();
                }
                session.report_error(e);
            }
        });
    }

    /// BN `on_elevator_try_use`, before an elevator moves. Stairs, and any
    /// place without an elevator that way, are not asked. A refusal costs no
    /// time and is told in the messages.
    pub fn lua_elevator_try_use(&mut self, dir: Vertical) -> bool {
        if !self.in_wave(gates::LUA_WORLD_HOOKS) || self.can_travel_vertical(dir) {
            return true;
        }
        let Some(om_terrain) = self.map.lift_name(dir).map(str::to_owned) else {
            return true;
        };
        // BN passes the square of the control that was examined.
        let control = crate::Direction::ALL
            .into_iter()
            .filter_map(|d| self.player.neighbor(d))
            .find(|&p| {
                self.map
                    .at(p)
                    .is_some_and(|c| c.terrain.id == "t_elevator_control")
            })
            .unwrap_or(self.player);
        let pos = (control.x.into(), control.y.into(), self.elevation().into());
        match self
            .lua_run(Subject::default(), |session, live| {
                let result = session.ask_live(Event::Elevator(pos, &om_terrain), Stop::Early, live);
                if result.is_err() {
                    if let Some(live) = live {
                        live.fail();
                    }
                }
                result
            })
            .unwrap_or_else(|| Ok(crate::mods::Reply::default()))
        {
            Ok(reply) if !reply.allowed => {
                if let Some(session) = &mut self.lua_session {
                    session.notice(
                        "승강기가 반응하지 않습니다. / The elevator does not respond.".into(),
                    );
                }
                false
            }
            Ok(_) => true,
            Err(e) => {
                if let Some(session) = &mut self.lua_session {
                    session.report_error(e);
                }
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{mods::ModIndex, Catalog, MapSpec, Point, Survivor, Wave, World};
    use serde_json::json;

    fn world_with_script(wave: Wave, script: &str) -> World<'static> {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mods_root =
            std::env::temp_dir().join(format!("crt_world_hooks_{}_{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&mods_root);
        let base_dir = mods_root.join("base");
        let mod_dir = mods_root.join("world_hooks_test");
        std::fs::create_dir_all(&base_dir).unwrap();
        std::fs::create_dir_all(&mod_dir).unwrap();
        std::fs::write(
            base_dir.join("modinfo.json"),
            r#"[
                {"type":"MOD_INFO","id":"base","name":"base","core":true},
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2}
            ]"#,
        )
        .unwrap();
        std::fs::write(
            mod_dir.join("modinfo.json"),
            r#"[{ "type": "MOD_INFO", "id": "world_hooks_test", "name": "Test", "category": "content", "dependencies": ["base"], "lua_api_version": 2 }]"#,
        )
        .unwrap();
        std::fs::write(mod_dir.join("main.lua"), script).unwrap();
        let data: &'static Catalog = Box::leak(Box::new(
            ModIndex::discover(&mods_root)
                .unwrap()
                .resolve_existing(&["base", "world_hooks_test"])
                .unwrap()
                .load_with_maps()
                .unwrap()
                .0,
        ));
        let runtime = data.start_lua(&["world_hooks_test"]).unwrap();
        let _ = std::fs::remove_dir_all(&mods_root);
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": vec!["....."; 5], "fill_ter": "t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_lua(&runtime).unwrap();
        w
    }

    /// Verify `on_mission_start` and `on_mission_end` receive mission ID and
    /// success flag, and are silent before `LUA_WORLD_HOOKS`.
    #[test]
    fn mission_hooks_receive_id_and_outcome() {
        let script = r#"
game.add_hook("on_mission_start", function(p)
    gdebug.log_info("start:" .. p.mission_type .. ":" .. p.mission.id)
end)
game.add_hook("on_mission_end", function(p)
    gdebug.log_info("end:" .. p.mission_type .. ":" .. tostring(p.success))
end)
"#;
        let mut w = world_with_script(Wave::CURRENT, script);
        w.lua_mission_start("MISSION_TEST");
        w.lua_mission_end("MISSION_TEST", true);
        w.lua_mission_end("MISSION_FAIL", false);
        let msgs: Vec<_> = w.lua_messages().collect();
        assert_eq!(
            msgs,
            vec![
                "world_hooks_test: start:MISSION_TEST:MISSION_TEST",
                "world_hooks_test: end:MISSION_TEST:true",
                "world_hooks_test: end:MISSION_FAIL:false",
            ]
        );

        let mut old = world_with_script(Wave::of_release("0.209.0").unwrap(), script);
        old.lua_mission_start("MISSION_TEST");
        old.lua_mission_end("MISSION_TEST", true);
        assert!(old.lua_messages().next().is_none());
    }

    /// Verify `on_weather_changed` fires only when weather actually changes
    /// (not on the initial observation or repeated identical weather).
    #[test]
    fn weather_changed_fires_only_on_transitions() {
        let script = r#"
game.add_hook("on_weather_changed", function(p)
    gdebug.log_info("wx:" .. p.old_weather_id .. "->" .. p.weather_id)
end)
"#;
        let mut w = world_with_script(Wave::CURRENT, script);
        w.lua_weather_changed("clear");
        w.lua_weather_changed("clear");
        w.lua_weather_changed("rain");
        w.lua_weather_changed("rain");
        w.lua_weather_changed("clear");
        let msgs: Vec<_> = w.lua_messages().collect();
        assert_eq!(
            msgs,
            vec![
                "world_hooks_test: wx:clear->rain",
                "world_hooks_test: wx:rain->clear",
            ]
        );
    }

    /// Verify `on_explosion_start` receives position, damage, radius, and fire.
    #[test]
    fn explosion_hook_receives_pos_and_power() {
        let script = r#"
game.add_hook("on_explosion_start", function(p)
    gdebug.log_info("boom:" .. p.pos.x .. "," .. p.pos.y .. "," .. p.pos.z .. ":" .. p.damage .. ":" .. p.radius .. ":" .. tostring(p.fire))
end)
"#;
        let mut w = world_with_script(Wave::CURRENT, script);
        w.lua_explosion_start(Point { x: 3, y: 4 }, 42, 6, true);
        let msgs: Vec<_> = w.lua_messages().collect();
        assert_eq!(msgs, vec!["world_hooks_test: boom:3,4,0:42:6:true"]);
    }
}
