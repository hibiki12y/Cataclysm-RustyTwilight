//! Auto-mopping while walking with a wielded mop
//! (`gates::LUA_CORE_EVENTS_MOPPING`, BN `data/json/lua/traits/lua_traits.lua`:
//! `on_character_try_move_with_auto_mop`).
//!
//! When the survivor walks (not running, crouching, or prone) while wielding
//! an item that can be used as `"MOP"`, every moppable spill field in the
//! 3x3 area around the destination tile is cleared at `150` moves per tile.
//! Non-moppable fields (such as smoke, web, or fungal haze) stay untouched.

use super::super::{gates, statistics::Gait, World};
use crate::Point;

/// BN `lua_traits.lua:359` and `iuse::mop`: 150 moves per cleared tile.
const MOP_MOVES_PER_TILE: u32 = 150;

impl World<'_> {
    /// Whether the currently wielded item can be used as a mop (`"MOP"`).
    fn is_wielding_mop(&self) -> bool {
        let Some(item) = self.weapon() else {
            return false;
        };
        self.item_definition(item).is_some_and(|def| {
            def.use_actions.contains("MOP") || def.uses.values().any(|u| u.action == "MOP")
        })
    }

    /// Clear moppable spill fields in the 3x3 area around `self.player` when
    /// walking with a wielded mop. Returns the extra move cost (`150` per
    /// cleared tile).
    pub(in crate::world) fn auto_mop_on_walk(&mut self, gait: Gait) -> u32 {
        if !self.in_wave(gates::LUA_CORE_EVENTS_MOPPING)
            || gait != Gait::Walk
            || !self.is_wielding_mop()
        {
            return 0;
        }
        let p = self.player;
        let max_x = self.map.width().saturating_sub(1);
        let max_y = self.map.height().saturating_sub(1);
        let mut mopped = 0_u32;
        for y in p.y.saturating_sub(1)..=p.y.saturating_add(1).min(max_y) {
            for x in p.x.saturating_sub(1)..=p.x.saturating_add(1).min(max_x) {
                if self.mop_spills_at(Point { x, y }) {
                    mopped += 1;
                }
            }
        }
        mopped.saturating_mul(MOP_MOVES_PER_TILE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Calendar, Catalog, Direction, FieldKind, MapSpec, Wave};
    use serde_json::json;
    use std::sync::OnceLock;

    fn catalog() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
                .unwrap()
        })
    }

    fn yard(wave: Wave, wield_id: Option<&str>) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".....", ".....", "....."],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(catalog()).unwrap(), Point { x: 1, y: 1 }).unwrap();
        let mut player = json!({
            "name": "Tester",
            "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
            "base_age": 25,
            "thirst": 0, "fatigue": 0, "stamina": 10_000, "stored_calories": 17_500,
            "worn": [{"typeid": "backpack"}],
        });
        if let Some(id) = wield_id {
            player["inv"] = json!([{"typeid": id}]);
        }
        for part in crate::BodyPart::MAIN {
            player["body"][part.id()] = json!({"hp_cur": 84, "hp_max": 84});
        }
        let text = format!("# version 30\n{}", json!({"turn": 0, "player": player}));
        let save = crate::BnSave::parse(&text, catalog()).unwrap();
        w.enable_wave(wave).unwrap();
        w.import_bn_save(&save).unwrap();
        if let Some(id) = wield_id {
            let iid = w
                .instances()
                .find(|it| it.position.is_none() && w.item_id(it.kind) == id)
                .unwrap()
                .id;
            w.wield_starting_item(iid).unwrap();
        }
        w.enable_environment(Calendar::new(0, 0, 30).unwrap(), 42)
            .unwrap();
        w.add_field(Point { x: 2, y: 1 }, FieldKind::Blood, 1)
            .unwrap();
        w.add_field(Point { x: 3, y: 1 }, FieldKind::Water, 1)
            .unwrap();
        w.add_field(Point { x: 2, y: 2 }, FieldKind::Smoke, 1)
            .unwrap();
        w
    }

    /// Walking while wielding a mop clears moppable spills (blood, water) in
    /// the 3x3 area around the destination, leaves non-moppable fields (smoke)
    /// alone, and adds 150 moves per cleared tile.
    #[test]
    fn walking_with_mop_clears_only_moppable_fields_and_charges_moves() {
        let mut w = yard(Wave::CURRENT, Some("mop"));
        assert!(w.is_wielding_mop());
        let before = w.elapsed_moves();
        w.apply(Action::Step(Direction::East));
        assert_eq!(w.field_at(Point { x: 2, y: 1 }, FieldKind::Blood), 0);
        assert_eq!(w.field_at(Point { x: 3, y: 1 }, FieldKind::Water), 0);
        assert!(w.field_at(Point { x: 2, y: 2 }, FieldKind::Smoke) > 0);
        // Base step cost (100) + 2 cleared tiles * 150 = 400.
        assert_eq!(w.elapsed_moves() - before, 400);
    }

    /// Without a mop, running, or on an older wave (`0.209.0`), walking never
    /// auto-mops or charges extra moves.
    #[test]
    fn no_auto_mop_without_mop_while_running_or_on_older_wave() {
        // Non-mop item wielded.
        let mut stick = yard(Wave::CURRENT, Some("stick"));
        let before = stick.elapsed_moves();
        stick.apply(Action::Step(Direction::East));
        assert!(stick.field_at(Point { x: 2, y: 1 }, FieldKind::Blood) > 0);
        assert_eq!(stick.elapsed_moves() - before, 100);

        // Running with a mop.
        let mut run = yard(Wave::CURRENT, Some("mop"));
        run.running = true;
        run.apply(Action::Step(Direction::East));
        assert!(run.field_at(Point { x: 2, y: 1 }, FieldKind::Blood) > 0);

        // Older wave (`0.209.0`) never auto-mops.
        let old_wave = Wave::of_release("0.209.0").unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".....", ".....", "....."],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut old = World::new(spec.build(catalog()).unwrap(), Point { x: 1, y: 1 }).unwrap();
        old.enable_wave(old_wave).unwrap();
        old.set_survivor(crate::Survivor::new(catalog())).unwrap();
        old.enable_environment(Calendar::new(0, 0, 30).unwrap(), 42)
            .unwrap();
        old.add_field(Point { x: 2, y: 1 }, FieldKind::Blood, 1)
            .unwrap();
        let before_old = old.elapsed_moves();
        old.apply(Action::Step(Direction::East));
        assert!(old.field_at(Point { x: 2, y: 1 }, FieldKind::Blood) > 0);
        assert_eq!(old.elapsed_moves() - before_old, 100);
    }
}
