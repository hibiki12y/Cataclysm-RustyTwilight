//! BN `data/json/lua/cooking.lua`: applies a cooking-skill enjoyment bonus to
//! newly crafted comestibles and stores it in `NativeItemState::vars`.

use crate::world::{gates, World};

/// BN `item:set_var_num("comestible_fun", ...)` key.
pub(in crate::world) const COMESTIBLE_FUN: &str = "comestible_fun";

/// BN `data/json/lua/cooking.lua::scale_cooked_food_fun`.
pub(in crate::world) fn scale_cooked_food_fun(fun: i32, cooking_level: u8) -> i32 {
    if cooking_level == 0 || fun == 0 {
        return fun;
    }
    let level = f64::from(cooking_level);
    if fun > 0 {
        return (f64::from(fun) * (1.0 + level * 0.05)).floor() as i32;
    }
    let scaled_magnitude = (-f64::from(fun) * (1.0 - level * 0.05)).max(0.0);
    -(scaled_magnitude.floor() as i32)
}

impl World<'_> {
    /// Store the cooking-scaled enjoyment value on a crafted comestible item.
    pub(in crate::world) fn apply_cooking_taste_bonus(&mut self, id: u64) {
        if !self.in_wave(gates::LUA_CORE_EVENTS_COOKING) {
            return;
        }
        let Some(kind) = self.instance(id).map(|item| item.kind) else {
            return;
        };
        let Some(food) = self.map.catalog().food_details(kind) else {
            return;
        };
        let cooking_level = self.skill("cooking");
        let cooked_fun = scale_cooked_food_fun(food.fun, cooking_level);
        // Omit empty state when the bonus leaves base enjoyment unchanged.
        if cooked_fun == food.fun {
            return;
        }
        let _ = self.update_item_state(id, |state| {
            state
                .vars
                .insert(COMESTIBLE_FUN.to_owned(), cooked_fun.to_string());
        });
    }

    /// Saved `comestible_fun` taste override for a physical item, if any.
    pub fn cooked_food_fun(&self, id: u64) -> Option<i32> {
        if !self.in_wave(gates::LUA_CORE_EVENTS_COOKING) {
            return None;
        }
        self.item_state(id)?
            .vars
            .get(COMESTIBLE_FUN)?
            .parse::<i32>()
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{crafting::RecipeCatalog, Catalog, MapSpec, Point, Survivor, Wave};
    use serde_json::json;
    use std::sync::OnceLock;

    fn fixtures() -> &'static (Catalog, RecipeCatalog) {
        static DATA: OnceLock<(Catalog, RecipeCatalog)> = OnceLock::new();
        DATA.get_or_init(|| {
            let items = Catalog::from_json(
                &json!([
                    {"type": "terrain", "id": "t_floor", "name": "floor", "move_cost": 2,
                     "symbol": ".", "flags": ["TRANSPARENT", "FLAT"]},
                    {"type": "COMESTIBLE", "id": "test_meal", "name": "test meal",
                     "comestible_type": "FOOD", "weight": "200 g", "volume": "250 ml",
                     "symbol": "%", "calories": 300, "quench": 0, "fun": 20, "charges": 1}
                ])
                .to_string(),
            )
            .unwrap();
            let recipes = RecipeCatalog::from_json(
                &json!([
                    {"type": "recipe", "result": "test_meal", "category": "CC_FOOD",
                     "subcategory": "CSC_FOOD_OTHER", "skill_used": "cooking",
                     "difficulty": 0, "time": "1 s", "autolearn": true,
                     "components": []}
                ])
                .to_string(),
            )
            .unwrap();
            (items, recipes)
        })
    }

    fn world_with_cooking(wave: Wave, level: u8) -> World<'static> {
        let (catalog, _) = fixtures();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": ["..."], "fill_ter": "t_floor"})).unwrap();
        let mut w = World::new(spec.build(catalog).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(catalog)).unwrap();
        w.enable_needs().unwrap();
        if level > 0 {
            let mut profile = crate::character::CharacterProfile::valley(Survivor::new(catalog), 1);
            profile.skills.insert("cooking".to_owned(), level);
            w.enable_training(&profile).unwrap();
        }
        w
    }

    /// Checks: `scale_cooked_food_fun` matches BN `data/json/lua/cooking.lua`.
    /// Why: positive values scale up by +5% per level and negative values scale
    /// toward zero by -5% per level, floored toward zero. How: assert key
    /// positive, negative, zero, and cap cases.
    #[test]
    fn scale_cooked_food_fun_matches_bn_lua() {
        assert_eq!(scale_cooked_food_fun(20, 0), 20);
        assert_eq!(scale_cooked_food_fun(0, 10), 0);
        assert_eq!(scale_cooked_food_fun(20, 1), 21);
        assert_eq!(scale_cooked_food_fun(10, 1), 10);
        assert_eq!(scale_cooked_food_fun(5, 4), 6);
        assert_eq!(scale_cooked_food_fun(20, 10), 30);
        assert_eq!(scale_cooked_food_fun(-10, 5), -7);
        assert_eq!(scale_cooked_food_fun(-10, 20), 0);
        assert_eq!(scale_cooked_food_fun(-10, 25), 0);
    }

    /// Checks: crafting a comestible stores the scaled `comestible_fun` in
    /// `NativeItemState::vars`, persists across snapshot/restore, and is
    /// omitted under `0.209.0`. Why: L04:events.cooking must keep taste bonuses
    /// on crafted food while leaving released saves unchanged. How: craft
    /// `test_meal` (`fun: 20`) with cooking level 10 under `Wave::CURRENT` and
    /// `0.209.0`, then reload the snapshot.
    #[test]
    fn crafted_food_keeps_taste_bonus_across_save_and_restore() {
        let (_, recipes) = fixtures();
        let mut w = world_with_cooking(Wave::CURRENT, 10);
        let report = w.craft(recipes, "test_meal", 1).unwrap();
        let id = report.produced[0];
        assert_eq!(w.cooked_food_fun(id), Some(30));
        assert_eq!(w.meal_preview(id).unwrap().taste.fun, 30);

        let saved = w.snapshot().unwrap();
        let mut reloaded = world_with_cooking(Wave::CURRENT, 10);
        reloaded
            .restore_snapshot(&saved, |_| unreachable!("one zone"))
            .unwrap();
        assert_eq!(reloaded.cooked_food_fun(id), Some(30));
        assert_eq!(reloaded.meal_preview(id).unwrap().taste.fun, 30);

        let mut base = world_with_cooking(Wave::CURRENT, 0);
        let base_report = base.craft(recipes, "test_meal", 1).unwrap();
        let base_id = base_report.produced[0];
        assert_eq!(base.cooked_food_fun(base_id), None);
        assert_eq!(base.meal_preview(base_id).unwrap().taste.fun, 20);

        let mut old = world_with_cooking(Wave::of_release("0.209.0").unwrap(), 10);
        let old_report = old.craft(recipes, "test_meal", 1).unwrap();
        let old_id = old_report.produced[0];
        assert_eq!(old.cooked_food_fun(old_id), None);
        assert!(old.meal_preview(old_id).is_none());
        assert!(old
            .item_state(old_id)
            .map_or(true, |s| !s.vars.contains_key(COMESTIBLE_FUN)));
    }
}
