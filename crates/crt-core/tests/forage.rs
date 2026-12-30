//! Pick wild plants, forage underbrush, tap maples and fertilize crops with the
//! shipped BN data. Day 0 of the calendar is the first day of spring.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    character::CharacterProfile,
    work::{Answer, Order, Target, WorkEnd, WorkReport, Worker},
    Action, Calendar, Catalog, CropStage, Direction, Dose, Fertilizer, GeneratedMap, MapSpec,
    Outcome, Point, Spawn, SpawnKind, Survivor, Wave, World, ZombieStats,
};
use serde_json::{json, Value};

const DAY: u32 = 8_640_000;
const HERE: Point = Point { x: 0, y: 0 };
const THERE: Point = Point { x: 1, y: 0 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// The survivor stands on soil, west of the square `tile`.
fn bare(tile: char) -> World<'static> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows": [format!(".{tile}."), "..."],
        "fill_ter": "t_dirt",
        "terrain": {
            "A": "t_tree_apple", "B": "t_shrub_blueberry", "U": "t_underbrush",
            "M": "t_tree_maple", "H": "t_tree_hickory"
        },
        "furniture": { "n": "f_dandelion", "d": "f_dahlia", "p": "f_mutpoppy" }
    }))
    .unwrap();
    World::new(map.build(data()).unwrap(), HERE).unwrap()
}

fn settle(w: &mut World<'static>, day: u16, season: u8, wave: Wave) {
    let calendar = Calendar::new(day, 12, season).unwrap();
    w.enable_wave(wave).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_settlement(calendar).unwrap();
}

fn game(tile: char, day: u16) -> World<'static> {
    let mut w = bare(tile);
    settle(&mut w, day, 14, Wave::CURRENT);
    w
}

fn give(w: &mut World<'static>, id: &str) -> u64 {
    w.give_starting_item(data().item_kind(id).unwrap()).unwrap()
}

fn order(pick: &str) -> Order {
    Order {
        worker: Worker::Survivor,
        target: Target::Square(THERE),
        pick: pick.into(),
        tool: None,
        answer: Answer::None,
    }
}

fn run(w: &mut World<'static>, job: &str) -> anyhow::Result<WorkReport> {
    w.start_work(job, order(""), u32::MAX)
}

fn finish(w: &mut World<'static>, job: &str, pick: &str) -> WorkReport {
    let report = w.start_work(job, order(pick), u32::MAX).unwrap();
    assert_eq!(report.end, WorkEnd::Finished, "{job}");
    report
}

/// Each line of the forage jobs for the square, with its choice and either its
/// moves or the English refusal.
fn offers(w: &World<'static>) -> Vec<(&'static str, String, Result<u32, String>)> {
    w.work_offers(Worker::Survivor, &Target::Square(THERE))
        .into_iter()
        .filter(|o| {
            ["forage_", "maple_", "crop_"]
                .iter()
                .any(|p| o.job.id.starts_with(p))
        })
        .map(|o| {
            let plan = o.plan.map(|p| p.moves).map_err(|why| why.en);
            (o.job.id, o.order.pick, plan)
        })
        .collect()
}

fn terrain(w: &World<'static>) -> &'static str {
    &w.map().at(THERE).unwrap().terrain.id
}

/// Items of one kind that are carried (`None`) or lie on a square.
fn count(w: &World<'static>, id: &str, at: Option<Point>) -> u32 {
    w.instances()
        .filter(|i| i.position == at && w.item_id(i.kind) == id)
        .map(|i| u32::from(i.count))
        .sum()
}

fn held(w: &World<'static>, id: &str) -> u32 {
    count(w, id, None) + count(w, id, Some(HERE))
}

fn saved(w: &World<'static>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn restore(w: &World<'static>, mut fresh: World<'static>) -> World<'static> {
    let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    fresh
        .restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |_| Ok(bare('.')))
        .unwrap();
    assert_eq!(saved(&fresh), saved(w));
    fresh
}

/// What: the lists of a season. Why: BN gives an apple tree 2 to 5 apples in
/// autumn and only sticks otherwise, and a blueberry bush nothing outside
/// spring. How: pick in autumn and in spring and count what arrived.
#[test]
fn picking_follows_the_season() {
    let mut w = game('A', 28);
    assert_eq!(offers(&w), [("forage_pick", String::new(), Ok(1000))]);
    let report = finish(&mut w, "forage_pick", "");
    assert!((500..=1500).contains(&report.moves), "{}", report.moves);
    assert!((2..=5).contains(&held(&w, "apple")));
    // Sticks are never taken into the pack.
    assert!((1..=2).contains(&count(&w, "stick_long", Some(HERE))));
    assert_eq!(terrain(&w), "t_tree_apple_harvested");
    assert!(offers(&w).is_empty());

    let mut spring = game('A', 0);
    finish(&mut spring, "forage_pick", "");
    assert_eq!(held(&spring, "apple"), 0);
    assert!(held(&spring, "stick_long") > 0);

    let mut bush = game('B', 28);
    let refusal = "Nothing can be harvested from this now.";
    assert_eq!(offers(&bush)[0].2, Err(refusal.into()));
    let before = saved(&bush);
    assert!(run(&mut bush, "forage_pick").is_err());
    assert_eq!(saved(&bush), before);

    let mut flower = game('n', 0);
    finish(&mut flower, "forage_pick", "");
    assert!(flower.map().at(THERE).unwrap().furniture.is_none());
    assert!((1..=4).contains(&held(&flower, "raw_dandelion")));
    restore(&flower, game('n', 0));
}

/// What: survival adds to the harvest. Why: BN adds `scale_num` for each level,
/// here up to 5 more apples at level 10. How: the same tree and the same die
/// with level 0 and level 10.
#[test]
fn survival_brings_more() {
    let apples = |level: u8| {
        let mut w = bare('A');
        let catalog = data().character_catalog().unwrap();
        let mut profile = catalog.create(data(), &Default::default(), 42).unwrap();
        profile.skills.insert("survival".into(), level);
        w.set_survivor(profile.survivor(data())).unwrap();
        settle(&mut w, 28, 14, Wave::CURRENT);
        w.enable_training(&profile).unwrap();
        finish(&mut w, "forage_pick", "");
        held(&w, "apple")
    };
    let (low, high) = (apples(0), apples(10));
    assert!(high > low && high <= 10, "{low} {high}");
}

/// What: foraging underbrush, also stopped and saved half way. Why: BN takes
/// `100000 / 5 / rng(8, 20)` moves without skill and leaves the underbrush of
/// the season. How: work in one piece and in two with a reload between them.
#[test]
fn foraging_brush_resumes_after_a_reload() {
    let mut whole = game('U', 28);
    let report = finish(&mut whole, "forage_search", "");
    assert!((1000..=2500).contains(&report.moves), "{}", report.moves);
    assert_eq!(terrain(&whole), "t_underbrush_harvested_autumn");

    let mut half = game('U', 28);
    let first = half.start_work("forage_search", order(""), 500).unwrap();
    assert_eq!(first.end, WorkEnd::Spent);
    let mut half = restore(&half, game('U', 28));
    assert_eq!(terrain(&half), "t_underbrush");
    let rest = half.continue_work(u32::MAX).unwrap();
    assert_eq!(first.moves + rest.moves, report.moves);
    assert_eq!(saved(&half), saved(&whole));
}

/// What: foraging really gives things. Why: BN draws the group of the season
/// with a chance of `survival * 3 + per - 3` percent, 35 here, and forest
/// trash only one time in ten. How: forage 40 bushes at different times with
/// level 10. Far more than one in ten must give something, it must lie at the
/// feet, and it must stay there after a reload.
#[test]
fn foraging_brush_finds_things() {
    let bush = || {
        let mut w = bare('U');
        let catalog = data().character_catalog().unwrap();
        let mut profile = catalog.create(data(), &Default::default(), 42).unwrap();
        profile.skills.insert("survival".into(), 10);
        w.set_survivor(profile.survivor(data())).unwrap();
        settle(&mut w, 28, 14, Wave::CURRENT);
        w.enable_training(&profile).unwrap();
        w
    };
    let mut found = 0;
    for n in 0..40 {
        let mut w = bush();
        w.advance_time(n * 600 + 100).unwrap();
        let report = finish(&mut w, "forage_search", "");
        let lying = w.instances().filter(|i| i.position == Some(HERE)).count();
        let said = report.said.iter().any(|s| s.en.starts_with("At your feet"));
        let listed = report.said.iter().any(|s| s.en.starts_with("Found"));
        assert_eq!(lying > 0, said || listed, "{:?}", report.said);
        if lying > 0 {
            found += 1;
            restore(&w, bush());
        }
    }
    assert!(found >= 10, "{found}");
}

/// What: a picked plant opens again after a season boundary, once. Why: BN
/// `restock_fruits` follows `transforms_into` when the season changed. How:
/// pick on the first day of autumn and look one second before and after winter,
/// with a reload between.
#[test]
fn harvested_plants_open_at_the_next_season() {
    let mut w = game('A', 28);
    finish(&mut w, "forage_pick", "");
    // Winter begins 14 days after noon of day 28, less half a day.
    let winter = 14 * u64::from(DAY) - u64::from(DAY / 2);
    let rest = u32::try_from(winter - w.elapsed_moves() - 100).unwrap();
    w.advance_time(rest).unwrap();
    assert_eq!(terrain(&w), "t_tree_apple_harvested");
    let mut w = restore(&w, game('A', 28));
    w.advance_time(100).unwrap();
    assert_eq!(terrain(&w), "t_tree_apple");
    assert_eq!(offers(&w).len(), 1);
    restore(&w, game('A', 28));
}

/// A game of an earlier release keeps its rules: no line, no regrowth, no sap.
#[test]
fn earlier_campaigns_stay_as_they_were() {
    let old = Wave::of_release("0.209.0").unwrap();
    for tile in ['A', 'B', 'U', 'M', 'H', 'n', 'd', 'p'] {
        let mut w = bare(tile);
        settle(&mut w, 0, 14, old);
        assert!(offers(&w).is_empty(), "{tile}");
        let before = saved(&w);
        assert!(run(&mut w, "forage_pick").is_err());
        assert_eq!(saved(&w), before);
    }

    // A harvested tree stays as it is past a season boundary. The jar on a
    // tapped maple is in the tests of worksite/forage/clock.rs.
    let map: MapSpec = serde_json::from_value(json!({
        "rows": [".a.", "..."],
        "fill_ter": "t_dirt",
        "terrain": { "a": "t_tree_apple_harvested" }
    }))
    .unwrap();
    let mut w = World::new(map.build(data()).unwrap(), HERE).unwrap();
    settle(&mut w, 0, 14, old);
    w.advance_time(14 * DAY).unwrap();
    assert_eq!(terrain(&w), "t_tree_apple_harvested");

    let mut w = bare('.');
    settle(&mut w, 0, 30, old);
    let seed = give(&mut w, "seed_corn");
    give(&mut w, "fertilizer_commercial");
    w.till(THERE).unwrap();
    w.sow(THERE, seed).unwrap();
    assert!(offers(&w).is_empty());
}

fn tapper() -> (World<'static>, u64) {
    let mut w = bare('M');
    settle(&mut w, 0, 30, Wave::CURRENT);
    let jar = give(&mut w, "jar_3l_glass");
    for id in ["hand_drill", "hammer", "tree_spile"] {
        give(&mut w, id);
    }
    (w, jar)
}

fn sap(w: &World<'static>, vessel: u64) -> u16 {
    w.contents(vessel).map_or(0, |stack| stack.charges)
}

/// What: tap a maple and let a jar fill, then take the jar and the tap. Why: BN
/// gives 224 charges a year, one in each 8678 seconds of spring with seasons of
/// 30 days, which is 10 from noon to noon, and a 3 L jar holds 12. How: wait a day at a time with a reload
/// between.
#[test]
fn a_tapped_maple_fills_the_vessel() {
    let (mut w, jar) = tapper();
    assert_eq!(offers(&w), [("maple_tap", String::new(), Ok(2000))]);
    finish(&mut w, "maple_tap", "");
    assert_eq!(terrain(&w), "t_tree_maple_tapped");
    assert_eq!(held(&w, "tree_spile"), 0);
    let pick = jar.to_string();
    finish(&mut w, "maple_vessel", &pick);
    assert_eq!(w.instance(jar).unwrap().position, Some(THERE));
    let rest = DAY - u32::try_from(w.elapsed_moves()).unwrap();
    w.advance_time(rest).unwrap();
    // From noon of day 0 to noon of day 1.
    assert_eq!(sap(&w, jar), 10);

    let fresh = tapper().0;
    let mut w = restore(&w, fresh);
    w.advance_time(DAY).unwrap();
    assert_eq!(sap(&w, jar), 12);
    finish(&mut w, "maple_vessel_take", "");
    assert_ne!(w.instance(jar).unwrap().position, Some(THERE));
    assert_eq!(sap(&w, jar), 12);
    finish(&mut w, "maple_untap", "");
    assert_eq!(terrain(&w), "t_tree_maple");
    assert_eq!(held(&w, "tree_spile"), 1);
    restore(&w, tapper().0);
}

/// What: a bucket from the bag is put under the tap and fills.
/// Why: BN `maple_tree_sap_container` counts the room of open vessels
/// wherever they are, because it sets them down. A game of 0.210.0 refuses.
/// How: put a bucket from the bag under the tap, wait a day and take it. It
/// comes back full to the ground, because the sap would run out in the bag.
#[test]
fn a_tapped_maple_fills_a_bucket_from_the_bag() {
    for old in [false, true] {
        let mut w = bare('M');
        let wave = if old {
            Wave::of_release("0.210.0").unwrap()
        } else {
            Wave::CURRENT
        };
        settle(&mut w, 0, 30, wave);
        let bucket = give(&mut w, "bucket");
        for id in ["hand_drill", "hammer", "tree_spile"] {
            give(&mut w, id);
        }
        finish(&mut w, "maple_tap", "");
        let pick = bucket.to_string();
        if old {
            assert!(w
                .start_work("maple_vessel", order(&pick), u32::MAX)
                .is_err());
            continue;
        }
        finish(&mut w, "maple_vessel", &pick);
        assert_eq!(w.instance(bucket).unwrap().position, Some(THERE));
        w.advance_time(DAY).unwrap();
        let drops = sap(&w, bucket);
        assert!(drops >= 9, "{drops}");
        let mut fresh = bare('M');
        settle(&mut fresh, 0, 30, wave);
        let mut w = restore(&w, fresh);
        finish(&mut w, "maple_vessel_take", "");
        assert_eq!(w.instance(bucket).unwrap().position, Some(HERE));
        assert_eq!(sap(&w, bucket), drops);
    }
}

/// BN asks for a drill, then a hammer, then the spile.
#[test]
fn tapping_names_what_is_missing() {
    let mut w = game('M', 0);
    let why = |w: &World<'static>| offers(w)[0].2.clone().unwrap_err();
    assert_eq!(
        why(&w),
        "You need a tool to drill the crust to tap this maple tree."
    );
    give(&mut w, "hand_drill");
    assert_eq!(
        why(&w),
        "You need a tool to hammer the spile into the crust to tap this maple tree."
    );
    give(&mut w, "hammer");
    assert_eq!(why(&w), "You need a tree spile to tap this maple tree.");
}

fn farm() -> (World<'static>, u64) {
    let mut w = bare('.');
    settle(&mut w, 0, 30, Wave::CURRENT);
    let seed = give(&mut w, "seed_corn");
    give(&mut w, "fertilizer_commercial");
    (w, seed)
}

fn sown() -> World<'static> {
    let (mut w, seed) = farm();
    w.till(THERE).unwrap();
    w.sow(THERE, seed).unwrap();
    w
}

/// What: a floor that was left catches up when the survivor returns. Why: BN
/// `restock_fruits` and `produce_sap` run for a map when it loads again. How:
/// leave a tapped maple for a day and a harvested apple tree past a season.
#[test]
fn a_left_floor_catches_up() {
    let away = |w: &mut World<'static>, moves: u32| {
        w.enter_zone("cellar", Some(bare('.'))).unwrap();
        w.advance_time(moves).unwrap();
        w.enter_zone("valley", None).unwrap();
    };
    let (mut w, jar) = tapper();
    finish(&mut w, "maple_tap", "");
    finish(&mut w, "maple_vessel", &jar.to_string());
    assert_eq!(sap(&w, jar), 0);
    away(&mut w, DAY);
    // Nine or ten of the 224 charges of a year run in a day.
    assert!((9..=11).contains(&sap(&w, jar)), "{}", sap(&w, jar));

    let mut w = game('A', 28);
    finish(&mut w, "forage_pick", "");
    away(&mut w, 14 * DAY);
    assert_eq!(terrain(&w), "t_tree_apple");
}

/// What: a creature on the bush does not stop foraging. Why: BN `game::examine`
/// goes on to the terrain, and `shrub_wildveggies` only asks. How: put a
/// zombie on the underbrush and read the offers.
#[test]
fn a_creature_on_the_bush_does_not_stop_foraging() {
    let mut w = bare('U');
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    settle(&mut w, 28, 14, Wave::CURRENT);
    w.spawn_monster(THERE, "mon_zombie").unwrap();
    assert_eq!(offers(&w)[0].0, "forage_search");
}

/// What: an implant that is off still has its tools. Why: BN
/// `has_quality` of a character asks each bionic, powered or not. How: carry a
/// spile only, with the integrated toolset switched off.
#[test]
fn a_toolset_that_is_off_taps_a_maple() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let mut data = Catalog::load_for_mission(&path).unwrap();
        data.enable_implant_rules();
        data
    });
    let map: MapSpec = serde_json::from_value(json!({
        "rows": [".M.", "..."],
        "fill_ter": "t_dirt",
        "terrain": { "M": "t_tree_maple" }
    }))
    .unwrap();
    let mut w = World::new(map.build(data).unwrap(), HERE).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    settle(&mut w, 0, 14, Wave::CURRENT);
    w.enable_surgery(&["bio_tools"], 0, 20).unwrap();
    assert!(!w.bionic_active("bio_tools"));
    let spile = data.item_kind("tree_spile").unwrap();
    w.give_starting_item(spile).unwrap();
    assert_eq!(offers(&w), [("maple_tap", String::new(), Ok(2000))]);
}

/// What: fertilizer makes a plant older, once. Why: BN moves the birthday back
/// by six tenths of a growth step, 444342 of 740571 seconds for corn with
/// seasons of 30 days, so the seedling comes after 296229 seconds. How: compare
/// with an untreated plant one second before and at that time, with a reload.
#[test]
fn fertilizer_advances_a_crop_once() {
    let mut plain = sown();
    let mut w = sown();
    let kind = data().item_kind("fertilizer_commercial").unwrap();
    let pack = w.instances().find(|i| i.kind == kind).unwrap().id;
    assert_eq!(w.pack_charges(pack), Some(60));
    let report = finish(&mut w, "crop_fertilize", "fertilizer_commercial");
    assert_eq!(report.moves, 1000);
    assert_eq!(w.pack_charges(pack), Some(59));
    let crop = w.crop_at(THERE).unwrap().clone();
    assert_eq!(crop.fertilizer, Some(Fertilizer::Given));
    assert_eq!(
        offers(&w)[0].2,
        Err("This plant has already been fertilized.".into())
    );
    let seedling = crop.planted_at + 296_229 * 100;
    let to = |w: &mut World<'static>, at: u64| {
        let moves = u32::try_from(at - w.elapsed_moves()).unwrap();
        w.advance_time(moves).unwrap();
        w.crop_at(THERE).unwrap().stage
    };
    assert_eq!(to(&mut w, seedling - 100), CropStage::Seed);
    let mut w = restore(&w, farm().0);
    assert_eq!(to(&mut w, seedling), CropStage::Seedling);
    let own = plain.crop_at(THERE).unwrap().planted_at + 296_229 * 100;
    assert_eq!(to(&mut plain, own), CropStage::Seed);
    assert!(!saved(&plain).to_string().contains("fertilizer\":\""));
    restore(&w, farm().0);
}

/// What: restore refuses a token that no play can make. Why: only an import
/// can find BN's token on a plant. How: change a checkpoint by hand.
#[test]
fn restore_refuses_a_forged_token() {
    let mut w = sown();
    finish(&mut w, "crop_fertilize", "fertilizer_commercial");
    let text = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
    let forged = text.replace("\"fertilizer\":\"given\"", "\"fertilizer\":\"imported\"");
    assert_ne!(forged, text);
    let mut copy = farm().0;
    let snapshot = serde_json::from_str(&forged).unwrap();
    let why = copy
        .restore_snapshot(&snapshot, |_| Ok(bare('.')))
        .unwrap_err();
    assert!(format!("{why:#}").contains("fertilizer"), "{why:#}");
}

/// What: the hickory root and the dahlia need a tool that digs. Why: BN checks
/// `has_quality( DIG )`, gives `rng(1, 3 + survival)` roots and takes 20
/// seconds and one turn. How: try without and with a shovel.
#[test]
fn roots_need_a_digging_tool() {
    let mut w = game('H', 0);
    let lines = offers(&w);
    assert_eq!(lines[1].2, Err("You have no tool to dig with…".into()));
    give(&mut w, "shovel");
    assert_eq!(
        offers(&w)[1],
        ("forage_hickory_root", String::new(), Ok(2100))
    );
    finish(&mut w, "forage_hickory_root", "");
    assert_eq!(terrain(&w), "t_tree_hickory_dead");
    assert!((1..=3).contains(&count(&w, "hickory_root", Some(HERE))));
    restore(&w, game('H', 0));

    let mut bare_hands = game('d', 0);
    finish(&mut bare_hands, "forage_dahlia", "");
    assert_eq!(held(&bare_hands, "dahlia_root"), 0);
    assert!(held(&bare_hands, "seed_dahlia") > 0);
    let mut w = game('d', 0);
    give(&mut w, "shovel");
    finish(&mut w, "forage_dahlia", "");
    assert!(held(&w, "dahlia_root") > 0);
    assert!(w.map().at(THERE).unwrap().furniture.is_none());

    let winter = game('d', 42);
    assert_eq!(
        offers(&winter)[0].2,
        Err("This flower is dead.  You can't get it.".into())
    );
}

fn sleeper(painkiller: bool, wait: u32) -> World<'static> {
    sleeper_after(0, painkiller, wait)
}

/// The same after `awake` moves without sleep.
fn sleeper_after(awake: u32, painkiller: bool, wait: u32) -> World<'static> {
    let mut w = bare('p');
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    let calendar = Calendar::new(0, 12, 14).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_settlement(calendar).unwrap();
    if awake > 0 {
        w.advance_time(awake).unwrap();
    }
    if painkiller {
        // Keep painkiller below the 240 overdose threshold of sm-drugs while
        // still masking the poppy root damage.
        let dose = Dose {
            id: "pkill2",
            seconds: 1800,
            ..Default::default()
        };
        w.take_dose(dose).unwrap();
    }
    // The painkiller reaches its strength in a few minutes.
    w.advance_time(60_000 + wait).unwrap();
    if painkiller {
        let relief = w.needs().unwrap().effect_symptoms.unwrap().painkiller;
        assert!(relief >= 4, "{relief}");
    }
    w
}

/// What: the roots of a poppy. Why: BN catches one time in three without rain
/// and hurts both legs by 4. The harm wakes the sleeper unless a painkiller
/// hides it, and a mouth protection of 5 keeps the survivor awake. How: try at
/// several times until the die catches, then repeat with a painkiller and with
/// a sealed suit.
#[test]
fn a_poppy_catches_who_breathes_it() {
    let pick = |painkiller: bool, wait: u32| {
        let mut w = sleeper(painkiller, wait);
        let hurt = |w: &World<'static>| {
            let body = w.injuries().unwrap();
            body.part(crt_core::BodyPart::LegL).hp
        };
        let (leg, start) = (hurt(&w), w.elapsed_moves());
        let report = finish(&mut w, "forage_poppy", "");
        assert!(held(&w, "poppy_bud") > 0);
        let asleep = report.said.iter().any(|s| s.en == "You fall asleep…");
        (asleep, leg - hurt(&w), w.elapsed_moves() - start)
    };
    for painkiller in [false, true] {
        let caught = (0..40)
            .map(|n| pick(painkiller, n * 600))
            .find(|seen| seen.0)
            .expect("one time in three");
        assert!(caught.1 > 0, "{caught:?}");
        if painkiller {
            // A rested survivor wakes at the first check, after five minutes.
            assert!(caught.2 > 50, "{caught:?}");
        } else {
            assert_eq!(caught.2, 50);
        }
    }
}

/// What: the filter of a mask protects only after it was prepared. Why: BN
/// `gasmask` sets `overwrite_env_resist` on activation, so an idle mask gives
/// 1. How: a campaign with fungal infections, an idle and a prepared mask.
#[test]
fn an_idle_mask_does_not_keep_a_poppy_away() {
    let caught = |prepare: bool| {
        (0..20u32)
            .filter(|n| {
                let mut w = bare('p');
                w.set_survivor(Survivor::new(data())).unwrap();
                w.enable_injuries().unwrap();
                w.enable_combat().unwrap();
                w.enable_needs().unwrap();
                w.enable_disease_progression().unwrap();
                w.enable_parasites().unwrap();
                settle(&mut w, 0, 14, Wave::CURRENT);
                let calendar = Calendar::new(0, 12, 14).unwrap();
                w.enable_environment(calendar, 35).unwrap();
                w.enable_monster_tactics().unwrap();
                w.enable_advanced_tactics().unwrap();
                w.enable_combat_effects().unwrap();
                w.enable_lifecycle(81).unwrap();
                w.enable_thermoregulation().unwrap();
                w.enable_hazard_fields().unwrap();
                w.enable_fungal_monsters().unwrap();
                w.enable_fungal_infections().unwrap();
                let id = give(&mut w, "mask_gas");
                let worn = w.apply(Action::ToggleInstance(id));
                assert!(matches!(worn, Outcome::Worn(_)), "{worn:?}");
                if prepare {
                    w.prepare_gas_mask(id).unwrap();
                }
                w.advance_time(n * 600 + 100).unwrap();
                let report = finish(&mut w, "forage_poppy", "");
                report.said.iter().any(|s| s.en == "You fall asleep…")
            })
            .count()
    };
    assert!(caught(false) > 0);
    assert_eq!(caught(true), 0);
}

/// What: a mouth protection of 5 or more keeps the poppy away. Why: BN tests
/// `resist < 5` after the die. How: wear a charged gas mask and try at many times;
/// without it some of the same times catch.
#[test]
fn a_filter_mask_keeps_the_poppy_away() {
    let caught = |mask: bool| {
        (0..20u32)
            .filter(|n| {
                let mut w = bare('p');
                w.set_survivor(Survivor::new(data())).unwrap();
                w.enable_injuries().unwrap();
                w.enable_combat().unwrap();
                settle(&mut w, 0, 14, Wave::CURRENT);
                let calendar = Calendar::new(0, 12, 14).unwrap();
                w.enable_environment(calendar, 35).unwrap();
                if mask {
                    let id = give(&mut w, "mask_gas");
                    let worn = w.apply(Action::ToggleInstance(id));
                    assert!(
                        matches!(worn, Outcome::Worn(_)),
                        "{worn:?} {:?}",
                        w.instance(id)
                    );
                }
                w.advance_time(n * 600 + 100).unwrap();
                let report = finish(&mut w, "forage_poppy", "");
                report.said.iter().any(|s| s.en == "You fall asleep…")
            })
            .count()
    };
    assert!(caught(false) > 0);
    assert_eq!(caught(true), 0);
}

/// What: the two hours of the poppy. Why: BN calls `fall_asleep( 2_hours )`
/// and then takes 50 moves. How: a survivor who was awake for twenty hours, with
/// a painkiller, is not rested before the two hours end.
#[test]
fn a_tired_sleeper_stays_down_two_hours() {
    let slept = (0..40)
        .find_map(|n| {
            let mut w = sleeper_after(20 * 360_000, true, n * 600);
            let start = w.elapsed_moves();
            let report = finish(&mut w, "forage_poppy", "");
            let asleep = report.said.iter().any(|s| s.en == "You fall asleep…");
            asleep.then(|| w.elapsed_moves() - start)
        })
        .expect("one time in three");
    assert_eq!(slept, 720_000 + 50);
}

/// What: a survivor who dies in the sleep of the poppy stays dead. Why: the
/// 50 moves after the sleep must not fail, or the engine takes the whole
/// picking back. How: put a killer beside the sleeper and try at many times,
/// until the blow that wakes them hits a deadly place.
#[test]
fn a_sleeper_can_die_under_the_poppy() {
    let killer = ZombieStats {
        hp: 100,
        speed: 100,
        vision_night: 40,
        melee_dice: 250,
        melee_dice_sides: 250,
        attack_cost: 100,
    };
    let died = (0..200).any(|n| {
        let mut w = sleeper(true, n * 600);
        w.spawn_zombie(Point { x: 0, y: 1 }, killer).unwrap();
        let report = w.start_work("forage_poppy", order(""), u32::MAX);
        let report = report.expect("death is no error");
        let asleep = report.said.iter().any(|s| s.en == "You fall asleep…");
        if asleep && w.hp() == 0 {
            assert!(held(&w, "poppy_bud") > 0);
            assert!(w.map().at(THERE).unwrap().furniture.is_none());
        }
        asleep && w.hp() == 0
    });
    assert!(died);
}

/// A tame saddled horse east of the survivor, and the plant west of them.
fn stable() -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["A..", "..."], "fill_ter": "t_floor", "terrain": { "A": "t_tree_apple" }
    }))
    .unwrap();
    let horse = Spawn::new(SpawnKind::Monster, "mon_horse", Point { x: 2, y: 0 }, 1);
    let generated = GeneratedMap {
        map: spec.build(data()).unwrap(),
        spawns: vec![horse],
    };
    let mut w = World::from_frontier(generated, 42, Point { x: 1, y: 0 }).unwrap();
    let survivor = Survivor::new(data());
    w.set_survivor(survivor).unwrap();
    let mut profile = CharacterProfile::valley(survivor, 0);
    profile.skills.insert("survival".into(), 1);
    w.enable_training(&profile).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_lifecycle(42).unwrap();
    let calendar = Calendar::new(28, 12, 14).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_settlement(calendar).unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_environment(calendar, 42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.enable_animal_mounts(175).unwrap();
    w.enable_animal_care().unwrap();
    for name in ["cattlefodder", "horse_tack"] {
        let id = w.place_single_by_id(Point { x: 2, y: 0 }, name).unwrap();
        assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    }
    w
}

/// What: a rider cannot work on a plant. Why: BN `game::examine` says "You
/// cannot do that while mounted." How: look at the line of an apple tree on
/// foot and from the back of a horse.
#[test]
fn a_rider_cannot_pick() {
    let mut w = stable();
    w.feed_animal(Direction::East).unwrap();
    w.toggle_animal_tack(Direction::East).unwrap();
    let tree = Point { x: 0, y: 0 };
    let line = |w: &World<'static>| {
        let offers = w.work_offers(Worker::Survivor, &Target::Square(tree));
        let offer = offers.into_iter().find(|o| o.job.id == "forage_pick");
        let offer = offer.expect("the line");
        offer.plan.map(|p| p.moves).map_err(|why| why.en)
    };
    assert_eq!(line(&w), Ok(1000));
    // The horse carries the survivor to its own square.
    w.mount_animal(Direction::East).unwrap();
    let beside = Point { x: 1, y: 0 };
    assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    assert_eq!(w.player(), beside);
    assert_eq!(line(&w), Err("You cannot do that while mounted.".into()));
}
