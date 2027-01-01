//! The translocator list: register and deactivate the gates next to the
//! survivor, travel between them and cast the translocation spell at one.
//! The rules are in `world::translocation` of the core, the rows in
//! `view::translocator`.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{gates, Direction, Point, TranslocatorLocation, TravelBlock, World};

use super::{
    panels::{After, Deed, PanelDef, Said, Step},
    Session,
};
use crate::{
    messages::Message,
    view::{marks::Tone, translocator::list},
};

pub(crate) const ID: &str = "translocator";

pub(crate) const PANEL: PanelDef = PanelDef {
    id: ID,
    key: None,
    label: ("이동 장치", "Translocator"),
    available: |game| {
        let world = &game.mission.world;
        world.in_wave(gates::SM_TRANSLOCATOR)
            && !game.mission.phase.finished()
            && world.survivor().is_some()
            && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
            && (!beside(world).is_empty() || world.translocation_spells().next().is_some())
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

/// Rows 1 to 9 are the gates within reach, by the place of their square.
const REACH: u64 = 9;
/// Rows that travel from a gate within reach, one for each registered gate.
pub(crate) const TRAVEL: u64 = 100;
/// The reason shown while a spell has nowhere to go.
pub(crate) const NOWHERE: u64 = 999;
/// Rows that cast a spell: `CAST * (spell + 1) + gate`.
pub(crate) const CAST: u64 = 1000;

const NAME: &str = "name";
const SURE: &str = "sure";
pub(crate) const DEACTIVATE: char = 'd';
/// Bytes of a gate name, the limit of the rules.
const NAME_LIMIT: usize = 128;

/// The gates within reach: the row and the square of each.
pub(crate) fn beside(world: &World) -> Vec<(u64, Point)> {
    let player = world.player();
    std::iter::once(Some(player))
        .chain(Direction::ALL.into_iter().map(|d| player.neighbor(d)))
        .zip(1..=REACH)
        .filter_map(|(at, row)| Some((row, at?)))
        .filter(|&(_, at)| world.has_translocator_at(at))
        .collect()
}

/// Whether the survivor can travel from a registered gate within reach.
pub(crate) fn at_gate(world: &World) -> bool {
    let zone = world.active_zone();
    beside(world)
        .iter()
        .any(|&(_, at)| world.knows_translocator(zone, at))
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    match row {
        1..=REACH => examine(game, row, deed),
        NOWHERE => Err(said(
            "등록한 이동 장치가 없습니다. 장치를 조사해 등록하세요.",
            "No translocator is registered. Examine one first.",
        )),
        _ => {
            ensure!(*deed == Deed::Act('.'), "no such action");
            travel(game, row)
        }
    }
}

fn said(ko: &str, en: &str) -> anyhow::Error {
    Said(Message::new(Tone::Warn, ko, en)).into()
}

fn examine(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    let (_, at) = beside(world)
        .into_iter()
        .find(|&(found, _)| found == row)
        .context("no translocator there")?;
    let zone = world.active_zone().to_owned();
    let known = world.knows_translocator(&zone, at);
    match deed {
        Deed::Act('.') if !known => Ok(Step::Text {
            field: NAME,
            label: ("이 장치의 이름", "Name this gate"),
            text: String::new(),
            limit: NAME_LIMIT,
        }),
        Deed::Act('.') => Err(said(
            "아래에서 목적지를 고르세요. d는 해제입니다.",
            "Choose a destination below. d deactivates.",
        )),
        Deed::Act(DEACTIVATE) if known => Ok(Step::Text {
            field: SURE,
            label: ("장치를 해제하려면 y", "Type y to deactivate the gate"),
            text: String::new(),
            limit: 4,
        }),
        Deed::Text { field, text } if field == NAME => {
            world.register_translocator(at, text)?;
            game.tell(Message::new(
                Tone::Plain,
                "전송 관문을 활성화합니다.",
                "Translocator gate active.",
            ));
            Ok(Step::Changed)
        }
        // A Korean keyboard types that key as a vowel.
        Deed::Text { field, text } if field == SURE => {
            if !matches!(text.trim(), "y" | "Y" | "ㅛ") {
                return Ok(Step::Free);
            }
            world.unregister_translocator(&zone, at)?;
            game.tell(Message::new(
                Tone::Plain,
                "이동 장치를 해제했습니다.",
                "Translocator gate deactivated.",
            ));
            Ok(Step::Changed)
        }
        _ => bail!("no such action"),
    }
}

fn travel(game: &mut Session, row: u64) -> Result<Step> {
    let world = &mut game.mission.world;
    let (spell, gate) = if row >= CAST {
        let spell = usize::try_from(row / CAST - 1)?;
        let spell = world.translocation_spells().nth(spell);
        (Some(spell.context("no such spell")?.id.clone()), row % CAST)
    } else {
        ensure!(at_gate(world), "no registered translocator within reach");
        (None, row.checked_sub(TRAVEL).context("no such row")?)
    };
    let gate = world
        .translocators()
        .get(usize::try_from(gate)?)
        .context("no such gate")?;
    let gate: TranslocatorLocation = gate.location();
    if let Some(block) = world.translocation_block(&gate.zone, gate.position) {
        let (ko, en) = reason(block);
        return Err(said(ko, en));
    }
    let arrived = match spell {
        Some(spell) => {
            let report = world.cast_translocation(&spell, &gate).map_err(|_| {
                said(
                    "지금은 시전할 수 없습니다. 마력과 상태를 확인하세요.",
                    "You cannot cast it now. Check mana and state.",
                )
            })?;
            report.success
        }
        None => {
            world.translocate_to(&gate.zone, gate.position)?;
            true
        }
    };
    game.mission.update_valley();
    game.tell(if arrived {
        Message::new(
            Tone::Plain,
            "이동 장치로 이동했습니다.",
            "You arrive at the gate.",
        )
    } else {
        Message::new(Tone::Warn, "주문에 실패했습니다.", "The spell fails.")
    });
    Ok(Step::Then(After::Map))
}

/// Why the trip is refused, in Korean and English.
fn reason(block: TravelBlock) -> (&'static str, &'static str) {
    use TravelBlock::*;
    match block {
        Unregistered => ("등록하지 않은 장치입니다.", "That gate is not registered."),
        Dead => ("죽은 뒤에는 이동할 수 없습니다.", "You are dead."),
        Shell => ("먼저 껍데기에서 나오세요.", "Leave your shell first."),
        Riding => ("먼저 탈것에서 내리세요.", "Dismount first."),
        Webbed => ("먼저 거미줄에서 벗어나세요.", "Escape the web first."),
        Grabbed => ("먼저 붙잡힌 상태를 푸세요.", "Break the grab first."),
        Aboard => ("먼저 차량에서 내리세요.", "Leave the vehicle first."),
        Missing => (
            "목적지의 장치가 없거나 막혔습니다.",
            "The gate there is gone or blocked.",
        ),
        Occupied => (
            "목적지의 장치를 무언가 막고 있습니다.",
            "Something stands on that gate.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::tests::campaign,
        controls::{powers::PowersPage, Mode},
        mission::CampaignRules,
        view::{Language, View},
    };
    use crt_core::{mods::ModIndex, Calendar, Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::{fs, path::Path, sync::OnceLock};
    use unicode_width::UnicodeWidthStr;

    const HOME: Point = Point { x: 2, y: 4 };
    /// Beside [`HOME`].
    const NEAR: Point = Point { x: 2, y: 5 };
    /// The second gate, far from the first.
    const FAR: Point = Point { x: 9, y: 4 };
    const FAR_SIDE: Point = Point { x: 8, y: 4 };

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
            let mut data = ModIndex::discover(&root.join("mods"))
                .unwrap()
                .resolve(&["MagicalNights"])
                .unwrap()
                .load_for_mission()
                .unwrap();
            let dir = std::env::temp_dir().join(format!("crt_gates_{}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            let cart = json!([{
                "id": "test_cart", "type": "SPELL", "name": { "str": "cart" },
                "description": "test spell", "valid_targets": ["ground"],
                "flags": ["NO_FAIL", "NO_LEGS", "NO_HANDS"],
                "effect": "summon_vehicle", "effect_str": "shopping_cart",
                "shape": "blast", "energy_source": "NONE",
                "base_casting_time": 100, "final_casting_time": 100,
                "min_range": 8, "max_range": 8,
                "min_duration": 300, "max_duration": 300, "max_level": 0
            }]);
            fs::write(dir.join("spells.json"), cart.to_string()).unwrap();
            data.load_spells(&dir).unwrap();
            data.enable_spell_effects(&root.join("mods/MagicalNights"))
                .unwrap();
            let _ = fs::remove_dir_all(&dir);
            data
        })
    }

    /// A game on a small floor with two translocator gates.
    fn game(wave: Wave, spells: &[(&str, u8)], player: Point) -> Session<'static> {
        let mut game = campaign(CampaignRules::default(), None);
        let data = data();
        let mut rows = vec!["............".to_owned(); 9];
        rows[usize::from(NEAR.y)] = "..G.........".into();
        rows[usize::from(FAR.y)] = ".........G..".into();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows, "fill_ter": "t_floor",
            "furniture": { "G": "f_magiclysm_translocator_gate" }
        }))
        .unwrap();
        let noon = Calendar::new(0, 12, 14).unwrap();
        let mut world = World::new(spec.build(data).unwrap(), player).unwrap();
        world.enable_wave(wave).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.seed_combat(3);
        world.enable_injuries().unwrap();
        world.enable_needs().unwrap();
        world.enable_combat().unwrap();
        world.enable_settlement(noon).unwrap();
        world
            .enable_vehicles(data.vehicle_catalog().unwrap(), noon)
            .unwrap();
        world.enable_mutations(&[]).unwrap();
        world.enable_bionics(&[], 0).unwrap();
        world.enable_magic(20, spells).unwrap();
        game.mission.world = world;
        game
    }

    fn frames(game: &Session, shown: &[(&str, &str)]) {
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let color = false;
                let frame = View { language, color }.frame(game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                assert!(
                    frame.lines().all(|l| l.width() <= usize::from(cols)),
                    "{frame}"
                );
                for &(ko, en) in shown {
                    assert!(frame.contains(language.text(ko, en)), "{frame}");
                }
            }
        }
    }

    fn name(game: &mut Session, row: u64, name: &str) {
        game.choose(ID, row, Deed::Act('.')).unwrap();
        game.choose(
            ID,
            row,
            Deed::Text {
                field: NAME.into(),
                text: name.into(),
            },
        )
        .unwrap();
    }

    fn row_of(world: &World, at: Point) -> u64 {
        beside(world).iter().find(|&&(_, p)| p == at).unwrap().0
    }

    /// Examine a gate, name it, travel to another one and deactivate it. The
    /// recorded choices replay to the same game.
    #[test]
    fn a_gate_is_named_travelled_to_and_deactivated() {
        let start = || game(Wave::CURRENT, &[], FAR_SIDE);
        let mut game = start();
        let far = row_of(&game.mission.world, FAR);
        game.open_panel(ID).unwrap();
        name(&mut game, far, "far");
        frames(
            &game,
            &[
                ("곁의 장치: far", "Gate here: far"),
                ("이동: far", "Travel: far"),
            ],
        );
        let before = game.mission.world.elapsed_moves();
        game.choose(ID, TRAVEL, Deed::Act('.')).unwrap();
        assert!(game.panel().is_none());
        assert_eq!(game.mission.world.player(), FAR);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        game.open_panel(ID).unwrap();
        let here = row_of(&game.mission.world, FAR);
        game.choose(ID, here, Deed::Act(DEACTIVATE)).unwrap();
        game.choose(
            ID,
            here,
            Deed::Text {
                field: SURE.into(),
                text: "y".into(),
            },
        )
        .unwrap();
        assert!(game.mission.world.translocators().is_empty());

        let mut replayed = start();
        let recorded = game.commands().to_owned();
        replayed.replay(&recorded).unwrap();
        assert_eq!(replayed.mission.world.player(), FAR);
        assert!(replayed.mission.world.translocators().is_empty());
        assert_eq!(replayed.commands(), recorded);
    }

    /// BN's fake local gateway opens the same travel list as examining
    /// the furniture. A nearby gate works without learning a spell.
    #[test]
    fn the_local_gateway_uses_the_registered_destination() {
        let mut game = game(Wave::CURRENT, &[], FAR_SIDE);
        let world = &mut game.mission.world;
        let kind = data().item_kind("translocation_caster").unwrap();
        let gateway = world.give_starting_item(kind).unwrap();
        world.register_translocator(FAR, "far").unwrap();
        let before = world.mana();
        game.activate_item(gateway).unwrap();
        assert_eq!(game.panel().unwrap().id, ID);
        game.choose(ID, TRAVEL, Deed::Act('.')).unwrap();
        assert_eq!(game.mission.world.player(), FAR);
        assert_eq!(game.mission.world.mana(), before);
        assert_eq!(game.mission.world.known_spells().count(), 0);
    }

    /// The translocation spell opens the list of gates from the powers screen
    /// and takes the survivor there. Without a gate it says why and costs
    /// nothing.
    #[test]
    fn the_translocation_spell_asks_for_a_registered_gate() {
        let mut game = game(Wave::CURRENT, &[("translocate_self", 20)], HOME);
        let cast = |game: &mut Session| {
            game.begin_powers().unwrap();
            game.powers_key('s').unwrap();
            assert_eq!(game.powers.page, PowersPage::Spells);
            game.powers_key('.').unwrap();
            assert!(game.mode == Mode::Panel && game.panel.id == ID);
        };
        cast(&mut game);
        let gate_row = row_of(&game.mission.world, NEAR);
        let before = game.mission.world.elapsed_moves();
        frames(
            &game,
            &[(
                "등록한 이동 장치가 없습니다.",
                "No translocator is registered.",
            )],
        );
        assert!(game.choose(ID, NOWHERE, Deed::Act('.')).is_err());
        assert_eq!(game.mission.world.elapsed_moves(), before);
        name(&mut game, gate_row, "home");
        frames(&game, &[("주문: home", "Cast: home")]);
        game.cancel();
        cast(&mut game);
        let mana = game.mission.world.mana();
        game.choose(ID, CAST, Deed::Act('.')).unwrap();
        assert!(game.panel().is_none());
        assert!(game.mission.world.elapsed_moves() > before);
        assert!(game.mission.world.mana() < mana);
        assert_eq!(game.mission.world.player(), NEAR);
    }

    /// Older rules show no list and leave the powers screen as it was.
    #[test]
    fn older_rules_have_no_translocator_list() {
        let older = Wave::of_release("0.209.0").unwrap();
        let mut game = game(older, &[], HOME);
        assert!(game.lists().all(|def| def.id != ID));
        assert!(game.open_panel(ID).is_err());
    }

    /// BN tells the survivor who sees a summoned vehicle leave.
    #[test]
    fn a_leaving_summoned_vehicle_is_told() {
        let mut game = game(Wave::CURRENT, &[("test_cart", 0)], HOME);
        let aim = Point { x: 4, y: 3 };
        game.mission.world.cast_spell("test_cart", aim).unwrap();
        assert_eq!(game.mission.world.vehicles().count(), 1);
        for _ in 0..5 {
            game.key('.').unwrap();
            if game.mission.world.vehicles().count() == 0 {
                break;
            }
        }
        assert_eq!(game.mission.world.vehicles().count(), 0);
        frames(
            &game,
            &[(
                "당신의 shopping_cart이(가) 사라졌습니다.",
                "Your shopping_cart winks out of existence.",
            )],
        );
    }
}
