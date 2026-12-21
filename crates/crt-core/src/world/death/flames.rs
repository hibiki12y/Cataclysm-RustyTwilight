//! What the survivor saw of gasoline and fire deaths during the last
//! action. This is feedback only and never decides what burns.
use super::bursts::Burst;
use crate::{
    catalog::{Catalog, DeathBurst},
    Monster, World,
};
use serde::{Deserialize, Serialize};

/// Ordered by severity, so a summary can lead with the worst fire.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlameOutcome {
    /// The spark went out and left no fire.
    Fizzled,
    /// An unlit body caught fire as it fell.
    Ignited,
    /// A burning body spread its fire over the surrounding squares.
    Exploded,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlameDeath {
    pub monster: String,
    pub outcome: FlameOutcome,
}

impl FlameDeath {
    /// Only gasoline can catch fire or fizzle at the moment of death.
    pub(in crate::world) fn possible(&self, data: &Catalog) -> bool {
        let burst = data
            .monster_definition(&self.monster)
            .and_then(|def| def.death_burst());
        match burst {
            Some(DeathBurst::Gasoline) => true,
            Some(DeathBurst::Fireball) => self.outcome == FlameOutcome::Exploded,
            _ => false,
        }
    }
}

impl World<'_> {
    /// Fire deaths in view during the last action, in the order they
    /// happened. The next action clears them, as it does the combat log.
    pub fn flame_deaths(&self) -> &[FlameDeath] {
        self.lifecycle.as_ref().map_or(&[], |s| s.flames())
    }

    /// Record before the new fire and smoke can hide the square.
    pub(super) fn witness_flames(&mut self, actor: &Monster<'_>, burst: &Burst) {
        let outcome = match burst {
            Burst::Fizzle => FlameOutcome::Fizzled,
            Burst::Spark => FlameOutcome::Ignited,
            Burst::Fireball | Burst::Conflagration => FlameOutcome::Exploded,
            Burst::None | Burst::Pressure(..) => return,
        };
        if !self.can_see(actor.position) {
            return;
        }
        if let Some(life) = &mut self.lifecycle {
            life.record_flames(FlameDeath {
                monster: actor.kind.id().to_owned(),
                outcome,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cell, Map, Point, WorldSnapshot};
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    const SITE: Point = Point { x: 3, y: 2 };

    fn yard(id: &str) -> World<'static> {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        let data = DATA.get_or_init(|| {
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
        });
        let cell = Cell {
            terrain: data.terrain("t_dirt").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data, 7, 5, vec![cell; 35]);
        let mut w = World::new(map, Point { x: 1, y: 2 }).unwrap();
        w.enable_lifecycle(5).unwrap();
        w.enable_death_effects().unwrap();
        w.enable_death_spawns().unwrap();
        w.enable_death_blasts().unwrap();
        w.spawn_monster(SITE, id).unwrap();
        w
    }

    /// A lit gasoline zombie reports its fire once. The report survives a
    /// save and the next action clears it. The loader refuses a report
    /// that names a creature without fuel or a fireball that fizzled.
    #[test]
    fn a_fire_report_lasts_one_action_and_cannot_be_forged() {
        let mut w = yard("mon_gas_zombie");
        w.ignite_monster(0, 9);
        assert!(w.flame_deaths().is_empty());
        assert!(w.kill_monster(0));
        let expected = [FlameDeath {
            monster: "mon_gas_zombie".into(),
            outcome: FlameOutcome::Exploded,
        }];
        assert_eq!(w.flame_deaths(), expected);
        let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let load = |raw: serde_json::Value| {
            let snap: WorldSnapshot = serde_json::from_value(raw).unwrap();
            let mut copy = yard("mon_gas_zombie");
            copy.restore_snapshot(&snap, |_| unreachable!())
                .map(|_| copy)
        };
        let mut copy = load(saved.clone()).unwrap();
        assert_eq!(copy.flame_deaths(), expected);
        copy.clear_action_feedback();
        assert!(copy.flame_deaths().is_empty());
        let quiet = serde_json::to_value(copy.snapshot().unwrap()).unwrap();
        assert!(quiet["lifecycle"].get("flames").is_none());
        for (id, outcome) in [
            ("mon_zombie", "exploded"),
            ("mon_hazmatbot", "exploded"),
            ("mon_zombie_flamer", "fizzled"),
            ("mon_unknown", "ignited"),
        ] {
            let mut raw = saved.clone();
            raw["lifecycle"]["flames"] = json!([{"monster":id,"outcome":outcome}]);
            let error = load(raw).err().unwrap().to_string();
            assert_eq!(error, "invalid fire death report", "{id}");
        }
    }

    /// Fire behind the survivor's back must stay unknown. A pressure blast
    /// and an ordinary death are never reported as flames.
    #[test]
    fn only_visible_fires_are_reported() {
        for (id, lit) in [("mon_hazmatbot", false), ("mon_zombie", true)] {
            let mut w = yard(id);
            if lit {
                w.ignite_monster(0, 9);
            }
            assert!(w.kill_monster(0));
            assert!(w.flame_deaths().is_empty(), "{id}");
        }
        let mut w = yard("mon_gas_zombie");
        let wall = Cell {
            terrain: w.map().catalog().terrain("t_wall").unwrap(),
            furniture: None,
        };
        let floor = w.map().at(SITE).unwrap();
        let cells = (0..35)
            .map(|i| if i % 7 == 2 { wall } else { floor })
            .collect();
        w.map = Map::from_cells(w.map().catalog(), 7, 5, cells);
        assert!(!w.can_see(SITE));
        w.ignite_monster(0, 9);
        assert!(w.kill_monster(0));
        assert!(w.flame_deaths().is_empty());
    }
}
