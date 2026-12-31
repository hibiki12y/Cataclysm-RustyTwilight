//! Player treatment through the real inventory, NPC body and snapshot code.
use super::*;
use crate::{
    world::community::body::{Affliction, Parts, ResidentPart, ResidentTrait},
    Item, Survivor, UseDenial,
};

fn clinic() -> World<'static> {
    let mut w = camp(Some(Wave::CURRENT));
    w.set_survivor(Survivor::new(&data().0)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    add(&mut w, "cook", at(1, 1), Duty::Guard, &[]);
    w
}

fn give(w: &mut World<'_>, name: &str) -> u64 {
    w.give_starting_item(data().0.item_kind(name).unwrap())
        .unwrap()
}

fn wound(id: &str, part: BodyPart) -> Affliction {
    Affliction {
        id: id.into(),
        part: part.id().into(),
        start: 0,
        seconds: 600,
        intensity: 1,
        permanent: false,
    }
}

fn body() -> Profile {
    Profile {
        parts: Some(Parts::new([70, 80, 0, 84, 84, 84].map(|hp| ResidentPart {
            hp,
            max: 84,
            broken: hp == 0,
        }))),
        ..Profile::default()
    }
}

/// Previewing or cancelling must not roll a cure or consume a dose. Check
/// stale item, target, part and slot choices against the whole saved world.
#[test]
fn resident_remedy_refuses_stale_choices_without_side_effects() {
    let mut w = clinic();
    let pack = give(&mut w, "bandages");
    let bad = give(&mut w, "harmful");
    let floor = w.place_single_by_id(at(0, 0), "bandages").unwrap();
    assert_eq!(
        w.resident_remedy_cost(1, pack, 0),
        Err(UseDenial::NoPartHelped)
    );
    w.npc_mut(1).hp = 60;
    let before = bytes(&w);
    assert_eq!(w.resident_remedies(1), [(pack, 0, Item::Bandage)]);
    assert_eq!(w.resident_remedy_parts(1, pack, 0), [BodyPart::Torso]);
    for (id, item, slot, part) in [
        (0, pack, 0, BodyPart::Torso),
        (2, pack, 0, BodyPart::Torso),
        (1, 0, 0, BodyPart::Torso),
        (1, u64::MAX, 0, BodyPart::Torso),
        (1, floor, 0, BodyPart::Torso),
        (1, bad, 0, BodyPart::Torso),
        (1, pack, usize::MAX, BodyPart::Torso),
        (1, pack, 0, BodyPart::ArmL),
    ] {
        assert!(w.use_resident_remedy(id, item, slot, part).is_err());
    }
    assert_eq!(bytes(&w), before);
    w.npc_mut(1).position = at(5, 1);
    let moved = bytes(&w);
    assert!(w.resident_remedies(1).is_empty());
    assert!(w.use_resident_remedy(1, pack, 0, BodyPart::Torso).is_err());
    assert_eq!(bytes(&w), moved);
}

/// BN adds the NPC interaction cost only to the final dose of medicine.
/// Continue a partially used pack after a save and compare every timer.
#[test]
fn resident_remedy_bandages_charge_last_dose_and_resume() {
    let start = || {
        let mut w = clinic();
        let pack = w.insert_items(Item::Bandage, 3, None).unwrap();
        w.npc_mut(1).hp = 60;
        (w, pack)
    };
    let (mut w, pack) = start();
    let apply = |w: &mut World<'_>, moves| {
        let before = w.elapsed_moves();
        let time = w.elapsed_cost(moves);
        assert_eq!(w.resident_remedy_cost(1, pack, 0), Ok(time));
        let report = w.use_resident_remedy(1, pack, 0, BodyPart::Torso).unwrap();
        assert_eq!(report.moves, moves);
        assert_eq!(w.elapsed_moves() - before, u64::from(time));
        assert_eq!(report.care.unwrap().bandage, 4);
        assert!(!w.injuries().unwrap().part(BodyPart::Torso).bandaged);
        assert_eq!(state(w, 1)["dressings"]["0"]["bandage_wounds"], 24);
    };
    apply(&mut w, 300);
    assert_eq!(w.pack_charges(pack), Some(2));
    let mut copy = load(start().0, &bytes(&w)).unwrap();
    for game in [&mut w, &mut copy] {
        apply(game, 300);
        apply(game, 600);
        assert!(game.instance(pack).is_none());
        assert!(game.resident_remedies(1).is_empty());
    }
    assert_eq!(bytes(&copy), bytes(&w));
}

/// A full-health bleeding limb takes priority over damage. A rag is spent
/// even on a non-ally and leaves one bloody rag in the survivor's world.
#[test]
fn resident_remedy_prefers_bleeding_and_leaves_the_used_rag() {
    let start = || {
        let mut w = clinic();
        let rag = give(&mut w, "rag");
        let wrap = give(&mut w, "bandages");
        w.install_profile(
            1,
            Profile {
                afflictions: vec![wound("bleed", BodyPart::LegR)],
                ..body()
            },
        )
        .unwrap();
        (w, rag, wrap)
    };
    let (mut w, rag, wrap) = start();
    assert_eq!(w.resident_remedy_parts(1, wrap, 0)[0], BodyPart::LegR);
    assert_eq!(w.resident_remedy_parts(1, rag, 0), [BodyPart::LegR]);
    let result = w.use_resident_remedy(1, rag, 0, BodyPart::LegR).unwrap();
    assert_eq!(result.moves, 500);
    assert_eq!(result.care.unwrap().bleed, Some(true));
    assert!(w.instance(rag).is_none());
    assert_eq!(
        w.instances()
            .filter(|it| w.item_id(it.kind) == "rag_bloody")
            .count(),
        1
    );
    assert_eq!(w.resident_remedy_parts(1, wrap, 0)[0], BodyPart::ArmL);
    assert_eq!(bytes(&load(start().0, &bytes(&w)).unwrap()), bytes(&w));
}

/// A healing tool uses its own battery and the healer's skill. Check that
/// the surviving tool cannot be reused empty and a broken limb stays broken.
#[test]
fn resident_remedy_checks_patient_biology_and_trains_the_healer() {
    let mut w = clinic();
    let training = serde_json::from_value(json!({
        "scenario":"test","profession":"test","title":"test","female":false,"age":30,
        "cash":0,"start_day":0,"location":"test",
        "stats":{"strength":8,"dexterity":8,"intelligence":8,"perception":8},
        "traits":[],"skills":{"firstaid":2},"items":[],
        "known_books":[],"points":{"stats":0,"traits":0,"skills":0}
    }))
    .unwrap();
    w.enable_training(&training).unwrap();
    let tool = give(&mut w, "medtool");
    let wrap = give(&mut w, "bandages");
    let mut profile = body();
    profile.mutations.insert(
        "SPECIAL".into(),
        ResidentTrait {
            current: true,
            ..Default::default()
        },
    );
    w.install_profile(1, profile).unwrap();
    assert_eq!(
        w.resident_remedy_cost(1, wrap, 0),
        Err(UseDenial::Incompatible)
    );
    assert!(!w
        .resident_remedy_parts(1, tool, 0)
        .contains(&BodyPart::Head));
    assert_eq!(w.resident_remedy_healing(1, tool, 0, BodyPart::Torso), 12);
    let mut broken = w.clone();
    let care = broken
        .use_resident_remedy(1, tool, 0, BodyPart::ArmL)
        .unwrap()
        .care
        .unwrap();
    assert_eq!(care.gained, 0);
    assert_eq!(broken.npc(1).unwrap().part_hp(BodyPart::ArmL), 0);
    let report = w.use_resident_remedy(1, tool, 0, BodyPart::Torso).unwrap();
    assert_eq!(report.moves, 150);
    assert_eq!(report.care.unwrap().gained, 12);
    assert_eq!(w.npc(1).unwrap().part_hp(BodyPart::Torso), 82);
    assert!(w.training().unwrap().practice["firstaid"] > 0);
    assert_eq!(w.tool_charges(tool), Some(0));
    assert_eq!(
        w.resident_remedy_cost(1, tool, 0),
        Err(UseDenial::NeedsCharges(2))
    );
    let before = bytes(&w);
    assert!(w.use_resident_remedy(1, tool, 0, BodyPart::Torso).is_err());
    assert_eq!(bytes(&w), before);
}

/// A carried vessel keeps its ID while each treatment consumes one liquid
/// dose. Check wound clearance, disinfectant and painkiller persistence.
#[test]
fn resident_remedy_liquid_targets_only_the_selected_wound() {
    let start = || {
        let mut w = clinic();
        let jar = give(&mut w, "jar");
        let cleaner = data().0.item_kind("cleaner").unwrap();
        w.fill_empty_vessel(jar, cleaner, 2).unwrap();
        w.install_profile(
            1,
            Profile {
                afflictions: vec![
                    wound("bite", BodyPart::ArmR),
                    wound("infected", BodyPart::LegL),
                ],
                ..body()
            },
        )
        .unwrap();
        (w, jar)
    };
    let (mut w, jar) = start();
    let (item, slot, kind) = w.resident_remedies(1)[0];
    assert_eq!(item, jar);
    assert_eq!(w.item_id(kind), "cleaner");
    assert_eq!(w.resident_remedy_parts(1, jar, slot)[0], BodyPart::ArmR);
    let result = w.use_resident_remedy(1, jar, slot, BodyPart::ArmR).unwrap();
    assert_eq!(result.moves, 100);
    assert_eq!(result.care.unwrap().bite, Some(true));
    assert_eq!(w.contents(jar).unwrap().charges, 1);
    assert!(state(&w, 1)["doses"]["pkill1"].is_object());
    assert!(w
        .resident_effects(1)
        .iter()
        .any(|e| e.id == "disinfected" && e.part == "arm_r"));
    let mut restored = load(start().0, &bytes(&w)).unwrap();
    let result = restored
        .use_resident_remedy(1, jar, slot, BodyPart::LegL)
        .unwrap();
    assert_eq!(result.moves, 400);
    assert_eq!(result.care.unwrap().infection, Some(true));
    assert!(restored.contents(jar).is_none());
    assert!(restored.instance(jar).is_some());
    let active = |w: &World<'_>, effect: &str| w.resident_effects(1).iter().any(|e| e.id == effect);
    assert!(active(&restored, "recover"));
    assert!(active(&restored, "pkill1"));
    pass(&mut restored, 130);
    assert!(!active(&restored, "pkill1"));
    let mut after_dose = load(start().0, &bytes(&restored)).unwrap();
    assert_eq!(bytes(&after_dose), bytes(&restored));
    for w in [&mut restored, &mut after_dose] {
        pass(w, 180);
        assert!(active(w, "recover"));
        assert!(!state(w, 1)["doses"]["pkill1"].is_object());
    }
    assert_eq!(bytes(&after_dose), bytes(&restored));
}

/// A real BN bandage treats a stranger without consuming the player's
/// wound. Repeat underwater, where heal_actor must refuse before spending.
#[test]
fn resident_remedy_real_bandage_on_land_and_underwater() {
    let catalog = crate::catalog::checkout::data();
    for terrain in ["t_floor", "t_water_cube"] {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":["~.."], "fill_ter":"t_floor", "terrain":{"~":terrain}
        }))
        .unwrap();
        let mut w = World::new(spec.build(catalog).unwrap(), at(0, 0)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(catalog)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_community(&data().1).unwrap();
        let id = add(&mut w, "cook", at(1, 0), Duty::Guard, &[]);
        w.npc_mut(id).hp = 70;
        let pack = w.give_starting_item(Item::Bandage).unwrap();
        let (found, slot, kind) = w.resident_remedies(id)[0];
        assert_eq!((found, kind), (pack, Item::Bandage));
        if terrain == "t_water_cube" {
            let before = bytes(&w);
            assert_eq!(
                w.resident_remedy_cost(id, pack, slot),
                Err(UseDenial::Underwater)
            );
            assert!(w
                .use_resident_remedy(id, pack, slot, BodyPart::Torso)
                .is_err());
            assert_eq!(bytes(&w), before);
        } else {
            let report = w
                .use_resident_remedy(id, pack, slot, BodyPart::Torso)
                .unwrap();
            assert_eq!(report.moves, 600);
            assert_eq!(report.care.unwrap().bandage, 4);
            assert!(w.instance(pack).is_none());
            assert!(!w.injuries().unwrap().part(BodyPart::Torso).bandaged);
        }
    }
}

/// A combat turn moves the clock of an imported bleed. Save before treating
/// it and check that only an actual recorded cure permits the missing wound.
#[test]
fn resident_remedy_remembers_an_imported_bleed_after_reload() {
    let start = || {
        let mut w = clinic();
        w.enable_combat().unwrap();
        let rag = give(&mut w, "rag");
        w.install_profile(
            1,
            Profile {
                afflictions: vec![wound("bleed", BodyPart::LegR)],
                ..body()
            },
        )
        .unwrap();
        (w, rag)
    };
    let (mut w, rag) = start();
    pass(&mut w, 1);
    assert!(npc(&w, 1).profile().unwrap().afflictions[0].start > 0);
    let mut resumed = load(start().0, &bytes(&w)).unwrap();
    for game in [&mut w, &mut resumed] {
        let report = game.use_resident_remedy(1, rag, 0, BodyPart::LegR).unwrap();
        assert_eq!(report.care.unwrap().bleed, Some(true));
        assert_eq!(state(game, 1)["cured"], json!([["bleed", "leg_r"]]));
    }
    assert_eq!(bytes(&w), bytes(&resumed));
    assert_eq!(bytes(&load(start().0, &bytes(&w)).unwrap()), bytes(&w));
    assert_eq!(
        refusal(start().0, &w, "/features/survival/cured", Value::Null),
        "invalid resident profile"
    );
}

fn cut(w: &mut World<'_>, part: BodyPart) {
    use crate::{AttackReport, Combatant, DamageReport, DamageType};
    let mut report = AttackReport::new(
        Combatant::Monster("mon_wolf".into()),
        Combatant::Resident(1),
        10,
        0,
    );
    report.part = Some(part);
    report.damage.push(DamageReport {
        kind: DamageType::Cut,
        raw: 8,
        blocked: 0,
        dealt: 8,
        flared: Default::default(),
    });
    w.wound(1, &mut report, true, w.elapsed_moves());
}

/// A cut at move zero shares the timestamp of imported effects. The blow
/// must give the resident parts, but its treatment must not invent a cure.
#[test]
fn resident_remedy_never_claims_a_combat_bleed_as_imported() {
    let start = || {
        let mut w = clinic();
        w.enable_combat().unwrap();
        let rag = give(&mut w, "rag");
        (w, rag)
    };
    let (mut w, rag) = start();
    cut(&mut w, BodyPart::LegR);
    assert!(npc(&w, 1).profile().unwrap().parts.is_some());
    let report = w.use_resident_remedy(1, rag, 0, BodyPart::LegR).unwrap();
    assert_eq!(report.care.unwrap().bleed, Some(true));
    assert!(state(&w, 1)["cured"].is_null());
    assert_eq!(bytes(&load(start().0, &bytes(&w)).unwrap()), bytes(&w));
    for (id, part) in [
        ("bleed", "leg_r"),
        ("bleed", "foot_r"),
        ("bite", "leg_r"),
        ("infected", "torso"),
    ] {
        assert_eq!(
            refusal(
                start().0,
                &w,
                "/features/survival",
                json!({"cured":[[id, part]]})
            ),
            "invalid resident survival state"
        );
    }
}

/// One side of the dressing ends before the other, between recovery ticks.
/// Round-trip the boundary saves and reject an expired timer put back by hand.
#[test]
fn resident_dressings_expire_independently_between_ticks() {
    let start = || {
        let mut w = clinic();
        w.npc_mut(1).hp = 60;
        w.keep_dressing(1, BodyPart::Torso, false, 60);
        w.keep_dressing(1, BodyPart::Torso, true, 120);
        w
    };
    let mut w = start();
    pass(&mut w, 59);
    assert_eq!(w.dressing_effects(1).len(), 2);
    w = load(start(), &bytes(&w)).unwrap();
    pass(&mut w, 1);
    let row = &state(&w, 1)["dressings"]["0"];
    assert!(row["bandaged_until"].is_null() && row["bandage_wounds"].is_null());
    assert_eq!(row["disinfected_until"], 12_000);
    assert_eq!(row["disinfect_wounds"], 24);
    assert_eq!(
        refusal(
            start(),
            &w,
            "/features/survival/dressings/0/bandaged_until",
            json!(6_000)
        ),
        "invalid resident survival state"
    );
    w = load(start(), &bytes(&w)).unwrap();
    pass(&mut w, 60);
    assert!(state(&w, 1).is_null());
    assert_eq!(bytes(&load(start(), &bytes(&w)).unwrap()), bytes(&w));
}

/// A parked resident can arrive during import or after play begins. Resume
/// before treatment so each path must recover its own original bleed.
#[test]
fn resident_remedy_replays_distant_bleeds_after_placement() {
    let origin = [0, 0, 0];
    let start = |early: bool| {
        let mut w = camp(Some(Wave::CURRENT));
        w.set_survivor(Survivor::new(&data().0)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_combat().unwrap();
        let rag = give(&mut w, "rag");
        w.map.native = Some(std::sync::Arc::new(crate::map::NativeFloor {
            bare: Default::default(),
            origin,
            saved: !0,
            connections: [0; 6],
            offsets: Default::default(),
            sky: Default::default(),
            sites: Default::default(),
        }));
        let profile = Profile {
            afflictions: vec![wound("bleed", BodyPart::LegR)],
            ..body()
        };
        let absent = serde_json::from_value(json!({
            "abs":[1,1,0],
            "resident": {
                "id":7,"position":at(1,1),"name":"Pat","class":"helper",
                "faction":"camp","chat":"TALK_NONE","strength":8,"health":[84,84],
                "hostile":false,"follows":false,"stock":{},"job":null,
                "state":{
                    "stored_kcal":17500,"stomach_kcal":0,"thirst":0,"fatigue":0,
                    "sleep_deprivation":0,"health":0,"stimulant":0,"owed":0,
                    "weapon":[],"worn":[],"carried":[],"profile":profile
                }
            }
        }))
        .unwrap();
        w.register_absent_residents(&[absent], None).unwrap();
        if early {
            w.place_distant_on_import(&[(w.active_zone().to_owned(), origin, false)])
                .unwrap();
        }
        (w, rag)
    };
    for early in [false, true] {
        let (mut w, rag) = start(early);
        pass(&mut w, 1);
        if !early {
            let zone = w.active_zone().to_owned();
            w.place_distant_in_zone(&zone, origin, false).unwrap();
        }
        pass(&mut w, 1);
        let mut resumed = load(start(early).0, &bytes(&w)).unwrap();
        resumed
            .use_resident_remedy(1, rag, 0, BodyPart::LegR)
            .unwrap();
        assert_eq!(state(&resumed, 1)["cured"], json!([["bleed", "leg_r"]]));
        assert_eq!(
            bytes(&load(start(early).0, &bytes(&resumed)).unwrap()),
            bytes(&resumed)
        );
    }
}

/// Both bodies bleed on the same part. Treating the survivor's old body
/// must leave the companion's imported wound alone across a control swap.
#[test]
fn resident_remedy_does_not_credit_a_cure_to_the_other_body() {
    let start = || {
        let mut w = clinic();
        w.enable_combat().unwrap();
        w.npc_mut(1).duty = Duty::Follow;
        w.install_profile(
            1,
            Profile {
                afflictions: vec![wound("bleed", BodyPart::LegR)],
                ..body()
            },
        )
        .unwrap();
        w.contact_bleed(BodyPart::LegR, 60);
        w
    };
    let mut w = start();
    w.control_npc(1).unwrap();
    let rag = give(&mut w, "rag");
    let report = w.use_resident_remedy(1, rag, 0, BodyPart::LegR).unwrap();
    assert_eq!(report.care.unwrap().bleed, Some(true));
    assert!(state(&w, 1)["cured"].is_null());
    let mut resumed = load(start(), &bytes(&w)).unwrap();
    resumed.control_npc(1).unwrap();
    assert_eq!(resumed.injuries().unwrap().part(BodyPart::LegR).bleeding, 0);
    assert!(npc(&resumed, 1).wound("bleed", BodyPart::LegR, resumed.elapsed_moves()) > 0);
    assert_eq!(
        bytes(&load(start(), &bytes(&resumed)).unwrap()),
        bytes(&resumed)
    );
}

/// A controlled companion takes its pickup along and the old body eats its
/// own food. Neither item can belong to both outfits on a mid-swap reload.
#[test]
fn resident_control_keeps_pickups_and_food_with_the_right_body() {
    let start = || {
        let mut w = pickers(true, Duty::Follow);
        w.set_survivor(Survivor::new(&data().0)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.npc_mut(1).position = at(1, 1);
        let ration = give(&mut w, "ration");
        (w, ration)
    };
    let (mut w, ration) = start();
    let coin = w.place_single_by_id(at(1, 1), "coin").unwrap();
    w.take_things(1, at(1, 1));
    assert_eq!(state(&w, 1)["found"], json!([coin]));
    w.control_npc(1).unwrap();
    assert!(w.instance(coin).is_some());
    assert!(state(&w, 1)["found"].is_null());
    w.npc_mut(1).needs.thirst = 200;
    w.npc_mut(1).needs.stored_kcal = 14_000;
    pass(&mut w, 300);
    assert!(w.kind_anywhere(ration).is_none());
    assert!(state(&w, 1)["spent"].is_null());
    let mut resumed = load(start().0, &bytes(&w)).unwrap();
    assert_eq!(bytes(&resumed), bytes(&w));
    resumed.control_npc(1).unwrap();
    assert!(resumed.cargo_item(coin).is_some());
    assert!(resumed.kind_anywhere(ration).is_none());
    assert_eq!(
        bytes(&load(start().0, &bytes(&resumed)).unwrap()),
        bytes(&resumed)
    );
}
