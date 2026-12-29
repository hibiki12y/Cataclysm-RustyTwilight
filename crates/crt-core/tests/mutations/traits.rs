//! Body, sense and diet fields of mutations, read apart from older rules.
use super::*;
use crt_core::{
    mods::ModIndex,
    BodyPart, BodySite,
    DamageType::{Acid, Bash, Bullet, Cut, Heat, Psi, Stab},
    MutationTraits,
};
use std::collections::{BTreeMap, BTreeSet};

/// One value for each kind of field that older releases did not read.
fn every_field() -> Value {
    json!({
        "armor":[{"parts":["TORSO","hand_l"],"cut":2}],
        "attacks":{"attack_text_u":"You gore %s","attack_text_npc":"%1$s gores %2$s","chance":20,
            "strength_damage":{"values":[{"damage_type":"stab","amount":1}]}},
        "encumbrance_always":[["torso",3],["hand_l",4]],
        "encumbrance_covered":[["foot_l",5]],
        "wet_protection":[{"part":"torso","ignored":2},{"part":"eyes","neutral":1}],
        "bodytemp_modifiers":[-10,20],
        "scent_intensity":300, "scent_mask":-100, "scent_type":"sc_flower",
        "vitamin_rates":[["vitC",-900],["iron",60]],
        "vitamins_absorb_multi":[["flesh",[["vitC",0]]]],
        "can_only_eat":["junk"], "can_only_heal_with":["bandages"], "can_heal_with":["salve"],
        "enchantments":["named"],
        "mut_enchantments":[{"special_vision":["INFRARED"]}],
        "flags":["ONE","TWO"],
        "ugliness":3, "visibility":2, "kcal_scale":0.5, "bodytemp_sleep":100,
        "scent_modifier":0.5, "crafting_speed_modifier":0.5,
        "craft_skill_bonus":[["tailor",-2],["cooking",1]]
    })
}

/// A small campaign with mutagen. `extra` adds fields to its two traits.
fn catalog(extra: Value) -> Catalog {
    let mut hide = json!({"type":"mutation","id":"hide","category":["FAST"],
        "movecost_modifier":0.9,"active":true,"cost":4,"time":100,"hunger":true,
        "lumination":[["head",8]]});
    let mut horns = json!({"type":"mutation","id":"horns","category":["FAST"],
        "prereqs":["hide"],"speed_modifier":1.1,"hearing_modifier":0.5});
    for row in [&mut hide, &mut horns] {
        for (key, value) in extra.as_object().unwrap() {
            row[key] = value.clone();
        }
    }
    Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        hide, horns,
        {"type":"COMESTIBLE","id":"mutagen","comestible_type":"DRINK","phase":"liquid","weight":"250 g",
         "volume":"250 ml","use_action":{"type":"mutagen","mutation_category":"FAST"}},
        {"type":"GENERIC","id":"bottle","weight":"5 g","volume":"500 ml",
         "container_data":{"contains":"500 ml","seals":true,"watertight":true}}
    ]).to_string()).unwrap()
}

fn campaign(data: &Catalog) -> World<'_> {
    let mut w = bare(data, false);
    w.enable_combat().unwrap();
    w.enable_mutations(&["hide"]).unwrap();
    w.enable_mutation_progression().unwrap();
    w.enable_mutation_powers().unwrap();
    w
}

/// The rule numbers were printed by CRT 0.208.0, before these fields were
/// read. A campaign from that release must keep them, with and without
/// armor, attacks and the other new fields in the data.
#[test]
fn older_rule_numbers_are_unchanged() {
    for extra in [json!({}), every_field(), json!({"attacks": 7})] {
        let data = catalog(extra);
        let mut w = bare(&data, false);
        w.enable_mutations(&["hide"]).unwrap();
        assert_eq!(save(&w)["mutations"]["rules"], 7702288667913097333_u64);
        assert_eq!(
            save(&campaign(&data))["mutations"]["rules"],
            2279688466833410_u64
        );
    }
}

/// Save between two doses of mutagen with data that lacks the new fields.
/// Data that has them must resume the save and give the same second dose.
#[test]
fn older_save_resumes_between_doses() {
    let (old, new) = (catalog(json!({})), catalog(every_field()));
    let mut w = campaign(&old);
    let m = bottle(&mut w, "bottle", "mutagen", 2);
    assert!(matches!(w.apply(Consume(m)), Outcome::Consumed(_)));
    assert!(w.has_mutation("horns"));
    let mut resumed = campaign(&new);
    resumed
        .restore_snapshot(
            &serde_json::from_value(save(&w)).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    let horns = resumed.mutations().find(|m| m.id == "horns").unwrap();
    assert_eq!(horns.traits.values.ugliness, 3);
    for who in [&mut w, &mut resumed] {
        assert!(matches!(who.apply(Consume(m)), Outcome::Consumed(_)));
        who.advance_time(1_000).unwrap();
    }
    assert_eq!(save(&w), save(&resumed));
}

/// Count each field in the shipped data, so that a record that is skipped
/// or read as empty shows up. Attacks may only name existing mutations.
#[test]
fn shipped_records_are_complete() {
    let d = real();
    d.check_mutation_traits().unwrap();
    let count = |has: fn(&MutationTraits) -> bool| d.mutations().filter(|m| has(&m.traits)).count();
    assert_eq!(count(|t| !t.armor.is_empty()), 38);
    assert_eq!(count(|t| !t.attacks.is_empty()), 27);
    assert_eq!(count(|t| !t.encumbrance_always.is_empty()), 19);
    assert_eq!(count(|t| !t.encumbrance_covered.is_empty()), 9);
    assert_eq!(count(|t| !t.wet_protection.is_empty()), 42);
    assert_eq!(count(|t| t.values.visibility != 0), 184);
    assert_eq!(count(|t| t.values.kcal_scale != 0.), 2);
    assert_eq!(count(|t| t.values.temperature_speed_modifier != 0.), 4);
    assert_eq!(count(|t| t.values.skill_rust_multiplier != 1.), 2);
    assert_eq!(count(|t| t.values.overmap_sight != 0.), 2);
    assert_eq!(count(|t| t.values.local_detail_sight != 0.), 1);
    assert_eq!(count(|t| t.bodytemp_modifiers != [0, 0]), 28);
    assert_eq!(count(|t| t.values.bodytemp_sleep != 0), 15);
    assert_eq!(count(|t| t.scent_intensity.is_some()), 3);
    assert_eq!(count(|t| t.scent_mask.is_some()), 2);
    assert_eq!(count(|t| t.scent_type.is_some()), 3);
    assert_eq!(count(|t| !t.vitamin_rates.is_empty()), 1);
    assert_eq!(count(|t| !t.vitamins_absorb_multi.is_empty()), 6);
    assert_eq!(count(|t| !t.special_vision.is_empty()), 4);
    assert_eq!(count(|t| t.values.crafting_speed_modifier != 1.), 2);
    assert_eq!(count(|t| !t.craft_skill_bonus.is_empty()), 3);
    // One record sets the default, so compare the records themselves.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let records = ["mutations/mutations.json", "obsoletion/mutations.json"]
        .into_iter()
        .flat_map(|file| {
            let text = std::fs::read_to_string(root.join(file)).unwrap();
            serde_json::from_str::<Vec<Value>>(&text).unwrap()
        });
    let mut ugly = 0;
    for row in records.filter(|r| r.get("ugliness").is_some()) {
        let m = d.mutation(row["id"].as_str().unwrap()).unwrap();
        assert_eq!(row["ugliness"], m.traits.values.ugliness, "{}", m.id);
        ugly += 1;
    }
    assert_eq!(ugly, 162);
    for attack in d.mutations().flat_map(|m| &m.traits.attacks) {
        for id in attack.required.iter().chain(&attack.blockers) {
            assert!(d.mutation(id).is_some(), "{id}");
        }
    }
}

/// Compare a few shipped mutations with the numbers in their records, one
/// for each way in which BN writes parts, damage groups and pairs.
#[test]
fn shipped_values() {
    let traits = |id: &str| &real().mutation(id).unwrap().traits;
    // `physical` fills cut, stab and bullet. `bash` has its own number.
    let fur = &traits("CHITIN_FUR2").armor;
    assert_eq!(fur.len(), 12);
    assert_eq!(
        fur[&BodySite::Mouth],
        BTreeMap::from([(Bash, 10.), (Cut, 7.), (Stab, 7.), (Bullet, 7.)])
    );
    let bark = &traits("BARK").armor[&BodySite::HandL];
    assert_eq!(
        *bark,
        BTreeMap::from([(Cut, 3.), (Stab, 3.), (Bullet, 3.), (Heat, 1.)])
    );
    assert_eq!(traits("THINSKIN").armor[&BodySite::Torso][&Bash], -2.);
    assert!(traits("SHELL2").armor.keys().eq([&BodySite::Torso]));

    let fangs = &traits("FANGS").attacks;
    assert_eq!(fangs.len(), 4);
    assert_eq!((fangs[0].chance, fangs[1].chance), (20, 18));
    assert_eq!(fangs[0].site, Some(BodySite::Mouth));
    assert!(fangs[0].blockers.contains("MUZZLE_RAT") && fangs[1].required.contains("MUZZLE"));
    let antlers = &traits("ANTLERS").attacks[0];
    assert_eq!((antlers.site, antlers.base[0].amount), (None, -10.));
    assert_eq!(
        (
            antlers.per_strength[0].kind,
            antlers.per_strength[0].armor_multiplier
        ),
        (Bash, 1.)
    );
    assert_eq!(traits("RABBIT_FEET").attacks[0].per_strength[0].amount, 1.5);
    assert_eq!(traits("INCISORS").attacks[0].base.len(), 2);
    assert!(traits("VINES3").attacks[0].hardcoded);

    assert_eq!(
        traits("ARACHNID_ARMS").encumbrance_always[&BodySite::ArmR],
        40
    );
    let wet = traits("SLIMY").wet_protection[&BodySite::LegL];
    assert_eq!((wet.ignored, wet.neutral, wet.good), (0, 7, 14));
    assert_eq!(traits("ROT2").bodytemp_modifiers, [-750, -750]);
    assert_eq!(traits("DOWN").bodytemp_modifiers, [250, 800]);
    assert_eq!(traits("EATHEALTH").values.kcal_scale, 0.3);
    assert_eq!(traits("SMELLY2").scent_intensity, Some(1200));
    let flowers = traits("FLOWERS");
    assert_eq!(flowers.scent_mask, Some(-200));
    assert_eq!(flowers.scent_type.as_deref(), Some("sc_flower"));
    assert_eq!(traits("CARNIVORE").vitamin_rates["vitC"], -1200);
    assert_eq!(traits("LACTOSE").vitamins_absorb_multi["milk"]["iron"], 0.);
    assert!(traits("LIZ_IR").special_vision.contains("INFRARED"));
    assert!(traits("ELECTRORECEPTORS")
        .special_vision
        .contains("ELECTROSENSE"));
    assert!(traits("CANNIBAL").flags.contains("CANNIBAL"));
    assert_eq!(traits("CHIMERAARMOR").values.crafting_speed_modifier, 0.5);
    assert_eq!(traits("PAWS").craft_skill_bonus["tailor"], -2);
    let large = &traits("PAWS_LARGE").craft_skill_bonus;
    assert_eq!(
        (large.len(), large["tailor"], large["cooking"]),
        (9, -4, -2)
    );
}

/// Resolve copies of copies, declared before their parents. Entries by body
/// part, vitamin and material merge, attacks add up, numbers scale, and a
/// record that only changes a flag keeps everything else.
#[test]
fn copies_combine_with_their_ancestors() {
    let mut base = every_field();
    base["type"] = json!("mutation");
    base["abstract"] = json!("base");
    let data = Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":"."},
        {"type":"mutation","id":"last","copy-from":"middle","extend":{"flags":["ADDED"]},"delete":{"flags":["ONE"]}},
        {"type":"mutation","id":"plain","copy-from":"base"},
        {"type":"mutation","id":"middle","copy-from":"base",
         "armor":[{"parts":"head","all":1,"non_physical":2,"psi":3}],
         "attacks":[{"attack_text_u":"u","attack_text_npc":"n","chance":4,"hardcoded_effect":true}],
         "encumbrance_always":[["torso",7]],
         "wet_protection":[{"part":"torso","good":1}],
         "vitamin_rates":[["vitC",5]],
         "vitamins_absorb_multi":[["milk",[["iron",0.5]]]],
         "craft_skill_bonus":[["tailor",9],["traps",3]],
         "can_only_eat":["honey"], "scent_mask":-5, "enchantments":[],
         "mut_enchantments":[{"id":"sonar"},{"condition":"ACTIVE","special_vision":["DRONE_CAM"]}],
         "proportional":{"ugliness":0.5,"kcal_scale":2},
         "relative":{"bodytemp_sleep":-20,"crafting_speed_modifier":0.25,"scent_modifier":0.25}},
        {"type":"enchantment","id":"sonar","condition":"ALWAYS","special_vision":["SONAR"]},
        {"type":"enchantment","id":"named","special_vision":["NAMED"]},
        base,
    ]).to_string()).unwrap();
    data.check_mutation_traits().unwrap();
    let old = every_field();
    let (middle, last) = (
        &data.mutation("middle").unwrap().traits,
        &data.mutation("last").unwrap().traits,
    );
    assert_eq!(middle.armor[&BodySite::Torso], BTreeMap::from([(Cut, 2.)]));
    let head = &middle.armor[&BodySite::Head];
    assert_eq!(
        (head.len(), head[&Cut], head[&Acid], head[&Psi]),
        (12, 1., 2., 3.)
    );
    assert_eq!(middle.attacks.len(), 2);
    assert_eq!(
        middle.attacks[0].player_text,
        old["attacks"]["attack_text_u"]
    );
    assert_eq!(
        middle.encumbrance_always,
        BTreeMap::from([(BodySite::Torso, 7), (BodySite::HandL, 4)])
    );
    assert_eq!(middle.wet_protection[&BodySite::Torso].good, 1);
    assert_eq!(middle.wet_protection[&BodySite::Torso].ignored, 0);
    assert_eq!(middle.wet_protection[&BodySite::Eyes].neutral, 1);
    assert_eq!(
        (middle.vitamin_rates["vitC"], middle.vitamin_rates["iron"]),
        (5, 60)
    );
    assert_eq!(middle.vitamins_absorb_multi.len(), 2);
    assert_eq!(middle.can_only_eat, BTreeSet::from(["honey".to_owned()]));
    assert_eq!(
        (middle.scent_intensity, middle.scent_mask),
        (Some(300), Some(-5))
    );
    assert_eq!(middle.bodytemp_modifiers, [-10, 20]);
    let v = middle.values;
    // BN cuts off the fraction: half of three is one.
    assert_eq!((v.ugliness, v.kcal_scale), (1, 1.));
    assert_eq!((v.bodytemp_sleep, v.scent_modifier), (80, 0.75));
    assert_eq!(v.crafting_speed_modifier, 0.75);
    // BN puts new skills into the inherited map but never replaces one.
    let dice = &middle.craft_skill_bonus;
    assert_eq!((dice["tailor"], dice["cooking"], dice["traps"]), (-2, 1, 3));
    assert!(middle.special_vision.iter().eq(["INFRARED", "SONAR"]));
    let plain = &data.mutation("plain").unwrap().traits;
    assert!(plain.special_vision.iter().eq(["INFRARED", "NAMED"]));
    assert!(last.flags.iter().eq(["ADDED", "TWO"]));
    let mut expected = middle.clone();
    expected.flags.clone_from(&last.flags);
    assert_eq!(*last, expected);
}

/// A malformed field must not stop a campaign that never reads it. The
/// check for new rules names the mutation. Its copies are malformed too.
#[test]
fn malformed_fields_are_refused_only_by_the_check() {
    catalog(every_field()).check_mutation_traits().unwrap();
    for (key, value) in [
        ("armor", json!([{"parts":"tail","cut":1}])),
        ("armor", json!([{"parts":"ALL","cut":"1"}])),
        (
            "attacks",
            json!({"attack_text_u":"u","attack_text_npc":"n","chance":4}),
        ),
        (
            "attacks",
            json!({"attack_text_u":"u","attack_text_npc":"n","chance":0,"hardcoded_effect":true}),
        ),
        (
            "attacks",
            json!({"attack_text_u":"","attack_text_npc":"n","chance":4,"hardcoded_effect":true}),
        ),
        (
            "attacks",
            json!({"attack_text_u":"u","attack_text_npc":"n","chance":4,"hardcoded_effect":true,
            "base_damage":{"damage_type":"cut","amount":1}}),
        ),
        (
            "attacks",
            json!({"attack_text_u":"u","attack_text_npc":"n","chance":4,
            "base_damage":{"damage_type":"wind","amount":1}}),
        ),
        ("encumbrance_always", json!([["torso"]])),
        ("wet_protection", json!([{"good":1}])),
        ("bodytemp_modifiers", json!([5, 4])),
        ("ugliness", json!(1.5)),
        ("kcal_scale", json!(1e300)),
        // A Lua build also reads these as RPG perks and refuses the data.
        #[cfg(not(feature = "lua"))]
        ("crafting_speed_modifier", json!(-1)),
        #[cfg(not(feature = "lua"))]
        ("craft_skill_bonus", json!([["tailor"]])),
        ("vitamin_rates", json!({"vitC":1})),
        ("can_only_eat", json!([1])),
    ] {
        let data = catalog(json!({ key: value }));
        assert_eq!(
            data.mutation("hide").unwrap().traits,
            MutationTraits::default()
        );
        let error = data.check_mutation_traits().unwrap_err().to_string();
        assert!(error.starts_with("mutation hide: "), "{key}: {error}");
    }
    let copied = json!([
        {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":"."},
        {"type":"mutation","id":"copy","copy-from":"base"},
        {"type":"mutation","abstract":"base","relative":{"ugliness":"2"}},
    ]);
    let data = Catalog::from_json(&copied.to_string()).unwrap();
    assert!(data.check_mutation_traits().is_err());
}

/// Mods edit a base mutation by copying it under its own name. Load one
/// through the ordinary mod loader and keep the fields it does not name.
#[test]
fn mods_extend_shipped_mutations() {
    let index =
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods")).unwrap();
    let data = index
        .resolve(&["aftershock"])
        .unwrap()
        .load_for_mission()
        .unwrap();
    data.check_mutation_traits().unwrap();
    let (fur, base) = (
        data.mutation("FUR").unwrap(),
        real().mutation("FUR").unwrap(),
    );
    assert!(fur.category.contains("MASTODON") && !base.category.contains("MASTODON"));
    assert_eq!(fur.traits, base.traits);
    assert_eq!(fur.traits.armor[&BodySite::Eyes][&Bash], 3.);
    let tusks = &data.mutation("TUSKS").unwrap().traits.attacks[0];
    assert!(tusks.base.iter().map(|u| u.kind).eq([Stab, Bash]));
}

/// A survivor of strength 8 with these traits under the rules of `release`.
fn born(traits: &[&str], release: &str) -> World<'static> {
    let mut w = unborn(release);
    w.enable_mutations(traits).unwrap();
    w
}

fn unborn(release: &str) -> World<'static> {
    let data = real();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["......"],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(0)).unwrap();
    w.enable_wave(crt_core::Wave::of_release(release).unwrap())
        .unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
    w
}

/// Tough and Fragile gave a new survivor no other hit points, because only a
/// game with injected mutagen counted them. `Character::recalc_hp` always
/// does. Compare the pools with those of BN, reload them, and check that a
/// game of the last release keeps its own.
#[test]
fn starting_traits_change_the_hit_points() {
    for (traits, hp) in [
        (&["TOUGH"][..], 100),
        (&["TOUGH2"], 109),
        (&["TOUGH3"], 117),
        (&["FLIMSY"], 63),
        (&["FLIMSY2"], 42),
        (&["FLIMSY3"], 21),
        // 60 + 3 * 6 + 3: it takes two points of strength.
        (&["BENDY2"], 81),
        (&["TOUGH", "MUT_TOUGH"], 117),
        (&["FASTREADER"], 84),
    ] {
        let pools = |w: &World<'_>| {
            let parts = w.injuries().unwrap().parts();
            parts
                .map(|(_, part)| (part.hp, part.max_hp))
                .collect::<Vec<_>>()
        };
        let w = born(traits, "0.211.0");
        assert_eq!(pools(&w), vec![(hp, hp); 6], "{traits:?}");
        let mut again = born(traits, "0.211.0");
        again
            .restore_snapshot(
                &serde_json::from_value(save(&w)).unwrap(),
                |_| unreachable!(),
            )
            .unwrap();
        assert_eq!(save(&again), save(&w));
        assert_eq!(pools(&born(traits, "0.210.0")), vec![(84, 84); 6]);
    }
}

/// A trait gained in play changes the pools too and keeps their ratio. Drink
/// mutagen that can only give a trait with hit points, hurt, in both rules.
#[test]
fn a_trait_gained_later_scales_the_hit_points() {
    let data = Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"mutation","id":"thick","category":["FAST"],"dodge_modifier":-1,"hp_modifier_secondary":0.5},
        {"type":"COMESTIBLE","id":"mutagen","comestible_type":"DRINK","phase":"liquid","weight":"250 g",
         "volume":"250 ml","use_action":{"type":"mutagen","mutation_category":"FAST"}},
        {"type":"GENERIC","id":"bottle","weight":"5 g","volume":"500 ml",
         "container_data":{"contains":"500 ml","seals":true,"watertight":true}}
    ]).to_string()).unwrap();
    for (release, hp) in [("0.210.0", (74, 84)), ("0.211.0", (111, 126))] {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), p(0)).unwrap();
        w.enable_wave(crt_core::Wave::of_release(release).unwrap())
            .unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_mutations(&[]).unwrap();
        w.injure(BodyPart::Torso, 10).unwrap();
        let id = bottle(&mut w, "bottle", "mutagen", 1);
        assert!(!matches!(w.apply(Consume(id)), Outcome::NotFood));
        assert!(w.has_mutation("thick"));
        let torso = w.injuries().unwrap().part(BodyPart::Torso);
        assert_eq!((torso.hp, torso.max_hp), hp, "{release}");
    }
}

/// The hearing traits had no effect for the same reason. A deaf survivor
/// hears nothing, and good ears hear half again as much.
#[test]
fn starting_traits_change_the_hearing() {
    for (name, factor) in [("GOODHEARING", 1.5), ("BADHEARING", 0.5), ("DEAF", 0.)] {
        assert_eq!(born(&[name], "0.211.0").hearing_ability(), factor);
        assert_eq!(born(&[name], "0.210.0").hearing_ability(), 1.);
    }
}

/// Reading took everybody the same time. `Character::read_speed` counts
/// intelligence and both reader traits, and a hard book adds a second for each
/// missing point. Compare the moves for a minute with the formula of BN.
#[test]
fn intelligence_and_traits_change_the_reading_time() {
    use crt_core::character::CharacterProfile;
    let minute = |traits: &[&str], intelligence: u8, hard: u8, release: &str| {
        let mut w = unborn(release);
        let mut profile = CharacterProfile::valley(Survivor::new(real()), 0);
        profile.stats.intelligence = intelligence;
        w.enable_training(&profile).unwrap();
        w.enable_mutations(traits).unwrap();
        w.reading_minute(hard)
    };
    for (traits, intelligence, hard, moves) in [
        (&[][..], 8, 0, 6000),
        (&[], 12, 0, 4800),
        (&[], 4, 0, 7200),
        (&["FASTREADER"], 8, 0, 4800),
        // 6000 * 1.3f, cut as in BN.
        (&["SLOWREADER"], 8, 0, 7799),
        (&["FASTREADER"], 12, 0, 3840),
        (&["SLOWREADER"], 6, 10, 8580 + 400),
    ] {
        let now = minute(traits, intelligence, hard, "0.211.0");
        assert_eq!(now, moves, "{traits:?} {intelligence}");
        let missing = u32::from(hard.saturating_sub(intelligence));
        let old = minute(traits, intelligence, hard, "0.210.0");
        assert_eq!(old, 6000 + 600 * missing);
    }
}
