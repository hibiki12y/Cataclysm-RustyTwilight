//! A made-up market, so that every delivery can be worked out by hand: a
//! ration costs 100 cents and a brick 70, both 1 ml, and a tank of 1,000
//! liters costs 10 cents. A faction of wealth 40,000 spends 300 cents.
use super::super::features::tests::{bytes, load, refusal};
use super::super::{CommunityCatalog, NpcAction, Profile};
use super::*;
use crate::{MapSpec, Point, Wave};
use serde_json::{json, Value};
use std::sync::OnceLock;

/// Three days of 100 moves each second.
const PERIOD: u64 = 25_920_000;

fn catalog(option: Option<f64>) -> Catalog {
    let item = |id: &str, price: u32, volume: &str| json!({"type":"GENERIC","id":id,"name":id,"volume":volume,"weight":"1 g","price":price});
    let group = |id: &str, kind: &str, entries: Value| json!({"type":"item_group","id":id,"subtype":kind,"entries":entries});
    let one = |id: &str| json!([{"item":id,"prob":1}]);
    let mut rows = vec![
        json!({"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]}),
        item("ration", 100, "1 ml"),
        item("brick", 70, "1 ml"),
        item("tank", 10, "1000 L"),
        item("coin", 10, "1 ml"),
        item("jerky", 1, "1 ml"),
        json!({"type":"COMESTIBLE","comestible_type":"DRINK","id":"water","name":"water",
            "phase":"liquid","volume":"250 ml","weight":"1 g","price":5}),
        json!({"type":"CONTAINER","id":"flask","name":"flask","volume":"1 L","weight":"10 g","price":20,
            "contains":"1 L","watertight":true,"rigid":true}),
        json!({"type":"COMESTIBLE","comestible_type":"DRINK","id":"spirit","name":"spirit",
            "phase":"liquid","volume":"250 ml","weight":"1 g","price":25,"container":"flask"}),
        group("spirits", "distribution", one("spirit")),
        group("rations", "distribution", one("ration")),
        group("bricks", "distribution", one("brick")),
        group("tanks", "distribution", one("tank")),
        group("wet", "distribution", one("water")),
        group(
            "mixed",
            "distribution",
            json!([{"item":"ration","prob":1},{"item":"brick","prob":1},{"item":"coin","prob":1}]),
        ),
        group(
            "first",
            "collection",
            json!([{"item":"ration","prob":100,"count":9},{"item":"brick","prob":100}]),
        ),
        group(
            "half_wet",
            "collection",
            json!([{"item":"water","prob":50},{"item":"ration","prob":100}]),
        ),
        group(
            "nested",
            "collection",
            json!([{"group":"nothing","prob":100},{"item":"ration","prob":100}]),
        ),
        group("nothing", "distribution", one("null")),
    ];
    if let Some(value) = option {
        rows.push(json!({"type":"EXTERNAL_OPTION","name":"RESTOCK_DELAY_MULT","stype":"float","value":value}));
    }
    Catalog::from_json(&Value::from(rows).to_string()).unwrap()
}

fn people() -> CommunityCatalog {
    let faction = |id: &str, wealth: i32| json!({"type":"faction","id":id,"name":id,"likes_u":9,"respects_u":5,"wealth":wealth});
    let mut mint = faction("mint", 400_000);
    mint["currency"] = json!("coin");
    let mut rows = vec![
        faction("modest", 40_000),
        faction("rich", 400_000),
        faction("vast", 100_000_000),
        faction("no_faction", 1),
        mint,
        json!({"type":"npc_class","id":"idler","name":"idler","job_description":"idles"}),
        json!({"type":"npc","id":"idler","name_suffix":"idler","class":"idler","faction":"modest"}),
    ];
    for (npc, faction, group) in [
        ("grocer", "modest", "rations"),
        ("mason", "modest", "bricks"),
        ("cooper", "rich", "tanks"),
        ("banker", "mint", "tanks"),
        ("tycoon", "vast", "rations"),
        ("general", "vast", "mixed"),
        ("barkeep", "modest", "wet"),
        ("distiller", "modest", "spirits"),
        ("cook", "modest", "half_wet"),
        ("pauper", "no_faction", "rations"),
    ] {
        rows.push(
            json!({"type":"npc_class","id":npc,"name":npc,"job_description":"trade",
            "shopkeeper_item_group":group}),
        );
        rows.push(json!({"type":"npc","id":npc,"name_suffix":npc,"class":npc,"faction":faction}));
    }
    CommunityCatalog::from_json(&Value::from(rows).to_string()).unwrap()
}

fn data() -> &'static (Catalog, CommunityCatalog) {
    static DATA: OnceLock<(Catalog, CommunityCatalog)> = OnceLock::new();
    DATA.get_or_init(|| (catalog(None), people()))
}

fn floor(data: &Catalog) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["............"],"fill_ter":"t_floor"})).unwrap();
    World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap()
}

/// A game with a community and the rules of a release, or of none.
fn town(wave: Option<Wave>) -> World<'static> {
    let mut w = floor(&data().0);
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_community(&data().1).unwrap();
    w
}

/// A game of this release with one resident.
fn shop(template: &str) -> World<'static> {
    let mut w = town(Some(Wave::CURRENT));
    w.spawn_npc(template, Point { x: 2, y: 0 }).unwrap();
    w
}

fn stock<'a>(w: &'a World<'_>) -> Vec<(&'a str, u16)> {
    let stock = &w.npc(1).unwrap().stock;
    stock.iter().map(|(id, &n)| (id.as_str(), n)).collect()
}

fn state(w: &World<'_>) -> (u64, u32) {
    let state = w.npc(1).unwrap().features.restock.as_ref().unwrap();
    (state.next, state.count)
}

/// Let time pass in steps, and keep the resident fed and rested: after some
/// days without water a resident of CRT dies and gets nothing.
fn wait(w: &mut World<'_>, mut moves: u64, step: u64) {
    let needs = w.npc(1).map(|n| n.needs.clone());
    while moves > 0 {
        let now = moves.min(step);
        w.advance_time(now as u32).unwrap();
        if let Some(needs) = needs.clone().filter(|_| w.npc(1).is_some_and(Npc::alive)) {
            w.npc_mut(1).needs = needs;
        }
        moves -= now;
    }
}

/// The money of BN is 0.75 % of the wealth, cut to whole cents.
#[test]
fn a_shop_spends_a_part_of_the_wealth_of_its_faction() {
    let wealth = [
        0,
        1,
        100,
        10_000,
        75_000,
        10_000_000,
        75_000_000,
        100_000_000,
        -5,
    ];
    let cents = wealth.map(money);
    assert_eq!(cents, [0, 0, 0, 75, 562, 75_000, 562_500, 750_000, 0]);
}

/// `RESTOCK_DELAY_MULT` scales the three days, cut to whole turns in f32 as
/// in BN. A mod can give 0, which counts as the smallest value of BN.
#[test]
fn the_world_option_scales_the_three_days() {
    for (option, moves) in [
        (None, PERIOD),
        (Some(0.01), 259_200),
        (Some(0.07), 1_814_400),
        (Some(0.5), 12_960_000),
        (Some(1.1), 28_512_000),
        (Some(3.3), 85_536_000),
        (Some(10.0), 259_200_000),
        (Some(0.0), 259_200),
        (Some(99.0), 259_200_000),
    ] {
        assert_eq!(period(&catalog(option)), moves, "{option:?}");
    }
}

/// BN multiplies the roll of 5 to 15 before it divides: 5 x 562,500 / 100 /
/// 250 gives 112, and another order would give 110.
#[test]
fn a_shop_gets_its_currency_in_the_order_of_bn() {
    let mut rolls = Random(1);
    let seen: std::collections::BTreeSet<u16> = (0..500)
        .map(|_| pieces(562_500, Some(250), &mut rolls))
        .collect();
    let expected = [112, 135, 157, 180, 202, 225, 247, 270, 292, 315, 337];
    assert!(seen.iter().copied().eq(expected), "{seen:?}");
    assert_eq!(pieces(562_500, None, &mut rolls), 0);
    // BN has no limit here. A stock of CRT holds 65,535 pieces of a kind.
    assert_eq!(pieces(750_000, Some(1), &mut rolls), u16::MAX);
    assert_eq!(pieces(562, Some(250), &mut rolls), 0);
}

/// BN fills a shop with single items: a collection gives its first hit only,
/// whatever its count says, and a hit on nothing is nothing.
#[test]
fn a_shop_draws_one_item_at_a_time() {
    let data = &data().0;
    for seed in 0..100 {
        let mut rolls = Random(seed);
        assert_eq!(
            data.draw_one("first", &mut rolls).as_deref(),
            Some("ration")
        );
        assert_eq!(data.draw_one("nested", &mut rolls), None);
        assert_eq!(data.draw_one("nothing", &mut rolls), None);
        assert_eq!(data.draw_one("EMPTY_GROUP", &mut rolls), None);
    }
}

/// A delivery ends when the money is gone, and the last item may cost more
/// than what is left: 300 cents buy 3 rations or 5 bricks. It also ends when
/// the 5,000 liters are full. A shop starts with such a delivery.
#[test]
fn money_and_space_end_a_delivery() {
    assert_eq!(stock(&shop("grocer")), [("ration", 3)]);
    assert_eq!(stock(&shop("mason")), [("brick", 5)]);
    assert_eq!(stock(&shop("cooper")), [("tank", 5)]);
    assert_eq!(state(&shop("grocer")), (PERIOD, 0));
}

/// The currency of the faction comes on top and costs neither money nor room:
/// 3,000 cents and a coin of 10 cents give 3 x (5 to 15) coins.
#[test]
fn the_currency_of_the_faction_comes_on_top() {
    let mut seen = std::collections::BTreeSet::new();
    let w = shop("banker");
    let order = w.order(1).unwrap();
    for seed in 0..300 {
        let goods = w.delivery(&order, &mut Random(seed));
        assert_eq!(goods["tank"], 5);
        seen.insert(goods["coin"]);
    }
    assert!(seen.iter().copied().eq((15..=45).step_by(3)), "{seen:?}");
}

/// From the eleventh item on, each one may be the last with 1 in 100.
#[test]
fn a_rich_shop_stops_by_chance() {
    let w = shop("tycoon");
    let order = w.order(1).unwrap();
    let sizes: Vec<u16> = (0..200)
        .map(|seed| w.delivery(&order, &mut Random(seed))["ration"])
        .collect();
    assert!(sizes.iter().all(|&n| n >= 11), "{sizes:?}");
    assert!(sizes.iter().any(|&n| n < 7_500), "{sizes:?}");
}

/// What CRT cannot sell is drawn again without a count. A group of liquids
/// only brings nothing, so the shop keeps its goods and the game goes on.
#[test]
fn goods_that_cannot_be_sold_are_drawn_again() {
    assert_eq!(stock(&shop("cook")), [("ration", 3)]);
    let mut w = shop("barkeep");
    w.npc_mut(1).stock = [("brick".to_owned(), 1)].into();
    wait(&mut w, PERIOD, PERIOD);
    assert_eq!(stock(&w), [("brick", 1)]);
    assert_eq!(state(&w), (2 * PERIOD, 1));
}

/// What: a shop buys liquids in their default container. Why: BN fills it to
/// the brim and counts both prices. How: a flask of 20 cents holds four
/// spirits of 25 cents, so 300 cents buy three of them. Games of release
/// 0.211.0 draw liquids again, until the shop stays without goods.
#[test]
fn a_liquid_comes_in_its_container() {
    let w = shop("distiller");
    let bottle = w.bottle("spirit").unwrap();
    assert_eq!((bottle.vessel.id.as_str(), bottle.charges), ("flask", 4));
    assert_eq!(bottle.size(), (1_000, 14_000));
    assert_eq!(stock(&w), [("spirit", 3)]);
    assert!(w.bottle("water").is_none() && w.bottle("flask").is_none());
    let mut old = town(Some(Wave::of_release("0.211.0").unwrap()));
    old.spawn_npc("distiller", Point { x: 2, y: 0 }).unwrap();
    assert_eq!(stock(&old), []);
}

/// Acceptance: after three days the goods are new. One second before, the
/// sold-out shop is still empty.
#[test]
fn a_shop_has_new_goods_after_three_days() {
    let mut w = shop("grocer");
    w.npc_mut(1).stock.clear();
    wait(&mut w, PERIOD - 100, PERIOD);
    assert_eq!((stock(&w), state(&w)), (vec![], (PERIOD, 0)));
    assert_eq!(w.restock_in(1), Some(100));
    wait(&mut w, 100, 100);
    assert_eq!(stock(&w), [("ration", 3)]);
    assert_eq!(state(&w), (2 * PERIOD, 1));
}

/// What the player did with the old goods goes with them: the delivery
/// replaces the stock and leaves the credit of a sale alone.
#[test]
fn a_delivery_replaces_what_is_left() {
    let mut w = shop("grocer");
    let npc = w.npc_mut(1);
    npc.stock.insert("brick".into(), 4);
    npc.credit = 70;
    wait(&mut w, PERIOD, PERIOD);
    assert_eq!(stock(&w), [("ration", 3)]);
    assert_eq!(w.npc(1).unwrap().credit, 70);
}

/// Acceptance: a game saved before a delivery and resumed has the same goods
/// after it, and a long wait gives what many short ones give.
#[test]
fn a_resumed_game_has_the_same_goods() {
    let day = PERIOD / 3;
    let mut w = shop("general");
    wait(&mut w, day, day);
    let mut resumed = load(shop("general"), &bytes(&w)).unwrap();
    assert_eq!(bytes(&resumed), bytes(&w));
    for days in [2, 3, 1] {
        wait(&mut w, days * day, 360_000);
        wait(&mut resumed, days * day, 9_000_000);
        assert_eq!(bytes(&resumed), bytes(&w));
        resumed = load(shop("general"), &bytes(&resumed)).unwrap();
    }
    assert_eq!(state(&w), (3 * PERIOD, 2));
    assert_ne!(
        w.npc(1).unwrap().stock,
        shop("general").npc(1).unwrap().stock
    );
}

/// A faction of wealth 1 has no money, so the shop keeps the goods that it
/// came with and shows no time. Those are the goods of its group only, as in
/// BN, without the extras of other residents.
#[test]
fn a_shop_without_money_keeps_its_first_goods() {
    let mut w = shop("pauper");
    let first = w.npc(1).unwrap().stock.clone();
    assert_eq!(stock(&w), [("ration", 1)]);
    assert_eq!(w.restock_in(1), None);
    wait(&mut w, 2 * PERIOD, PERIOD);
    assert_eq!(w.npc(1).unwrap().stock, first);
    assert_eq!(state(&w), (3 * PERIOD, 2));
}

/// Acceptance: the dead, the hostile and companions get nothing. Their clock
/// runs on, and a companion who guards again gets goods and can be loaded.
#[test]
fn the_dead_the_hostile_and_companions_get_nothing() {
    let cases: [fn(&mut World<'static>); 5] = [
        |w| w.hurt_npc(1, 1000),
        |w| {
            // Away from the player, whom a hostile resident would strike down.
            w.npc_mut(1).zone = "elsewhere".into();
            w.npc_mut(1).hostile = true;
        },
        |w| w.npc_mut(1).duty = Duty::Follow,
        |w| w.npc_mut(1).duty = Duty::Settled,
        |w| w.npc_mut(1).faction = "your_followers".into(),
    ];
    for (i, change) in cases.into_iter().enumerate() {
        let mut w = shop("grocer");
        w.npc_mut(1).stock.clear();
        change(&mut w);
        assert_eq!(w.restock_in(1), None, "case {i}");
        wait(&mut w, PERIOD, PERIOD);
        assert_eq!((stock(&w), state(&w).1), (vec![], 1), "case {i}");
    }
}

/// A recruited resident is an ally also while guarding (BN `is_player_ally`),
/// so no goods come, also after a reload. The test recruits in a game with
/// mission events, which remember the company, and then lets two periods pass.
#[test]
fn a_recruit_gets_nothing_while_guarding() {
    let campaign = || {
        let mut w = shop("grocer");
        w.enable_mission_events(None).unwrap();
        w
    };
    let mut w = campaign();
    w.npc_mut(1).position.x = 1;
    w.interact_npc(1, NpcAction::Follow).unwrap();
    w.interact_npc(1, NpcAction::Guard).unwrap();
    assert_eq!(w.npc(1).unwrap().duty, Duty::Guard);
    w.npc_mut(1).stock.clear();
    wait(&mut w, PERIOD, PERIOD);
    assert_eq!((stock(&w), w.restock_in(1)), (vec![], None));
    let mut resumed = load(campaign(), &bytes(&w)).unwrap();
    wait(&mut resumed, PERIOD, PERIOD);
    assert_eq!((stock(&resumed), state(&resumed).1), (vec![], 2));
}

/// Items that a mod blacklists are not in any item group, as in BN. The test
/// loads the market with a mod that bans bricks. A distribution then gives
/// only its other entries, and a collection goes on past a banned first entry.
#[test]
fn a_shop_never_gets_blacklisted_goods() {
    let dir = std::env::temp_dir().join(format!("crt-restock-ban-{}", std::process::id()));
    let (base, ban) = (dir.join("base"), dir.join("ban"));
    std::fs::create_dir_all(&base).unwrap();
    std::fs::create_dir_all(&ban).unwrap();
    let item = |id: &str| json!({"type":"GENERIC","id":id,"name":id,"volume":"1 ml","weight":"1 g","price":1});
    let group = |id: &str, kind: &str, entries: Value| json!({"type":"item_group","id":id,"subtype":kind,"entries":entries});
    let mixed = json!([{"item":"brick","prob":95},{"item":"ration","prob":5}]);
    let first = json!([{"item":"brick","prob":100},{"item":"ration","prob":100}]);
    let inline = json!([{"collection":[{"item":"brick"}],"prob":95},{"item":"ration","prob":5}]);
    let rows = json!([
        {"type":"MOD_INFO","id":"core","name":"base","core":true},
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
        item("brick"),
        item("ration"),
        group("mixed", "distribution", mixed.clone()),
        group("first", "collection", first),
        group("inline", "distribution", inline),
        group("named", "collection", json!([{"group":"mixed"}])),
        group("only", "distribution", json!([{"item":"brick"}])),
    ]);
    std::fs::write(base.join("modinfo.json"), rows.to_string()).unwrap();
    let rows = json!([
        {"type":"MOD_INFO","id":"ban","name":"ban","dependencies":["core"]},
        {"type":"ITEM_BLACKLIST","items":["brick"]}
    ]);
    std::fs::write(ban.join("modinfo.json"), rows.to_string()).unwrap();
    let index = crate::mods::ModIndex::discover(&dir).unwrap();
    let (data, _) = index.resolve(&["ban"]).unwrap().load_with_maps().unwrap();
    for seed in 0..100 {
        let mut rolls = Random(seed);
        for name in ["mixed", "first", "inline", "named"] {
            let drawn = data.draw_one(name, &mut rolls);
            assert_eq!(drawn.as_deref(), Some("ration"), "{name}");
        }
        assert_eq!(data.draw_one("only", &mut rolls), None);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// The clock of the world stops at its largest value. An edited save can put
/// a delivery there, and the shop must then neither wait nor loop for ever.
#[test]
fn a_clock_at_its_end_brings_no_more_goods() {
    let mut w = shop("grocer");
    w.npc_mut(1).features.restock.as_mut().unwrap().next = u64::MAX;
    w.elapsed_moves = u64::MAX;
    w.restock_shop(1);
    assert_eq!(state(&w), (u64::MAX, 0));
}

/// A save cannot move the clock of a shop, give a clock to somebody without
/// one or drop it.
#[test]
fn edited_clocks_are_refused() {
    let w = shop("grocer");
    for (field, value) in [
        ("next", json!(0)),
        ("next", json!(PERIOD + 1)),
        ("next", json!(PERIOD - 1)),
        ("next", json!(2 * PERIOD)),
        ("count", json!(1)),
        ("seed", json!(1)),
        ("extra", json!(1)),
    ] {
        let path = format!("/features/restock/{field}");
        let reason = refusal(shop("grocer"), &w, &path, value.clone());
        let expected = if field == "extra" {
            "extra"
        } else {
            "invalid restock"
        };
        assert!(reason.contains(expected), "{field} {value}: {reason}");
    }
    let removed = refusal(shop("grocer"), &w, "/features/restock", Value::Null);
    assert_eq!(removed, "invalid restock");
    let mut idle = shop("idler");
    idle.advance_time(100).unwrap();
    assert!(!bytes(&idle).contains("restock"));
    let added = json!({"restock":{"seed":1,"next":PERIOD,"count":0}});
    let reason = refusal(shop("idler"), &idle, "/features", added);
    assert_eq!(reason, "invalid restock");
}

/// A resident who came later is not in the starting game. The clock must then
/// fit a spawn in the past.
#[test]
fn a_shop_that_came_later_continues_its_clock() {
    let mut w = town(Some(Wave::CURRENT));
    w.advance_time(700_000).unwrap();
    w.spawn_npc("grocer", Point { x: 2, y: 0 }).unwrap();
    assert_eq!(state(&w), (700_000 + PERIOD, 0));
    let later = |w: &World<'_>| load(town(Some(Wave::CURRENT)), &bytes(w));
    assert_eq!(bytes(&later(&w).unwrap()), bytes(&w));
    let future = refusal(
        town(Some(Wave::CURRENT)),
        &w,
        "/features/restock/next",
        json!(700_001 + PERIOD),
    );
    assert_eq!(future, "invalid restock");
}

/// Games without a wave and of earlier waves keep their goods, their needs and
/// their saves: no clock is stored and none is accepted.
#[test]
fn earlier_campaigns_never_restock() {
    let now = shop("grocer");
    let releases = ["0.208.0", "0.209.0"].map(Wave::of_release);
    for wave in [None, releases[0], releases[1]] {
        let mut w = town(wave);
        w.spawn_npc("grocer", Point { x: 2, y: 0 }).unwrap();
        // The goods of earlier releases: the full roll and three extras, of
        // which this catalog knows the jerky only.
        let goods = [("jerky", 2), ("ration", 1)];
        assert_eq!(stock(&w), goods);
        assert_eq!(w.npc(1).unwrap().needs, now.npc(1).unwrap().needs);
        wait(&mut w, 2 * PERIOD, PERIOD);
        assert_eq!(stock(&w), goods);
        assert_eq!(w.restock_in(1), None);
        assert!(!bytes(&w).contains("restock"));
    }
}

/// Acceptance: an imported shop keeps its saved goods until the saved time,
/// also across a load. Without a saved time, or with one that has passed, it
/// gets goods at once. A time beyond the delay of this world is cut to it.
#[test]
fn an_imported_shop_waits_for_its_saved_time() {
    let imported = |restock: Option<u64>| {
        let mut w = shop("grocer");
        if restock.is_some() {
            let profile = Profile {
                restock,
                ..Profile::default()
            };
            w.install_profile(1, profile).unwrap();
        }
        w.npc_mut(1).stock = [("brick".to_owned(), 2)].into();
        let due = w.npc(1).unwrap().profile().and_then(|p| p.restock);
        w.resume_shop(1, due);
        w
    };
    let mut w = imported(Some(100_000));
    wait(&mut w, 99_900, 99_900);
    assert_eq!(stock(&w), [("brick", 2)]);
    let mut resumed = load(imported(Some(100_000)), &bytes(&w)).unwrap();
    for w in [&mut w, &mut resumed] {
        wait(w, 100, 100);
        assert_eq!(stock(w), [("ration", 3)]);
        assert_eq!(state(w), (100_000 + PERIOD, 1));
    }
    assert_eq!(bytes(&resumed), bytes(&w));
    for past in [None, Some(0)] {
        let w = imported(past);
        assert_eq!((stock(&w), state(&w)), (vec![("ration", 3)], (PERIOD, 0)));
    }
    let far = imported(Some(10 * PERIOD));
    assert_eq!(
        (stock(&far), state(&far)),
        (vec![("brick", 2)], (PERIOD, 0))
    );
}

/// The shops of the game: their currency pieces follow the wealth and the
/// coin of their faction, and new goods replace the old ones.
#[test]
fn the_shops_of_the_game_get_the_money_of_their_faction() {
    let data = crate::catalog::checkout::data();
    let mut w = floor(data);
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_community(data.community_catalog().unwrap())
        .unwrap();
    let shops = [
        ("evac_merchant", "FMCNote", 562_500, 250),
        ("ranch_scrapper_1", "FMCNote", 75_000, 250),
        ("robofac_intercom", "RobofacCoin", 750_000, 5_000),
    ];
    for (x, (template, coin, cents, price)) in (1..).zip(shops) {
        let id = w.spawn_npc(template, Point { x, y: 0 }).unwrap();
        let npc = w.npc(id).unwrap();
        assert!(!npc.hostile, "{template}");
        let expected: Vec<u16> = (5..=15).map(|n| (n * cents / 100 / price) as u16).collect();
        assert!(expected.contains(&npc.stock[coin]), "{template}");
        assert!(npc.stock.len() > 1, "{template}");
        assert!(w.restock_in(id).is_some(), "{template}");
    }
}
