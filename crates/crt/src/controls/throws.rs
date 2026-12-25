//! The player of a controlled technique picks where to throw, as in BN's
//! knockback prompt: an opponent beside the survivor, then a square that lies
//! straight or diagonally from them. Only `Action::Hurl` takes time.

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Action, Direction, Monster, Outcome, Point};

use super::{
    panels::{Deed, PanelDef, PanelMenu, Step},
    Session,
};
use crate::view::{
    panels::{ListPanel, PanelRow},
    Language,
};

const ID: &str = "throws";

/// Opens by its id while a controlled technique is chosen and an opponent
/// stands beside the survivor.
pub(crate) const PANEL: PanelDef = PanelDef {
    id: ID,
    key: None,
    label: ("던질 방향", "Aim a throw"),
    available: |game| {
        !game.mission.phase.finished()
            && game.mission.world.can_aim_throw()
            && opponents(game).next().is_some()
    },
    open: |_| Step::Free,
    content,
    choose,
};

/// The monsters in sight beside the survivor.
fn opponents<'g>(game: &'g Session) -> impl Iterator<Item = (Direction, &'g Monster<'g>)> + 'g {
    let world = &game.mission.world;
    Direction::ALL.into_iter().filter_map(move |dir| {
        let at = world.player().neighbor(dir)?;
        let found = world.monsters().iter().find(|m| m.position == at)?;
        world.can_see_monster(found).then_some((dir, found))
    })
}

/// Row ids start at 1 and follow the monster, not its place in the list.
fn row_id(m: &Monster) -> u64 {
    m.slot() as u64 + 1
}

/// The direction from `from` to `to` on one of the eight lines.
fn line(from: Point, to: Point) -> Option<Direction> {
    let dx = i32::from(to.x) - i32::from(from.x);
    let dy = i32::from(to.y) - i32::from(from.y);
    if (dx, dy) == (0, 0) || (dx != 0 && dy != 0 && dx.abs() != dy.abs()) {
        return None;
    }
    Direction::ALL.into_iter().find(|&dir| {
        let step = Point { x: 1, y: 1 }.neighbor(dir);
        step.is_some_and(|p| (i32::from(p.x) - 1, i32::from(p.y) - 1) == (dx.signum(), dy.signum()))
    })
}

fn content(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(ID, tr("던질 방향", "Aim a throw"));
    list.rows = opponents(game)
        .map(|(dir, m)| {
            let fixed = m.has_monster_flag("IMMOBILE");
            let name = language.creature_label(&game.mission, m, dir);
            let mut row = PanelRow::new(row_id(m), [name, String::new()]);
            row.enabled = !fixed;
            row.detail = if fixed {
                tr("던질 수 없는 상대입니다.", "This one cannot be thrown.")
            } else {
                tr(
                    "직선이나 대각선의 칸을 고르세요.",
                    "Pick a square straight or diagonal.",
                )
            }
            .into();
            row
        })
        .collect();
    list.action('.', tr("방향 고르기", "Pick the way"));
    list
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let (target, from) = opponents(game)
        .find(|(_, m)| row_id(m) == row)
        .map(|(dir, m)| (dir, m.position))
        .context("this opponent is gone")?;
    match deed {
        Deed::Act('.') => Ok(Step::Square { from }),
        Deed::Square(to) => {
            let toward = line(from, *to).context("pick a square straight or diagonal")?;
            game.mission.apply(Action::Hurl { target, toward });
            ensure!(
                !matches!(
                    game.mission.last,
                    Some((Outcome::Blocked | Outcome::NoTarget, _))
                ),
                "you cannot throw that way"
            );
            Ok(Step::Changed)
        }
        _ => bail!("no such action"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            tests::{checkout, Table},
            Input,
        },
        controls::panels::tests::{frames, replayed},
        mission::{Mission, Start},
    };
    use crt_core::{MapSpec, Survivor, Wave, World};

    const AT: Point = Point { x: 10, y: 10 };

    /// A judo fighter with a zombie to the east, on open floor.
    fn mat(seed: u64, wave: Option<Wave>) -> Mission<'static> {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut game = start.build(data, Some(maps)).unwrap();
        let hall = serde_json::json!({"rows":vec![".".repeat(24);24],"fill_ter":"t_floor"});
        let spec: MapSpec = serde_json::from_value(hall).unwrap();
        let mut world = World::new(spec.build(data).unwrap(), AT).unwrap();
        if let Some(wave) = wave {
            world.enable_wave(wave).unwrap();
        }
        world
            .set_survivor(Survivor {
                strength: 20,
                dexterity: 20,
                melee: 10,
                ..Survivor::new(data)
            })
            .unwrap();
        world.enable_injuries().unwrap();
        world.seed_combat(seed);
        world.enable_combat().unwrap();
        world.enable_monster_tactics().unwrap();
        world.enable_lifecycle(42).unwrap();
        world.enable_advanced_tactics().unwrap();
        world.enable_combat_effects().unwrap();
        world.enable_weapon_attacks().unwrap();
        world.enable_martial_arts(7, &["style_judo"]).unwrap();
        world.enable_martial_techniques().unwrap();
        world.enable_martial_selection().unwrap();
        world.set_martial_style(Some("style_judo")).unwrap();
        world.set_technique(Some("tec_judo_throw")).unwrap();
        world
            .spawn_monster(Point { x: 11, y: 10 }, "mon_zombie")
            .unwrap();
        game.world = world;
        game
    }

    fn zombie(game: &Session) -> Point {
        game.mission.world.monsters()[0].position
    }

    fn open(game: &mut Session<'static>) -> anyhow::Result<()> {
        game.open_panel(ID)
    }

    fn row(game: &Session) -> u64 {
        row_id(&game.mission.world.monsters()[0])
    }

    /// Open the list, pick the zombie and confirm the square north east of
    /// it. Neither step takes time; the throw does.
    fn aim(game: &mut Session<'static>, up: bool) {
        let mut table = Table::new(game);
        open(game).unwrap();
        let now = game.mission.world.elapsed_moves();
        game.pick(ID, row(game), '.').unwrap();
        assert_eq!(game.map_cursor().unwrap().at, zombie(game));
        assert_eq!(game.mission.world.elapsed_moves(), now);
        for key in [Input::Right, Input::Right]
            .into_iter()
            .chain(up.then_some([Input::Up, Input::Up]).into_iter().flatten())
        {
            table.press(key, game);
        }
        table.press(Input::Enter, game);
    }

    /// Both languages at both sizes show the list, the throw and the damage
    /// that it did; a reload and a replay of the commands agree with play.
    #[test]
    fn the_aimed_throw_is_listed_replayed_and_logged() {
        // A second zombie stands north east of the first one.
        let crowded = |seed| {
            let mut game = mat(seed, Some(Wave::CURRENT));
            game.world
                .spawn_monster(Point { x: 12, y: 9 }, "mon_zombie")
                .unwrap();
            game
        };
        let records = |s: &Session| {
            let log = s.mission.world.combat_report();
            log.map_or(0, |log| {
                log.attacks
                    .iter()
                    .filter(|a| a.trajectory.is_some())
                    .count()
                    * log.attacks.len()
            })
        };
        let seed = (0..64)
            .find(|&seed| {
                let mut s = Session::new(crowded(seed));
                aim(&mut s, true);
                records(&s) == 3
            })
            .expect("a throw into the second zombie");
        let initial = crowded(seed);
        let mut s = Session::new(initial.clone());
        open(&mut s).unwrap();
        for (frame, title) in
            frames(&s)
                .iter()
                .zip(["던질 방향", "던질 방향", "Aim a throw", "Aim a throw"])
        {
            assert!(frame.contains(title), "{frame}");
        }
        s.cancel();
        aim(&mut s, true);
        assert!(s.mission.world.elapsed_moves() > 0);
        assert_eq!(
            serde_json::to_value(s.mission.world.snapshot().unwrap()).unwrap(),
            serde_json::to_value(replayed(&s).mission.world.snapshot().unwrap()).unwrap()
        );

        s.cancel();
        s.key('?').unwrap();
        let mut pages = vec![String::new(); 4];
        for _ in 0..s.combat_pages() {
            for (all, frame) in pages.iter_mut().zip(frames(&s)) {
                all.push_str(&frame);
            }
            s.key(']').unwrap();
        }
        for (all, texts) in pages.iter().zip([
            ["던져진 피해", "판정 없이 명중"],
            ["던져진 피해", "판정 없이 명중"],
            ["Damage from the throw", "Always hits"],
            ["Damage from the throw", "Always hits"],
        ]) {
            for text in texts {
                assert!(all.contains(text), "{text}\n{all}");
            }
        }
    }

    /// The technique menu says what a throw does.
    #[test]
    fn the_technique_menu_shows_how_it_throws() {
        let mut s = Session::new(mat(1, Some(Wave::CURRENT)));
        let index = s
            .mission
            .world
            .technique_choices()
            .position(|t| t.id == "tec_judo_throw")
            .unwrap()
            + 2;
        s.replay(&format!("@t{index}")).unwrap();
        for (frame, text) in frames(&s).iter().zip([
            "3초 이상 넘어짐",
            "3초 이상 넘어짐",
            "Falls 3 s or more",
            "Falls 3 s or more",
        ]) {
            assert!(frame.contains(text), "{frame}");
        }
    }

    /// No list without a controlled technique or in an earlier campaign, and a
    /// square off the eight lines changes nothing.
    #[test]
    fn the_list_is_refused_where_nothing_can_be_aimed() {
        let mut old = Session::new(mat(1, Wave::of_release("0.209.0")));
        assert!(open(&mut old).is_err());
        let mut plain = mat(1, Some(Wave::CURRENT));
        plain.world.set_technique(None).unwrap();
        assert!(open(&mut Session::new(plain)).is_err());

        assert_eq!(line(AT, AT), None);
        assert_eq!(line(AT, Point { x: 12, y: 11 }), None);
        assert_eq!(line(AT, Point { x: 7, y: 13 }), Some(Direction::SouthWest));
        let mut s = Session::new(mat(1, Some(Wave::CURRENT)));
        open(&mut s).unwrap();
        let zombie_row = row(&s);
        s.pick(ID, zombie_row, '.').unwrap();
        let off_the_lines = Deed::Square(Point { x: 13, y: 11 });
        assert!(s.choose(ID, zombie_row, off_the_lines).is_err());
        assert_eq!(s.mission.world.elapsed_moves(), 0);
        assert_eq!(zombie(&s), Point { x: 11, y: 10 });
    }

    /// An adjacent monster hidden by `bio_blindfold` must not appear in the
    /// aimed-throw opponent list.
    #[test]
    fn opponents_excludes_unseen_adjacent_monster() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (mut data, maps) = crt_core::Catalog::load_with_maps(&root).unwrap();
        data.enable_implant_rules();
        let data: &'static crt_core::Catalog = Box::leak(Box::new(data));
        let maps: &'static crt_core::MapLibrary = Box::leak(Box::new(maps));
        let temp = std::env::temp_dir().join(format!("crt-blind-throws-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(temp.join("maps/0.0.0")).unwrap();
        let raw = serde_json::json!({
            "turn": 43200,
            "player": {
                "name": "Explorer",
                "abs_pos": [4, 4, 0],
                "str_max": 20,
                "dex_max": 20,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "my_bionics": [
                    {"id": "bio_power_storage", "powered": false},
                    {"id": "bio_blindfold", "powered": false}
                ],
                "power_level": "90 kJ",
                "max_power_level": "100 kJ"
            },
            "active_monsters": [
                {"typeid": "mon_zombie", "pos_abs": [5, 4, 0], "hp": 20}
            ]
        });
        std::fs::write(temp.join("test.sav"), format!("# version 30\n{raw}")).unwrap();
        let map =
            serde_json::json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]]}]);
        std::fs::write(temp.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
        let save = crt_core::BnSave::load_world(&temp.join("test.sav"), data);
        let _ = std::fs::remove_dir_all(&temp);
        let save = save.unwrap();
        let mut mission = Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Start::default()
        }
        .build(data, Some(maps))
        .unwrap();
        let at = mission.world.monsters()[0].position;
        mission.world.set_bionic("bio_blindfold", true).unwrap();
        let s = Session::new(mission);
        assert!(!s.mission.world.can_see(at));
        assert!(opponents(&s).next().is_none());
        assert!(!(PANEL.available)(&s));
    }
}
