//! Cutting items into materials, with the numbers of BN's `salvage.cpp`.
use super::*;
use crt_core::{
    character::CharacterProfile,
    work::{Answer, Order, Target, Work, WorkEnd, WorkReport, Worker},
    Survivor, Wave,
};

/// A trained survivor who never fails the dice of BN: with fabrication 0 and
/// dexterity 12 each yield loses exactly 5 percent, whatever the seed.
fn start(wave: Wave, fabrication: u8, dexterity: u8, spec: serde_json::Value) -> World<'static> {
    start_in(data().0, wave, fabrication, dexterity, spec)
}

fn start_in(
    data: &'static Catalog,
    wave: Wave,
    fabrication: u8,
    dexterity: u8,
    spec: serde_json::Value,
) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(spec).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), pos(0)).unwrap();
    w.enable_wave(wave).unwrap();
    let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
    profile.skills.insert("fabrication".into(), fabrication);
    profile.stats.dexterity = dexterity;
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_training(&profile).unwrap();
    w
}

fn floor() -> serde_json::Value {
    json!({"rows":["....."],"fill_ter":"t_floor"})
}

fn shop(fabrication: u8, dexterity: u8) -> World<'static> {
    start(Wave::CURRENT, fabrication, dexterity, floor())
}

fn give(w: &mut World<'_>, id: &str) -> u64 {
    let (data, _) = data();
    w.give_starting_item(data.item_kind(id).unwrap()).unwrap()
}

fn lay(w: &mut World<'_>, x: u16, id: &str) -> u64 {
    w.place_single_by_id(pos(x), id).unwrap()
}

fn order(target: Target) -> Order {
    Order {
        worker: Worker::Survivor,
        target,
        pick: String::new(),
        tool: None,
        answer: Answer::None,
    }
}

fn cut(w: &mut World<'_>, id: u64, budget: u32) -> WorkReport {
    w.start_work("cut_up", order(Target::Item(id)), budget)
        .unwrap()
}

/// Charges of one item type on a square.
fn charges(w: &World<'_>, x: u16, id: &str) -> u32 {
    w.instances()
        .filter(|it| it.position == Some(pos(x)) && w.item_id(it.kind) == id)
        .map(|it| u32::from(w.pack_charges(it.id).unwrap_or(1)))
        .sum()
}

/// The refusal that the menu shows for an item, or None if it can be cut.
/// Outer None if there is no line.
fn line(w: &World<'_>, job: &str, target: Target) -> Option<Option<String>> {
    w.nearby_offers()
        .into_iter()
        .find(|o| o.job.id == job && o.order.target == target)
        .map(|o| o.plan.err().map(|why| why.en))
}

fn refused(w: &World<'_>, id: u64, part: &str) {
    let why = line(w, "cut_up", Target::Item(id)).unwrap();
    assert!(why.as_deref().is_some_and(|w| w.contains(part)), "{why:?}");
}

fn reload(original: &World<'static>, w: &World) -> World<'static> {
    let mut new = original.clone();
    new.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&new), bytes(w));
    new
}

/// Why: acceptance line 1, a knife cuts an item that no recipe takes apart,
/// with BN's time and yield. How: jeans weigh 600 g of cotton, which is 7.5
/// rags; 5 percent are always lost here, and 5 percent more at dexterity 2.
/// The menu line names the yield before the work starts.
#[test]
fn a_knife_cuts_jeans_into_rags() {
    let (_, recipes) = data();
    assert!(recipes.disassembly("jeans").is_none());
    for (dexterity, rags) in [(12, 7), (2, 6)] {
        let mut w = shop(0, dexterity);
        give(&mut w, "knife_butcher");
        let jeans = lay(&mut w, 1, "jeans");
        let offer = w
            .nearby_offers()
            .into_iter()
            .find(|o| o.job.id == "cut_up" && o.order.target == Target::Item(jeans))
            .unwrap();
        let plan = offer.plan.unwrap();
        assert_eq!(plan.moves, 180);
        let note = plan.note.unwrap();
        assert_eq!(
            (note.ko.as_str(), note.en.as_str()),
            ("재료: 7 rag.", "Yields up to 7 rag.")
        );
        let report = cut(&mut w, jeans, 1000);
        assert_eq!((report.moves, report.end), (180, WorkEnd::Finished));
        assert!(w.instance(jeans).is_none());
        assert_eq!(charges(&w, 0, "rag"), rags);
        assert!(report.said.iter().any(|s| s.en == "You finish salvaging."));
    }
}

/// Why: skill changes the speed but not the yield, and BN's ACT_LONGSALVAGE
/// uses the workbench. How: fabrication 5 works at 121 and a bench of 1.2 at
/// pace 120, so 180 moves of work take 149 and 150.
#[test]
fn skill_and_a_workbench_speed_the_work() {
    for (fabrication, spec, moves) in [
        (5, floor(), 149),
        (
            0,
            json!({"rows":["..W.."],"fill_ter":"t_floor","furniture":{"W":"f_workbench"}}),
            150,
        ),
        (0, floor(), 180),
    ] {
        let near = if moves == 150 { 1 } else { 0 };
        let mut w = start(Wave::CURRENT, fabrication, 12, spec);
        give(&mut w, "knife_butcher");
        let jeans = lay(&mut w, 1, "jeans");
        if near == 1 {
            assert!(matches!(
                w.apply(Action::Step(crt_core::Direction::East)),
                Outcome::Moved
            ));
        }
        let report = cut(&mut w, jeans, 1000);
        assert_eq!((report.moves, report.end), (moves, WorkEnd::Finished));
    }
}

/// Why: each material needs a tool of one of BN's qualities, and counted
/// products come as charges. How: a sword needs a saw, gives 28.5 scrap minus
/// the loss, and a knife alone is refused. A tool for the wood or for the
/// steel of a hammer is enough, and BN then gives both.
#[test]
fn a_tool_for_one_material_cuts_the_whole_item() {
    let mut w = shop(0, 12);
    give(&mut w, "knife_butcher");
    let sword = lay(&mut w, 1, "sword_metal");
    refused(&w, sword, "proper tools");
    give(&mut w, "hacksaw");
    let report = cut(&mut w, sword, 9000);
    assert_eq!((report.moves, report.end), (4500, WorkEnd::Finished));
    assert_eq!(charges(&w, 0, "scrap"), 28);

    for tools in [
        &["knife_butcher"][..],
        &["hacksaw"],
        &["knife_butcher", "hacksaw"],
    ] {
        let mut w = shop(0, 12);
        for tool in tools {
            give(&mut w, tool);
        }
        let hammer = lay(&mut w, 1, "hammer");
        cut(&mut w, hammer, 9000);
        assert_eq!(
            (charges(&w, 0, "scrap"), charges(&w, 0, "splinter")),
            (5, 1),
            "{tools:?}"
        );
    }
}

/// What: a dryer gives its plastic and its scrap with a tool for either of
/// them. Why: BN's `complete_salvage` never asks for the tools, although its
/// question warns of the material without one. How: for all four tool sets
/// compare the menu in both languages with the drops. The warning names the
/// material and may not say that it is lost. A save in the middle holds no
/// yield, so a build with another rule can have written it.
#[test]
fn a_dryer_gives_both_materials_with_a_tool_for_one() {
    for (knife, saw) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut w = shop(0, 12);
        let fresh = w.clone();
        if knife {
            give(&mut w, "pockknife");
        }
        if saw {
            give(&mut w, "hacksaw");
        }
        let dryer = lay(&mut w, 1, "hair_dryer");
        if !knife && !saw {
            refused(&w, dryer, "proper tools");
            let before = bytes(&w);
            assert!(w
                .start_work("cut_up", order(Target::Item(dryer)), 9000)
                .is_err());
            assert_eq!(bytes(&w), before);
            continue;
        }
        let offer = w
            .nearby_offers()
            .into_iter()
            .find(|o| o.job.id == "cut_up" && o.order.target == Target::Item(dryer))
            .unwrap();
        let note = offer.plan.unwrap().note.unwrap();
        for text in [&note.ko, &note.en] {
            assert!(text.contains("6 plastic chunk"), "{text}");
            assert!(text.contains("6 scrap metal"), "{text}");
        }
        let (ko, en) = match (knife, saw) {
            (true, false) => (
                " Steel(을)를 해체하는데 필요한 적절한 도구가 없습니다.",
                " You lack proper tools to salvage Steel.",
            ),
            (false, true) => (
                " Plastic(을)를 해체하는데 필요한 적절한 도구가 없습니다.",
                " You lack proper tools to salvage Plastic.",
            ),
            _ => ("", ""),
        };
        let list = "6 plastic chunk, 6 scrap metal";
        assert_eq!(note.ko, format!("재료: {list}.{ko} 분해할 수도 있습니다."));
        assert_eq!(
            note.en,
            format!("Yields up to {list}.{en} It could be disassembled instead.")
        );
        assert_eq!(cut(&mut w, dryer, 1000).end, WorkEnd::Spent);
        let mut saved = reload(&fresh, &w);
        let report = saved.continue_work(9000).unwrap();
        assert_eq!((report.moves, report.end), (292, WorkEnd::Finished));
        assert!(saved.instance(dryer).is_none());
        assert_eq!(charges(&saved, 0, "plastic_chunk"), 6);
        assert_eq!(charges(&saved, 0, "scrap"), 6);
    }
}

/// Why: acceptance line 1, damage costs a fixed part of the yield. How: a bat
/// of 1133 g gives 5.04 splinters; with BN's damage levels 1 to 4 and the
/// usual loss it gives 3, 3, 2 and 1.
#[test]
fn damage_lowers_the_yield() {
    for (damage, splinters) in [(0, 4), (1, 3), (2, 3), (3, 2), (4, 1)] {
        let mut w = shop(0, 12);
        give(&mut w, "knife_butcher");
        let bat = give(&mut w, "bat");
        for _ in 0..damage {
            assert_eq!(w.damage_weapon(bat), Some(false));
        }
        cut(&mut w, bat, 9000);
        assert!(w.instance(bat).is_none());
        assert_eq!(charges(&w, 0, "splinter"), splinters, "{damage}");
    }
}

/// Why: acceptance line 2, only materials that a tool quality lists give
/// anything, and NO_SALVAGE items give nothing. How: items of paper, of
/// cardboard, of stone and a rag have no line, not even a refused one.
#[test]
fn some_items_cannot_be_cut() {
    let mut w = shop(0, 12);
    give(&mut w, "knife_butcher");
    for id in ["textbook_chemistry", "cardboard", "rock", "rag"] {
        let item = lay(&mut w, 1, id);
        assert_eq!(line(&w, "cut_up", Target::Item(item)), None, "{id}");
    }
}

/// Why: BN refuses what holds something, what is too light and the item as
/// its own tool. How: a bottle with water and a chainsaw with fuel are not
/// empty, socks of 32 g are lighter than a rag, and a glaive alone cannot cut
/// itself while a second one can.
#[test]
fn bn_refusals_keep_the_item() {
    let (data, _) = data();
    let mut w = shop(0, 12);
    give(&mut w, "knife_butcher");
    give(&mut w, "hacksaw");
    let bottle = lay(&mut w, 1, "bottle_plastic");
    w.place_liquid(bottle, data.item_kind("water_clean").unwrap(), 1)
        .unwrap();
    refused(&w, bottle, "empty");
    let socks = lay(&mut w, 1, "socks");
    refused(&w, socks, "too small");

    let mut w = shop(0, 12);
    let glaive = lay(&mut w, 1, "glaive");
    refused(&w, glaive, "proper tools");
    let before = bytes(&w);
    assert!(w
        .start_work("cut_up", order(Target::Item(glaive)), 100)
        .is_err());
    assert_eq!(bytes(&w), before);
    lay(&mut w, 1, "glaive");
    assert_eq!(line(&w, "cut_up", Target::Item(glaive)), Some(None));
}

/// Why: BN asks before it cuts what is worn or wielded and cuts it on a yes.
/// The order of the line is that yes, and the line says where the item is.
/// How: a worn jacket and a wielded bat are offered with the warning, cut and
/// gone from the body.
#[test]
fn worn_and_wielded_items_are_cut_after_a_warning() {
    let mut w = shop(0, 12);
    give(&mut w, "knife_butcher");
    let jacket = give(&mut w, "jacket_leather");
    let bat = give(&mut w, "bat");
    let worn = w.apply(Action::ToggleInstance(jacket));
    assert!(matches!(worn, Outcome::Worn(_)), "{worn:?}");
    if w.weapon_instance() != Some(bat) {
        w.apply(Action::ToggleInstance(bat));
    }
    assert!(w.instance(jacket).unwrap().equipped && w.weapon_instance() == Some(bat));
    for (id, ko, en) in [
        (
            jacket,
            "leather jacket (입고 있음)",
            "leather jacket (worn)",
        ),
        (bat, "baseball bat (들고 있음)", "baseball bat (wielded)"),
    ] {
        let offer = w
            .nearby_offers()
            .into_iter()
            .find(|o| o.job.id == "cut_up" && o.order.target == Target::Item(id))
            .unwrap();
        let label = offer.label.unwrap();
        assert_eq!((label.ko.as_str(), label.en.as_str()), (ko, en));
        assert!(offer.plan.unwrap().note.unwrap().ko.contains("물품입니다"));
        assert_eq!(cut(&mut w, id, 9000).end, WorkEnd::Finished);
        assert!(w.instance(id).is_none());
    }
    assert_eq!(w.weapon_instance(), None);
}

/// Three items that can be cut and three that cannot, on the own square.
fn pile(wave: Wave) -> (World<'static>, World<'static>, [u64; 6]) {
    pile_in(data().0, wave)
}

fn pile_in(data: &'static Catalog, wave: Wave) -> (World<'static>, World<'static>, [u64; 6]) {
    let mut w = start_in(data, wave, 0, 12, floor());
    give(&mut w, "knife_butcher");
    give(&mut w, "hacksaw");
    let ids = [
        "jeans",
        "sword_metal",
        "cudgel",
        "rag",
        "socks",
        "bottle_plastic",
    ]
    .map(|id| lay(&mut w, 1, id));
    w.place_liquid(ids[5], data.item_kind("water_clean").unwrap(), 1)
        .unwrap();
    let fresh = w.clone();
    stand_on(&mut w, &ids);
    (w, fresh, ids)
}

/// Walk onto the items of the next square, which picks them up, and put them
/// down again under the survivor.
fn stand_on(w: &mut World<'_>, ids: &[u64]) {
    assert_eq!(
        w.apply(Action::Step(crt_core::Direction::East)),
        Outcome::Moved
    );
    for &id in ids {
        if w.instance(id).unwrap().position.is_none() {
            let dropped = w.apply(Action::Drop {
                id,
                count: 1,
                position: pos(1),
            });
            assert!(matches!(dropped, Outcome::Dropped(_)), "{dropped:?}");
        }
    }
}

fn cut_all(w: &mut World<'_>, budget: u32) -> WorkReport {
    w.start_work("cut_up_all", order(Target::Square(pos(1))), budget)
        .unwrap()
}

/// Why: acceptance line 3 and 4, BN's "salvage everything" takes what lies on
/// the own square in turn, and a pause and a save in the middle do not change
/// the result. How: 180 + 4500 + 160 moves; stop after 1000, save, go on.
/// The refused items stay.
#[test]
fn a_pile_is_cut_in_turn_across_a_save() {
    let (mut w, empty, ids) = pile(Wave::CURRENT);
    let offer = w
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "cut_up_all")
        .unwrap();
    assert_eq!(offer.order.target, Target::Square(pos(1)));
    assert_eq!(offer.label.unwrap().en, "3 items");
    let plan = offer.plan.unwrap();
    assert_eq!(plan.moves, 180);
    let menu = Work::new(&w, offer.job, offer.order, &plan);
    assert_eq!(w.work_time(&menu), Some(4840));
    assert!(plan.note.unwrap().ko.contains("물품 3개"));

    let report = cut_all(&mut w, 1000);
    assert_eq!((report.moves, report.end), (1000, WorkEnd::Spent));
    assert_eq!(charges(&w, 1, "rag"), 7 + 1);
    let work = w.current_work().unwrap();
    assert_eq!((work.total, work.remaining()), (4500, 3680));
    assert_eq!(work.notes, json!({"queue":[ids[1], ids[2]]}));

    let mut saved = reload(&empty, &w);
    assert_eq!(saved.work_time(saved.current_work().unwrap()), Some(3840));
    let rest = saved.continue_work(9000).unwrap();
    assert_eq!((rest.moves, &rest.end), (3840, &WorkEnd::Finished));
    assert_eq!(w.continue_work(9000).unwrap(), rest);
    assert_eq!(bytes(&saved), bytes(&w));
    assert_eq!(charges(&w, 1, "scrap"), 28);
    assert_eq!(charges(&w, 1, "splinter"), 1);
    for id in &ids[..3] {
        assert!(w.instance(*id).is_none());
    }
    for id in &ids[3..] {
        assert!(w.instance(*id).is_some());
    }
}

/// The menu must add the rounded duration of each cut. At fabrication 5,
/// a rate of 121 turns 231 and 1740 into 191 and 1439 world moves, one
/// more than rounding the combined work. A save must keep fractional work.
#[test]
fn a_batch_estimates_each_cut_at_its_current_speed() {
    let mut w = shop(5, 12);
    give(&mut w, "hacksaw");
    let ids = ["sheet", "honey_scraper"].map(|kind| lay(&mut w, 1, kind));
    let fresh = w.clone();
    stand_on(&mut w, &ids);
    let offer = w
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "cut_up_all")
        .unwrap();
    let plan = offer.plan.unwrap();
    assert_eq!(plan.moves, 231);
    let menu = Work::new(&w, offer.job, offer.order, &plan);
    let before = bytes(&w);
    let mut single = w.clone();
    assert_eq!(cut(&mut single, ids[0], 9000).moves, 191);
    assert_eq!(cut(&mut single, ids[1], 9000).moves, 1439);
    assert_eq!(w.work_time(&menu), Some(1630));
    assert_eq!(bytes(&w), before);
    assert_eq!(cut_all(&mut w, 17).end, WorkEnd::Spent);
    let mut restored = reload(&fresh, &w);
    let work = restored.current_work().unwrap();
    assert_eq!((work.total, work.worked), (231, 20));
    assert_eq!(restored.work_time(work), Some(1613));
    let rest = restored.continue_work(9000).unwrap();
    assert_eq!((rest.moves, rest.end), (1613, WorkEnd::Finished));
}

/// Why: a hacksaw cuts steel but cannot cut cotton after it destroys the
/// only edge. How: change the order and add a spare knife, then compare the
/// time and products against cutting the same items one at a time.
#[test]
fn a_batch_uses_only_tools_that_survive_earlier_cuts() {
    for (first, spare) in [(true, false), (false, false), (true, true)] {
        let mut w = shop(0, 12);
        give(&mut w, "hacksaw");
        if spare {
            give(&mut w, "pockknife");
        }
        let mut kinds = ["honey_scraper", "sheet"];
        if !first {
            kinds.reverse();
        }
        let ids = kinds.map(|kind| lay(&mut w, 1, kind));
        stand_on(&mut w, &ids);
        let mut single = w.clone();
        let mut cost = cut(&mut single, ids[0], 9000).moves;
        if first && !spare {
            refused(&single, ids[1], "proper tools");
        } else {
            cost += cut(&mut single, ids[1], 9000).moves;
        }
        let offer = w
            .nearby_offers()
            .into_iter()
            .find(|o| o.job.id == "cut_up_all")
            .unwrap();
        // With one cut the row exists only for recorded orders.
        assert_eq!(offer.label.is_some(), !first || spare);
        let report = cut_all(&mut w, 9000);
        assert_eq!((report.moves, report.end), (cost, WorkEnd::Finished));
        assert_eq!(w.instance(ids[1]), single.instance(ids[1]));
        for kind in ["scrap", "rag"] {
            assert_eq!(charges(&w, 1, kind), charges(&single, 1, kind));
        }
    }
}

/// What: a pile gives every material too, and warns when an earlier cut
/// takes the only edge for the plastic of two dryers. Why: BN asks again
/// before each cut. How: reverse the order or keep a spare knife, and compare
/// the batch preview with the products after a save. Round each dryer before
/// adding its yield.
#[test]
fn mixed_materials_follow_the_batch_tool_order_across_a_save() {
    for (first, spare) in [(true, false), (false, false), (true, true)] {
        let mut w = shop(0, 12);
        give(&mut w, "hacksaw");
        if spare {
            give(&mut w, "pockknife");
        }
        let mut kinds = ["honey_scraper", "hair_dryer", "hair_dryer"];
        if !first {
            kinds.reverse();
        }
        let ids = kinds.map(|kind| lay(&mut w, 1, kind));
        let fresh = w.clone();
        stand_on(&mut w, &ids);
        let mut single = w.clone();
        let cost: u32 = ids
            .into_iter()
            .map(|id| cut(&mut single, id, 9000).moves)
            .sum();
        let note = w
            .nearby_offers()
            .into_iter()
            .find(|o| o.job.id == "cut_up_all")
            .unwrap()
            .plan
            .unwrap()
            .note
            .unwrap();
        let can_cut_plastic = !first || spare;
        for text in [&note.ko, &note.en] {
            assert!(text.contains("12 plastic chunk"), "{text}");
            assert!(text.contains("scrap metal"), "{text}");
        }
        let warned = note.en.contains("tools to salvage Plastic.");
        assert_eq!(warned, !can_cut_plastic, "{}", note.en);
        assert_eq!(cut_all(&mut w, 100).end, WorkEnd::Spent);
        let mut saved = reload(&fresh, &w);
        let rest = saved.continue_work(9000).unwrap();
        assert_eq!((rest.moves, &rest.end), (cost - 100, &WorkEnd::Finished));
        assert_eq!(w.continue_work(9000).unwrap(), rest);
        assert_eq!(bytes(&w), bytes(&saved));
        assert_eq!(charges(&w, 1, "plastic_chunk"), 12);
        for kind in ["scrap", "plastic_chunk"] {
            assert_eq!(charges(&w, 1, kind), charges(&single, 1, kind));
        }
    }
}

/// Why: a skipped target must add neither time nor work, even in a queue
/// from an older save. How: the saw can still cut a pipe after the scraper.
/// Put the skipped sheet back into the saved list before continuing.
#[test]
fn a_batch_skips_only_the_targets_that_lost_their_tool() {
    let mut w = shop(0, 12);
    give(&mut w, "hacksaw");
    let ids = ["honey_scraper", "sheet", "pipe"].map(|kind| lay(&mut w, 1, kind));
    let fresh = w.clone();
    stand_on(&mut w, &ids);
    let mut single = w.clone();
    let first = cut(&mut single, ids[0], 9000).moves;
    let cost = first + cut(&mut single, ids[2], 9000).moves;
    let offer = w
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "cut_up_all")
        .unwrap();
    assert_eq!(offer.label.unwrap().en, "2 items");
    let plan = offer.plan.unwrap();
    let menu = Work::new(&w, offer.job, offer.order, &plan);
    assert_eq!(w.work_time(&menu), Some(cost));
    let note = plan.note.unwrap();
    assert!(note.en.contains("2 items"));
    assert!(note.ko.contains("물품 2개"));
    assert_eq!(cut_all(&mut w, 100).end, WorkEnd::Spent);
    assert_eq!(
        w.current_work().unwrap().notes,
        json!({"queue": [ids[0], ids[2]]})
    );
    let mut saved = reload(&fresh, &w);
    let mut state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert_eq!(w.continue_work(first - 100).unwrap().end, WorkEnd::Spent);
    let mut last = reload(&fresh, &w);
    let paused = last
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "cut_up_all")
        .unwrap();
    assert_eq!(paused.label.unwrap().en, "1 item");
    assert_eq!(paused.plan.unwrap().moves, cost - first);
    assert_eq!(last.continue_work(9000).unwrap().moves, cost - first);
    let path = find(&state, "queue").unwrap();
    *state.pointer_mut(&path).unwrap() = json!(ids);
    let mut old = fresh;
    old.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
        .unwrap();
    let old_offer = old
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "cut_up_all")
        .unwrap();
    assert_eq!(old_offer.label.unwrap().en, "2 items");
    assert_eq!(old.work_time(old.current_work().unwrap()), Some(cost - 100));
    let report = saved.continue_work(9000).unwrap();
    assert_eq!(
        (report.moves, &report.end),
        (cost - 100, &WorkEnd::Finished)
    );
    assert_eq!(old.continue_work(9000).unwrap(), report);
    assert_eq!(bytes(&old), bytes(&saved));
    assert_eq!(bytes(&last), bytes(&saved));
    assert!(saved.instance(ids[1]).is_some());
    assert_eq!(charges(&saved, 1, "rag"), 0);
}

/// Why: only accepted cuts remove a tool, one physical copy at a time.
/// How: two scrapers are a pair of usable edges until both are cut. Without
/// a saw they stay on the ground and serve for both pieces of cloth.
#[test]
fn a_skipped_or_spare_tool_can_still_cut() {
    for saw in [false, true] {
        let mut w = shop(0, 12);
        if saw {
            give(&mut w, "hacksaw");
        }
        let ids =
            ["honey_scraper", "sheet", "honey_scraper", "jeans"].map(|kind| lay(&mut w, 1, kind));
        stand_on(&mut w, &ids);
        let report = cut_all(&mut w, 9000);
        assert_eq!(report.end, WorkEnd::Finished);
        assert!(w.instance(ids[1]).is_none());
        assert_eq!(w.instance(ids[0]).is_none(), saw);
        assert_eq!(w.instance(ids[2]).is_none(), saw);
        assert_eq!(w.instance(ids[3]).is_some(), saw);
    }
}

/// Why: BN offers "salvage everything" only for the own square and only for
/// two items or more. How: a pile next to the survivor, and one item under
/// him, have no line.
#[test]
fn a_square_is_cut_only_from_on_top() {
    let mut w = shop(0, 12);
    give(&mut w, "knife_butcher");
    let ids = [lay(&mut w, 1, "jeans"), lay(&mut w, 1, "jeans")];
    for x in [0, 1] {
        assert_eq!(line(&w, "cut_up_all", Target::Square(pos(x))), None);
    }
    assert!(w
        .start_work("cut_up_all", order(Target::Square(pos(1))), 100)
        .is_err());
    stand_on(&mut w, &ids);
    assert_eq!(line(&w, "cut_up_all", Target::Square(pos(1))), Some(None));
}

/// The whole game data, which has the drops of monsters.
fn monsters() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// Why: acceptance line 4, ACT_LONGSALVAGE is `no_resume`: a fight stops it,
/// and as soon as time passes without it the progress and the list are gone
/// and the items are whole. How: a zombie comes next to the survivor in the
/// middle of the pile.
#[test]
fn an_interruption_loses_the_progress_and_keeps_the_items() {
    let (mut w, _, ids) = pile_in(monsters(), Wave::CURRENT);
    assert_eq!(cut_all(&mut w, 500).end, WorkEnd::Spent);
    w.spawn_monster(pos(2), "mon_zombie").unwrap();
    let report = w.continue_work(9000).unwrap();
    assert_eq!(report.end, WorkEnd::Disturbed);
    assert!(w.current_work().unwrap().remaining() > 0);
    w.apply(Action::Wait);
    assert!(w.current_work().is_none());
    assert!(w.continue_work(9000).is_err());
    assert!(w.instance(ids[1]).is_some() && w.instance(ids[2]).is_some());
    assert_eq!(charges(&w, 1, "scrap"), 0);
}

/// Why: a save must give the same work and the same dice, and a record that
/// play cannot write is refused. How: stop a single item, restore it, then
/// change the list of a pile to each impossible form. An id that no longer
/// exists is kept and skipped.
#[test]
fn saved_lists_are_checked() {
    let mut one = shop(0, 12);
    give(&mut one, "knife_butcher");
    let jeans = lay(&mut one, 1, "jeans");
    let empty = one.clone();
    assert_eq!(cut(&mut one, jeans, 100).end, WorkEnd::Spent);
    let mut saved = reload(&empty, &one);
    assert_eq!(
        saved.continue_work(900).unwrap(),
        one.continue_work(900).unwrap()
    );
    assert_eq!(bytes(&saved), bytes(&one));

    let (mut w, empty, ids) = pile(Wave::CURRENT);
    cut_all(&mut w, 100);
    let state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let path = find(&state, "queue").expect("saved list");
    let load = |bad: serde_json::Value| {
        let mut state = state.clone();
        *state.pointer_mut(&path).unwrap() = bad;
        let mut new = empty.clone();
        new.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
            .map(|()| new)
    };
    for bad in [
        json!([]),
        json!([ids[1], ids[0]]),
        json!([ids[0], ids[0]]),
        json!([0, ids[0]]),
        json!([ids[0], 1_000_000]),
        json!("jeans"),
    ] {
        assert!(load(bad.clone()).is_err(), "{bad}");
    }
    let notes = path.trim_end_matches("/queue").to_owned();
    let mut extra = state.clone();
    extra.pointer_mut(&notes).unwrap()["extra"] = json!(1);
    assert!(empty
        .clone()
        .restore_snapshot(&serde_json::from_value(extra).unwrap(), |_| unreachable!())
        .is_err());
    let mut without = load(json!([ids[0], ids[1], ids[2]])).unwrap();
    assert_eq!(without.continue_work(9000).unwrap().end, WorkEnd::Finished);
}

/// The JSON pointer of the first member with this name.
fn find(value: &serde_json::Value, name: &str) -> Option<String> {
    match value {
        serde_json::Value::Object(map) => map.iter().find_map(|(key, inner)| {
            if key == name {
                return Some(format!("/{key}"));
            }
            find(inner, name).map(|rest| format!("/{}{rest}", key.replace('/', "~1")))
        }),
        serde_json::Value::Array(list) => list
            .iter()
            .enumerate()
            .find_map(|(i, inner)| find(inner, name).map(|rest| format!("/{i}{rest}"))),
        _ => None,
    }
}

/// Why: BN refuses its butcher menu inside a closed shell, and "salvage
/// everything" is only there. The salvage key, one item, has no such check.
/// How: retract into the shell on a pile with the knife on the floor.
#[test]
fn a_closed_shell_refuses_the_whole_square_only() {
    let mut w = shop(0, 12);
    let ids = [lay(&mut w, 1, "knife_butcher"), lay(&mut w, 1, "jeans")];
    let more = lay(&mut w, 1, "jeans");
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_mutations(&["SHELL2"]).unwrap();
    w.enable_mutation_progression().unwrap();
    w.enable_mutation_powers().unwrap();
    assert_eq!(
        w.apply(Action::Step(crt_core::Direction::East)),
        Outcome::Moved
    );
    for id in [ids[0], ids[1], more] {
        if w.instance(id).unwrap().position.is_none() {
            let dropped = w.apply(Action::Drop {
                id,
                count: 1,
                position: pos(1),
            });
            assert!(matches!(dropped, Outcome::Dropped(_)), "{dropped:?}");
        }
    }
    assert_eq!(line(&w, "cut_up_all", Target::Square(pos(1))), Some(None));
    w.use_mutation("SHELL2").unwrap();
    let why = line(&w, "cut_up_all", Target::Square(pos(1))).unwrap();
    assert!(
        why.as_deref().is_some_and(|w| w.contains("shell")),
        "{why:?}"
    );
    assert!(w
        .start_work("cut_up_all", order(Target::Square(pos(1))), 100)
        .is_err());
    assert_eq!(line(&w, "cut_up", Target::Item(ids[1])), Some(None));
}

/// Why: a campaign of an earlier release must play as before. How: in a world
/// of 0.209.0 there is no line, the order fails without a change and the save
/// with a pile holds no job.
#[test]
fn an_earlier_campaign_has_no_salvage() {
    let (mut w, _, ids) = pile(Wave::of_release("0.209.0").unwrap());
    assert!(w.nearby_offers().is_empty());
    let before = bytes(&w);
    assert!(w
        .start_work("cut_up", order(Target::Item(ids[0])), 100)
        .is_err());
    assert_eq!(bytes(&w), before);
}

/// Why: BN practises fabrication by at most 5 per item and only up to level
/// 1. How: at level 0 the exercise grows by a little, at level 2 not at all.
#[test]
fn cutting_practises_fabrication_up_to_one() {
    for (level, learns) in [(0, true), (2, false)] {
        let (mut w, ..) = pile(Wave::CURRENT);
        if level == 2 {
            w = shop(2, 12);
            give(&mut w, "knife_butcher");
            let ids = [lay(&mut w, 1, "jeans"), lay(&mut w, 1, "jeans")];
            stand_on(&mut w, &ids);
        }
        let before = w.training().unwrap().experience;
        assert_eq!(cut_all(&mut w, 90_000).end, WorkEnd::Finished);
        let gained = w.training().unwrap().experience - before;
        assert_eq!(gained > 0, learns, "{level}: {gained}");
    }
}

/// Why: BN lets a tool with mods be cut up, gives the removable mods back and
/// loses the fixed ones. How: cut two hotplates, each with one of the two
/// kinds of a battery mod, with a hacksaw and count the loose mods.
#[test]
fn a_removable_mod_survives_its_tool() {
    const MOD: &str = "magazine_battery_medium_mod";
    for fixed in [false, true] {
        let mut w = shop(5, 12);
        give(&mut w, "hacksaw");
        let plate = give(&mut w, "hotplate");
        w.set_initial_charge(plate, 0).ok();
        w.update_item_state(plate, |s| {
            s.toolmods.push(crt_core::character::FittedToolMod {
                id: MOD.into(),
                fixed,
                ..Default::default()
            });
        })
        .unwrap();
        let report = cut(&mut w, plate, 90_000);
        assert_eq!(report.end, WorkEnd::Finished);
        assert!(w.instance(plate).is_none());
        let loose = w.instances().filter(|it| w.item_id(it.kind) == MOD);
        assert_eq!(loose.count(), usize::from(!fixed));
        reload(&shop(5, 12), &w);
    }
}
