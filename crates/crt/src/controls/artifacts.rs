//! What the client does with legacy artifacts: the square of an activation and
//! the pages of the analyzer. The rules are in `world::items::relics`.
use anyhow::{bail, Result};

use super::{
    panels::{Deed, PanelMenu, Step},
    Session,
};
use crate::view::{panels::ListPanel, uses::done, Language};

/// Activate the artifact. One that throws fire or acid asks for a square.
pub(super) fn activate(game: &mut Session, item: u64, slot: usize, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    let (_, action) = world
        .use_action(item, slot)
        .ok_or_else(|| anyhow::anyhow!("no such item"))?;
    let report = match *deed {
        Deed::Act('.') if world.artifact_needs_square(item) => {
            return Ok(Step::Square {
                from: world.player(),
            })
        }
        Deed::Act('.') => world.use_item(item, slot)?,
        Deed::Square(at) if world.artifact_needs_square(item) => world.use_artifact_at(item, at)?,
        _ => bail!("no such action"),
    };
    let message = done(world, report, action);
    game.tell(message);
    Ok(Step::Changed)
}

/// The page of the analyzer that is open above the list of work, or the list.
pub(super) fn work_content(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let report = menu.pages.last().and_then(|page| {
        let lines = game.mission.world.artifact_report(page.key)?;
        Some(language.artifact_report(lines))
    });
    report.unwrap_or_else(|| language.work_list(game))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        controls::{homestead::work, panels::Page, uses},
        mission::Mission,
        view::{panels::rows, screen::plain},
    };
    use crt_core::{Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
    use serde_json::json;
    use std::path::Path;
    use unicode_width::UnicodeWidthStr;

    fn session_with_artifact() -> (Session<'static>, u64, u64) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let mut data = Catalog::load_for_mission(&root).unwrap();
        data.add_artifacts(&[
            json!({
                "type": "artifact_tool",
                "id": "art_client_heal",
                "name": "Mending Charm",
                "description": "Heals.",
                "volume": "250 ml",
                "weight": "250 g",
                "materials": ["stone"],
                "sym": "*",
                "max_charges": 3,
                "def_charges": 2,
                "charges_per_use": 1,
                "charge_type": 1,
                "charge_req": 0,
                "effects_activated": [9],
                "effects_carried": [1]
            }),
            json!({
                "type": "artifact_tool",
                "id": "art_client_acid",
                "name": "Acid Vial",
                "description": "Acid.",
                "volume": "250 ml",
                "weight": "250 g",
                "materials": ["stone"],
                "sym": "*",
                "max_charges": 3,
                "def_charges": 2,
                "charges_per_use": 1,
                "charge_type": 0,
                "charge_req": 0,
                "effects_activated": [7]
            }),
        ])
        .unwrap();
        let data: &'static Catalog = Box::leak(Box::new(data));
        let map: MapSpec = serde_json::from_value(json!({
            "rows": [".A.", "...", "..."],
            "fill_ter": "t_floor",
            "terrain": {".": "t_floor", "A": "t_floor"},
            "furniture": {"A": "f_artifact_analyzer_console"}
        }))
        .unwrap();
        let mut world = World::new(map.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        world.seed_combat(42);
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.enable_senses(Calendar::default()).unwrap();
        world.enable_environment(Calendar::default(), 42).unwrap();
        world.enable_injuries().unwrap();
        let mut take = |id: &str| {
            let kind = data.item_kind(id).unwrap();
            world.give_starting_item(kind).unwrap()
        };
        let heal = take("art_client_heal");
        let acid = take("art_client_acid");
        let mut mission = Mission::new(data).unwrap();
        mission.world = world;
        (Session::new(mission), heal, acid)
    }

    /// What: activating a healing artifact and a square-targeting acid artifact
    /// through the use panel reports localized notes and prompts for a square.
    /// Why: verifies `controls::artifacts::activate` and `view::artifacts::note_words`.
    /// How: call `uses::PANEL.choose` on both artifacts and check messages and charges.
    #[test]
    fn use_panel_activates_direct_and_targeted_artifacts() {
        let (mut game, heal, acid) = session_with_artifact();
        let heal_row = game
            .mission
            .world
            .item_uses()
            .into_iter()
            .find(|u| u.item == heal)
            .and_then(|u| uses::row(&u))
            .unwrap();
        assert_eq!(
            (uses::PANEL.choose)(&mut game, heal_row, &Deed::Act('.')).unwrap(),
            Step::Changed
        );
        assert_eq!(game.mission.world.tool_charges(heal), Some(1));
        let msg = game.report.as_ref().expect("activation message");
        assert!(
            msg.text(Language::En).contains("healed"),
            "{}",
            msg.text(Language::En)
        );
        assert!(
            msg.text(Language::Ko).contains("상처"),
            "{}",
            msg.text(Language::Ko)
        );

        let acid_row = game
            .mission
            .world
            .item_uses()
            .into_iter()
            .find(|u| u.item == acid)
            .and_then(|u| uses::row(&u))
            .unwrap();
        assert!(matches!(
            (uses::PANEL.choose)(&mut game, acid_row, &Deed::Act('.')).unwrap(),
            Step::Square { .. }
        ));
        let target = Point { x: 2, y: 1 };
        assert_eq!(
            (uses::PANEL.choose)(&mut game, acid_row, &Deed::Square(target)).unwrap(),
            Step::Changed
        );
        assert_eq!(game.mission.world.tool_charges(acid), Some(1));
        assert!(
            game.mission
                .world
                .field_at(target, crt_core::FieldKind::Acid)
                > 0
        );
    }

    /// What: the nearby work list opens the artifact analyzer report page and
    /// fits both languages at 56x21 and 80x24.
    /// Why: verifies `work_content` and `artifact_report` client rendering.
    /// How: select the analyzer offer via `work::PANEL.choose`, open the page,
    /// and verify rendered row widths and expected headings.
    #[test]
    fn analyzer_page_renders_in_both_languages_and_sizes() {
        let (mut game, heal, _) = session_with_artifact();
        let offer = game
            .mission
            .world
            .nearby_offers()
            .into_iter()
            .find(|o| o.job.id == "artifact_analyzer" && o.order.pick == heal.to_string())
            .expect("analyzer offer");
        assert_eq!(
            (work::PANEL.choose)(&mut game, offer.row(), &Deed::Act('.')).unwrap(),
            Step::Page(heal)
        );
        let menu = PanelMenu {
            id: work::PANEL.id.into(),
            pages: vec![Page { key: heal, row: 0 }],
            ..PanelMenu::default()
        };
        for language in [Language::Ko, Language::En] {
            let panel = work_content(&game, &menu, language);
            for (cols, height) in [(56, 21), (80, 24)] {
                let rendered = rows(&panel, cols, height);
                assert!(rendered.len() <= usize::from(height));
                for line in &rendered {
                    let text = plain(&line.line);
                    assert!(text.width() <= usize::from(cols), "{text:?}");
                }
                let joined: String = rendered.iter().map(|r| plain(&r.line)).collect();
                assert!(joined.contains("Mending Charm"), "{joined}");
                assert!(
                    joined.contains(language.text("유물 분석", "ARTIFACT ANALYSIS")),
                    "{joined}"
                );
            }
        }
    }
}
