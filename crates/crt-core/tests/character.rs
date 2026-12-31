use std::path::Path;
use std::sync::OnceLock;

use crt_core::{
    character::{Attributes, CharacterCatalog, CharacterOptions, CharacterProfile, Points},
    Action, Catalog, MapLibrary, MapSpec, Outcome, Point, Season, World,
};
use serde_json::json;

fn checkout() -> &'static (Catalog, CharacterCatalog) {
    static DATA: OnceLock<(Catalog, CharacterCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load_for_mission(&root).unwrap();
        let characters = data.character_catalog().unwrap();
        (data, characters)
    })
}

/// Only the tests of the start locations need the maps.
fn with_maps() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap()
    })
}

fn start(options: CharacterOptions) -> anyhow::Result<CharacterProfile> {
    let (data, characters) = checkout();
    characters.create(data, &options, 42)
}

fn options(scene: &str, job: &str) -> CharacterOptions {
    CharacterOptions {
        scenario: scene.to_owned(),
        profession: job.to_owned(),
        ..Default::default()
    }
}

/// Compare the entire BN profession and scenario table, including a legacy
/// ident, a single-skill object and an inherited scenario-only occupation.
#[test]
fn real_character_catalog_and_scenario_filters() {
    let (_, data) = checkout();
    assert_eq!(
        (
            data.professions.len(),
            data.scenarios.len(),
            data.traits.len(),
            data.skills.len()
        ),
        (274, 40, 765, 28)
    );
    assert_eq!(
        data.traits.values().filter(|t| t.starting_trait).count(),
        200
    );
    assert_eq!(data.professions["waste_ranger"].skills["fabrication"], 5);
    assert_eq!(data.professions["urban_samurai"].skills["melee"], 2);
    assert!(!data.permits("evacuee", "neighborhood_watch"));
    assert!(data.permits("missed", "neighborhood_watch"));
    assert!(data.permits("missed", "unemployed"));
    assert!(!data.permits("lakesurface", "unemployed"));
    assert!(data.permits("lakesurface", "fisher"));
    assert!(!data.permits("evacuee", "medic_pilot"));
    assert!(data.permits("last_flight", "medic_pilot"));
    assert_eq!(
        data.professions
            .keys()
            .filter(|job| data.permits("evacuee", job))
            .count(),
        199
    );
}

/// BN's stable cost sort keeps the first declared job when costs tie. Check
/// the default for restricted starts and the generic job's special priority.
#[test]
fn scenario_defaults_follow_bn_profession_order() {
    let (_, catalog) = checkout();
    assert_eq!(
        catalog.scenarios_in_order().count(),
        catalog.scenarios.len()
    );
    assert_eq!(
        catalog.professions_in_order().count(),
        catalog.professions.len()
    );
    for (scenario, expected) in [
        ("Mine_bottom", "security"),
        ("lab_cargo_staff_1", "security"),
        ("lab_staff", "security"),
        ("lakesurface", "lagoon_creature"),
        ("last_flight", "heli_pilot_scenario"),
        ("evacuee", "unemployed"),
    ] {
        let default = catalog
            .professions_in_order()
            .filter(|job| catalog.permits(scenario, &job.id))
            .min_by_key(|job| (job.id != "unemployed", job.points))
            .unwrap();
        assert_eq!(default.id, expected, "{scenario}");
    }
}

/// Pick a female survivor with two traits, then replay the same seed. Ensure
/// the original gendered list, explicit charges and bonus items all survive.
#[test]
fn deterministic_start_and_trait_gear() {
    let choices = CharacterOptions {
        female: true,
        traits: vec!["MYOPIC".into(), "ASTHMA".into()],
        ..Default::default()
    };
    let p = start(choices.clone()).unwrap();
    assert_eq!(p, start(choices).unwrap());
    assert_eq!(
        p,
        serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap()
    );
    assert_eq!(p.location, "sloc_shelter");
    assert_eq!(p.title, "Survivor");
    assert!(p.traits.contains("hair_long"));
    for id in [
        "bra",
        "panties",
        "glasses_eye",
        "inhaler",
        "water_clean",
        "smart_phone",
    ] {
        assert!(p.items.iter().any(|i| i.id == id), "{id}");
    }
    assert!(!p.items.iter().any(|i| i.id == "boxer_shorts"));
    assert_eq!(
        p.items.iter().find(|i| i.id == "lighter").unwrap().charges,
        Some(25)
    );
    assert_eq!(p.calendar().at(0).day, 16);
    let mut maid = options("evacuee", "maid");
    assert_eq!(start(maid.clone()).unwrap().title, "Butler");
    maid.female = true;
    assert_eq!(start(maid).unwrap().title, "Maid");
}

/// Named item groups can carry ammo, attachments and loaded magazines.
/// Check the parent item association and the explicit no-auto-equip flag.
#[test]
fn rifleman_retains_magazines_and_their_contents() {
    let p = start(options("evacuee", "soldier")).unwrap();
    assert!(p.traits.contains("PROF_MILITARY"));
    let gear = |id: &str| p.items.iter().find(|i| i.id == id).unwrap();
    let gun = gear("m4a1");
    assert_eq!(gun.ammo.as_deref(), Some("556"));
    assert_eq!(gun.charges, Some(30));
    assert_eq!(
        gun.contents
            .iter()
            .map(|i| i.id.as_str())
            .collect::<Vec<_>>(),
        ["shoulder_strap", "holo_sight"]
    );
    let vest = gear("ballistic_vest_esapi");
    assert_eq!(vest.contents.len(), 2);
    assert!(vest
        .contents
        .iter()
        .all(|m| m.id == "stanag30" && m.ammo.as_deref() == Some("556") && m.charges == Some(30)));
    assert_eq!(gear("knife_combat").container.as_deref(), Some("sheath"));
    assert!(gear("ear_plugs").flags.contains("no_auto_equip"));
    assert_eq!(gear("light_disposable_cell").charges, Some(300));
    assert_eq!(p.skills["rifle"], 4);
    assert_eq!(p.survivor(&checkout().0).melee, 2);
}

/// Professions can override skills without losing a parent's traits or kit.
/// The scenario independently controls the year and season of the start.
#[test]
fn inheritance_locks_age_and_calendar_follow_bn_data() {
    let p = start(options("last_flight", "medic_pilot")).unwrap();
    assert_eq!(p.skills["driving"], 7);
    assert_eq!(p.skills["firstaid"], 4);
    assert!(p.items.iter().any(|i| i.id == "stethoscope"));
    assert!(p.traits.contains("PROF_MED"));
    assert!((25..=33).contains(&p.age));
    let mut school = options("evacuee", "student");
    school.age = Some(19);
    assert!(start(school.clone()).is_err());
    school.age = Some(18);
    let school = start(school).unwrap();
    assert_eq!(school.known_books.len(), 5);
    assert!(school.known_books.contains("textbook_speech"));
    let advanced = start(options("summer_advanced_start", "unemployed")).unwrap();
    let t = advanced.calendar().at(0);
    assert_eq!((t.year, t.season, t.day), (2, Season::Summer, 1));
    let patient = start(options("patient", "unemployed")).unwrap();
    assert!(patient.traits.contains("FLIMSY2"));
}

/// Check exclusive traits, profession and scenario prohibitions and the
/// special permission to select a mutation only in a laboratory start.
#[test]
fn conflicts_and_dependencies_are_checked_before_sampling_gear() {
    for (scene, job, ids) in [
        ("evacuee", "student", vec!["CARRY_PERMIT"]),
        ("evacuee", "unemployed", vec!["MYOPIC", "HYPEROPIC"]),
        ("evacuee", "unemployed", vec!["FASTHEALER", "SLOWHEALER"]),
        ("evacuee", "unemployed", vec!["QUICK", "QUICK"]),
        ("evacuee", "unemployed", vec!["NIGHTVISION2"]),
        ("patient", "unemployed", vec!["TOUGH"]),
        ("patient", "unemployed", vec!["CARRY_PERMIT"]),
    ] {
        let mut c = options(scene, job);
        c.traits = ids.into_iter().map(str::to_owned).collect();
        assert!(start(c.clone()).is_err(), "{c:?}");
    }
    let mut c = options("lab_chal", "unemployed");
    c.traits = vec!["NIGHTVISION2".into(), "TAIL_SNAKE".into()];
    let p = start(c).unwrap();
    assert!(p.items.iter().any(|i| i.id == "loincloth"));
    assert!(!p.items.iter().any(|i| i.id == "boxer_shorts"));
}

/// BN charges one point to learn the first two levels and adds profession
/// skills afterwards. Unspent skill points alone cannot fund extra strength.
#[test]
fn points_and_purchased_skills_use_separate_pools() {
    let mut choices = options("evacuee", "firefighter");
    choices.skills.insert("melee".into(), 3);
    choices.stats.intelligence = 10;
    let p = start(choices.clone()).unwrap();
    assert_eq!(p.skills["melee"], 7);
    assert_eq!(
        p.points,
        Points {
            stats: 2,
            traits: 2,
            skills: 2
        }
    );
    choices.skills.insert("melee".into(), 1);
    assert!(start(choices).is_err());
    let mut over = CharacterOptions {
        stats: Attributes {
            strength: 15,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(start(over.clone()).is_err());
    over.freeform = true;
    assert_eq!(start(over).unwrap().points.stats, -2);
}

/// Profession bonuses count toward the trained maximum. Buy the last
/// possible rank, then reject further spending, including a forged first
/// purchase on an athlete's already maxed swimming skill.
#[test]
fn scenario_skills_match_training_and_refuse_wasted_points() {
    let mut build = options("evacuee", "blackbelt");
    build.freeform = true;
    build.map_start = true;
    let initial = start(build.clone()).unwrap();
    assert_eq!(initial.skills["unarmed"], 9);
    build.skills.insert("unarmed".into(), 2);
    let ready = start(build.clone()).unwrap();
    assert_eq!(initial.points.skills - ready.points.skills, 1);
    assert_eq!(ready.skills["unarmed"], 10);
    assert_eq!(
        crt_core::character::Training::new(&ready, 42).skills,
        ready.skills
    );
    build.skills.insert("unarmed".into(), 3);
    assert!(start(build.clone()).is_err());
    build.map_start = false;
    assert_eq!(start(build.clone()).unwrap().skills["unarmed"], 12);
    build.map_start = true;
    build.profession = "worlds_greatest".into();
    build.skills.clear();
    assert_eq!(start(build.clone()).unwrap().skills["swimming"], 10);
    build.skills.insert("swimming".into(), 2);
    assert!(start(build).is_err());
}

/// A draft may temporarily overspend. The final character must use the
/// selected pool rule and receive the same seeded outfit as the preview.
#[test]
fn drafts_balance_before_launch_and_single_pool_can_buy_extra_stats() {
    let (data, catalog) = checkout();
    let mut build = CharacterOptions {
        name: Some("서윤".into()),
        stats: Attributes {
            strength: 14,
            dexterity: 10,
            ..Default::default()
        },
        ..Default::default()
    };
    let preview = catalog.preview(data, &build, 42).unwrap();
    assert_eq!(
        preview.profile.points,
        Points {
            stats: -2,
            traits: -2,
            skills: 0
        }
    );
    assert!(preview.check_budget(false).is_err());
    assert!(start(build.clone())
        .unwrap_err()
        .to_string()
        .contains("insufficient character points"));
    build.single_pool = true;
    let ready = start(build.clone()).unwrap();
    assert_eq!(
        ready.points,
        Points {
            stats: 0,
            traits: 0,
            skills: 0
        }
    );
    assert_eq!(ready.items, preview.profile.items);
    assert_eq!(ready.traits, preview.profile.traits);
    build.freeform = true;
    assert!(start(build)
        .unwrap_err()
        .to_string()
        .contains("one point pool"));
}

/// Changing jobs should only drop incompatible choices. Keep the first
/// conflicting selection and prove a forged launch cannot bypass validation.
#[test]
fn preview_traits_follow_scenario_and_job_without_mutating_the_catalog() {
    let (data, catalog) = checkout();
    let mut build = options("evacuee", "unemployed");
    let initial = catalog.available_traits(data, &build);
    assert!(initial.contains(&"CARRY_PERMIT"));
    assert!(initial.contains(&"HYPEROPIC"));
    assert!(!initial.contains(&"NIGHTVISION2"));
    build.traits.push("MYOPIC".into());
    assert!(!catalog
        .available_traits(data, &build)
        .contains(&"HYPEROPIC"));
    build.profession = "student".into();
    build
        .traits
        .extend(["HYPEROPIC".into(), "CARRY_PERMIT".into(), "MYOPIC".into()]);
    assert!(start(build.clone()).is_err());
    catalog.retain_compatible_traits(data, &mut build);
    assert_eq!(build.traits, ["MYOPIC"]);
    assert!(start(build)
        .unwrap()
        .items
        .iter()
        .any(|i| i.id == "glasses_eye"));
    assert!(catalog
        .available_traits(data, &options("lab_chal", "unemployed"))
        .contains(&"NIGHTVISION2"));
}

/// Old saves omit browser-only choices. Round-trip the old shape unchanged
/// and check that the new fields survive when explicitly supplied.
#[test]
fn named_survivors_leave_old_creation_records_unchanged() {
    let legacy = json!({
        "scenario":"evacuee", "profession":"unemployed", "female":false,
        "age":null, "location":null, "traits":[], "skills":{}, "freeform":false,
        "stats":{"strength":8, "intelligence":8, "perception":8, "dexterity":8}
    });
    let mut build: CharacterOptions = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(build, CharacterOptions::default());
    assert_eq!(serde_json::to_value(&build).unwrap(), legacy);
    build.name = Some("하늘".repeat(16));
    build.map_start = true;
    build.single_pool = true;
    assert!(start(build.clone()).is_ok());
    assert_eq!(
        build,
        serde_json::from_value(serde_json::to_value(&build).unwrap()).unwrap()
    );
    for invalid in ["", "  ", " Kim", "Kim\nLee", &"박".repeat(33)] {
        build.name = Some(invalid.into());
        assert!(start(build.clone())
            .unwrap_err()
            .to_string()
            .contains("invalid survivor name"));
    }
}

/// Prove forward references and blacklists with a tiny data set. Reject
/// cyclic copies and loops in the outfit replacement rules without panics.
#[test]
fn custom_creation_data_rejects_cycles() {
    let mut rows = json!([
        {"type":"terrain","id":"t","name":"floor","symbol":".","move_cost":2},
        {"type":"GENERIC","id":"a"},{"type":"GENERIC","id":"b"},
        {"type":"scenario","id":"evacuee","name":"Start","points":0,"allowed_locs":["house"],"blacklist_professions":true,"professions":["other"]},
        {"type":"profession","id":"unemployed","copy-from":"other","name":"Child"},
        {"type":"profession","id":"other","name":"Parent","points":1,"items":{"both":["a"]}},
        {"type":"profession_item_substitutions","item":"a","sub":[{"new":[{"item":"b","ratio":2}]}]}
    ]);
    let parse = |rows: &serde_json::Value| CharacterCatalog::from_json(&rows.to_string());
    let data = Catalog::from_json(&rows.to_string()).unwrap();
    let catalog = parse(&rows).unwrap();
    assert!(!catalog.permits("evacuee", "other"));
    let p = catalog
        .create(&data, &CharacterOptions::default(), 0)
        .unwrap();
    assert_eq!((p.items[0].id.as_str(), p.items[0].count), ("b", 2));
    rows.as_array_mut()
        .unwrap()
        .push(json!({"type":"profession_item_substitutions","item":"b","sub":[{"new":["a"]}]}));
    assert!(parse(&rows)
        .unwrap()
        .create(&data, &CharacterOptions::default(), 0)
        .is_err());
    rows[5]["copy-from"] = json!("unemployed");
    assert!(parse(&rows).is_err());
}

/// Check every valid scenario and profession pair twice against the real item
/// catalog. Freeform mode isolates definitions from the point budget.
#[test]
#[ignore = "extended BN starting equipment sweep"]
fn every_permitted_profession_resolves_real_starting_items() {
    let (data, catalog) = checkout();
    let mut n = 0;
    for scene in catalog.scenarios.keys() {
        for job in catalog
            .professions
            .keys()
            .filter(|id| catalog.permits(scene, id))
        {
            for female in [false, true] {
                let c = CharacterOptions {
                    female,
                    freeform: true,
                    ..options(scene, job)
                };
                let p = catalog
                    .create(data, &c, 42)
                    .unwrap_or_else(|e| panic!("{scene} {job} {e:#}"));
                assert!(p.items.iter().all(|i| i.count > 0 && data.has_item(&i.id)));
                p.survivor(data).validate(data).unwrap();
                let mut w = fresh();
                let gear = w
                    .equip_profile(&p)
                    .unwrap_or_else(|e| panic!("{scene} {job} {e:#}"));
                assert_eq!(
                    w.instances().count(),
                    gear.worn.len()
                        + gear.carried.len()
                        + gear.ground.len()
                        + usize::from(gear.wielded.is_some())
                );
                assert!(gear
                    .ground
                    .iter()
                    .all(|&id| w.pickup_preview(id) != Outcome::NeedsContainer));
                assert!(w.load().volume_ml <= w.load().storage_ml);
                n += 1;
            }
        }
    }
    assert_eq!(n, 6_246);
}

fn fresh() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["........"],"fill_ter":"t_floor"})).unwrap();
    let mut world = World::new(spec.build(&checkout().0).unwrap(), Point { x: 0, y: 0 }).unwrap();
    world.set_manual_pickup(true);
    world
}

/// A new start, whose profile already has everything inside its holder.
fn packed() -> crt_core::character::ScenarioOutfit {
    crt_core::character::ScenarioOutfit {
        packed: true,
        ..Default::default()
    }
}

fn gear_id(w: &World<'_>, name: &str) -> u64 {
    w.instances()
        .find(|it| w.item_id(it.kind) == name)
        .expect("missing equipment")
        .id
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

/// Equip a real soldier and fire a round. Saving and reloading must preserve
/// the fitted magazine's number and the distinct spare magazines in the vest.
#[test]
fn issued_rifle_and_spares_have_independent_loads() {
    let p = start(options("evacuee", "soldier")).unwrap();
    let mut w = fresh();
    let loot = w.place_single_by_id(Point { x: 1, y: 0 }, "m4a1").unwrap();
    let kit = w.equip_profile(&p).unwrap();
    assert_eq!(w.survivor(), Some(p.survivor(&checkout().0)));
    assert_eq!(w.weapon_instance(), kit.wielded);
    assert_ne!(w.weapon_instance(), Some(loot));
    assert_eq!(w.worn_armor_ids().collect::<Vec<_>>(), kit.worn);
    assert!(kit.worn.contains(&gear_id(&w, "molle_pack")));
    assert!(!w.instance(gear_id(&w, "ear_plugs")).unwrap().equipped);
    assert_eq!(
        w.battery(gear_id(&w, "light_disposable_cell"))
            .unwrap()
            .charges,
        300
    );
    let gun = w.wielded_ranged().unwrap();
    assert_eq!(w.item_id(gun.weapon), "m4a1");
    assert_eq!((gun.rounds, gun.capacity), (30, 30));
    assert_eq!(kit.installed, [gun.magazine_id.unwrap()]);
    assert_eq!(w.item_id(gun.ammo.unwrap()), "556");
    let spare: Vec<_> = kit
        .carried
        .iter()
        .filter_map(|&id| w.magazine_load(id))
        .collect();
    assert_eq!(spare, [(gun.ammo.unwrap(), 30); 2]);
    assert_eq!(w.elapsed_moves(), 0);
    assert!(w.last_pickups().is_empty());
    let mut resumed = w.clone();
    assert_eq!(w.apply(Action::Shoot(Point { x: 5, y: 0 })), Outcome::Fired);
    assert_eq!(w.wielded_ranged().unwrap().rounds, 29);
    resumed
        .restore_snapshot(
            &serde_json::from_slice(&bytes(&w)).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(bytes(&resumed), bytes(&w));
    assert_eq!(resumed.apply(Action::Unload), Outcome::Unloaded);
    assert_eq!(
        resumed.magazine_load(kit.installed[0]),
        Some((gun.ammo.unwrap(), 29))
    );
}

/// BN fills the Police Sniper's M24 to five and issues one separate pack.
/// Check both holsters before drawing and the physical pack after restore.
#[test]
fn sniper_starts_with_a_loaded_rifle_and_one_spare_pack() {
    let profile = start(CharacterOptions {
        map_start: true,
        freeform: true,
        ..options("evacuee", "sniper_police")
    })
    .unwrap();
    let mut w = fresh();
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    w.equip_scenario_outfit(&profile, packed()).unwrap();
    let rounds = |holster| {
        let id = gear_id(&w, holster);
        w.quick_draws()
            .into_iter()
            .find(|d| d.holster == id)
            .unwrap()
            .rounds
    };
    assert_eq!(rounds("back_holster"), 5);
    assert_eq!(rounds("holster"), 12);
    let packs = w
        .instances()
        .filter(|it| w.item_id(it.kind) == "308")
        .collect::<Vec<_>>();
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].count, 1);
    assert_eq!(w.loose_rounds(packs[0].id), Some(20));
    assert_eq!(w.elapsed_moves(), 0);
    let mut resumed = w.clone();
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&resumed), bytes(&w));
}

/// BN puts a waist holster below a belted one. Reverse the profession's
/// requests too, so neither storage priority nor item ids can set the menu.
#[test]
fn sniper_holsters_follow_their_layers_after_restore() {
    let mut profile = start(CharacterOptions {
        map_start: true,
        freeform: true,
        ..options("evacuee", "sniper_police")
    })
    .unwrap();
    for _ in 0..2 {
        let mut w = fresh();
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        let issued = w.equip_scenario_outfit(&profile, packed()).unwrap();
        let hip = gear_id(&w, "holster");
        let back = gear_id(&w, "back_holster");
        let worn = |w: &World<'_>| {
            w.worn_armor_ids()
                .filter(|id| [hip, back].contains(id))
                .collect::<Vec<_>>()
        };
        assert_eq!(worn(&w), [hip, back]);
        assert_eq!(issued.worn, w.worn_armor_ids().collect::<Vec<_>>());
        let mut loaded = w.clone();
        loaded
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(worn(&loaded), [hip, back]);
        assert_eq!(loaded.quick_draws(), w.quick_draws());
        let draws = loaded.quick_draws();
        assert_eq!(
            draws
                .iter()
                .map(|d| (d.holster, d.rounds))
                .collect::<Vec<_>>(),
            [(hip, 12), (back, 5)]
        );
        profile.items.reverse();
    }
}

/// What: a harness with two pistols and a hip holster are both worn, each
/// once. Why: each gun names its holster, so the harness came up twice and
/// took the place of the holster. How: give a pirate the holster of the
/// Police Sniper, which lies under the harness.
#[test]
fn a_harness_with_two_guns_keeps_the_other_holster() {
    let of = |job| {
        let options = CharacterOptions {
            map_start: true,
            freeform: true,
            ..options("evacuee", job)
        };
        start(options).unwrap()
    };
    let mut profile = of("prof_pirate");
    let harness = profile.items.iter_mut();
    let harness = harness.filter(|item| item.id == "baldric_holster");
    let pistols = &mut harness.last().unwrap().contents;
    assert_eq!(pistols.len(), 1);
    pistols[0].count = 2;
    let mut other = of("sniper_police").items;
    other.retain(|item| item.id == "holster");
    profile.items.retain(|item| item.id == "baldric_holster");
    profile.items.extend(other);
    let mut w = fresh();
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let kit = w.equip_scenario_outfit(&profile, packed()).unwrap();
    assert_eq!(kit.holstered.len(), 3);
    let worn: Vec<_> = w.worn_armor_ids().collect();
    let [harness, hip] = ["baldric_holster", "holster"].map(|name| gear_id(&w, name));
    assert_eq!(worn, [hip, harness]);
}

/// A valley start uses a different placement path. Check the loose M24
/// and its ammunition without changing what the survivor wields.
#[test]
fn sniper_valley_issues_the_same_load_without_holstering() {
    let profile = start(options("evacuee", "sniper_police")).unwrap();
    let mut w = fresh();
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let kit = w.equip_profile(&profile).unwrap();
    let id = gear_id(&w, "M24");
    assert_eq!(w.ranged_weapon(id).unwrap().rounds, 5);
    assert_eq!(kit.capped_loads, [(id, 5)]);
    assert!(kit.holstered.is_empty());
    let packs = w
        .instances()
        .filter(|it| w.item_id(it.kind) == "308")
        .map(|it| w.loose_rounds(it.id).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(packs, [20]);
}

/// Vary just the rifle's requested ammunition. A short load stays short,
/// and an incompatible round cannot be made valid by limiting the count.
#[test]
fn sniper_only_limits_compatible_excess_rounds() {
    let mut profile = start(options("evacuee", "sniper_police")).unwrap();
    let mut rifle = profile
        .items
        .iter()
        .find(|i| i.id == "M24")
        .unwrap()
        .clone();
    rifle.container = None;
    for (ammo, count, loaded, loose) in [
        ("308", 0, 0, None),
        ("308", 3, 3, None),
        ("308", 5, 5, None),
        ("45_jhp", 20, 0, Some(20)),
        ("308", 20, 5, None),
        ("308", u32::from(u16::MAX), 5, None),
    ] {
        rifle.ammo = Some(ammo.into());
        rifle.charges = Some(count);
        profile.items = vec![rifle.clone()];
        let mut w = fresh();
        let kit = w.equip_scenario_profile(&profile).unwrap();
        let id = gear_id(&w, "M24");
        let gun = w.ranged_weapon(id).unwrap();
        assert_eq!(
            kit.capped_loads,
            if loaded == 5 && count > 5 {
                vec![(id, 5)]
            } else {
                vec![]
            }
        );
        assert_eq!((gun.rounds, gun.capacity), (loaded, 5), "{ammo} {count}");
        let packs = w
            .instances()
            .filter(|it| w.item_id(it.kind) == ammo)
            .filter_map(|it| w.loose_rounds(it.id))
            .collect::<Vec<_>>();
        assert_eq!(
            packs,
            loose.into_iter().collect::<Vec<_>>(),
            "{ammo} {count}"
        );
    }
}

/// Issue the default water in a real bottle, drink it and keep the original
/// empty vessel. The lighter's explicit charges must survive a checkpoint.
#[test]
fn starting_water_and_tool_charges_remain_usable() {
    let p = start(CharacterOptions::default()).unwrap();
    let mut w = fresh();
    let kit = w.equip_profile(&p).unwrap();
    w.enable_needs().unwrap();
    let bottle = gear_id(&w, "bottle_plastic");
    let water = w.contents(bottle).unwrap();
    assert_eq!(kit.liquids, [water.id]);
    assert_eq!(w.item_id(water.kind), "water_clean");
    assert_eq!(w.food(bottle).unwrap().portions, 1);
    let lighter = gear_id(&w, "lighter");
    assert_eq!(w.tool_charges(lighter), Some(25));
    let mut resumed = w.clone();
    assert!(matches!(
        w.apply(Action::Consume(bottle)),
        Outcome::Consumed(_)
    ));
    assert!(w.contents(bottle).is_none());
    assert!(w.instance(bottle).is_some());
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(resumed.tool_charges(lighter), Some(25));
    assert_eq!(bytes(&w), bytes(&resumed));
}

/// A late invalid id must leave every counter and the original health
/// settings unchanged. A second issue must not duplicate a valid outfit.
#[test]
fn starting_gear_is_atomic_and_inventory_limits_apply() {
    let mut p = start(CharacterOptions::default()).unwrap();
    let mut w = fresh();
    let snapshot = bytes(&w);
    let last = p.items.last_mut().unwrap();
    last.contents.push(crt_core::character::StartingItem {
        id: "invalid".into(),
        count: 1,
        ..Default::default()
    });
    assert!(w.equip_profile(&p).is_err());
    assert_eq!(bytes(&w), snapshot);
    let mut p = start(CharacterOptions::default()).unwrap();
    p.items.retain(|i| i.id == "pockknife" || i.id == "lighter");
    let kit = w.equip_profile(&p).unwrap();
    let lighter = gear_id(&w, "lighter");
    assert_eq!(kit.ground, [lighter]);
    assert_eq!(w.instance(lighter).unwrap().position, Some(w.player()));
    assert_eq!(w.pickup_preview(lighter), Outcome::NoStorage);
    let snapshot = bytes(&w);
    assert!(w.equip_profile(&p).is_err());
    assert_eq!(bytes(&w), snapshot);
    w.set_manual_pickup(false);
    assert!(matches!(
        w.apply(Action::Pickup(lighter)),
        Outcome::PickedUp(_)
    ));
    assert_eq!(w.instance(lighter).unwrap().position, None);
    assert_eq!(w.tool_charges(lighter), Some(25));
    assert!(w.equip_profile(&p).is_err());
}

/// Training a new skill costs focus. Crossing a threshold changes the
/// actual attack time, and restoring keeps the new level and exercise RNG.
#[test]
fn learning_changes_live_costs_and_rejects_unearned_levels() {
    let profile = start(CharacterOptions::default()).unwrap();
    let setup = || {
        let mut w = fresh();
        w.equip_profile(&profile).unwrap();
        w.enable_needs().unwrap();
        w.enable_training(&profile).unwrap();
        w
    };
    let mut w = setup();
    let cost = w.attack_cost();
    assert_eq!(w.practice("melee", 100, 10), 100);
    assert_eq!(w.survivor().unwrap().melee, 1);
    assert!(w.attack_cost() < cost);
    assert_eq!(w.training().unwrap().focus, 99);
    assert_eq!(w.practice("melee", 200, 0), 0);
    let checkpoint = w.snapshot().unwrap();
    let mut restored = setup();
    restored
        .restore_snapshot(&checkpoint, |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&restored), bytes(&w));
    for actor in [&mut w, &mut restored] {
        actor.adjust_morale(60);
        actor.advance_time(120_000).unwrap();
        actor.practice("firstaid", 30, 10);
    }
    assert!(w.training().unwrap().focus > 100);
    assert_eq!(bytes(&restored), bytes(&w));
    for (path, value) in [
        ("/training/focus", json!(401)),
        ("/training/experience", json!(99)),
        ("/training/skills/melee", json!(2)),
        ("/training/practice/melee", json!(400)),
        ("/training/stats/intelligence", json!(20)),
        ("/survivor/melee", json!(0)),
    ] {
        let mut invalid = serde_json::to_value(&checkpoint).unwrap();
        *invalid.pointer_mut(path).unwrap() = value;
        let invalid = serde_json::from_value(invalid).unwrap();
        assert!(
            setup()
                .restore_snapshot(&invalid, |_| unreachable!())
                .is_err(),
            "{path}"
        );
    }
}

/// Exercise both learning traits against an ordinary survivor. Check that
/// fatigue limits focus even at high morale, including each BN boundary.
#[test]
fn traits_intelligence_and_fatigue_affect_learning() {
    use crt_core::character::{equilibrium, Training};
    for (id, intelligence, expected) in [("FASTLEARNER", 12, 135), ("SLOWLEARNER", 6, 75)] {
        let profile = start(CharacterOptions {
            traits: vec![id.into()],
            stats: Attributes {
                intelligence,
                ..Attributes::default()
            },
            freeform: true,
            ..CharacterOptions::default()
        })
        .unwrap();
        let mut learning = Training::new(&profile, 42);
        assert_eq!(learning.effective_focus(), expected);
        assert_eq!(learning.gain("fabrication", 100, 10), u32::from(expected));
        assert_eq!(learning.level("fabrication"), u8::from(expected >= 100));
    }
    for (fatigue, target) in [(190, 250), (191, 80), (383, 60), (575, 40), (1000, 20)] {
        assert_eq!(equilibrium(350, fatigue), target);
    }
    assert_eq!(equilibrium(-200, 0), 1);
    assert_eq!(equilibrium(3150, 0), 400);
}

/// Resolve the actual BN start location records. Inheritance retains the
/// house pool and PREFIX requires a separator after the complete base.
#[test]
fn start_location_variants_resolve_supported_map_ids() {
    let (data, maps) = with_maps();
    let (_, characters) = checkout();
    let houses = characters.start_maps("sloc_house", data, maps);
    assert!(houses.contains(&"house_01".to_owned()));
    assert_eq!(
        houses,
        characters.start_maps("sloc_house_boarded", data, maps)
    );
    let sites = characters.start_maps("sloc_cemetery", data, maps);
    assert!(sites.contains(&"cemetery_4square_00".to_owned()));
    assert!(sites.contains(&"Cemetery_1b".to_owned()));
    assert!(!sites.contains(&"cemetery_small".to_owned()));
    assert!(characters
        .start_maps("sloc_hospital", data, maps)
        .is_empty());
}

/// Install every scenario site on several valley layouts. An unsupported
/// site must leave a playable route home and all four exits intact.
#[test]
#[ignore = "extended scenario start and travel sweep"]
fn all_scenario_locations_leave_a_route_out_of_the_valley() {
    use crt_core::{
        overmap::{Frontier, Overmap, RegionCoord, Site},
        Direction::*,
        Distance,
    };
    let (data, maps) = with_maps();
    let (_, characters) = checkout();
    let sites: Vec<_> = characters
        .start_locations()
        .map(|loc| (loc, characters.start_maps(loc, data, maps)))
        .collect();
    let supported = sites.iter().filter(|(_, ids)| !ids.is_empty()).count();
    eprintln!(
        "{} locations, {supported} with matching map ids",
        sites.len()
    );
    for seed in [0, 42, 12345, u64::MAX] {
        let valley = Overmap::new(seed);
        let home = valley.landmark(Site::Shelter).unwrap();
        let fresh = World::new(valley.generate(data).unwrap(), home).unwrap();
        let plan = Frontier::new(seed);
        let mut fallback = Vec::new();
        for (loc, ids) in &sites {
            let mut w = fresh.clone();
            let start = w.start_in_valley(&valley, maps, loc, ids).unwrap();
            if start.fallback {
                fallback.push(*loc);
            }
            assert_eq!(start.position, w.player());
            assert!(
                w.map()
                    .route(start.position, home, Distance::Circular)
                    .is_some(),
                "{loc} {seed}"
            );
            for dir in [North, East, South, West] {
                assert!(
                    plan.exit(RegionCoord::VALLEY, w.map(), dir).is_some(),
                    "{loc} {seed} {dir:?}"
                );
            }
            let mut restored = w.clone();
            restored
                .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
                .unwrap();
            assert_eq!(bytes(&restored), bytes(&w), "{loc} {seed}");
        }
        eprintln!("seed {seed}, {} alternate starts", fallback.len());
    }
}

/// BN only wields marked gear. Check an ordinary survivor and an armed
/// profession with both outfits, including the physical ids after loading.
#[test]
fn scenario_outfits_keep_unmarked_weapons_in_inventory() {
    for female in [false, true] {
        for (job, held) in [("unemployed", None), ("lumberjack", Some("ax"))] {
            let profile = start(CharacterOptions {
                map_start: true,
                female,
                ..options("evacuee", job)
            })
            .unwrap();
            let mut w = fresh();
            let kit = w.equip_scenario_profile(&profile).unwrap();
            assert_eq!(kit.wielded, held.map(|id| gear_id(&w, id)));
            assert_eq!(w.weapon_instance(), kit.wielded);
            if job == "unemployed" {
                assert!(kit.carried.contains(&gear_id(&w, "pockknife")));
                let underwear = if female { "panties" } else { "boxer_shorts" };
                assert!(kit.worn.contains(&gear_id(&w, underwear)));
            }
            let mut restored = w.clone();
            restored
                .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
                .unwrap();
            assert_eq!(bytes(&restored), bytes(&w));
        }
    }
}

/// A save rebuilds the start and compares its items. Dress the only
/// profession with a water gun and check that its water is still in vessels,
/// as in every save made before imports could fill such a gun.
#[test]
fn a_profession_keeps_its_water_beside_the_water_gun() {
    let profile = start(options("evacuee", "jdelinquent")).unwrap();
    for scenario in [false, true] {
        let mut w = fresh();
        if scenario {
            w.equip_scenario_profile(&profile).unwrap();
        } else {
            w.equip_profile(&profile).unwrap();
        }
        let gun = gear_id(&w, "super_soaker");
        assert_eq!(w.ranged_weapon(gun).unwrap().rounds, 0);
        let water: u16 = w
            .instances()
            .filter_map(|it| w.contents(it.id))
            .filter(|stack| w.item_id(stack.kind) == "water")
            .map(|stack| stack.charges)
            .sum();
        assert_eq!(water, 8);
    }
}

/// Give two identical holstered pistols, a loose one and an incompatible
/// package. Only the declared pairs move inside. Compare every gun and
/// magazine id with the old placement, including overflow on another floor.
#[test]
fn scenario_holsters_keep_only_their_own_guns() {
    use crt_core::character::{ScenarioOutfit, StartingItem};
    let mut profile = start(options("evacuee", "cop")).unwrap();
    let gun = profile
        .items
        .iter()
        .find(|i| i.id == "usp_45")
        .unwrap()
        .clone();
    profile.items = vec![
        StartingItem {
            container: None,
            charges: Some(5),
            ..gun.clone()
        },
        StartingItem {
            count: 2,
            ..gun.clone()
        },
        StartingItem {
            container: Some("sheath".into()),
            ..gun
        },
        StartingItem {
            id: "knife_combat".into(),
            count: 1,
            container: Some("sheath".into()),
            ..Default::default()
        },
    ];
    let mut w = fresh();
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let mut old = w.clone();
    let loose = old
        .equip_scenario_outfit(
            &profile,
            ScenarioOutfit {
                loose_guns: true,
                ..Default::default()
            },
        )
        .unwrap();
    let ids = |world: &World<'_>, name: &str| {
        world
            .instances()
            .filter(|it| world.item_id(it.kind) == name)
            .map(|it| it.id)
            .collect::<Vec<_>>()
    };
    let [spare, first, second, wrong] = ids(&old, "usp_45").try_into().unwrap();
    let [left, right] = ids(&old, "holster").try_into().unwrap();
    assert!(loose.holstered.is_empty());
    let issued = w
        .equip_scenario_outfit(
            &profile,
            ScenarioOutfit {
                transfer_overflow: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(issued.holstered, [(left, first), (right, second)]);
    assert_eq!(issued.installed, loose.installed);
    assert_eq!(issued.installed.len(), 4);
    assert_eq!(w.weapon_instance(), None);
    w.unpack_starting_gear(&issued.ground).unwrap();
    for (host, gun) in issued.holstered {
        assert_eq!(w.nested(host).map(|it| it.id).collect::<Vec<_>>(), [gun]);
        assert!(w.instance(gun).is_none());
        assert!(!issued.ground.contains(&gun));
    }
    assert_eq!(ids(&w, "usp_45"), [spare, wrong]);
    assert_eq!(ids(&w, "knife_combat"), ids(&old, "knife_combat"));
    assert_eq!(w.ranged_weapon(spare), old.ranged_weapon(spare));
    assert_eq!(w.ranged_weapon(wrong), old.ranged_weapon(wrong));
    let mut resumed = w.clone();
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&resumed), bytes(&w));
    resumed.draw_holstered(left, first).unwrap();
    assert_eq!(resumed.wielded_ranged(), old.ranged_weapon(first));
}

/// Mix identical spare magazines with one loose copy and an incompatible
/// holder. The pouch takes only its first two magazines and leaves the rest
/// in their original order, including a battery that also fits the pouch.
#[test]
fn scenario_pouches_keep_only_their_declared_spares_up_to_capacity() {
    use crt_core::character::{ScenarioOutfit, StartingItem};
    let mut profile = start(options("evacuee", "cop")).unwrap();
    let mut pouch = profile
        .items
        .iter()
        .find(|i| i.id == "legpouch_large")
        .unwrap()
        .clone();
    let spare = pouch.contents[0].clone();
    let cell = StartingItem {
        id: "light_disposable_cell".into(),
        count: 1,
        charges: Some(27),
        ..Default::default()
    };
    pouch.contents = vec![
        cell,
        StartingItem {
            count: 3,
            ..spare.clone()
        },
    ];
    profile.items = vec![
        spare.clone(),
        pouch,
        StartingItem {
            id: "sheath".into(),
            count: 1,
            contents: vec![spare],
            ..Default::default()
        },
    ];
    let mut w = fresh();
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let mut old = w.clone();
    let mags = |world: &World<'_>| {
        let mut ids = world
            .instances()
            .filter(|it| world.item_id(it.kind) == "usp45mag")
            .map(|it| it.id)
            .collect::<Vec<_>>();
        ids.sort_unstable();
        ids
    };
    old.equip_scenario_outfit(
        &profile,
        ScenarioOutfit {
            loose_magazines: true,
            ..Default::default()
        },
    )
    .unwrap();
    let [loose, first, second, extra, wrong] = mags(&old).try_into().unwrap();
    let host = gear_id(&old, "legpouch_large");
    let battery = gear_id(&old, "light_disposable_cell");
    assert!(old.can_holster(host, battery));
    let kit = w
        .equip_scenario_outfit(
            &profile,
            ScenarioOutfit {
                transfer_overflow: true,
                ..Default::default()
            },
        )
        .unwrap();
    w.unpack_starting_gear(&kit.ground).unwrap();
    assert_eq!(kit.pouched, [(host, first), (host, second)]);
    assert_eq!(mags(&w), [loose, extra, wrong]);
    assert_eq!(w.battery(battery).unwrap().charges, 27);
    assert_eq!(
        w.nested(host).map(|it| it.id).collect::<Vec<_>>(),
        [first, second]
    );
    for id in [loose, first, second, extra, wrong] {
        assert_eq!(w.magazine_load(id), old.magazine_load(id));
    }
}

/// Give two identical flashlights, a loose spare and two incompatible
/// pairs. Compare physical ids with the loose outfit and remove one cell
/// after restoring the snapshot to check its partial charge.
#[test]
fn scenario_devices_keep_only_their_own_compatible_cells() {
    use crt_core::character::{ScenarioOutfit, StartingItem};
    let mut profile = start(options("evacuee", "cop")).unwrap();
    let cell = StartingItem {
        id: "light_disposable_cell".into(),
        count: 1,
        charges: Some(51),
        ..Default::default()
    };
    profile.items = vec![
        cell.clone(),
        StartingItem {
            count: 2,
            container: Some("flashlight".into()),
            ..cell.clone()
        },
        StartingItem {
            container: Some("camera_pro".into()),
            ..cell.clone()
        },
        StartingItem {
            id: "medium_battery_cell".into(),
            container: Some("flashlight".into()),
            ..cell
        },
    ];
    let mut w = fresh();
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let mut old = w.clone();
    let loose = old
        .equip_scenario_outfit(
            &profile,
            ScenarioOutfit {
                loose_cells: true,
                ..Default::default()
            },
        )
        .unwrap();
    let ids = |world: &World<'_>, name: &str| {
        let mut ids = world
            .instances()
            .filter(|it| world.item_id(it.kind) == name)
            .map(|it| it.id)
            .collect::<Vec<_>>();
        ids.sort_unstable();
        ids
    };
    assert!(loose.device_cells.is_empty());
    let [left, right, empty] = ids(&old, "flashlight").try_into().unwrap();
    let [spare, first, second, wrong] = ids(&old, "light_disposable_cell").try_into().unwrap();
    let kit = w.equip_scenario_profile(&profile).unwrap();
    assert_eq!(kit.device_cells, [(left, first), (right, second)]);
    assert_eq!(ids(&w, "light_disposable_cell"), [spare, wrong]);
    assert_eq!(
        gear_id(&w, "medium_battery_cell"),
        gear_id(&old, "medium_battery_cell")
    );
    assert!(!w.holds_items(empty));
    assert!(!w.holds_items(gear_id(&w, "camera_pro")));
    for (tool, cell) in kit.device_cells {
        assert_eq!(w.nested(tool).next().unwrap().id, cell);
        assert_eq!(w.battery(cell), old.battery(cell));
        assert!(!kit.ground.contains(&cell));
    }
    let mut resumed = w.clone();
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&resumed), bytes(&w));
    resumed.unload_tool_cell(left).unwrap();
    assert_eq!(resumed.battery(first).unwrap().charges, 51);
    assert!(resumed.instance(first).is_some());
    assert_eq!(resumed.nested(right).next().unwrap().id, second);
}

/// When several objects are marked, no_auto_equip wins and the first
/// eligible object stays in hand even if a stronger weapon follows it.
#[test]
fn scenario_wielding_honors_the_first_allowed_item() {
    let mut profile = start(CharacterOptions {
        map_start: true,
        ..Default::default()
    })
    .unwrap();
    profile.items = ["bat", "pockknife", "ax"]
        .into_iter()
        .map(|id| crt_core::character::StartingItem {
            id: id.into(),
            count: 1,
            flags: ["auto_wield".to_owned()].into(),
            ..Default::default()
        })
        .collect();
    profile.items[0].flags.insert("no_auto_equip".into());
    let mut w = fresh();
    let kit = w.equip_scenario_profile(&profile).unwrap();
    assert_eq!(kit.wielded, Some(gear_id(&w, "pockknife")));
    assert_eq!(kit.ground, [gear_id(&w, "bat"), gear_id(&w, "ax")]);
}

/// A loaded, unstrapped and unmarked rifle cannot fit without a pack. Take it
/// to the starting floor, drop it at the survivor's feet and reload its
/// magazine.
#[test]
fn scenario_overflow_keeps_the_loaded_rifle_on_the_starting_floor() {
    let mut profile = start(CharacterOptions {
        map_start: true,
        ..options("evacuee", "soldier")
    })
    .unwrap();
    profile.items.retain(|item| item.id == "m4a1");
    for item in &mut profile.items {
        item.contents.retain(|part| part.id != "shoulder_strap");
    }
    let mut w = fresh();
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let outfit = crt_core::character::ScenarioOutfit {
        packed: true,
        transfer_overflow: true,
        ..Default::default()
    };
    let overflow = w.equip_scenario_outfit(&profile, outfit).unwrap().ground;
    w.prepare_gun_mods().unwrap();
    let rifle = gear_id(&w, "m4a1");
    assert!(overflow.contains(&rifle));
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.instance(rifle).unwrap().position, None);
    w.unpack_starting_gear(&overflow).unwrap();
    assert_eq!(w.instance(rifle).unwrap().position, Some(w.player()));
    assert_eq!(w.ranged_weapon(rifle).unwrap().rounds, 30);
    let mut restored = w.clone();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&restored), bytes(&w));
}

/// The shower survivor starts with soap in hand. Give them a bag and a
/// second bar to test stowing, wielding and rejection of a swapped save id.
#[test]
fn scenario_held_tool_permission_belongs_to_the_issued_copy() {
    let mut profile = start(CharacterOptions {
        map_start: true,
        ..options("evacuee", "svictim")
    })
    .unwrap();
    for id in ["mbag", "soap"] {
        profile.items.push(crt_core::character::StartingItem {
            id: id.into(),
            count: 1,
            ..Default::default()
        });
    }
    let mut w = fresh();
    let kit = w.equip_scenario_profile(&profile).unwrap();
    let issued = kit.wielded.unwrap();
    let soap = w.instance(issued).unwrap().kind;
    assert_eq!(w.item_id(soap), "soap");
    let spare = w
        .instances()
        .find(|it| it.id != issued && it.kind == soap)
        .unwrap()
        .id;
    assert!(kit.carried.contains(&spare));
    assert_eq!(w.gear_change(spare), Outcome::Blocked);
    assert_eq!(
        w.apply(Action::ToggleInstance(issued)),
        Outcome::Stowed(soap)
    );
    assert_eq!(
        w.apply(Action::ToggleInstance(issued)),
        Outcome::Wielded(soap)
    );
    let mut restored = fresh();
    restored.equip_scenario_profile(&profile).unwrap();
    let mut forged = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    forged["inventory"]["weapon"] = json!(spare);
    let error = restored
        .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
        .unwrap_err();
    assert!(format!("{error:#}").contains("invalid wielded weapon"));
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&restored), bytes(&w));
}

/// Exercise both outfits of every selectable profession with the web
/// combat rules. Check BN's outer item, all overflow and the saved loadout.
#[test]
#[ignore = "extended BN scenario equipment sweep"]
fn all_scenario_outfits_match_bn_and_reload() {
    let (data, catalog) = checkout();
    let mut cases = 0;
    for job in catalog.professions_in_order() {
        let Some(scene) = catalog
            .scenarios_in_order()
            .find(|s| catalog.permits(&s.id, &job.id))
        else {
            continue;
        };
        for female in [false, true] {
            let profile = start(CharacterOptions {
                map_start: true,
                freeform: true,
                female,
                ..options(&scene.id, &job.id)
            })
            .unwrap();
            let mut w = fresh();
            w.enable_wave(crt_core::Wave::CURRENT).unwrap();
            w.set_survivor(profile.survivor(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_ranged().unwrap();
            w.enable_monster_tactics().unwrap();
            w.enable_advanced_tactics().unwrap();
            w.enable_combat_effects().unwrap();
            w.enable_weapon_attacks().unwrap();
            w.enable_environment(profile.calendar(), 42).unwrap();
            w.enable_thermoregulation().unwrap();
            w.enable_senses(profile.calendar()).unwrap();
            // As in a new game, the gun rules come before the outfit.
            w.enable_repair_outcomes(42).unwrap();
            w.enable_tailoring_adjustments().unwrap();
            w.enable_garment_sizing().unwrap();
            w.prepare_gun_mods().unwrap();
            w.prepare_advanced_gun_mods().unwrap();
            w.prepare_burst_fire().unwrap();
            w.prepare_gun_reliability().unwrap();
            w.prepare_gun_maintenance().unwrap();
            w.prepare_gun_wear().unwrap();
            let kit = w.equip_scenario_outfit(&profile, packed()).unwrap();
            let expected = profile
                .items
                .iter()
                .find(|i| i.flags.contains("auto_wield") && !i.flags.contains("no_auto_equip"))
                .map(|i| i.container.as_deref().unwrap_or(&i.id));
            assert_eq!(
                w.weapon().map(|i| w.item_id(i)),
                expected,
                "{} {female}",
                job.id
            );
            assert_eq!(w.weapon_instance(), kit.wielded);
            assert_eq!(
                w.instances().count(),
                kit.worn.len()
                    + kit.carried.len()
                    + kit.ground.len()
                    + usize::from(kit.wielded.is_some())
            );
            assert!(kit
                .ground
                .iter()
                .all(|&id| w.instance(id).unwrap().position == Some(w.player())));
            assert!(w.load().volume_ml <= w.load().storage_ml);
            let mut restored = w.clone();
            restored
                .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
                .unwrap_or_else(|e| panic!("{} {female}: {e:#}", job.id));
            assert_eq!(bytes(&restored), bytes(&w));
            cases += 1;
        }
    }
    assert_eq!(cases, 544);
}

/// Checks: `SCENARIO_BLACKLIST` whitelist and blacklist records restrict
/// `Scenario::selectable` and reject excluded starts in `preview`. Why: mods
/// like `innawoods` rely on `subtype: "whitelist"` (`["wilderness"]`) and
/// `No_Feral_Humans` relies on `subtype: "blacklist"` per BN
/// `src/scenario.cpp:255-306`. How: verify synthetic combinations (overlap,
/// empty whitelist, unknown id, invalid subtype) and the shipped `innawoods` +
/// `No_Feral_Humans` mods.
#[test]
fn scenario_blacklist_filters_whitelist_and_blacklist() {
    let base = json!([
        {"type":"start_location","id":"sloc_test","name":"Test","terrain":["field"]},
        {"type":"profession","id":"p_test","name":"Test","description":"","points":0},
        {"type":"scenario","id":"s_a","name":"A","description":"","points":0,"allowed_locs":["sloc_test"]},
        {"type":"scenario","id":"s_b","name":"B","description":"","points":0,"allowed_locs":["sloc_test"]},
        {"type":"scenario","id":"s_c","name":"C","description":"","points":0,"allowed_locs":["sloc_test"]},
    ]);
    let with_rows = |extra: serde_json::Value| {
        let mut rows = base.as_array().unwrap().clone();
        rows.extend(extra.as_array().unwrap().clone());
        CharacterCatalog::from_json(&json!(rows).to_string())
    };
    let cat = &checkout().0;

    // Whitelist narrows to {s_a, s_b}; blacklist removes s_b; unknown id is ignored.
    let filtered = with_rows(json!([
        {"type":"SCENARIO_BLACKLIST","subtype":"whitelist","scenarios":["s_a","s_b","s_missing"]},
        {"type":"SCENARIO_BLACKLIST","subtype":"blacklist","scenarios":["s_b","s_missing"]},
    ]))
    .unwrap();
    assert!(filtered.scenarios["s_a"].selectable(cat));
    assert!(!filtered.scenarios["s_b"].selectable(cat));
    assert!(!filtered.scenarios["s_c"].selectable(cat));

    // An empty whitelist leaves every scenario eligible except blacklisted ones.
    let only_black = with_rows(json!([
        {"type":"SCENARIO_BLACKLIST","subtype":"whitelist","scenarios":[]},
        {"type":"SCENARIO_BLACKLIST","subtype":"blacklist","scenarios":["s_c"]},
    ]))
    .unwrap();
    assert!(only_black.scenarios["s_a"].selectable(cat));
    assert!(only_black.scenarios["s_b"].selectable(cat));
    assert!(!only_black.scenarios["s_c"].selectable(cat));

    // Invalid subtype fails loading as in BN.
    assert!(with_rows(json!([
        {"type":"SCENARIO_BLACKLIST","subtype":"bogus","scenarios":["s_a"]},
    ]))
    .is_err());

    // Shipped innawoods + No_Feral_Humans keeps only wilderness selectable.
    let mods_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
    let data = crt_core::mods::ModIndex::discover(&mods_root)
        .unwrap()
        .resolve_existing(&["innawoods", "No_Ferals"])
        .unwrap()
        .load_for_mission()
        .unwrap();
    let chars = data.character_catalog().unwrap();
    assert!(chars.scenarios["wilderness"].selectable(&data));
    assert!(!chars.scenarios["evacuee"].selectable(&data));
    assert!(!chars.scenarios["assassination"].selectable(&data));
    assert!(!chars.scenarios["player_feral"].selectable(&data));
    let mut evac = options("evacuee", "unemployed");
    evac.map_start = true;
    let err = chars
        .preview(&data, &evac, 42)
        .err()
        .expect("evacuee must be rejected");
    assert!(
        format!("{err:#}").contains("unavailable scenario evacuee"),
        "{err:#}"
    );
}
