//! Exercise the current campaign resolver. Supplies in the local hand-in
//! matrix are fixtures. The merchant and animal jobs use the actual maps.
use super::*;
use crate::{community::TalkLock, Calendar, Survivor};
use std::collections::BTreeMap;

const CLAIRE: &str = "MISSION_ISHERWOOD_CLAIRE_1";
const CATS: &str = "MISSION_ISHERWOOD_CLAIRE_3";

fn start(rules: &CommunityCatalog, owner: &str) -> World<'static> {
    let mut w = base(rules, owner);
    w.set_manual_pickup(true);
    w.set_survivor(Survivor::new(&data().data)).unwrap();
    w.enable_mutations(&[]).unwrap();
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    w
}

fn job(id: &str) -> (World<'static>, Building<'static>) {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_mission_chains(id, None, &d.data, &d.maps, 42)
        .unwrap();
    let [b]: [_; 1] = Building::mission_route(&d.data, &d.maps, &rules, id, 42)
        .unwrap()
        .try_into()
        .ok()
        .unwrap();
    (start(&rules, owner.as_deref().unwrap()), b)
}

fn enter(w: &mut World<'static>, b: &Building<'static>) {
    w.enter_zone_at(
        "east",
        Some(b.fresh(0).unwrap()),
        b.gate(Direction::West).unwrap(),
    )
    .unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn resume(w: &World<'static>, initial: &World<'static>) -> World<'static> {
    let saved = bytes(w);
    let mut restored = initial.clone();
    restored
        .restore_snapshot(&serde_json::from_slice(&saved).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&restored), saved);
    restored
}

fn refused(w: &mut World<'_>, id: u32, action: NpcAction) {
    let before = bytes(w);
    assert!(w.interact_npc(id, action).is_err());
    assert_eq!(bytes(w), before);
}

fn provide(w: &mut World<'_>, goal: &Goal, skills: &mut BTreeMap<String, u8>) {
    let at = Point { x: 1, y: 1 };
    match goal {
        Goal::Item { item, count } => {
            let kind = w.map().catalog().item_kind(item).unwrap();
            let def = w.item_definition(kind).unwrap();
            if def.liquid {
                let mut left = *count;
                while left > 0 {
                    let drum = w.place_single_by_id(at, "30gal_drum").unwrap();
                    let n = left.min(u32::from(w.remaining_charges(drum, kind)));
                    w.place_liquid(drum, kind, n as u16).unwrap();
                    left -= n;
                }
            } else {
                let n = if def.count_by_charges && kind != crate::Item::Bandage {
                    count.div_ceil(u32::from(def.default_charges).max(1))
                } else {
                    *count
                };
                w.place_item_by_id(at, item, n).unwrap();
            }
        }
        Goal::ItemGroup { choices, count, .. } => {
            let item = choices
                .iter()
                .find(|s| w.map().catalog().item_kind(s).is_some())
                .unwrap()
                .clone();
            provide(
                w,
                &Goal::Item {
                    item,
                    count: *count,
                },
                skills,
            );
        }
        Goal::Skill { skill, level } => {
            skills.insert(skill.clone(), *level);
        }
        Goal::Any(goals) => provide(w, &goals[0], skills),
        Goal::All(goals) => {
            for g in goals {
                provide(w, g, skills)
            }
        }
        Goal::Days(_) => {}
        _ => panic!("not a local hand-in"),
    }
}

/// Walk all startable chains and check that every offered step can run.
/// For local jobs, restore before and after payment and reject a second claim.
#[test]
fn all_mission_chains_have_valid_followups_and_local_handins_pay_once() {
    let d = data();
    let book = d.data.community_catalog().unwrap();
    let mut runs = 0;
    let mut local = 0;
    for id in book.missions().keys() {
        let resolved = book.with_mission_chains(id, None, &d.data, &d.maps, 42);
        if matches!(id.as_str(), "MISSION_NULL" | "MISSION_RANCH_NURSE_10") {
            assert!(resolved.is_err());
            continue;
        }
        let (rules, owner) = resolved.unwrap_or_else(|e| panic!("{id}: {e:#}"));
        runs += 1;
        let def = &rules.missions()[id];
        let mut next = Some(def);
        let mut seen = BTreeSet::new();
        while let Some(q) = next.filter(|q| seen.insert(&q.id)) {
            assert_ne!(q.goal, Goal::Unsupported, "{id} -> {}", q.id);
            next = q.followup.as_ref().map(|k| &rules.missions()[k]);
        }
        if def.scenario_goal()
            || def.underground_issuer()
            || def.encounter().is_some()
            || def.site.writ.is_some()
            || !matches!(
                def.goal,
                Goal::Item { .. }
                    | Goal::ItemGroup { .. }
                    | Goal::Days(_)
                    | Goal::All(_)
                    | Goal::Any(_)
            )
        {
            continue;
        }
        eprintln!("hand-in {id}");
        let mut initial = start(&rules, owner.as_deref().unwrap());
        if let Goal::Days(days) = def.goal {
            initial
                .enable_senses(Calendar::new(days.try_into().unwrap(), 0, 30).unwrap())
                .unwrap();
        }
        let mut w = initial.clone();
        w.interact_npc(1, NpcAction::Accept).unwrap();
        let mut w = resume(&w, &initial);
        if !matches!(def.goal, Goal::Days(_)) {
            refused(&mut w, 1, report());
        }
        let mut skills = BTreeMap::new();
        provide(&mut w, &def.goal, &mut skills);
        let mut w = resume(&w, &initial);
        let action = NpcAction::Complete { skills };
        let paid = w.interact_npc(1, action.clone()).unwrap();
        assert_eq!(paid.completed.as_ref(), Some(id));
        assert_eq!(paid.credit, def.value);
        let mut w = resume(&w, &initial);
        refused(&mut w, 1, action);
        let quest = w.npc(1).unwrap().quest.as_ref().unwrap();
        if let Some(key) = def.followup.as_ref().filter(|key| *key != id) {
            assert_eq!(&quest.id, key);
            w.interact_npc(1, NpcAction::Accept).unwrap();
            assert_eq!(
                resume(&w, &initial)
                    .npc(1)
                    .unwrap()
                    .quest
                    .as_ref()
                    .unwrap()
                    .status,
                QuestStatus::Active
            );
        } else {
            assert_eq!(quest.status, QuestStatus::Completed);
        }
        local += 1;
    }
    assert_eq!((runs, local), (175, 108));
}

/// Starting at either herb request must preserve the cat rescue. Take its
/// cage, capture a real placed cat and verify the final book is paid once.
#[test]
fn claire_chain_carries_the_cat_assignment_through_both_herb_rewards() {
    let d = data();
    let book = d.data.community_catalog().unwrap();
    let (legacy, _) = book
        .with_hub_elevator(CLAIRE, None, &d.data, &d.maps, 42)
        .unwrap();
    assert_eq!(legacy.missions()[CATS].goal, Goal::Unsupported);
    assert!(book
        .with_mission_chains(CLAIRE, Some("isherwood_eddie"), &d.data, &d.maps, 42)
        .is_err());
    let (initial, b) = job(CLAIRE);
    let mut w = initial.clone();
    for (name, n, drinks) in [
        ("raw_dandelion", 50, &["thyme_oil"][..]),
        ("seed_bee_balm", 20, &["pine_tea", "bee_balm_tea"]),
    ] {
        w.interact_npc(1, NpcAction::Accept).unwrap();
        w.place_item_by_id(Point { x: 1, y: 1 }, name, n).unwrap();
        let paid = w.interact_npc(1, report()).unwrap();
        w = resume(&w, &initial);
        for drink in drinks {
            let jar = paid
                .received
                .iter()
                .copied()
                .find(|&id| {
                    w.contents(id)
                        .is_some_and(|s| w.item_id(s.kind) == *drink && s.charges == 2)
                })
                .unwrap();
            assert_eq!(w.item_id(w.instance(jar).unwrap().kind), "jar_glass_sealed");
        }
        refused(&mut w, 1, report());
    }
    assert_eq!(w.npc_quest(1).unwrap().id, CATS);
    let r = w.interact_npc(1, NpcAction::Accept).unwrap();
    let cage = r.received[0];
    assert_eq!(w.item_id(w.instance(cage).unwrap().kind), "chicken_cage");
    assert!(matches!(
        w.apply(Action::Pickup(cage)),
        Outcome::PickedUp(_)
    ));
    enter(&mut w, &b);
    solve(&mut w);
    let mut w = restore(&w, &b, &initial);
    w.enter_zone("valley", None).unwrap();
    w.populate_residents(None, 42).unwrap();
    assert!(w.quest_ready(1));
    let r = w.interact_npc(1, report()).unwrap();
    assert_eq!(r.completed.as_deref(), Some(CATS));
    assert_eq!(
        w.item_id(w.instance(r.received[0]).unwrap().kind),
        "isherwood_herbal_remedies"
    );
    refused(&mut restore(&w, &b, &initial), 1, report());
}

/// A reward jar must stay sealed across time and serialization. Pouring
/// one charge opens the same jar and starts normal aging for both stacks.
#[test]
fn eddie_chain_opens_the_sealed_milk_only_on_first_use() {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_mission_chains("MISSION_ISHERWOOD_EDDIE_1", None, &d.data, &d.maps, 42)
        .unwrap();
    let mut initial = start(&rules, owner.as_deref().unwrap());
    initial.enable_needs().unwrap();
    let mut w = initial.clone();
    for _ in 0..2 {
        w.interact_npc(1, NpcAction::Accept).unwrap();
        let goal = w.npc_quest(1).unwrap().goal.clone();
        provide(&mut w, &goal, &mut BTreeMap::new());
        let paid = w.interact_npc(1, report()).unwrap();
        let jar = paid
            .received
            .into_iter()
            .find(|&id| w.contents(id).is_some())
            .unwrap();
        w.apply(Action::Wait);
        w = resume(&w, &initial);
        let food = w.food(jar).unwrap();
        assert!(food.preserved);
        assert_eq!(food.age_seconds, 0);
        assert_eq!(w.item_id(food.kind), "milk");
        assert_eq!(
            w.item_id(w.instance(jar).unwrap().kind),
            "jar_3l_glass_sealed"
        );
        assert_eq!(w.remaining_charges(jar, food.kind), 0);
        let to = w
            .place_single_by_id(Point { x: 1, y: 1 }, "jar_glass")
            .unwrap();
        assert_eq!(
            w.apply(Action::Pour { from: jar, to }),
            Outcome::Poured(food.kind)
        );
        w = resume(&w, &initial);
        assert_eq!(w.item_id(w.instance(jar).unwrap().kind), "jar_3l_glass");
        assert_eq!(w.contents(jar).unwrap().charges, 11);
        assert_eq!(w.contents(to).unwrap().charges, 1);
        assert!(!w.food(jar).unwrap().preserved);
        assert_eq!(
            w.food(jar).unwrap().age_seconds,
            w.food(to).unwrap().age_seconds
        );
    }
}

/// Walk from the west gate to the mapgen merchant. A real offer dispenses
/// its own document once, then the original giver consumes it on report.
#[test]
fn trade_chains_issue_one_matching_writ_on_the_refugee_center_map() {
    for (id, doc) in [
        (
            "MISSION_CABIN_CHEMIST_SET_TRADE_ROUTE",
            "trade_writ_chemist",
        ),
        (
            "MISSION_LUMBERMILL_SET_TRADE_ROUTE",
            "trade_writ_lumberyard",
        ),
        ("MISSION_SCRAPPER_SET_TRADE_ROUTE", "trade_writ_scrap"),
    ] {
        let (initial, b) = job(id);
        let mut w = initial.clone();
        w.interact_npc(1, NpcAction::Accept).unwrap();
        refused(&mut w, 1, report());
        enter(&mut w, &b);
        let merchant = w
            .npcs()
            .find(|n| n.template == "evac_merchant")
            .unwrap()
            .clone();
        assert!(!w.writ_contact(merchant.id));
        let route = Direction::ALL
            .into_iter()
            .filter_map(|d| merchant.position.neighbor(d))
            .filter_map(|p| w.walking_route_avoiding(p, Some(merchant.position)))
            .min_by_key(|r| r.steps.len())
            .expect("walk to the merchant");
        for dir in route.steps {
            w.apply(Action::Step(dir));
        }
        assert!(w.writ_contact(merchant.id), "{id} at {:?}", w.player());
        let r = w.interact_npc(merchant.id, NpcAction::Talk).unwrap();
        assert_eq!(r.received.len(), 1);
        let item = r.received[0];
        assert_eq!(w.item_id(w.instance(item).unwrap().kind), doc);
        for (field, value) in [
            ("zone", json!("valley")),
            ("issued_at", json!(w.elapsed_moves())),
            ("merchant", json!(1)),
            ("instance", json!(0)),
        ] {
            let mut state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
            state["community"]["npcs"][0]["quest"]["evidence"]["writ"][field] = value;
            let mut copy = initial.clone();
            assert!(
                copy.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| b.fresh(0))
                    .is_err(),
                "{field}"
            );
            assert_eq!(bytes(&copy), bytes(&initial));
        }
        let mut w = restore(&w, &b, &initial);
        refused(&mut w, merchant.id, NpcAction::Talk);
        assert!(matches!(
            w.apply(Action::Pickup(item)),
            Outcome::PickedUp(_)
        ));
        let mut w = restore(&w, &b, &initial);
        w.enter_zone("valley", None).unwrap();
        w.populate_residents(None, 42).unwrap();
        // Without pockets the writ goes straight to the survivor's hand.
        // Compare a deliberate hand-in with reporting after dropping it.
        assert_eq!(w.weapon_instance(), Some(item));
        assert!(w.trader_item(item).is_none());
        assert!(w.quest_ready(1));
        let mut held = w.clone();
        let paid = held.interact_npc(1, report()).unwrap();
        assert_eq!(paid.completed.as_deref(), Some(id));
        assert!(held.weapon_instance().is_none() && held.instance(item).is_none());
        let mut held = restore(&held, &b, &initial);
        refused(&mut held, 1, report());
        assert!(matches!(
            w.apply(Action::Drop {
                id: item,
                count: 1,
                position: w.player()
            }),
            Outcome::Dropped(_)
        ));
        assert!(w.quest_ready(1));
        let paid = w.interact_npc(1, report()).unwrap();
        assert_eq!(paid.completed.as_deref(), Some(id));
        assert!(w.instance(item).is_none());
        refused(&mut restore(&w, &b, &initial), 1, report());
    }
}

/// The tracker invitation follows 100 confirmed zombie kills. Restore the
/// actual actor roster one short, then check that only the last death pays.
#[test]
fn hundred_zombie_chain_keeps_the_species_count_and_opens_the_tracker_offer() {
    let d = data();
    let id = "MISSION_KILL_100_Z";
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_mission_chains(id, None, &d.data, &d.maps, 42)
        .unwrap();
    let map: MapSpec =
        serde_json::from_value(json!({"rows":vec!["................";16],"fill_ter":"t_floor"}))
            .unwrap();
    let mut initial = World::new(map.build(&d.data).unwrap(), Point { x: 1, y: 1 }).unwrap();
    for y in 6..16 {
        for x in 6..16 {
            initial.spawn_monster(Point { x, y }, "mon_zombie").unwrap();
        }
    }
    initial.enable_lifecycle(42).unwrap();
    initial.enable_community(&rules).unwrap();
    initial
        .spawn_npc(owner.as_deref().unwrap(), Point { x: 2, y: 1 })
        .unwrap();
    initial.populate_residents(None, 42).unwrap();
    initial.enable_mission_events(None).unwrap();
    initial.enable_mission_rewards().unwrap();
    let mut w = initial.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    for _ in 0..99 {
        assert!(w.kill_monster(0));
    }
    let mut w = resume(&w, &initial);
    assert_eq!(w.npc(1).unwrap().quest.as_ref().unwrap().kills, 99);
    refused(&mut w, 1, report());
    assert!(w.kill_monster(0));
    let payment = w.interact_npc(1, report()).unwrap();
    assert_eq!(payment.completed.as_deref(), Some(id));
    assert_eq!(payment.credit, 250_000);
    let mut w = resume(&w, &initial);
    refused(&mut w, 1, report());
    assert_eq!(w.npc_quest(1).unwrap().id, "MISSION_RECRUIT_TRACKER");
    w.interact_npc(1, NpcAction::Accept).unwrap();
    resume(&w, &initial);
}

/// The merchant signs one writ for each trade job. A signature given in a
/// conversation is noted for the job like one from the short talk, and the
/// reply that would bring a second one is locked.
#[test]
fn trade_chains_issue_the_same_writ_in_a_conversation() {
    for (id, doc, ask) in [
        (
            "MISSION_CABIN_CHEMIST_SET_TRADE_ROUTE",
            "trade_writ_chemist",
            "Are you interested in any chemical supplies?",
        ),
        (
            "MISSION_LUMBERMILL_SET_TRADE_ROUTE",
            "trade_writ_lumberyard",
            "Are you interested in buying any processed lumber?",
        ),
        (
            "MISSION_SCRAPPER_SET_TRADE_ROUTE",
            "trade_writ_scrap",
            "Does this center need any metal?",
        ),
    ] {
        let (mut initial, b) = job(id);
        initial.enable_wave(crate::Wave::CURRENT).unwrap();
        let mut w = initial.clone();
        w.interact_npc(1, NpcAction::Accept).unwrap();
        enter(&mut w, &b);
        let merchant = w.npcs().find(|n| n.template == "evac_merchant").unwrap();
        let (merchant, at) = (merchant.id, merchant.position);
        approach(&mut w, at);
        w.interact_npc(merchant, NpcAction::Open).unwrap();
        answer(&mut w, merchant, ask);
        let given = w.interact_npc(merchant, NpcAction::Reply(0)).unwrap();
        assert_eq!(given.received.len(), 1, "{id}");
        let kind = w.instance(given.received[0]).unwrap().kind;
        assert_eq!(w.item_id(kind), doc);
        assert!(!w.writ_contact(merchant));
        let mut w = restore(&w, &b, &initial);
        refused(&mut w, merchant, NpcAction::Talk);
        w.interact_npc(merchant, NpcAction::Open).unwrap();
        answer(&mut w, merchant, ask);
        let lock = w.conversation(merchant).unwrap().replies[0].locked.clone();
        assert_eq!(lock, Some(TalkLock::Mission(doc.into())));
    }
}
