//! The charge timers, the shield and the switched on mutations of a BN save.
use super::*;
use crt_core::{BodyPower, MapSpec, World};

/// The catalog as the client loads it for an import: with the implant rules.
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let mut data = Catalog::load(&root).unwrap();
        data.enable_implant_rules();
        data
    })
}

fn fresh() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap()
}

fn module(id: &str, powered: bool, charge: i32) -> Value {
    json!({"id":id,"invlet":32,"powered":powered,"charge":charge,
        "ammo_loaded":"null","ammo_count":0,"bionic_tags":[]})
}

fn wired(modules: &[Value]) -> Value {
    let mut raw = fixture();
    let storage = module("bio_power_storage_mkII", false, 0);
    let mut all = vec![storage.clone(), storage];
    all.extend_from_slice(modules);
    raw["player"]["my_bionics"] = json!(all);
    raw["player"]["power_level"] = json!("200 kJ");
    raw
}

fn parse(raw: &Value) -> BnSave {
    BnSave::parse(&encoded(raw.clone()), data()).unwrap()
}

fn open(save: &BnSave) -> World<'static> {
    let mut w = fresh();
    w.import_bn_save(save).unwrap();
    w
}

/// An import with the mutation powers, as the client sets them up.
fn powered(save: &BnSave) -> World<'static> {
    let mut w = open(save);
    w.enable_environment(save.calendar(), 7).unwrap();
    w.enable_mutation_progression().unwrap();
    w.enable_mutation_powers().unwrap();
    w
}

fn resume(start: &World<'static>, w: &World<'_>) -> World<'static> {
    let mut copy = start.clone();
    copy.restore_snapshot(
        &serde_json::from_slice(&bytes(w)).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(bytes(&copy), bytes(w));
    copy
}

fn pass(w: &mut World<'_>, seconds: u32) {
    w.advance_time(seconds * 100).unwrap();
}

/// What: the scent mask keeps its switch and its timer. How: BN saved 3 free
/// turns of the 60, so power leaves in the 4th second and then in the 64th.
/// A save between the two payments resumes to the same bytes.
#[test]
fn a_device_timer_goes_on_where_bn_left_it() {
    let start = open(&parse(&wired(&[module("bio_scent_mask", true, 3)])));
    let mut w = start.clone();
    assert!(w.bionic_active("bio_scent_mask"));
    assert_eq!(w.implant_timer("bio_scent_mask"), Some(3));
    let full = w.bionic_power_j();
    pass(&mut w, 3);
    assert_eq!(
        (w.bionic_power_j(), w.implant_timer("bio_scent_mask")),
        (full, Some(0))
    );
    pass(&mut w, 1);
    assert_eq!(
        (w.bionic_power_j(), w.implant_timer("bio_scent_mask")),
        (full - 1000, Some(59))
    );
    pass(&mut w, 30);
    let mut copy = resume(&start, &w);
    pass(&mut copy, 29);
    assert_eq!(copy.bionic_power_j(), full - 1000);
    pass(&mut copy, 1);
    assert_eq!(copy.bionic_power_j(), full - 2000);
}

/// What: switching a device on again starts its charge time again, as in BN.
/// How: switch the imported scent mask off and on, then read the timer.
#[test]
fn a_switch_starts_the_charge_time_again() {
    let start = open(&parse(&wired(&[module("bio_scent_mask", true, 3)])));
    let mut w = start.clone();
    w.set_bionic("bio_scent_mask", false).unwrap();
    w.set_bionic("bio_scent_mask", true).unwrap();
    assert_eq!(w.implant_timer("bio_scent_mask"), Some(60));
    resume(&start, &w);
}

/// What: a device of one turn with a full timer takes nothing in the first
/// second. How: compare the power after one and two seconds with its cost.
#[test]
fn the_first_second_of_a_switched_on_device_is_free() {
    let mut w = open(&parse(&wired(&[module("bio_night_vision", true, 1)])));
    let full = w.bionic_power_j();
    let cost = u64::from(data().bionic("bio_night_vision").unwrap().upkeep_j);
    pass(&mut w, 1);
    assert_eq!(w.bionic_power_j(), full);
    pass(&mut w, 1);
    assert_eq!(w.bionic_power_j(), full - cost);
}

/// What: the shield of bio_ads and the sense, weapon and defense devices that
/// CRT supports are kept. How: import them and read the live state.
#[test]
fn supported_devices_and_the_shield_are_kept() {
    let mut shield = module("bio_ads", true, 4);
    shield["energy_stored"] = json!("40 kJ");
    let save = parse(&wired(&[
        shield,
        module("bio_ground_sonar", true, 0),
        module("bio_uncanny_dodge", true, 1),
        module("bio_laser", false, 0),
        module("bio_cqb", true, 1),
    ]));
    let w = open(&save);
    for id in [
        "bio_ads",
        "bio_ground_sonar",
        "bio_uncanny_dodge",
        "bio_cqb",
    ] {
        assert!(w.bionic_active(id), "{id}");
    }
    assert!(w.has_bionic("bio_laser"));
    assert_eq!(w.ads_stored_j(), 40_000);
    assert!(
        !save.warnings().iter().any(|s| s.contains("bionic")),
        "{:?}",
        save.warnings()
    );
    resume(&w, &w);
}

/// What: only a module without rules is left out, and the warning names it.
/// How: import an arm shotgun next to a supported module.
#[test]
fn an_unsupported_module_is_named() {
    let save = parse(&wired(&[
        module("bio_shotgun", false, 0),
        module("bio_night_vision", false, 0),
    ]));
    let named: Vec<_> = save
        .warnings()
        .iter()
        .filter(|s| s.contains("bionic"))
        .collect();
    assert_eq!(
        named,
        ["The bionic module bio_shotgun is not supported and was omitted."]
    );
    assert!(open(&save).has_bionic("bio_night_vision"));
}

/// What: with the mod Bionic Slots a body part takes only as many modules as it
/// has slots. A module that only these rules keep is then left out and named, and
/// the import still works. Without the mod all of them come along, as in BN.
/// How: import far more modules than the body has room for, with and without it.
#[test]
fn a_crowded_body_leaves_out_the_new_modules_by_name() {
    let ids = [
        "bio_ground_sonar",
        "bio_scent_mask",
        "bio_ads",
        "bio_uncanny_dodge",
        "bio_laser",
        "bio_railgun",
        "bio_chain_lightning",
        "bio_flashbang",
        "bio_shockwave",
        "bio_cqb",
        "bio_time_freeze",
        "bio_earplugs",
        "bio_ears",
        "bio_teleport",
        "bio_probability_travel",
        "bio_magnet",
    ];
    let raw = encoded(wired(&ids.map(|id| module(id, false, 0))));
    let text =
        |id| format!("The bionic module {id} does not fit into the body slots and was omitted.");
    let save = BnSave::parse(&raw, data()).unwrap();
    let w = open(&save);
    for id in ids {
        assert!(w.has_bionic(id), "{id}");
        assert!(!save.warnings().contains(&text(id)), "{id}");
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let mods = crt_core::mods::ModIndex::discover(&root.join("mods")).unwrap();
    let order = mods.resolve_existing(&["cbm_slots"]).unwrap();
    let mut data = order.load_with_maps().unwrap().0;
    data.enable_implant_rules();
    let save = BnSave::parse(&raw, &data).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.import_bn_save(&save).unwrap();
    let out: Vec<_> = ids.iter().filter(|id| !w.has_bionic(id)).collect();
    assert!(!out.is_empty());
    for id in out {
        assert!(save.warnings().contains(&text(id)), "{:?}", save.warnings());
    }
}

fn spinner(charge: u32) -> Value {
    let mut raw = fixture();
    let on = |charge: u32| json!({"key":32,"charge":charge,"powered":true,"show_sprite":true});
    raw["player"]["mutations"] = json!({
        "WEB_WEAVER":on(charge), "RUMINANT":on(0), "NAUSEA":on(0)
    });
    raw
}

/// What: a switched on mutation goes on and pays in the same turn as in BN.
/// How: BN saved 5 free turns of the web spinner, so the 6th second takes 8
/// thirst and the next payment is a full interval later. Save before it.
#[test]
fn a_mutation_pays_in_the_same_turn_as_in_bn() {
    let save = parse(&spinner(5));
    let start = powered(&save);
    let mut w = start.clone();
    assert!(w.mutation_powered("WEB_WEAVER"));
    assert!(w.body_power_on(BodyPower::Ruminant));
    assert_eq!(w.mutation_upkeep_in("WEB_WEAVER"), Some(600));
    assert!(save
        .warnings()
        .iter()
        .any(|s| s == "The active mutation Nausea cannot be continued and was switched off."));
    let thirst = w.needs().unwrap().thirst;
    pass(&mut w, 5);
    assert!(w.needs().unwrap().thirst <= thirst + 1);
    let mut copy = resume(&start, &w);
    pass(&mut copy, 1);
    assert!(copy.needs().unwrap().thirst >= thirst + 8);
    let interval = u64::from(
        data()
            .mutation("WEB_WEAVER")
            .unwrap()
            .power
            .as_ref()
            .unwrap()
            .cost
            .time,
    );
    assert_eq!(copy.mutation_upkeep_in("WEB_WEAVER"), Some(interval * 100));
    resume(&start, &copy);
}

/// What: a campaign from before these rules saves no new state and refuses
/// state that its rules never wrote. How: a 0.209.0 import as that release
/// wrote it, without the body record, next to one that keeps it.
#[test]
fn an_older_campaign_keeps_its_save_and_has_no_timers() {
    let raw = wired(&[module("bio_night_vision", true, 1)]);
    let mut value = serde_json::to_value(parse(&raw)).unwrap();
    older::rewind(&mut value, "0.209.0");
    let forged: BnSave = serde_json::from_value(value.clone()).unwrap();
    assert!(fresh().import_bn_save(&forged).is_err());
    value["progress"].as_object_mut().unwrap().remove("body");
    let old: BnSave = serde_json::from_value(value).unwrap();
    let start = open(&old);
    let mut w = start.clone();
    assert_eq!(w.implant_timer("bio_night_vision"), None);
    assert!(!String::from_utf8(bytes(&w))
        .unwrap()
        .contains("\"timers\":{\"bio_"));
    // The older rules take power from the first second on.
    let full = w.bionic_power_j();
    pass(&mut w, 1);
    assert!(w.bionic_power_j() < full);
    resume(&start, &w);
    assert_eq!(
        open(&parse(&raw)).implant_timer("bio_night_vision"),
        Some(1)
    );
}
