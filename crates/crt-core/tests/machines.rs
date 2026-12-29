//! Nanofabricator, forge, cloning vat, genome workstation and egg sacks, as a
//! client uses them, with the real data.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    work::{Offer, Target},
    Calendar, Catalog, GenomeScan, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};

const HOME: Point = Point { x: 1, y: 1 };
const EAST: Point = Point { x: 2, y: 1 };
const BEYOND: Point = Point { x: 3, y: 1 };
/// A free square next to the survivor.
const NORTH: Point = Point { x: 1, y: 0 };
/// A day of BN moves.
const DAY: u32 = 86_400 * 100;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        Catalog::load(&root.join("json")).unwrap()
    })
}

/// A room with the survivor next to `east`, then `beyond`.
fn room_in(wave: Wave, east: Value, beyond: Value) -> World<'static> {
    let mut terrain = serde_json::Map::new();
    let mut furniture = serde_json::Map::new();
    for (key, row) in [("1", east), ("2", beyond)] {
        if let Some(id) = row["ter"].as_str() {
            terrain.insert(key.into(), id.into());
        }
        if let Some(id) = row["furn"].as_str() {
            furniture.insert(key.into(), id.into());
        }
    }
    let map: MapSpec = serde_json::from_value(json!({
        "rows": ["......", "..12..", "......"],
        "fill_ter": "t_floor",
        "terrain": terrain,
        "furniture": furniture,
    }))
    .unwrap();
    let mut world = World::new(map.build(data()).unwrap(), HOME).unwrap();
    world.enable_wave(wave).unwrap();
    world.set_survivor(Survivor::new(data())).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world
}

fn room(east: Value, beyond: Value) -> World<'static> {
    room_in(Wave::CURRENT, east, beyond)
}

fn saved(world: &World<'_>) -> Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}

/// Save as text and restore into the same fresh room.
fn reload(world: &World<'_>, fresh: World<'static>) -> World<'static> {
    let text = serde_json::to_string(&world.snapshot().unwrap()).unwrap();
    let mut copy = fresh;
    copy.restore_snapshot(&serde_json::from_str(&text).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&copy), saved(world));
    copy
}

fn offers(world: &World<'_>, job: &str) -> Vec<Offer> {
    let all = world.nearby_offers();
    all.into_iter().filter(|o| o.job.id == job).collect()
}

fn run(world: &mut World<'_>, offer: Offer) {
    let job = offer.job.id;
    world.start_work(job, offer.order, 50_000).unwrap();
}

fn pick(world: &World<'_>, job: &str, prefix: &str) -> Offer {
    offers(world, job)
        .into_iter()
        .find(|o| o.order.pick.starts_with(prefix))
        .unwrap_or_else(|| panic!("no {job} {prefix}"))
}

fn ids(world: &World<'_>, name: &str) -> Vec<u64> {
    world
        .instances()
        .filter(|it| world.item_id(it.kind) == name)
        .map(|it| it.id)
        .collect()
}

/// Items of this type on this square.
fn lying(world: &World<'_>, name: &str, at: Point) -> usize {
    let here = world.instances().filter(|it| it.position == Some(at));
    here.filter(|it| world.item_id(it.kind) == name).count()
}

/// All units of this type, wherever they are.
fn charges(world: &World<'_>, name: &str) -> u32 {
    ids(world, name)
        .into_iter()
        .map(|id| u32::from(world.pack_charges(id).unwrap_or(1)))
        .sum()
}

fn give(world: &mut World<'_>, name: &str, vars: &[(&str, &str)]) -> u64 {
    let kind = data().item_kind(name).unwrap();
    let id = world.give_starting_item(kind).unwrap();
    if !vars.is_empty() {
        world
            .update_item_state(id, |state| {
                for (key, value) in vars {
                    state.vars.insert((*key).into(), (*value).into());
                }
            })
            .unwrap();
    }
    id
}

/// DNA is a liquid: the workstation and this helper leave it on the floor.
/// The pack here has 10 units.
fn pour_dna(world: &mut World<'_>, species: &str) {
    let id = world.place_single_by_id(NORTH, "dna").unwrap();
    assert_eq!(world.pack_charges(id), Some(10));
    let species = species.to_owned();
    world
        .update_item_state(id, |state| {
            state.vars.insert("specimen_sample".into(), species);
        })
        .unwrap();
}

fn furn(world: &World<'_>, at: Point) -> String {
    world.map().at(at).unwrap().furniture.unwrap().id.clone()
}

fn fabricator() -> World<'static> {
    room(
        json!({"ter": "t_nanofab"}),
        json!({"ter": "t_nanofab_body"}),
    )
}

/// What: the fabricator makes the item of the template on its body and takes
/// 5 nanomaterial for each 250 ml (BN `iexamine::nanofab`). Why: its one job.
/// The portable unit is furniture and is its own body. How: with both kinds, a
/// template that names a scalpel, a pack of 50 canisters, one order.
#[test]
fn the_fabricator_prints_the_item_of_its_template() {
    let portable = || room(json!({"furn": "f_nanofab_portable"}), json!({}));
    let kinds: [(&dyn Fn() -> World<'static>, Point); 2] =
        [(&fabricator, BEYOND), (&portable, EAST)];
    for (fresh, spout) in kinds {
        let mut world = fresh();
        give(
            &mut world,
            "standard_template_construct",
            &[("NANOFAB_ITEM_ID", "scalpel")],
        );
        assert!(offers(&world, "nanofab")[0].plan.is_err());
        world.place_item_by_id(NORTH, "nanomaterial", 1).unwrap();
        let offer = pick(&world, "nanofab", "");
        run(&mut world, offer);
        assert_eq!(lying(&world, "scalpel", spout), 1);
        assert_eq!(charges(&world, "nanomaterial"), 45);
        reload(&world, fresh());
    }
}

/// What: a template that CRT spawned has no variables and still offers the
/// recipes of one `nanofab_template_` group, the same ones every time. Why:
/// BN draws the group when the template is created. How: ask twice, and after
/// a reload.
#[test]
fn a_blank_template_keeps_one_group() {
    let mut world = fabricator();
    give(&mut world, "standard_template_construct", &[]);
    let picks = |w: &World<'_>| -> Vec<String> {
        let all = offers(w, "nanofab").into_iter();
        all.map(|o| o.order.pick).collect()
    };
    let first = picks(&world);
    assert!(first.len() > 1, "{first:?}");
    assert_eq!(picks(&reload(&world, fabricator())), first);
    assert_eq!(picks(&world), first);
}

/// What: the forge turns 1 sheet metal and 5 canisters into a superalloy
/// sheet on its body. Why: BN `iexamine::nanoforge`. How: one order.
#[test]
fn the_forge_makes_a_superalloy_sheet() {
    let make = || {
        room(
            json!({"ter": "t_nanoforge"}),
            json!({"ter": "t_nanoforge_body"}),
        )
    };
    let mut world = make();
    world.place_item_by_id(NORTH, "nanomaterial", 1).unwrap();
    world.place_item_by_id(NORTH, "sheet_metal", 1).unwrap();
    let offer = pick(&world, "nanoforge", "");
    run(&mut world, offer);
    assert_eq!(lying(&world, "alloy_sheet", BEYOND), 1);
    assert!(ids(&world, "sheet_metal").is_empty());
    assert_eq!(charges(&world, "nanomaterial"), 45);
}

/// A vat on the grid of a battery and a water wheel: an active vat eats
/// power and shuts down without it.
fn vat() -> World<'static> {
    powered(json!(["......", "..VBG.", "......"]))
}

fn powered(rows: Value) -> World<'static> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "furniture": {"V": "f_cloning_vat", "B": "f_battery", "G": "f_water_wheel_turbine"},
    }))
    .unwrap();
    let mut world = World::new(map.build(data()).unwrap(), HOME).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data())).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world
}

fn loaded_vat() -> World<'static> {
    load(vat())
}

fn load(mut world: World<'static>) -> World<'static> {
    give(&mut world, "embryo_empty", &[]);
    pour_dna(&mut world, "mon_chicken");
    let offer = pick(&world, "cloning_vat_start", "");
    run(&mut world, offer);
    assert_eq!(furn(&world, EAST), "f_cloning_vat_active");
    assert!(ids(&world, "embryo_empty").is_empty());
    assert_eq!(charges(&world, "dna"), 9);
    world
}

/// What: the vat takes the womb and the DNA, goes on after a reload, and ends
/// after 12 hours for each size step (a chicken is tiny: 12) with an embryo that holds
/// the species, or with a dirty womb and a part. Why: BN
/// `cloning_vat_activate` and `cloning_vat_finalize`. How: stop one move turn
/// before the end, reload, then wait.
#[test]
fn the_vat_grows_its_specimen_across_a_reload() {
    let mut world = loaded_vat();
    world.advance_time(DAY / 2 - 3_000).unwrap();
    assert_eq!(furn(&world, EAST), "f_cloning_vat_active");
    let mut world = reload(&world, vat());
    world.advance_time(6_000).unwrap();
    assert_eq!(furn(&world, EAST), "f_cloning_vat");
    let embryos = ids(&world, "embryo");
    if let [embryo] = embryos[..] {
        let vars = &world.item_state(embryo).unwrap().vars;
        assert_eq!(vars["place_monster_override"], "mon_chicken");
    } else {
        assert_eq!(lying(&world, "embryo_empty", EAST), 1);
    }
    let offer = pick(&world, "cloning_vat_take", "");
    run(&mut world, offer);
    assert!(world.instances().all(|it| it.position != Some(EAST)));
    reload(&world, vat());
}

/// What: a vat without grid power shuts down and the specimen is lost. Why:
/// BN gives the active vat a `steady_consumer`. How: a vat with no grid,
/// then one hour.
#[test]
fn an_unpowered_vat_loses_its_specimen() {
    let mut world = load(powered(json!(["......", "..V...", "......"])));
    world.advance_time(360_000).unwrap();
    assert_eq!(furn(&world, EAST), "f_cloning_vat");
    assert!(ids(&world, "embryo").is_empty());
    reload(&world, powered(json!(["......", "..V...", "......"])));
}

/// What: a cancelled incubation leaves a dirty womb and a part, and the dirty
/// womb cannot start another one. Why: BN `cloning_vat_examine`. How: cancel,
/// take the remains, pour new DNA, ask again.
#[test]
fn a_cancelled_incubation_kills_the_specimen() {
    let mut world = loaded_vat();
    let offer = pick(&world, "cloning_vat_cancel", "");
    run(&mut world, offer);
    assert_eq!(furn(&world, EAST), "f_cloning_vat");
    let womb = ids(&world, "embryo_empty")[0];
    assert!(world
        .item_state(womb)
        .unwrap()
        .faults
        .contains("fault_bionic_nonsterile"));
    assert!(ids(&world, "embryo").is_empty());
    let offer = pick(&world, "cloning_vat_take", "");
    run(&mut world, offer);
    pour_dna(&mut world, "mon_chicken");
    assert!(world
        .nearby_offers()
        .iter()
        .filter(|o| o.job.id == "cloning_vat_start")
        .all(|o| o.plan.is_err()));
    reload(&world, vat());
}

fn sack(furn: &str) -> World<'static> {
    room(json!({ "furn": furn }), json!({}))
}

/// What: a harvested sack is left ruptured and gives 4 to 20 eggs, and half
/// the time spiders of its own species around it. Why: BN `egg_sack_generic`.
/// How: the three sacks at many moments until one of them had spiders.
#[test]
fn an_egg_sack_gives_eggs_and_sometimes_spiders() {
    for (furniture, species) in [
        ("f_egg_sackbw", "mon_spider_widow_giant_s"),
        ("f_egg_sackcs", "mon_spider_cellar_giant_s"),
        ("f_egg_sackws", "mon_spider_web_s"),
    ] {
        let mut spiders = false;
        for wait in 0..12 {
            let mut world = sack(furniture);
            world.advance_time(100 * wait + 100).unwrap();
            let offer = pick(&world, "egg_sack", "");
            run(&mut world, offer);
            assert_eq!(furn(&world, EAST), "f_egg_sacke");
            let eggs: u32 = world
                .instances()
                .filter(|it| world.item_id(it.kind) == "spider_egg")
                .map(|it| u32::from(it.count))
                .sum();
            assert!((4..=20).contains(&eggs), "{eggs}");
            for monster in world.zombies() {
                assert_eq!(monster.kind.id(), species);
                spiders = true;
            }
            assert!(offers(&world, "egg_sack").is_empty());
        }
        assert!(spiders, "{species}");
    }
}

/// Harvest each kind of egg sack until spiders appear. A campaign must
/// rebuild the whole brood from the empty room and reject forged births.
#[test]
fn spiderlings_survive_a_save() {
    for (furniture, species) in [
        ("f_egg_sackbw", "mon_spider_widow_giant_s"),
        ("f_egg_sackcs", "mon_spider_cellar_giant_s"),
        ("f_egg_sackws", "mon_spider_web_s"),
    ] {
        let mut fresh = sack(furniture);
        fresh.enable_lifecycle(42).unwrap();
        let world = (1..=12)
            .find_map(|wait| {
                let mut trial = fresh.clone();
                trial.advance_time(100 * wait).unwrap();
                let offer = pick(&trial, "egg_sack", "");
                run(&mut trial, offer);
                (!trial.monsters().is_empty()).then_some(trial)
            })
            .expect("a brood of spiderlings");
        assert!(world.monsters().iter().all(|m| m.kind.id() == species));
        let copy = reload(&world, fresh.clone());
        assert_eq!(copy.monsters(), world.monsters());
        let good = saved(&world);
        let births = &good["lifecycle"]["zones"][world.active_zone()]["births"];
        assert_eq!(births.as_array().unwrap().len(), world.monsters().len());
        for (key, value) in [
            ("kind", "mon_zombie"),
            ("side", "Friendly"),
            ("cause", "exhumed"),
            ("maker", "mon_spider_web"),
        ] {
            let mut edited = good.clone();
            edited["lifecycle"]["zones"][world.active_zone()]["births"][0][key] = json!(value);
            let snapshot = serde_json::from_value(edited).unwrap();
            let error = fresh
                .clone()
                .restore_snapshot(&snapshot, |_| unreachable!())
                .unwrap_err();
            assert_eq!(error.root_cause().to_string(), "impossible birth", "{key}");
        }
    }
}

fn workstation() -> World<'static> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows": ["..B...", "..E...", "..G..."],
        "fill_ter": "t_floor",
        "furniture": {"B": "f_battery", "E": "f_griddna_editor", "G": "f_water_wheel_turbine"},
    }))
    .unwrap();
    let mut world = World::new(map.build(data()).unwrap(), HOME).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data())).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    world
}

/// What: the grid workstation examines a complete sample, copies it to a USB
/// drive, makes DNA that the vat accepts, and researches until the species
/// mutates. An incomplete sample is not listed. Why: `dna_editor_iuse::use`
/// is where the DNA of the vat comes from. How: legacy drives with a zombie
/// sample of 3/3 scans and one of 1/3, then each menu line.
#[test]
fn the_workstation_reads_copies_mutates_and_produces() {
    let mut world = workstation();
    let sample = |progress| {
        [
            ("specimen_sample", "mon_zombie"),
            ("specimen_sample_progress", progress),
            ("specimen_name", "zombie"),
        ]
    };
    give(&mut world, "genome_drive", &sample("1"));
    let whole = give(&mut world, "genome_drive", &sample("3"));
    let drive = give(&mut world, "usb_drive", &[]);
    world.advance_time(210_000).unwrap();
    // Three lines and two copy targets (the USB drive and the other genome
    // drive) for the whole sample, none for the partial one.
    assert_eq!(offers(&world, "dna_editor").len(), 5);

    let power = world.grid().unwrap().stored_kj;
    let offer = pick(&world, "dna_editor", "examine/");
    run(&mut world, offer);
    assert_eq!(world.grid().unwrap().stored_kj, power);

    let offer = pick(&world, "dna_editor", &format!("copy/{whole}/{drive}"));
    run(&mut world, offer);
    assert_eq!(world.grid().unwrap().stored_kj, power - 5);
    let inside: Vec<_> = world.nested(drive).collect();
    assert_eq!(inside.len(), 1);
    assert_eq!(
        world.item_state(inside[0].id).unwrap().vars,
        world.item_state(whole).unwrap().vars
    );

    assert!(pick(&world, "dna_editor", "dna/").plan.is_err());
    world.place_item_by_id(NORTH, "biomaterial", 1).unwrap();
    let offer = pick(&world, "dna_editor", &format!("dna/{whole}"));
    run(&mut world, offer);
    let dna = ids(&world, "dna")[0];
    let vars = &world.item_state(dna).unwrap().vars;
    assert_eq!(vars["specimen_sample"], "mon_zombie");
    assert_eq!(charges(&world, "biomaterial"), 9);
    reload(&world, workstation());

    let species = |w: &World<'_>| w.item_state(whole).unwrap().vars["specimen_sample"].clone();
    for _ in 0..60 {
        world.place_item_by_id(NORTH, "biomaterial", 1).unwrap();
        world.place_item_by_id(NORTH, "mutagen", 1).unwrap();
        world.advance_time(100).unwrap();
        let offer = pick(&world, "dna_editor", &format!("research/{whole}"));
        run(&mut world, offer);
        if species(&world) != "mon_zombie" {
            break;
        }
    }
    assert_ne!(species(&world), "mon_zombie");
}

/// What: the genome sampler fills a drive that the workstation can read. Why:
/// it is the only source of samples, so without it the vat never had DNA. How:
/// stand in a corridor with a cow that cannot leave. Scan an empty square, scan
/// without a drive, then until the sampler succeeds. The same cow gives no
/// second sample, also after a reload, and a scan without charges is refused.
#[test]
fn the_sampler_takes_one_sample_from_each_creature() {
    let start = || {
        let map: MapSpec =
            serde_json::from_value(json!({"rows": ["..."], "fill_ter": "t_floor"})).unwrap();
        let mut world = World::new(map.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.seed_combat(3);
        world.set_survivor(Survivor::new(data())).unwrap();
        let noon = Calendar::new(0, 12, 14).unwrap();
        world.enable_senses(noon).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world
    };
    let (empty, cow) = (Point { x: 0, y: 0 }, Point { x: 2, y: 0 });
    let mut world = start();
    world.spawn_monster(cow, "mon_cow").unwrap();
    let flat = give(&mut world, "genome_sampler", &[]);
    assert!(world.sample_genome(flat, cow, None).is_err());
    let cells: Vec<_> = (0..8)
        .map(|_| {
            let id = give(&mut world, "light_plus_battery_cell", &[]);
            let full = world.battery(id).unwrap().capacity;
            world.set_initial_charge(id, full).unwrap();
            id
        })
        .collect();
    let charge = |world: &World<'_>| -> u32 {
        let level = |&id: &u64| world.battery(id).unwrap().charges;
        cells.iter().map(level).sum()
    };
    let scan = |world: &mut World<'_>, id, at| world.sample_genome(id, at, None).unwrap();
    assert_eq!(scan(&mut world, flat, empty), GenomeScan::NoCreature);
    assert_eq!(scan(&mut world, flat, cow), GenomeScan::NoStorage);
    assert_eq!(world.elapsed_moves(), 0);
    let drive = give(&mut world, "usb_drive", &[]);
    // BN asks which of several devices takes the first sample.
    let mut two = world.clone();
    let other = give(&mut two, "usb_drive", &[]);
    let choice = GenomeScan::ChooseDrive(vec![drive, other]);
    let before = two.elapsed_moves();
    assert_eq!(scan(&mut two, flat, cow), choice);
    assert_eq!(two.elapsed_moves(), before);
    assert!(two.sample_genome(flat, cow, Some(flat)).is_err());
    let chosen = two.sample_genome(flat, cow, Some(other)).unwrap();
    assert_ne!(chosen, choice);
    assert!(two.elapsed_moves() > before);

    let until = |world: &mut World<'_>, wanted: fn(&GenomeScan) -> bool| loop {
        let before = (charge(world), world.elapsed_moves());
        let result = scan(world, flat, cow);
        assert!(world.elapsed_moves() > before.1);
        let used = if result == GenomeScan::Known { 0 } else { 25 };
        assert_eq!(charge(world), before.0 - used);
        if wanted(&result) {
            break result;
        }
        assert_eq!(result, GenomeScan::Failed);
    };
    let stored = until(&mut world, |scan| matches!(scan, GenomeScan::Stored { .. }));
    let GenomeScan::Stored { species, held, .. } = stored else {
        unreachable!()
    };
    assert_eq!((species.as_str(), held), ("mon_cow", 1));
    let files: Vec<_> = world.nested(drive).collect();
    assert_eq!(files.len(), 1);
    let vars = &world.item_state(files[0].id).unwrap().vars;
    assert_eq!(vars["specimen_sample"], "mon_cow");
    assert_eq!(vars["specimen_sample_progress"], "1");
    // A save knows the monsters that its map began with.
    let mut fresh = start();
    fresh.spawn_monster(cow, "mon_cow").unwrap();
    let mut world = reload(&world, fresh);
    until(&mut world, |scan| *scan == GenomeScan::Known);
}

/// What: the carried workstation offers the same lines as the furniture and
/// needs its own charges. Why: BN gives the tool the `dna_editor` action.
/// How: a sample and an empty workstation in the pack.
#[test]
fn the_carried_workstation_needs_charges() {
    let mut world = vat();
    let tool = give(&mut world, "dna_editor", &[]);
    give(
        &mut world,
        "genome_drive",
        &[
            ("specimen_sample", "mon_chicken"),
            ("specimen_sample_progress", "2"),
        ],
    );
    let rows = world.work_offers(crt_core::work::Worker::Survivor, &Target::Item(tool));
    let rows: Vec<_> = rows.iter().filter(|o| o.job.id == "dna_editor").collect();
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|o| o.plan.is_err()));
}

/// What: a campaign of the rules before this package has none of these jobs,
/// and its save has no vat. Why: released saves replay unchanged. How: the
/// released wave next to every machine.
#[test]
fn an_older_campaign_has_no_machines() {
    for (east, beyond) in [
        (
            json!({"ter": "t_nanofab"}),
            json!({"ter": "t_nanofab_body"}),
        ),
        (json!({"furn": "f_cloning_vat"}), json!({})),
        (json!({"furn": "f_egg_sackws"}), json!({})),
    ] {
        let world = room_in(Wave::of_release("0.209.0").unwrap(), east, beyond);
        let jobs = ["nanofab", "cloning_vat_start", "egg_sack"];
        assert!(world
            .nearby_offers()
            .iter()
            .all(|o| !jobs.contains(&o.job.id)));
        assert!(!saved(&world).to_string().contains("cloning_vats"));
    }
}
