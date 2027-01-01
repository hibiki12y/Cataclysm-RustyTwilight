//! Regression tests for `IS_ARMOR` gunmods (`shoulder_strap`, `pistol_lanyard`,
//! `belt_clip`) and manual reload/unload (`ammo_targets`/`ammo_slot`) on slung
//! firearms and crossbows (#151, #176).

use std::{path::Path, sync::OnceLock};

use crt_core::{
    character::{CharacterCatalog, CharacterOptions, ScenarioOutfit, StartingItem},
    Action, ArmorLayer, BnSave, BodyPart, BodySite, Calendar, Catalog, GunModError, Item, MapSpec,
    Outcome, Point, Survivor, Wave, WearDenial, World,
};
use serde_json::json;

const START: Point = Point { x: 1, y: 1 };

fn checkout() -> (&'static Catalog, &'static CharacterCatalog) {
    static DATA: OnceLock<(Catalog, CharacterCatalog)> = OnceLock::new();
    let (data, characters) = DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let characters = CharacterCatalog::load(&root).unwrap();
        (data, characters)
    });
    (data, characters)
}

fn kind(id: &str) -> Item {
    checkout().0.item_kind(id).unwrap()
}

fn fresh(wave: Wave) -> World<'static> {
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["........", "........", "........", "........"],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), START).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
    w.seed_combat(42);
    w.set_manual_pickup(true);
    w
}

fn packed_outfit() -> ScenarioOutfit {
    ScenarioOutfit {
        packed: true,
        ..Default::default()
    }
}

fn equip_profession(scenario: &str, profession: &str) -> World<'static> {
    equip_profession_in(scenario, profession, Wave::CURRENT)
}

fn equip_profession_in(scenario: &str, profession: &str, wave: Wave) -> World<'static> {
    let (data, characters) = checkout();
    let options = CharacterOptions {
        scenario: scenario.into(),
        profession: profession.into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let profile = characters.create(data, &options, 42).unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["........", "........", "........", "........"],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), START).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_environment(profile.calendar(), 42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_senses(profile.calendar()).unwrap();
    w.seed_combat(42);
    w.set_manual_pickup(true);
    w.equip_scenario_outfit(&profile, packed_outfit()).unwrap();
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w
}

fn find_item(w: &World<'_>, id: &str) -> u64 {
    w.instances()
        .find(|it| w.item_id(it.kind) == id)
        .unwrap_or_else(|| panic!("missing item {id}"))
        .id
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

/// What: Starting strapped weapons on `soldier`, `prof_combat_medic`,
/// `bionic_prepper`, `crossbow_hunter`, `swat`, and `specops` install
/// `shoulder_strap` as a `gun_mod` and start worn over the shoulder.
/// Why: Issue #151 — `packed.rs` previously dropped `shoulder_strap` into
/// hidden nested `contents`, leaving `gun_mods` without the strap and
/// preventing the rifle/crossbow from inheriting `IS_ARMOR`.
/// How: Equip each profession on a `Wave::CURRENT` scenario world, verify
/// `shoulder_strap` is in `gun_mods` (not `contents`), check torso armor stats
/// (`encumbrance == volume / 750`, `protection == 0`), worn status, and
/// snapshot roundtrip.
#[test]
fn starting_strapped_weapons_install_shoulder_strap_and_start_worn() {
    for (scenario, profession, weapon) in [
        ("evacuee", "soldier", "m4a1"),
        ("evacuee", "prof_combat_medic", "m4a1"),
        ("evacuee", "bionic_prepper", "crossbow"),
        ("evacuee", "crossbow_hunter", "crossbow"),
        ("evacuee", "swat", "ar15"),
        ("evacuee", "specops", "hk_mp5sd"),
    ] {
        let w = equip_profession(scenario, profession);
        let gun = find_item(&w, weapon);
        let mods: Vec<&str> = w.gun_mods(gun).map(|(_, k)| w.item_id(k)).collect();
        assert!(
            mods.contains(&"shoulder_strap"),
            "{profession}/{weapon} gun_mods={mods:?}"
        );
        assert!(
            !w.holds_items(gun),
            "{profession}/{weapon} should not hide strap in nested contents"
        );
        assert!(
            w.worn_armor_ids().any(|id| id == gun),
            "{profession}/{weapon} should start worn over the shoulder"
        );
        let it = w.instance(gun).unwrap();
        assert!(it.equipped, "{profession}/{weapon} should be equipped");
        assert_ne!(
            w.weapon_instance(),
            Some(gun),
            "{profession}/{weapon} should be worn, not wielded"
        );
        let stats = w
            .armor_instance_stats(gun)
            .unwrap_or_else(|| panic!("{profession}/{weapon} missing armor_instance_stats"));
        assert!(stats.covers(BodyPart::Torso));
        assert!(!stats.covers(BodyPart::Head));
        assert_eq!(stats.protection, 0);
        let (_, volume_ml) = w.dimensions(it);
        assert_eq!(
            stats.encumbrance,
            (volume_ml / 750) as u16,
            "{profession}/{weapon} volume={volume_ml}"
        );
        assert_eq!(
            w.site_cover(gun, BodySite::Torso),
            Some(u32::from(stats.encumbrance))
        );

        let mut restored = w.clone();
        restored
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap_or_else(|e| panic!("{profession}/{weapon} restore failed: {e:#}"));
        assert_eq!(bytes(&restored), bytes(&w));
    }
}

/// The fire shortcut changes the meaning of a saved key. A soldier from
/// the previous release still wears the rifle without the new menu row.
#[test]
fn old_soldier_keeps_the_previous_fire_shortcut() {
    let old = equip_profession_in("evacuee", "soldier", Wave::of_release("0.284.0").unwrap());
    let rifle = find_item(&old, "m4a1");
    assert!(old.worn_armor_ids().any(|id| id == rifle));
    assert!(!old
        .fire_choices()
        .any(|choice| matches!(choice, crt_core::FireChoice::Wield { .. })));
}

/// What: Installing `shoulder_strap`, `pistol_lanyard`, or `belt_clip` turns a
/// gun into wearable armor, removing it revokes wearability, and Wave 3
/// (`0.210.0`) still refuses `shoulder_strap` to preserve old save rules.
/// Why: Issue #151 requires `IS_ARMOR` gunmods to work through standard
/// installation/removal while preserving 0.210.0 save compatibility.
/// How: Install and remove `shoulder_strap` on `m4a1` in `Wave::CURRENT` and
/// check `armor_instance_stats`, then verify `Wave::of_release("0.210.0")`
/// returns `GunModError::Unsupported`.
#[test]
fn installing_and_removing_sling_toggles_wearability_and_respects_wave_gate() {
    let mut w = fresh(Wave::CURRENT);
    w.prepare_gun_mods().unwrap();
    let gun = w.give_starting_item(kind("m4a1")).unwrap();
    let strap = w.give_starting_item(kind("shoulder_strap")).unwrap();
    w.wield_starting_item(gun).unwrap();

    assert!(w.armor_instance_stats(gun).is_none());
    assert_eq!(
        w.apply(Action::InstallGunMod(strap)),
        Outcome::GunModInstalled(kind("shoulder_strap"))
    );
    assert!(w
        .gun_mods(gun)
        .any(|(id, k)| id == strap && k == kind("shoulder_strap")));
    let stats = w.armor_instance_stats(gun).expect("strapped gun is armor");
    assert!(stats.covers(BodyPart::Torso));
    assert_eq!(stats.protection, 0);

    assert_eq!(
        w.apply(Action::RemoveGunMod(strap)),
        Outcome::GunModRemoved(kind("shoulder_strap"))
    );
    assert!(w.armor_instance_stats(gun).is_none());

    let mut old = fresh(Wave::of_release("0.210.0").unwrap());
    old.prepare_gun_mods().unwrap();
    let old_gun = old.give_starting_item(kind("m4a1")).unwrap();
    let old_strap = old.give_starting_item(kind("shoulder_strap")).unwrap();
    old.wield_starting_item(old_gun).unwrap();
    assert_eq!(
        old.apply(Action::InstallGunMod(old_strap)),
        Outcome::GunModBlocked(GunModError::Unsupported)
    );
}

/// What: `Reload item` (`ammo_targets`/`reload_selected`) and `Unload item`
/// (`unload_selected`) list and operate on strapped rifles and crossbows
/// whether worn or wielded.
/// Why: Issue #176 — strapped weapons vanished from `Reload item` and
/// `Unload item`, blocking `crossbow_hunter` from reloading bolts from a
/// quiver and `soldier`/`swat` from reloading/unloading rifles.
/// How: Equip `crossbow_hunter`, `soldier`, and `swat`, verify their strapped
/// weapons appear in `ammo_targets()`, unload and reload them, and verify
/// round counts and quiver bolt consumption.
#[test]
fn strapped_weapons_appear_in_reload_and_unload_targets() {
    // crossbow_hunter: crossbow with shoulder_strap + quiver with bolts
    let mut hunter = equip_profession("surrounded", "crossbow_hunter");
    let xbow = find_item(&hunter, "crossbow");
    assert!(hunter
        .ammo_targets()
        .iter()
        .any(|t| t.id == xbow && t.unload_moves.is_some()));

    // Wield the worn crossbow, unload its bolt, then reload from the quiver.
    assert_eq!(
        hunter.apply(Action::ToggleInstance(xbow)),
        Outcome::Wielded(kind("crossbow"))
    );
    assert_eq!(hunter.ranged_weapon(xbow).unwrap().rounds, 1);
    hunter.unload_selected(xbow).unwrap();
    assert_eq!(hunter.ranged_weapon(xbow).unwrap().rounds, 0);
    assert!(hunter
        .ammo_targets()
        .iter()
        .any(|t| t.id == xbow && t.reload));
    let offers = hunter.reload_offers(xbow);
    assert!(
        !offers.is_empty(),
        "crossbow_hunter should have bolt offers"
    );
    hunter
        .reload_selected(xbow, offers[0].source.id, None)
        .unwrap();
    assert_eq!(hunter.ranged_weapon(xbow).unwrap().rounds, 1);

    // soldier M4A1 and swat AR-15: listed for both reload and unload while worn.
    for (profession, weapon) in [("soldier", "m4a1"), ("swat", "ar15")] {
        let mut w = equip_profession("evacuee", profession);
        let gun = find_item(&w, weapon);
        let target = w
            .ammo_targets()
            .into_iter()
            .find(|t| t.id == gun)
            .unwrap_or_else(|| panic!("{profession}/{weapon} missing from ammo_targets"));
        assert!(target.reload, "{profession}/{weapon} should be reloadable");
        assert!(
            target.unload_moves.is_some(),
            "{profession}/{weapon} should be unloadable"
        );
        w.unload_selected(gun).unwrap();
        assert_eq!(w.ranged_weapon(gun).unwrap().magazine, None);
        let offers = w.reload_offers(gun);
        assert!(
            !offers.is_empty(),
            "{profession}/{weapon} should have mag offers"
        );
        w.reload_selected(gun, offers[0].source.id, None).unwrap();
        assert!(w.ranged_weapon(gun).unwrap().magazine.is_some());
    }
}

/// What: A firearm or crossbow that already has a nested item in `contents`
/// (e.g. an unsupported mod like `brass_catcher`) still appears in `ammo_targets` and can be unloaded
/// and reloaded without losing its nested item.
/// Why: Issue #176 — `World::ammo_slot` previously rejected any weapon with
/// `self.holds_items(base.id)`.
/// How: Equip a `StartingItem` `crossbow` carrying `brass_catcher` in
/// `contents` alongside loose bolts, verify `holds_items` is true, then unload
/// and reload via `ammo_targets`, `unload_selected`, and `reload_selected`.
#[test]
fn weapon_with_nested_contents_still_reloads_and_unloads() {
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["........", "........", "........", "........"],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), START).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.set_manual_pickup(true);

    let mut profile = crt_core::character::CharacterProfile::valley(Survivor::new(data), 15);
    profile.items = vec![
        StartingItem {
            id: "backpack".into(),
            count: 1,
            ..Default::default()
        },
        StartingItem {
            id: "crossbow".into(),
            count: 1,
            ammo: Some("bolt_metal".into()),
            charges: Some(1),
            contents: vec![StartingItem {
                id: "brass_catcher".into(),
                count: 1,
                ..Default::default()
            }],
            ..Default::default()
        },
        StartingItem {
            id: "bolt_metal".into(),
            count: 1,
            charges: Some(5),
            ..Default::default()
        },
    ];
    w.equip_scenario_outfit(&profile, packed_outfit()).unwrap();
    w.prepare_gun_mods().unwrap();
    let xbow = find_item(&w, "crossbow");
    assert!(
        w.holds_items(xbow),
        "setup should place the catcher in nested contents"
    );
    let target = w
        .ammo_targets()
        .into_iter()
        .find(|t| t.id == xbow)
        .expect("weapon with nested contents must appear in ammo_targets");
    assert!(target.unload_moves.is_some());
    w.unload_selected(xbow).unwrap();
    assert_eq!(w.ranged_weapon(xbow).unwrap().rounds, 0);
    let offers = w.reload_offers(xbow);
    assert!(!offers.is_empty());
    w.reload_selected(xbow, offers[0].source.id, None).unwrap();
    assert_eq!(w.ranged_weapon(xbow).unwrap().rounds, 1);
    assert!(w.holds_items(xbow), "nested item should remain intact");
}

/// What: A strapped firearm transitions cleanly across Worn, Wielded, and
/// Carried via `ToggleInstance` (wield/unwield) and `Wear`
/// (wear/take off), inherits `BELTED`/`SKINTIGHT` layers and `COMPACT`
/// (zero layer penalty), coexists with a worn shield on the shoulder, enforces
/// `MAX_WORN_PER_TYPE` and power-armor exclusions, and rejects forged worn
/// unstrapped guns on snapshot restore.
/// Why: Issue #151 — strapped guns are both weapons and armor, so wearing
/// and wielding must stay independent without breaking BN layer/wear rules.
/// How: Exercise `crossbow_hunter` worn<->wielded<->carried transitions,
/// check `pistol_lanyard` and `belt_clip` layers, verify shield/power-armor/
/// duplicate-limit checks, and verify snapshot rejection + BN save import.
#[test]
fn slung_gun_wear_wield_transitions_layers_and_save_validation() {
    // 1. crossbow_hunter: worn <-> wielded without bag space, then carried with a backpack.
    let mut hunter = equip_profession("surrounded", "crossbow_hunter");
    let xbow = find_item(&hunter, "crossbow");
    assert_eq!(
        hunter.armor_instance_profile(xbow).unwrap().layer,
        ArmorLayer::Belted
    );
    let penalty_with_xbow = hunter.layer_penalty(BodySite::Torso);
    assert_eq!(
        hunter.apply(Action::ToggleInstance(xbow)),
        Outcome::Wielded(kind("crossbow"))
    );
    assert_eq!(hunter.weapon_instance(), Some(xbow));
    assert!(!hunter.worn_armor_ids().any(|id| id == xbow));
    // COMPACT flag inherited from shoulder_strap means zero torso layer penalty.
    assert_eq!(hunter.layer_penalty(BodySite::Torso), penalty_with_xbow);

    // Sling directly from wielded back onto the shoulder.
    assert_eq!(
        hunter.apply(Action::Wear(xbow)),
        Outcome::Worn(kind("crossbow"))
    );
    assert_eq!(hunter.weapon_instance(), None);
    assert!(hunter.worn_armor_ids().any(|id| id == xbow));

    // With storage, take off into bag and wear again from bag.
    let pack = hunter
        .place_single_by_id(Point { x: 2, y: 1 }, "backpack")
        .unwrap();
    assert_eq!(
        hunter.apply(Action::Pickup(pack)),
        Outcome::PickedUp(kind("backpack"))
    );
    assert_eq!(
        hunter.apply(Action::ToggleInstance(pack)),
        Outcome::Worn(kind("backpack"))
    );
    assert_eq!(
        hunter.apply(Action::Wear(xbow)),
        Outcome::Removed(kind("crossbow"))
    );
    assert!(!hunter.worn_armor_ids().any(|id| id == xbow));
    assert_eq!(
        hunter.apply(Action::Wear(xbow)),
        Outcome::Worn(kind("crossbow"))
    );
    assert!(hunter.worn_armor_ids().any(|id| id == xbow));

    // 2. pistol_lanyard (Belted) and belt_clip (Underwear / SKINTIGHT) layers.
    let mut w = fresh(Wave::CURRENT);
    w.prepare_gun_mods().unwrap();
    let w_pack = w.give_starting_item(kind("backpack")).unwrap();
    let usp = w.give_starting_item(kind("usp_45")).unwrap();
    let lanyard = w.give_starting_item(kind("pistol_lanyard")).unwrap();
    let lcp = w.give_starting_item(kind("rugerlcp")).unwrap();
    let clip = w.give_starting_item(kind("belt_clip")).unwrap();
    w.wield_starting_item(usp).unwrap();
    assert_eq!(
        w.apply(Action::ToggleInstance(w_pack)),
        Outcome::Worn(kind("backpack"))
    );
    assert_eq!(
        w.apply(Action::InstallGunMod(lanyard)),
        Outcome::GunModInstalled(kind("pistol_lanyard"))
    );
    assert_eq!(
        w.armor_instance_profile(usp).unwrap().layer,
        ArmorLayer::Belted
    );
    assert_eq!(w.apply(Action::Wear(usp)), Outcome::Worn(kind("usp_45")));

    assert_eq!(
        w.apply(Action::ToggleInstance(lcp)),
        Outcome::Wielded(kind("rugerlcp"))
    );
    assert_eq!(
        w.apply(Action::InstallGunMod(clip)),
        Outcome::GunModInstalled(kind("belt_clip"))
    );
    assert_eq!(
        w.armor_instance_profile(lcp).unwrap().layer,
        ArmorLayer::Underwear
    );
    assert_eq!(w.apply(Action::Wear(lcp)), Outcome::Worn(kind("rugerlcp")));

    // The clip and lanyard both make a gun wearable, only the latter
    // appears in BN's empty-hand fire menu.
    assert_eq!(
        w.fire_choices().collect::<Vec<_>>(),
        [crt_core::FireChoice::Wield {
            gun: usp,
            rounds: 0
        }]
    );

    // 3. Shield blocks wielding a 2H strapped rifle, NOT wearing it on the shoulder.
    let mut s = fresh(Wave::CURRENT);
    s.prepare_gun_mods().unwrap();
    let bag = s.give_starting_item(kind("rucksack")).unwrap();
    let rifle = s.give_starting_item(kind("m107a1")).unwrap();
    let strap = s.give_starting_item(kind("shoulder_strap")).unwrap();
    let shield = s.give_starting_item(kind("shield_wooden")).unwrap();
    s.wield_starting_item(rifle).unwrap();
    assert_eq!(
        s.apply(Action::ToggleInstance(bag)),
        Outcome::Worn(kind("rucksack"))
    );
    assert_eq!(
        s.apply(Action::InstallGunMod(strap)),
        Outcome::GunModInstalled(kind("shoulder_strap"))
    );
    assert_eq!(s.apply(Action::Wear(rifle)), Outcome::Worn(kind("m107a1")));
    assert_eq!(
        s.apply(Action::ToggleInstance(shield)),
        Outcome::Worn(kind("shield_wooden"))
    );
    // Cannot wield 2H rifle while wearing hand-restricting shield.
    assert_eq!(s.wield_change(rifle), Outcome::HandsBusy);
    // Can take off and wear the strapped rifle on the shoulder while wearing the shield.
    assert_eq!(
        s.apply(Action::Wear(rifle)),
        Outcome::Removed(kind("m107a1"))
    );
    assert_eq!(s.apply(Action::Wear(rifle)), Outcome::Worn(kind("m107a1")));

    // 4. MAX_WORN_PER_TYPE (at most 2 worn rifles of the same kind), power armor exclusion,
    //    and forged snapshot rejection.
    let mut lim = fresh(Wave::CURRENT);
    lim.prepare_gun_mods().unwrap();
    let lim_pack = lim.give_starting_item(kind("rucksack")).unwrap();
    let mut pairs = Vec::new();
    for _ in 0..3 {
        let g = lim.give_starting_item(kind("m4a1")).unwrap();
        let st = lim.give_starting_item(kind("shoulder_strap")).unwrap();
        pairs.push((g, st));
    }
    assert_eq!(
        lim.apply(Action::ToggleInstance(lim_pack)),
        Outcome::Worn(kind("rucksack"))
    );
    let mut guns = Vec::new();
    for (g, st) in pairs {
        assert_eq!(
            lim.apply(Action::ToggleInstance(g)),
            Outcome::Wielded(kind("m4a1"))
        );
        assert_eq!(
            lim.apply(Action::InstallGunMod(st)),
            Outcome::GunModInstalled(kind("shoulder_strap"))
        );
        guns.push(g);
    }
    assert_eq!(
        lim.apply(Action::Wear(guns[0])),
        Outcome::Worn(kind("m4a1"))
    );
    assert_eq!(
        lim.apply(Action::Wear(guns[1])),
        Outcome::Worn(kind("m4a1"))
    );
    assert_eq!(lim.wear_denial(guns[2]), Some(WearDenial::OnlyOne));
    assert_eq!(lim.apply(Action::Wear(guns[2])), Outcome::Blocked);

    // Power armor blocks wearing a strapped rifle lacking POWERARMOR_COMPATIBLE.
    let mut pa = fresh(Wave::CURRENT);
    pa.prepare_gun_mods().unwrap();
    let pa_rifle = pa.give_starting_item(kind("m4a1")).unwrap();
    let pa_strap = pa.give_starting_item(kind("shoulder_strap")).unwrap();
    let exo = pa.give_starting_item(kind("power_armor_exo_2")).unwrap();
    pa.wield_starting_item(pa_rifle).unwrap();
    assert_eq!(
        pa.apply(Action::InstallGunMod(pa_strap)),
        Outcome::GunModInstalled(kind("shoulder_strap"))
    );
    assert_eq!(
        pa.apply(Action::ToggleInstance(exo)),
        Outcome::Worn(kind("power_armor_exo_2"))
    );
    assert_eq!(pa.wear_denial(pa_rifle), Some(WearDenial::UnderPowerArmor));
    assert_eq!(pa.apply(Action::Wear(pa_rifle)), Outcome::Blocked);

    // Forged snapshot claiming an unstrapped m4a1 is worn must fail validation.
    let mut bare = fresh(Wave::CURRENT);
    bare.prepare_gun_mods().unwrap();
    let plain = bare.give_starting_item(kind("m4a1")).unwrap();
    let mut forged = serde_json::to_value(bare.snapshot().unwrap()).unwrap();
    forged["inventory"]["worn"] = json!([plain]);
    let err = bare
        .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
        .unwrap_err();
    assert!(format!("{err:#}").contains("invalid worn armor"), "{err:#}");

    // 5. BN native save import of a worn strapped rifle restores gun_mods and worn state.
    let (data, _) = checkout();
    let raw = json!({
        "turn": 90062,
        "player": {
            "name": "Soldier",
            "abs_pos": [-20, 60, 1],
            "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
            "base_age": 25, "stamina": 7654,
            "worn": [
                {"typeid": "jacket_leather"},
                {"typeid": "m4a1", "contents": {"items": [
                    {"typeid": "shoulder_strap"},
                    {"typeid": "holo_sight"}
                ]}}
            ]
        }
    });
    let save = BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["........", "........", "........", "........"],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut imported = World::new(spec.build(data).unwrap(), START).unwrap();
    imported.prepare_gun_mods().unwrap();
    imported.set_manual_pickup(true);
    imported.import_bn_save(&save).unwrap();
    let imp_gun = find_item(&imported, "m4a1");
    let imp_mods: Vec<&str> = imported
        .gun_mods(imp_gun)
        .map(|(_, k)| imported.item_id(k))
        .collect();
    assert!(imp_mods.contains(&"shoulder_strap"), "{imp_mods:?}");
    assert!(imp_mods.contains(&"holo_sight"), "{imp_mods:?}");
    assert!(imported.worn_armor_ids().any(|id| id == imp_gun));
}

/// Checks that worlds of released versions still start with a slung rifle as
/// they did: the strap lies inside, nobody can wear the gun, and the world
/// saves and opens. A save builds its starting world again, so a strap that
/// moved onto the gun there would keep the save from opening. It equips the
/// soldier under each older wave.
#[test]
fn older_worlds_keep_the_strap_inside_the_rifle() {
    for release in [
        "0.210.0", "0.211.0", "0.212.0", "0.213.0", "0.214.0", "0.215.0",
    ] {
        let mut w = equip_profession_in(
            "evacuee",
            "soldier",
            Wave::of_release(release).expect("released wave"),
        );
        let gun = find_item(&w, "m4a1");
        let strap = kind("shoulder_strap");
        assert!(w.gun_mods(gun).all(|(_, part)| part != strap), "{release}");
        assert!(w
            .packed_gear()
            .iter()
            .any(|p| p.holder == gun && p.kind == strap));
        assert!(!w.has_sling(gun) && w.armor_instance_stats(gun).is_none());
        assert!(!w.worn_armor_ids().any(|id| id == gun), "{release}");
        assert!(w.ammo_targets().iter().all(|t| t.id != gun), "{release}");
        assert_eq!(w.apply(Action::Wear(gun)), Outcome::Blocked, "{release}");
        let mut restored = w.clone();
        restored
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(bytes(&restored), bytes(&w), "{release}");
    }
}
