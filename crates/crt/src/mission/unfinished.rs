//! Go on with an unfinished item. The rules are in the core.
use super::{Mission, Phase};
use anyhow::{ensure, Context, Result};
use crt_core::{crafting::CraftReport, gates, BnSave, MOVES_PER_TURN};

impl Mission<'_> {
    /// Character::has_recipe: a known recipe, and from the gate on also one
    /// without a primary skill or from a book in reach. The list and a load
    /// ask the same question.
    pub(crate) fn may_continue(&self, id: &str) -> bool {
        self.knows_recipe(id)
            || self.world.in_wave(gates::B_CRAFT_IN_PROGRESS_RESUME)
                && self.recipes().is_some_and(|recipes| {
                    recipes.get(id).is_some_and(|r| r.skill_used.is_none())
                        || self.world.recipe_guide(recipes, id).is_some()
                })
    }

    /// Make the work that BN was doing the current craft again. A refusal
    /// leaves the item in the list of unfinished items, which names it.
    pub(super) fn start_imported_craft(&mut self, save: &BnSave) {
        let Some((recipes, work)) = self.recipes().zip(save.running_craft()) else {
            return;
        };
        if self.may_continue(&work.recipe) {
            // The list shows why it could not start.
            let _ = self.world.start_imported_craft(recipes, work);
        }
    }

    /// Turn an unfinished item into the current craft and work on it.
    pub(crate) fn resume_item(&mut self, id: u64) -> Result<CraftReport> {
        let recipes = self.recipes().context("crafting is unavailable")?;
        ensure!(!self.phase.finished(), "work is unavailable");
        // The core answers first: it names a recipe that the game lacks.
        let recipe = self.world.item_state(id).and_then(|s| s.craft.as_deref());
        if let Some(recipe) = recipe.map(|c| c.recipe.as_str()) {
            ensure!(
                recipes.get(recipe).is_none() || self.may_continue(recipe),
                "unknown recipe {recipe}"
            );
        }
        let report = self.world.resume_item(recipes, id, 600 * MOVES_PER_TURN)?;
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        self.last = None;
        self.clear_work_reports();
        self.campaign
            .as_mut()
            .expect("crafting campaign")
            .craft_report = Some(report.clone());
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        checkpoint,
        client::tests::{checkout, encode},
        controls::Session,
        mission::Start,
        view::{Language, View},
    };
    use crt_core::BnSave;
    use serde_json::json;

    /// A BN survivor at noon who works on a half done pot helmet on his square,
    /// started as the game starts an import.
    fn imported(recipe: &str) -> Session<'static> {
        let (data, maps) = checkout();
        let dir =
            std::env::temp_dir().join(format!("crt-craft-{recipe}-{}", std::process::id()));
        let segment = dir.join("maps/-1.-1.0");
        std::fs::create_dir_all(&segment).unwrap();
        let character = json!({"turn":43200,"player":{
            "id":1,"name":"Mina","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,
            "per_max":8,"stamina":8000,
            "activity":{"type":"ACT_CRAFT","targets":[77],
                "actor":{"actor_data":{"recipe":recipe,"craft_counter":5_000_000}}}}});
        let craft = json!({"typeid":"craft","id":77,"charges":1,"item_counter":5_000_000,
        "item_vars":{"craft_tools_fully_prepaid":"1"},
        "components":[{"typeid":"rag","charges":4},{"typeid":"pot"}],
        "craft_data":{"making":recipe,
            "comps_used":[{"type":"rag","count":4},{"type":"pot","count":1}]}});
        let map = json!([{"version":30,"coordinates":[-1,-1,0],
            "terrain":[["t_floor",144]],"items":[5,5,[craft]]}]);
        std::fs::write(dir.join("test.sav"), format!("# version 30\n{character}")).unwrap();
        std::fs::write(segment.join("-1.-1.0.map"), map.to_string()).unwrap();
        let save = BnSave::load_world(&dir.join("test.sav"), data);
        std::fs::remove_dir_all(&dir).unwrap();
        let save = save.unwrap();
        let start = Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        };
        let mut mission = start.prepare(data, Some(maps)).unwrap();
        let setup = crate::compat::Options::default()
            .setup(data, None, Some(save.clone()))
            .unwrap();
        crate::compat::activate(&mut mission, data, setup, &[]).unwrap();
        mission.activate_start().unwrap();
        Session::new(mission)
    }

    fn reload(game: &Session) -> Session<'static> {
        let (data, maps) = checkout();
        checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
    }

    fn frames(game: &Session, shown: impl Fn(Language) -> &'static str) {
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(game, cols, rows);
                let packed = |text: &str| text.split_whitespace().collect::<String>();
                assert!(
                    packed(&frame).contains(&packed(shown(language))),
                    "{frame}"
                );
            }
        }
    }

    /// What: an import with running work starts with that work as the current
    /// craft, no time passed, and it survives a reload and goes on with `>`.
    /// Why: the client makes the start. How: half of the 12,000 moves of a pot
    /// helmet, then the crafting menu in both languages and sizes.
    #[test]
    fn a_running_craft_of_bn_is_current_in_the_game() {
        let mut game = imported("pot_helmet");
        let job = game.mission.world.current_craft().expect("the job");
        assert_eq!((job.recipe.as_str(), job.remaining()), ("pot_helmet", 6000));
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        let mut again = reload(&game);
        assert_eq!(encode(&again), encode(&game));
        game.key('&').unwrap();
        frames(&game, |language| language.text("냄비 투구", "pot helmet"));
        again.key('&').unwrap();
        for game in [&mut game, &mut again] {
            game.key('>').unwrap();
        }
        assert_eq!(encode(&again), encode(&game));
        assert!(game.mission.world.elapsed_moves() > 0);
    }

    /// What: an unknown recipe starts the campaign, and the item stays in the
    /// list, which says why. Why: a refusal must not stop the import. How: the
    /// list of unfinished items.
    #[test]
    fn an_unknown_recipe_waits_in_the_list() {
        let mut game = imported("no_such_recipe");
        assert!(game.mission.world.current_craft().is_none());
        game.open_panel("unfinished-craft").unwrap();
        frames(&game, |language| language.text("모름", "Unknown"));
    }
}
