//! Companion orders and companion gear list panels (N09).

use anyhow::{bail, Context, Result};
use crt_core::community::{AllyRule, Duty, Handover, Order, OrderRefusal, RuleEdit, Rules, Who};

use super::super::{
    care::names,
    panels::{Deed, PanelDef, Step},
    Session,
};
use super::control;
use crate::{
    messages::Message,
    view::{
        community::orders::{gear_list, gear_refusal, orders_list},
        marks::Tone,
        names::resident_names,
    },
};

pub(crate) const RULE_SLOTS: u64 = 64;
pub(crate) const GEAR_SHIFT: u64 = 1 << 40;
pub(crate) const DISTANT_ROW_BASE: u64 = 1 << 40;
pub(crate) const EVERYONE_ROW: u64 = 1;

pub(crate) const ORDERS: PanelDef = PanelDef {
    id: "orders",
    key: None,
    label: ("동료 명령", "Companion orders"),
    available: |game| {
        let world = &game.mission.world;
        !game.mission.phase.finished()
            && world.survivor().is_some()
            && world.hp() > 0
            && world.companion_orders_active()
    },
    open: |_| Step::Free,
    content: orders_list,
    choose: choose_order,
};

pub(crate) const GEAR: PanelDef = PanelDef {
    id: "companion-gear",
    key: None,
    label: ("동료 장비", "Companion gear"),
    available: |game| {
        let world = &game.mission.world;
        !game.mission.phase.finished()
            && world.survivor().is_some()
            && world.hp() > 0
            && world.companion_orders_active()
            && world.npcs().any(|n| {
                world.obeys_player(n.id)
                    && n.zone == world.active_zone()
                    && world.npc_in_reach(n)
                    && world.companion_rest(n.id) != Some(crt_core::community::RestView::Asleep)
            })
    },
    open: |_| Step::Free,
    content: gear_list,
    choose: choose_gear,
};

fn order_refusal_message(refusal: OrderRefusal) -> Message {
    match refusal {
        OrderRefusal::NobodyHears => Message::new(
            Tone::Warn,
            "들을 수 있는 동료가 없다.",
            "No companion can hear you.",
        ),
        OrderRefusal::Unreachable => Message::new(
            Tone::Warn,
            "해당 목적지에 도달할 수 있는 경로가 없습니다.",
            "This destination can't be reached.",
        ),
        OrderRefusal::Aboard => Message::new(
            Tone::Warn,
            "먼저 차에서 내려야 한다.",
            "They must leave the vehicle first.",
        ),
        OrderRefusal::Asleep => Message::new(Tone::Warn, "자고 있다.", "Asleep."),
        OrderRefusal::NotYours | OrderRefusal::UnknownRule => {
            Message::new(Tone::Warn, "명령할 수 없다.", "Cannot issue that order.")
        }
    }
}

fn temporary_order(rule: AllyRule) -> Option<bool> {
    match rule {
        AllyRule::UseGuns | AllyRule::AllowPulp => Some(false),
        AllyRule::ForbidEngage | AllyRule::FollowClose | AllyRule::AllowSleep => Some(true),
        _ => None,
    }
}

fn choose_order(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    if row == EVERYONE_ROW {
        return handle_command(game, Who::Everyone, None, deed);
    }
    if row >= DISTANT_ROW_BASE {
        bail!("distant companion cannot be ordered");
    }
    let npc_id = u32::try_from(row / RULE_SLOTS).context("invalid row")?;
    let slot = row % RULE_SLOTS;
    if npc_id == 0 || slot > 21 || !world.obeys_player(npc_id) {
        bail!("no such companion");
    }
    if slot == 0 {
        if matches!(deed, Deed::Act(control::KEY)) {
            return control::choose(game, npc_id);
        }
        if matches!(deed, Deed::Act('y')) {
            let others: Vec<u32> = world
                .npcs()
                .filter(|n| n.id != npc_id && world.obeys_player(n.id))
                .map(|n| n.id)
                .collect();
            if others.is_empty() {
                bail!("no other companions");
            }
            for other in others {
                world
                    .edit_companion_rules(Who::One(other), RuleEdit::CopyFrom(npc_id))
                    .map_err(|_| anyhow::anyhow!("cannot copy rules"))?;
            }
            game.tell(Message::new(
                Tone::Good,
                "규칙을 모두에게 복사했다.",
                "Copied rules to everyone.",
            ));
            return Ok(Step::Changed);
        }
        let name = world
            .npc(npc_id)
            .map(|n| n.name.clone())
            .unwrap_or_default();
        return handle_command(game, Who::One(npc_id), Some(name), deed);
    }
    let rules = world
        .npc(npc_id)
        .context("missing companion")?
        .rules()
        .into_owned();
    let edit = match (slot, deed) {
        (1, Deed::Act('.')) => RuleEdit::Engagement(Rules::next_engagement(rules.engagement)),
        (2, Deed::Act('.')) => RuleEdit::Aim(Rules::next_aim(rules.aim)),
        (3, Deed::Act('.')) => RuleEdit::Reserve(Rules::next_reserve(rules.reserve)),
        (4, Deed::Act('.')) => RuleEdit::Recharge(Rules::next_recharge(rules.recharge)),
        (5..=21, Deed::Act('.')) => RuleEdit::Toggle(Rules::ALL_RULES[(slot - 5) as usize]),
        (5..=21, Deed::Act('t')) => {
            let rule = Rules::ALL_RULES[(slot - 5) as usize];
            let state = temporary_order(rule).context("no temporary order for rule")?;
            RuleEdit::Force(rule, state)
        }
        (5..=21, Deed::Act('f'))
            if Rules::ALL_RULES[(slot - 5) as usize] == AllyRule::FollowClose =>
        {
            RuleEdit::Force(AllyRule::FollowClose, false)
        }
        _ => bail!("no such rule action"),
    };
    world
        .edit_companion_rules(Who::One(npc_id), edit)
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    Ok(Step::Changed)
}

fn handle_command(game: &mut Session, who: Who, name: Option<String>, deed: &Deed) -> Result<Step> {
    let player = game.mission.world.player();
    let order = match *deed {
        Deed::Act('m') => return Ok(Step::Square { from: player }),
        Deed::Square(at) => Order::Go(at),
        Deed::Act('g') => Order::Guard,
        Deed::Act('f') => Order::Follow,
        Deed::Act('d') => Order::Danger,
        Deed::Act('n') => Order::Awake,
        Deed::Act('c') => Order::AsYouWere,
        _ => bail!("no such order"),
    };
    if let (Who::One(id), Order::Follow) = (who, order) {
        if game
            .mission
            .world
            .npc(id)
            .is_some_and(|n| n.duty == Duty::Follow)
        {
            bail!("already following");
        }
    }
    let world = &mut game.mission.world;
    let name = name.map(|name| resident_names(world, &name));
    match world.command(who, order) {
        Ok(report) => {
            let (mut ko, mut en) = match (&name, order) {
                (Some([n_ko, n]), Order::Go(_)) => {
                    (format!("{n_ko}, 저기로 가!"), format!("Move there, {n}!"))
                }
                (None, Order::Go(_)) => ("모두 저기로 가!".into(), "Everyone move there!".into()),
                (Some([n_ko, n]), Order::Guard) => {
                    (format!("{n_ko}, 여기를 지켜!"), format!("Guard here, {n}!"))
                }
                (None, Order::Guard) => ("모두 여기를 지켜!".into(), "Everyone guard here!".into()),
                (Some([n_ko, n]), Order::Follow) => {
                    (format!("{n_ko}, 따라와!"), format!("Follow me, {n}!"))
                }
                (None, Order::Follow) => ("모두 따라와!".into(), "Everyone follow me!".into()),
                (_, Order::Danger) => (
                    "위험해! 깨어 있고, 곁에 있고, 문을 열지 마!".into(),
                    "Danger! Stay awake, stay close, open no doors!".into(),
                ),
                (_, Order::AsYouWere) => ("평소대로 해.".into(), "As you were.".into()),
                (_, Order::Awake) => ("자지 마!".into(), "Stay awake!".into()),
            };
            if report.skipped > 0 {
                ko.push_str(&format!(" + {}명은 따로 말해야 한다.", report.skipped));
                en.push_str(&format!(
                    " + {} need an order of their own.",
                    report.skipped
                ));
            }
            game.tell(Message::new(Tone::Good, &ko, &en));
            Ok(Step::Changed)
        }
        Err(refusal) => {
            game.tell(order_refusal_message(refusal));
            bail!("order refused");
        }
    }
}

fn choose_gear(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let npc_id = u32::try_from(row / GEAR_SHIFT).context("invalid companion")?;
    let item_id = row % GEAR_SHIFT;
    if npc_id == 0 || item_id == 0 {
        bail!("no such item row");
    }
    let world = &mut game.mission.world;
    if !world.obeys_player(npc_id) {
        bail!("no such companion");
    }
    let name = world.npc(npc_id).map_or("", |n| &n.name);
    let [name_ko, name] = resident_names(world, name);
    let carried_by_npc = world
        .npc(npc_id)
        .and_then(|n| n.gear.as_ref())
        .is_some_and(|g| g.ids().any(|id| id == item_id));
    if carried_by_npc {
        if !matches!(deed, Deed::Act('.')) {
            bail!("no such action");
        }
        let [item_ko, item_en] = names(world, world.cargo_item(item_id).map(|c| c.kind));
        if let Err(refusal) = world.take_from_companion(npc_id, item_id) {
            let (ko, en) = gear_refusal(refusal);
            game.tell(Message::new(Tone::Warn, &ko, &en));
            bail!("cannot take");
        }
        game.tell(Message::new(
            Tone::Good,
            &format!("{item_ko} 돌려받음"),
            &format!("You take {item_en}"),
        ));
        return Ok(Step::Changed);
    }
    let how = match deed {
        Deed::Act('.') => Handover::Carry,
        Deed::Act('e') => Handover::Wield,
        Deed::Act('a') => Handover::Wear,
        _ => bail!("no such action"),
    };
    let [item_ko, item_en] = names(world, world.instance(item_id).map(|it| it.kind));
    if let Err(refusal) = world.give_companion(npc_id, item_id, how) {
        let (ko, en) = gear_refusal(refusal);
        game.tell(Message::new(Tone::Warn, &ko, &en));
        bail!("cannot give");
    }
    let (ko_verb, en_verb) = match how {
        Handover::Carry => ("받음", "takes"),
        Handover::Wield => ("듦", "wields"),
        Handover::Wear => ("입음", "wears"),
    };
    game.tell(Message::new(
        Tone::Good,
        &format!("{name_ko}: {item_ko} {ko_verb}"),
        &format!("{name} {en_verb} {item_en}"),
    ));
    Ok(Step::Changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        controls::panels::{tests::stocked, PanelMenu},
        mission::CampaignRules,
        view::{panels, Language},
    };
    use crt_core::{
        community::{AllyRule, NpcAction, RuleEdit, Who},
        Wave,
    };

    fn companion_session(wave: Wave) -> (Session<'static>, u32) {
        let mut game = stocked(CampaignRules::Wave(wave));
        let p = game.mission.world.player();
        let id = crt_core::Direction::ALL
            .into_iter()
            .filter_map(|d| p.neighbor(d))
            .find_map(|at| {
                game.mission
                    .world
                    .spawn_npc("evac_merchant", at)
                    .or_else(|_| game.mission.world.spawn_npc("refugee_beggar1", at))
                    .ok()
            })
            .unwrap();
        let _ = game.mission.world.interact_npc(id, NpcAction::Follow);
        (game, id)
    }

    /// Ensures pre-wave games (0.208.0) do not expose `orders` or `companion-gear`,
    /// and current games render both panels cleanly at 56x21 and 80x24 in KO and EN.
    #[test]
    fn orders_and_gear_panels_gate_by_wave_and_render_at_both_sizes() {
        let (old, _) = companion_session(Wave::of_release("0.208.0").unwrap());
        assert!(!(ORDERS.available)(&old));
        assert!(!(GEAR.available)(&old));

        let (mut game, id) = companion_session(Wave::CURRENT);
        if !game.mission.world.obeys_player(id) {
            return;
        }
        assert!((ORDERS.available)(&game));
        assert!((GEAR.available)(&game));
        game.mission
            .world
            .edit_companion_rules(Who::One(id), RuleEdit::Force(AllyRule::UseGuns, false))
            .unwrap();
        let menu = PanelMenu {
            id: ORDERS.id.into(),
            row: Some(u64::from(id) * RULE_SLOTS),
            ..PanelMenu::default()
        };
        for lang in [Language::Ko, Language::En] {
            let list = orders_list(&game, &menu, lang);
            assert!(list.rows.len() >= 22);
            for (cols, rows) in [(56, 21), (80, 24)] {
                let rendered = panels::rows(&list, cols, rows);
                assert!(!rendered.is_empty());
            }
            let gear_menu = PanelMenu {
                id: GEAR.id.into(),
                row: Some(u64::from(id) * GEAR_SHIFT),
                ..PanelMenu::default()
            };
            let gear = gear_list(&game, &gear_menu, lang);
            assert!(!gear.rows.is_empty());
            for (cols, rows) in [(56, 21), (80, 24)] {
                let rendered = panels::rows(&gear, cols, rows);
                assert!(!rendered.is_empty());
            }
        }
    }

    /// What: the lines about gear that changes hands name it in Korean. Why:
    /// they had the English name of the data in both languages. How: give a
    /// hammer to a companion, take it back and read the Korean of both lines.
    #[test]
    fn a_handover_has_the_korean_name_of_the_item() {
        let (mut game, id) = companion_session(Wave::CURRENT);
        assert!(game.mission.world.obeys_player(id));
        let world = &mut game.mission.world;
        let here = world.player();
        let hammer = crt_core::Direction::ALL
            .into_iter()
            .filter_map(|dir| here.neighbor(dir))
            .find_map(|at| world.place_single_by_id(at, "hammer").ok())
            .unwrap();
        world.apply(crt_core::Action::Pickup(hammer));
        assert_eq!(world.instance(hammer).unwrap().position, None);
        let row = u64::from(id) * GEAR_SHIFT + hammer;
        for (key, done) in [('e', "망치 듦"), ('.', "망치 돌려받음")] {
            let step = choose_gear(&mut game, row, &Deed::Act(key));
            let line = game.report.as_ref().unwrap().text(Language::Ko);
            assert!(step.is_ok() && line.contains(done), "{line}");
        }
    }

    /// Checks that unplaced distant BN followers (following and guarding) make
    /// `orders` openable without local companions, appear read-only with their
    /// global coordinates, and render cleanly in KO and EN at 56x21 and 80x24.
    #[test]
    fn distant_followers_render_in_orders_panel_and_are_read_only() {
        use crate::{controls::panels::tests::frames, mission::Start};
        use crt_core::{BnSave, Catalog, MapLibrary};
        use serde_json::json;
        use std::path::Path;
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            OnceLock,
        };
        static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-distant-orders-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
        let npc = |id: i32, name: &str, abs: [i32; 3], attitude: i32| {
            json!({
                "id": id,
                "name": name,
                "abs_pos": abs,
                "myclass": "NC_NONE",
                "my_fac": "no_faction",
                "attitude": attitude,
                "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
                "hp_cur": [84, 84, 84, 84, 84, 84],
                "hp_max": [84, 84, 84, 84, 84, 84],
                "stored_kcal": 17500, "stomach_kcal": 0,
                "thirst": 0, "fatigue": 0, "sleep_deprivation": 0,
                "health": 0, "stim": 0, "owed": 0,
                "inv": [], "worn": [], "weapon": null,
                "chatbin": {"first_topic": "TALK_NONE", "missions": [], "missions_assigned": []}
            })
        };
        std::fs::write(
            dir.join("test.sav"),
            format!(
                "# version 30\n{}",
                json!({
                    "turn": 123,
                    "player": {
                        "id": 1, "name": "Explorer", "abs_pos": [-7, -7, 0],
                        "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
                        "stamina": 8000, "followers": [7, 9]
                    },
                    "active_monsters": []
                })
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join("master.gsav"),
            format!("# version 30\n{}", json!({"active_missions": []})),
        )
        .unwrap();
        std::fs::write(
            dir.join("o.-1.-1"),
            format!(
                "# version 30\n{}",
                json!({
                    "layers": vec![json!([["road_ew", 32400]]); 21],
                    "npcs": [
                        npc(7, "Maya", [-74, -7, 0], 3),
                        npc(9, "Sam", [-74, -10, 0], 0),
                    ]
                })
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join("maps/-1.-1.0/-1.-1.0.map"),
            json!([{"version": 30, "coordinates": [-1, -1, 0], "terrain": [["t_floor", 144]]}])
                .to_string(),
        )
        .unwrap();
        let data = DATA.get_or_init(|| {
            Catalog::load_with_start_maps(
                &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
            )
            .unwrap()
        });
        let save = BnSave::load_world(&dir.join("test.sav"), &data.0).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let save: BnSave = serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
        let mut mission = Start {
            campaign: true,
            seed: Some(7),
            bn_import: Some(&save),
            ..Start::default()
        }
        .prepare(&data.0, Some(&data.1))
        .unwrap();
        let setup = crate::compat::Options::default()
            .setup(&data.0, None, Some(save))
            .unwrap();
        crate::compat::activate(&mut mission, &data.0, setup, &[]).unwrap();
        mission.activate_start().unwrap();
        let mut game = Session::new(mission);

        assert!((ORDERS.available)(&game));
        assert!(!(GEAR.available)(&game));
        let menu = PanelMenu {
            id: ORDERS.id.into(),
            row: Some(DISTANT_ROW_BASE + 7),
            ..PanelMenu::default()
        };
        let ko = orders_list(&game, &menu, Language::Ko);
        let en = orders_list(&game, &menu, Language::En);
        assert!(ko.actions.is_empty());
        assert!(en.actions.is_empty());
        let maya_ko = ko
            .rows
            .iter()
            .find(|r| r.id == DISTANT_ROW_BASE + 7)
            .unwrap();
        let sam_en = en
            .rows
            .iter()
            .find(|r| r.id == DISTANT_ROW_BASE + 9)
            .unwrap();
        assert!(!maya_ko.enabled && !sam_en.enabled);
        assert!(maya_ko.cells[1].contains("동행"));
        assert!(maya_ko.cells[2].contains("(-74, -7) Z0"));
        assert!(sam_en.cells[1].contains("Guard"));
        assert!(sam_en.cells[2].contains("(-74, -10) Z0"));
        assert!(choose_order(&mut game, DISTANT_ROW_BASE + 7, &Deed::Act('f')).is_err());

        game.open_panel(ORDERS.id).unwrap();
        let rendered = frames(&game);
        assert!(rendered[0].contains("Maya") && rendered[0].contains("(-74, -7) Z0"));
        assert!(rendered[2].contains("Sam") && rendered[2].contains("Guard"));
        game.restore_panel(menu).unwrap();
        let selected = frames(&game);
        assert!(selected[0].contains("Maya") && selected[0].contains("(-74, -7) Z0"));
    }
}
