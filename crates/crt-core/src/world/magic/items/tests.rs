use crate::{Catalog, Cell, Map, Point, Survivor, World};
use std::path::Path;

fn catalog(mods: &[&str]) -> Catalog {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
    let index = crate::mods::ModIndex::discover(&root).unwrap();
    let plan = index.resolve_existing(mods).unwrap();
    let mut data = plan.load_for_mission().unwrap();
    if let Some(mn) = plan.root("MagicalNights") {
        data.enable_spell_effects(mn).unwrap();
        data.enable_spell_teachers(mn).unwrap();
    }
    data
}

fn caster(data: &Catalog) -> World<'_> {
    let floor = Cell {
        terrain: data.terrain("t_floor").unwrap(),
        furniture: None,
    };
    let mut w = World::new(
        Map::from_cells(data, 25, 25, vec![floor; 25 * 25]),
        Point { x: 12, y: 12 },
    )
    .unwrap();
    w.enable_wave(crate::Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    if data.has_player_magic() {
        w.enable_magic(8, &[]).unwrap();
    }
    w
}

fn spell_slot(w: &World, item: u64) -> usize {
    w.item_uses()
        .iter()
        .find(|i| i.item == item && i.action.action == "cast_spell")
        .unwrap()
        .slot
}

/// The shipped fireball can also hit its caster. Aim the disposable wand
/// at open ground, refuse a bad square and check level, charges and mana.
#[test]
fn ranged_wand_asks_for_target_when_self_is_allowed() {
    let data = catalog(&["MagicalNights"]);
    let mut w = caster(&data);
    let wand = w
        .give_starting_item(data.item_kind("wand_disp_fireball_minor").unwrap())
        .unwrap();
    let slot = spell_slot(&w, wand);
    assert!(w.cast_spell_needs_target(wand, slot));
    assert_eq!(
        w.cast_spell_item_denial(wand, slot),
        Some(crate::UseDenial::NotWielded)
    );
    w.wield_starting_item(wand).unwrap();
    let before = w.mana();
    assert_eq!(w.power(wand), Some((wand, 20)));
    let bad = w
        .cast_spell_from_item(wand, slot, Point { x: 40, y: 12 })
        .unwrap_err();
    assert!(bad.to_string().contains("out of sight or range"), "{bad:#}");
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(w.power(wand), Some((wand, 20)));
    let target = Point { x: 20, y: 12 };
    let report = w.cast_spell_from_item(wand, slot, target).unwrap();
    assert!(report.success);
    assert_eq!(report.cast.level, 5);
    assert_eq!(report.cast.impact, target);
    assert_eq!(report.cast.radius, 5);
    assert_eq!(report.power, 40);
    assert_eq!(report.self_damage, 0);
    assert_eq!(report.experience, 0);
    assert_eq!(w.mana(), before);
    assert_eq!(w.power(wand), Some((wand, 19)));
    assert_eq!(w.learned_spell_level("fireball"), None);
}

/// A mask can run dry while invisibility persists. Restore its unlearned
/// effect after the last charge and reject effects with no item source.
#[test]
fn a_worn_mask_keeps_its_spell_on_reload() {
    let data = catalog(&["MagicalNights"]);
    let mut w = caster(&data);
    w.enable_senses(crate::Calendar::default()).unwrap();
    w.enable_environment(crate::Calendar::default(), 42)
        .unwrap();
    w.enable_thermoregulation().unwrap();
    let mask = w
        .give_starting_item(data.item_kind("mmask_disappearance").unwrap())
        .unwrap();
    let slot = spell_slot(&w, mask);
    assert!(!w.cast_spell_needs_target(mask, slot));
    assert_eq!(
        w.cast_spell_item_denial(mask, slot),
        Some(crate::UseDenial::NotWorn)
    );
    assert!(matches!(w.toggle_instance(mask), crate::Outcome::Worn(_)));
    let mut fresh = w.clone();
    let report = w.cast_spell_from_item(mask, slot, w.player()).unwrap();
    assert!(report.success);
    assert!(w.has_spell_effect("invisibility"));
    assert_eq!(
        w.cast_spell_item_denial(mask, slot),
        Some(crate::UseDenial::NeedsCharges(12))
    );
    assert_eq!(w.learned_spell_level("invisibility"), None);
    assert!(!w.knows_effect_source("invisibility", 16));
    assert!(!w.knows_effect_source("haste", 1));
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(fresh.spell_effects(), w.spell_effects());
}

/// A standalone Aftershock survivor can aim a decoy, save it and then
/// swap places with that hologram. A flare cannot target a normal monster.
#[test]
fn aftershock_casters_filter_and_restore_their_targets() {
    let data = catalog(&["aftershock"]);
    let mut w = caster(&data);
    let decoy = w
        .give_starting_item(data.item_kind("afs_holo_decoy_caster").unwrap())
        .unwrap();
    let swap = w
        .give_starting_item(data.item_kind("afs_holo_transposition_caster").unwrap())
        .unwrap();
    let flare = w
        .give_starting_item(data.item_kind("afs_holo_flare_caster").unwrap())
        .unwrap();
    let slot = spell_slot(&w, decoy);
    let target = Point { x: 17, y: 12 };
    let mut fresh = w.clone();
    assert!(w.cast_spell_needs_target(decoy, slot));
    assert!(w.cast_spell_from_item(decoy, slot, target).unwrap().success);
    assert_eq!(w.power(decoy), Some((decoy, 1)));
    assert_eq!(w.known_spells().count(), 0);
    assert_eq!(w.monsters().len(), 1);
    let image = &w.monsters()[0];
    assert_eq!(image.kind.id(), "mon_hologram");
    let position = image.position;
    assert!(w.distance_to(target, position) <= 1);
    assert_eq!(image.summon_until(), Some(4000));
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(fresh.monsters()[0].position, position);
    let old = fresh.player();
    assert!(
        fresh
            .cast_spell_from_item(swap, spell_slot(&fresh, swap), position)
            .unwrap()
            .success
    );
    assert_eq!(fresh.player(), position);
    assert_eq!(fresh.monsters()[0].position, old);
    let other = Point { x: 13, y: 13 };
    fresh.zombies.push(crate::Monster::from_definition(
        1,
        other,
        data.monster_definition("mon_zombie").unwrap(),
    ));
    let flash = spell_slot(&fresh, flare);
    assert!(fresh.cast_spell_from_item(flare, flash, other).is_err());
    assert_eq!(fresh.power(flare), Some((flare, 15)));
    assert!(
        fresh
            .cast_spell_from_item(flare, flash, old)
            .unwrap()
            .success
    );
    assert_eq!(fresh.power(flare), Some((flare, 14)));
}

/// Arcana's NO_INGEST drinks use one portion through the bottle. A
/// healing spell can also leave a lasting effect after the bottle empties.
#[test]
fn arcana_drinks_cast_without_a_spellbook() {
    let data = catalog(&["Arcana"]);
    let mut w = caster(&data);
    let bottle = data.item_kind("flask_glass").unwrap();
    let mana = w.give_starting_item(bottle).unwrap();
    let heal = w.give_starting_item(bottle).unwrap();
    w.add_liquid(mana, data.item_kind("arcana_mana_potion").unwrap(), 2)
        .unwrap();
    w.add_liquid(heal, data.item_kind("healing_potion").unwrap(), 1)
        .unwrap();
    let mut fresh = w.clone();
    w.modify_energy(crate::SpellEnergy::Mana, -800);
    let before = w.mana();
    assert!(
        w.cast_spell_from_item(mana, spell_slot(&w, mana), w.player())
            .unwrap()
            .success
    );
    assert_eq!(w.mana(), before + 750);
    assert_eq!(w.contents(mana).unwrap().charges, 1);
    assert!(
        w.cast_spell_from_item(heal, spell_slot(&w, heal), w.player())
            .unwrap()
            .success
    );
    assert!(w.contents(heal).is_none());
    assert!(w.has_spell_effect("potion_healing"));
    assert_eq!(w.known_spells().count(), 0);
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(fresh.has_spell_effect("potion_healing"));
}

/// Resolve the active actors in each standalone mod and the combined
/// load order, including the fake BN gateway and all nested extra spells.
#[test]
fn every_item_spell_resolves() {
    for (mods, expected) in [
        (&["bn"][..], 1),
        (&["aftershock"], 5),
        (&["Arcana"], 57),
        (&["MagicalNights"], 60),
        (&["Arcana", "aftershock", "MagicalNights"], 120),
    ] {
        let data = catalog(mods);
        let mut w = caster(&data);
        w.enable_senses(crate::Calendar::default()).unwrap();
        w.enable_environment(crate::Calendar::default(), 42)
            .unwrap();
        let mut count = 0;
        for item in data.item_definitions() {
            for action in item.uses.values() {
                if let crate::UseRule::CastSpell(spec) = &action.rule {
                    count += 1;
                    let spell = w.spell(&spec.spell_id).expect("missing item spell");
                    assert!(
                        w.valid_spell_chain(spell),
                        "{mods:?}: {} => {} {:?}",
                        item.id,
                        spec.spell_id,
                        data.spell_fault(&spec.spell_id)
                    );
                }
            }
        }
        assert_eq!(count, expected, "{mods:?}");
    }
}

/// Force a fizzle with a difficult spell and compare it to an otherwise
/// identical no-fail tool that draws on its user instead of its battery.
#[test]
fn a_fizzle_costs_time_and_player_energy_replaces_charges() {
    let mut data=Catalog::from_json(&serde_json::json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
        {"type":"SPELL","id":"tiring","name":"Tiring","description":"x","valid_targets":["self"],
        "effect":"recover_energy","effect_str":"STAMINA","energy_source":"MANA","base_energy_cost":35,
        "base_casting_time":100,"min_damage":50,"difficulty":100,"flags":["NO_HANDS","NO_LEGS"]},
        {"type":"TOOL","id":"fizzle","name":"wand","weight":"200 g","volume":"250 ml",
        "initial_charges":10,"max_charges":10,"charges_per_use":5,
        "use_action":{"type":"cast_spell","spell_id":"tiring"}},
        {"type":"TOOL","id":"focus","name":"focus","weight":"200 g","volume":"250 ml",
        "initial_charges":10,"max_charges":10,"charges_per_use":5,"flags":["USE_PLAYER_ENERGY"],
        "use_action":{"type":"cast_spell","spell_id":"tiring","no_fail":true}}
    ]).to_string()).unwrap();
    data.enable_spell_progression(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods/MagicalNights"),
    )
    .unwrap();
    let mut w = caster(&data);
    let wand = w
        .give_starting_item(data.item_kind("fizzle").unwrap())
        .unwrap();
    let focus = w
        .give_starting_item(data.item_kind("focus").unwrap())
        .unwrap();
    let start = w.mana();
    let failed = w
        .cast_spell_from_item(wand, spell_slot(&w, wand), w.player())
        .unwrap();
    assert!(!failed.success);
    assert_eq!(w.elapsed_moves(), 100);
    assert_eq!(w.power(wand), Some((wand, 10)));
    assert_eq!(w.mana(), start);
    let paid = w
        .cast_spell_from_item(focus, spell_slot(&w, focus), w.player())
        .unwrap();
    assert!(paid.success);
    assert_eq!(w.mana(), start - 35);
    assert_eq!(w.power(focus), Some((focus, 10)));
    assert_eq!(w.known_spells().count(), 0);
}

/// A divine scroll leaves its paper, light, timed event and enchantment.
/// Save after consuming the only copy so validation must follow the chain.
#[test]
fn arcana_scroll_stages_fields_and_restores_followups() {
    let data = catalog(&["Arcana"]);
    let mut w = caster(&data);
    w.enable_senses(crate::Calendar::default()).unwrap();
    w.enable_environment(crate::Calendar::default(), 42)
        .unwrap();
    let kind = data.item_kind("scroll_sun").unwrap();
    let scroll = w.give_starting_item(kind).unwrap();
    let slot = spell_slot(&w, scroll);
    assert!(!w.cast_spell_needs_target(scroll, slot));
    let mut fresh = w.clone();
    let nearby = Point { x: 13, y: 12 };
    let report = w.cast_spell_from_item(scroll, slot, w.player()).unwrap();
    assert!(report.success);
    assert_eq!(w.count(kind), 0);
    assert_eq!(w.count(data.item_kind("scroll_blank").unwrap()), 1);
    assert_eq!(w.field_at(nearby, crate::FieldKind::VeilLight), 1);
    assert!(w.has_spell_effect("adrenaline"));
    assert_eq!(w.timed_events().len(), 1);
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(fresh.field_at(nearby, crate::FieldKind::VeilLight), 1);
    assert_eq!(fresh.spell_effects(), w.spell_effects());
}

/// The heart makes several mutation rolls in one move. Restoring needs
/// the real category, threshold and roll order even after spending blood.
#[test]
fn a_sacramental_heart_replays_each_mutation() {
    let data = catalog(&["Arcana"]);
    let mut w = caster(&data);
    w.enable_mutations(&[]).unwrap();
    w.enable_mutation_progression().unwrap();
    let heart = w
        .give_starting_item(data.item_kind("draconic_heart_mutator").unwrap())
        .unwrap();
    w.set_initial_charge(heart, 10).unwrap();
    w.wield_starting_item(heart).unwrap();
    let mut fresh = w.clone();
    let report = w
        .cast_spell_from_item(heart, spell_slot(&w, heart), w.player())
        .unwrap();
    assert!(report.success);
    assert_eq!(w.tool_charges(heart), Some(5));
    assert!(w.has_mutation("ARCANA_DRAGONCLAWS"));
    assert!(w.has_mutation("ARCANA_INNERHEAT"));
    let saved = w.snapshot().unwrap();
    let mut bad = serde_json::to_value(&saved).unwrap();
    bad["mutations"]["marloss"][0]["op"]["spell"] = "arcana_item_mana_potion".into();
    let error = fresh
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .unwrap_err();
    assert!(
        error.to_string().contains("invalid marloss history"),
        "{error:#}"
    );
    fresh.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(fresh.mutation_scores(), w.mutation_scores());
}

/// Recharge a real mana crystal, install it in the wand and finish it
/// after a reload. The loose mana and the survivor's mana stay separate.
#[test]
fn a_reusable_wand_draws_on_its_loaded_crystal() {
    let data = catalog(&["MagicalNights"]);
    let mut w = caster(&data);
    w.enable_ranged().unwrap();
    let wand = w
        .give_starting_item(data.item_kind("wand_fireball_minor").unwrap())
        .unwrap();
    let cell = w
        .give_starting_item(data.item_kind("small_mana_crystal").unwrap())
        .unwrap();
    let mana = data.item_kind("crystallized_mana").unwrap();
    let loose = w.give_starting_item(mana).unwrap();
    w.wield_starting_item(wand).unwrap();
    let mut fresh = w.clone();
    let slot = spell_slot(&w, wand);
    assert_eq!(
        w.cast_spell_item_denial(wand, slot),
        Some(crate::UseDenial::NeedsCharges(1))
    );
    w.reload_selected(cell, loose, Some(2)).unwrap();
    let mut old = w.clone();
    old.wave = crate::Wave::of_release("0.273.0");
    assert!(old.tool_cell_offer(wand, cell).is_none());
    assert_eq!(old.power(wand), None);
    w.load_tool_cell(wand, cell).unwrap();
    assert_eq!(w.installed_charge(wand), Some((2, 50)));
    let target = Point { x: 20, y: 12 };
    let before = w.mana();
    assert!(w.cast_spell_from_item(wand, slot, target).unwrap().success);
    assert_eq!(w.magazine_load(cell), Some((mana, 1)));
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(fresh.power(wand), Some((cell, 1)));
    assert!(
        fresh
            .cast_spell_from_item(wand, slot, target)
            .unwrap()
            .success
    );
    assert_eq!(fresh.magazine_load(cell), None);
    assert_eq!(fresh.installed_charge(wand), Some((0, 50)));
    assert_eq!(fresh.loose_rounds(loose), Some(98));
    assert_eq!(fresh.mana(), before);
    assert_eq!(
        fresh.cast_spell_item_denial(wand, slot),
        Some(crate::UseDenial::NeedsCharges(1))
    );
}

/// Divine Seal heals on a bare floor. An empty plant transformation
/// must not block the charm's healing and consecration effects.
#[test]
fn a_divine_seal_heals_without_dead_plants() {
    let data = catalog(&["Arcana"]);
    let mut w = caster(&data);
    let charm = w
        .give_starting_item(data.item_kind("divine_sealing_charm").unwrap())
        .unwrap();
    w.set_initial_charge(charm, 1).unwrap();
    assert!(matches!(w.toggle_instance(charm), crate::Outcome::Worn(_)));
    w.injure(crate::BodyPart::ArmL, 25).unwrap();
    let report = w
        .cast_spell_from_item(charm, spell_slot(&w, charm), w.player())
        .unwrap();
    assert!(report.success);
    assert_eq!(report.healed, 25);
    assert_eq!(w.tool_charges(charm), Some(0));
    assert!(w.has_spell_effect("arcana_divine_healing_effects"));
}

/// A destructive scroll still hits monsters on a map without a settlement
/// journal. Breaking a patch of grass must not assume that journal exists.
#[test]
fn a_destruction_scroll_can_hit_without_a_settlement() {
    let data = catalog(&["Arcana"]);
    let mut w = caster(&data);
    let tile = Point { x: 13, y: 12 };
    w.map.rebuild_tile(
        tile,
        Cell {
            terrain: data.terrain("t_grass").unwrap(),
            furniture: None,
        },
    );
    w.enable_senses(crate::Calendar::default()).unwrap();
    w.enable_environment(crate::Calendar::default(), 42)
        .unwrap();
    w.zombies.push(crate::Monster::from_definition(
        1,
        tile,
        data.monster_definition("mon_zombie").unwrap(),
    ));
    let kind = data.item_kind("scroll_destruction").unwrap();
    let scroll = w.give_starting_item(kind).unwrap();
    let report = w
        .cast_spell_from_item(scroll, spell_slot(&w, scroll), w.player())
        .unwrap();
    assert!(report.success);
    assert!(report
        .hits
        .iter()
        .any(|hit| hit.position == tile && hit.damage.dealt > 0));
    assert_eq!(w.map.at(tile).unwrap().terrain.id, "t_grass");
    assert_eq!(w.count(kind), 0);
    assert_eq!(w.count(data.item_kind("scroll_blank").unwrap()), 1);
}

/// Divine Seal renews the eastern grass before cleansing the western
/// resin. Restore both scans in effect order and refuse a reversed record.
#[test]
fn a_seal_replays_two_terrain_scans_in_one_cast() {
    let data = catalog(&["Arcana"]);
    let mut w = caster(&data);
    let resin = Point { x: 9, y: 10 };
    let grass = Point { x: 10, y: 10 };
    for (p, name) in [(resin, "t_floor_resin"), (grass, "t_grass_dead")] {
        w.map.rebuild_tile(
            p,
            Cell {
                terrain: data.terrain(name).unwrap(),
                furniture: None,
            },
        );
    }
    let charm = w
        .give_starting_item(data.item_kind("divine_sealing_charm").unwrap())
        .unwrap();
    w.set_initial_charge(charm, 1).unwrap();
    let mut fresh = w.clone();
    assert!(matches!(w.toggle_instance(charm), crate::Outcome::Worn(_)));
    let report = w
        .cast_spell_from_item(charm, spell_slot(&w, charm), w.player())
        .unwrap();
    assert!(report.success);
    let save = w.snapshot().unwrap();
    let mut bad = serde_json::to_value(&save).unwrap();
    let scans = bad["magic"]["terrain"]["valley"].as_array_mut().unwrap();
    assert_eq!(scans.len(), 2);
    scans.reverse();
    let error = fresh
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("invalid terrain spell history"),
        "{error:#}"
    );
    fresh.restore_snapshot(&save, |_| unreachable!()).unwrap();
    assert_eq!(
        fresh.map.at(resin).unwrap().terrain.id,
        "t_rock_floor_no_roof"
    );
    let grown = &fresh.map.at(grass).unwrap().terrain.id;
    assert!(matches!(grown.as_str(), "t_grass" | "t_moss"));
    assert_eq!(grown, &w.map.at(grass).unwrap().terrain.id);
}
