use super::{Item, World};
use crate::{catalog::checkout::data, Action, Cell, Map, Outcome, Point, Survivor, Wave};

fn kind(name: &str) -> Item {
    data().item_kind(name).unwrap()
}

fn armed(names: &[&str]) -> World<'static> {
    let floor = Cell {
        terrain: data().terrain("t_floor").unwrap(),
        furniture: None,
    };
    let map = Map::from_cells(data(), 8, 5, vec![floor; 40]);
    let mut w = World::new(map, Point { x: 1, y: 2 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.seed_combat(42);
    for &id in names {
        w.give_starting_item(kind(id)).unwrap();
    }
    w.wield_starting_item(1).unwrap();
    w
}

fn saved(w: &World<'_>) -> serde_json::Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(start: &World<'static>, w: &World<'_>) -> World<'static> {
    let mut next = start.clone();
    next.restore_snapshot(
        &serde_json::from_value(saved(w)).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    next
}

/// A broken reservoir spills water in ordinary liquid portions. Break
/// a full water gun and count its loose charges after a checkpoint.
#[test]
fn liquid_gun_load_spills_into_recoverable_ground_portions() {
    let start = armed(&["super_soaker"]);
    let mut w = start.clone();
    let water = kind("water");
    let gun = w.weapon_instance().unwrap();
    w.set_mounted_load(gun, water, 8);
    w.spill_gun(gun).unwrap();
    let w = resume(&start, &w);
    assert_eq!(w.ranged_weapon(gun).unwrap().rounds, 0);
    let charges = w
        .instances()
        .filter(|it| it.kind == water)
        .map(|it| {
            assert_eq!(it.position, Some(w.player));
            assert!(w.loose_rounds(it.id).is_none());
            w.pack_charges(it.id).unwrap()
        })
        .sum::<u16>();
    assert_eq!(charges, 8);
}

/// Two identical guns and packs must stay distinct. Choose the second pack,
/// save before reloading and check that only that pack loses a real round.
#[test]
fn preference_belongs_to_the_gun_and_pack() {
    let start = armed(&[
        "remington_870",
        "remington_870",
        "shot_00",
        "shot_00",
        "9mm",
    ]);
    let mut w = start.clone();
    let old = saved(&w);
    assert!(!old.to_string().contains("preferred_ammo"));
    assert_eq!(
        w.default_ammo_sources()
            .iter()
            .map(|s| s.id)
            .collect::<Vec<_>>(),
        [3, 4]
    );
    assert!(w.select_default_ammo(4).unwrap());
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(w.preferred_ammo(2), None);
    assert_eq!(w.wielded_ranged().unwrap().rounds, 0);
    let chosen = saved(&w);
    for id in [0, 1, 2, 5, u64::MAX] {
        assert!(w.select_default_ammo(id).is_err());
        assert_eq!(saved(&w), chosen);
    }
    let mut restored = resume(&start, &w);
    let rounds = restored.loose_rounds(4).unwrap();
    assert_eq!(restored.preferred_ammo(1), Some(4));
    assert_eq!(restored.apply(Action::Reload), Outcome::Reloaded);
    assert_eq!(restored.loose_rounds(3), Some(rounds));
    assert_eq!(restored.loose_rounds(4), Some(rounds - 1));
    assert_eq!(restored.wielded_ranged().unwrap().rounds, 1);
    assert!(!w.select_default_ammo(4).unwrap());
    assert_eq!(saved(&w), old);
    assert_eq!(saved(&resume(&start, &w)), old);
}

/// An empty magazine is a valid preference, even before the survivor has
/// rounds. A failed reload cannot install it or spend any moves.
#[test]
fn preferred_magazine_waits_for_ammo_and_survives_insertion() {
    let start = armed(&["glock_19", "glockmag", "glockmag", "stanag30"]);
    let mut w = start.clone();
    assert!(w.select_default_ammo(3).unwrap());
    assert!(w.select_default_ammo(4).is_err());
    let before = saved(&w);
    assert_eq!(w.apply(Action::Reload), Outcome::NoAmmo);
    assert_eq!(saved(&w), before);
    w.give_starting_item(kind("9mm")).unwrap();
    assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
    assert_eq!(w.wielded_ranged().unwrap().magazine_id, Some(3));
    let mut restored = resume(&start, &w);
    assert_eq!(restored.preferred_ammo(1), Some(3));
    assert_eq!(restored.apply(Action::Unload), Outcome::Unloaded);
    assert_eq!(restored.magazine_load(3), Some((kind("9mm"), 15)));
    assert_eq!(restored.apply(Action::Reload), Outcome::Reloaded);
    assert_eq!(restored.wielded_ranged().unwrap().magazine_id, Some(3));
}

/// The bow preview and shooting must agree on a quivered or loose arrow.
/// Consuming a selected pack clears it and restores normal draw order.
#[test]
fn reload_and_shoot_obeys_the_selected_pack() {
    let mut w = armed(&["shortbow", "quiver", "arrow_wood", "arrow_wood"]);
    w.load_bandolier(2, 3, 1).unwrap();
    let (held, _) = w.bandolier_load(2).unwrap();
    assert!(w
        .default_ammo_sources()
        .iter()
        .any(|s| s.id == held && s.holder.is_some()));
    let before = w.loose_rounds(4).unwrap();
    w.select_default_ammo(4).unwrap();
    assert_eq!(w.wielded_ranged().unwrap().ammo, Some(kind("arrow_wood")));
    assert_eq!(w.consume_round(), Some(kind("arrow_wood")));
    assert_eq!(w.loose_rounds(4), Some(before - 1));
    assert_eq!(w.bandolier_load(2), Some((held, 1)));
    w.select_default_ammo(held).unwrap();
    assert_eq!(w.consume_round(), Some(kind("arrow_wood")));
    assert_eq!(w.bandolier_load(2), None);
    assert_eq!(w.preferred_ammo(1), None);
    assert_eq!(w.consume_round(), Some(kind("arrow_wood")));
}

/// A preference may be for the next load. Select slugs while buckshot is
/// still in the gun, then unload and verify that the following shot uses slugs.
#[test]
fn a_preference_cannot_mix_rounds_or_use_a_dropped_pack() {
    let start = armed(&["remington_870", "shot_00", "shot_slug"]);
    let mut w = start.clone();
    assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
    w.select_default_ammo(3).unwrap();
    let slugs = w.loose_rounds(3);
    assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
    assert_eq!(w.wielded_ranged().unwrap().ammo, Some(kind("shot_00")));
    assert_eq!(w.loose_rounds(3), slugs);
    assert_eq!(w.apply(Action::Unload), Outcome::Unloaded);
    let mut dropped = w.clone();
    assert_eq!(
        dropped.place_carried(3, 1, dropped.player()),
        Outcome::Dropped(kind("shot_slug"))
    );
    assert!(dropped.select_default_ammo(3).is_err());
    let mut dropped = resume(&start, &dropped);
    assert_eq!(dropped.apply(Action::Reload), Outcome::Reloaded);
    assert_eq!(
        dropped.wielded_ranged().unwrap().ammo,
        Some(kind("shot_00"))
    );
    assert_eq!(dropped.loose_rounds(3), slugs);
    assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
    assert_eq!(w.wielded_ranged().unwrap().ammo, Some(kind("shot_slug")));
    assert_eq!(w.apply(Action::Shoot(Point { x: 4, y: 2 })), Outcome::Fired);
    assert_eq!(w.wielded_ranged().unwrap().rounds, 0);
}

/// Corrupted references must fail atomically. Point a saved preference at
/// its own weapon, another caliber or an unallocated id and restore it.
#[test]
fn invalid_saved_ammo_sources_cannot_replace_the_current_inventory() {
    let mut w = armed(&["remington_870", "shot_00", "9mm"]);
    w.select_default_ammo(2).unwrap();
    let before = saved(&w);
    for id in [0, 1, 3, u64::MAX] {
        let mut changed = before.clone();
        changed["inventory"]["carried"][0]["preferred_ammo"] = id.into();
        let state = serde_json::from_value(changed).unwrap();
        assert!(w.restore_snapshot(&state, |_| unreachable!()).is_err());
        assert_eq!(saved(&w), before);
    }
}

/// Fill just the selected magazine from one of two identical packs. Inserting
/// it into a stowed pistol and ejecting it must leave the wielded gun alone.
#[test]
fn manual_reload_names_every_physical_item_and_charges_each_operation_once() {
    let start = armed(&["glock_19", "glock_19", "glockmag", "glockmag", "9mm", "9mm"]);
    let mut w = start.clone();
    let all = w.loose_rounds(5).unwrap();
    let mass = w.load().weight_mg;
    assert_eq!(
        w.ammo_targets().iter().map(|t| t.id).collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );
    let options = w.reload_offers(4);
    assert_eq!(
        options.iter().map(|o| o.source.id).collect::<Vec<_>>(),
        [5, 6]
    );
    assert_eq!(options[0].quantity, 15);
    let raw = w.handling_cost(4).unwrap() + 100 + 2 * w.round_handling(kind("9mm"), 3) + 300;
    let elapsed = w.elapsed_cost(raw);
    assert_eq!(w.reload_selected(4, 6, Some(3)).unwrap(), raw);
    assert_eq!(w.elapsed_moves(), u64::from(elapsed));
    assert_eq!(w.magazine_load(3), None);
    assert_eq!(w.magazine_load(4), Some((kind("9mm"), 3)));
    assert_eq!(w.loose_rounds(5), Some(all));
    assert_eq!(w.loose_rounds(6), Some(all - 3));
    let mut w = resume(&start, &w);
    let choices = w.reload_offers(2);
    assert_eq!(choices[0].source.id, 4);
    assert!(choices[0].insert && choices[1].insert);
    let before = w.elapsed_moves();
    let cost = w.elapsed_cost(choices[0].moves);
    assert_eq!(w.reload_selected(2, 4, None).unwrap(), choices[0].moves);
    assert_eq!(w.elapsed_moves() - before, u64::from(cost));
    assert_eq!(w.wielded_ranged().unwrap().magazine_id, None);
    assert_eq!(w.ranged_weapon(2).unwrap().magazine_id, Some(4));
    assert_eq!(w.load().weight_mg, mass);
    let mut w = resume(&start, &w);
    assert_eq!(w.unload_selected(2).unwrap(), 56);
    assert_eq!(w.magazine_load(4), Some((kind("9mm"), 3)));
    let saved_before = saved(&w);
    assert!(w.unload_selected(1).is_err());
    assert!(w.unload_selected(2).is_err());
    assert_eq!(saved(&w), saved_before);
    w.reload_selected(3, 5, Some(7)).unwrap();
    assert_eq!(w.unload_selected(3).unwrap(), 200);
    assert_eq!(w.magazine_load(3), None);
    assert_eq!(w.magazine_load(4), Some((kind("9mm"), 3)));
    assert_eq!(w.load().weight_mg, mass);
}

/// Load a pistol with an empty magazine, top it off in place, and swap it.
/// Reject wrong calibers, bogus ids and excessive quantities without changes.
#[test]
fn explicit_magazine_swap_and_rejected_choices_are_atomic() {
    let start = armed(&["glock_19", "glockmag", "glockmag", "9mm", "223", "stanag30"]);
    let mut w = start.clone();
    for (target, source, count) in [
        (1, 4, None),
        (1, 6, None),
        (1, 2, Some(1)),
        (2, 5, None),
        (2, 4, Some(0)),
        (2, 4, Some(16)),
        (0, 2, None),
        (u64::MAX, 4, None),
    ] {
        let before = saved(&w);
        assert!(w.reload_selected(target, source, count).is_err());
        assert_eq!(saved(&w), before);
    }
    assert_eq!(w.reload_selected(1, 2, None).unwrap(), 224);
    assert_eq!(w.wielded_ranged().unwrap().magazine_id, Some(2));
    assert_eq!(w.wielded_ranged().unwrap().rounds, 0);
    w.reload_selected(1, 4, Some(4)).unwrap();
    assert_eq!(w.wielded_ranged().unwrap().rounds, 4);
    w.reload_selected(3, 4, Some(6)).unwrap();
    w.reload_selected(1, 3, None).unwrap();
    assert_eq!(w.magazine_load(2), Some((kind("9mm"), 4)));
    assert_eq!(w.wielded_ranged().unwrap().magazine_id, Some(3));
    assert_eq!(w.wielded_ranged().unwrap().rounds, 6);
    let mut w = resume(&start, &w);
    let before = saved(&w);
    assert!(w.unload_selected(3).is_err());
    assert_eq!(saved(&w), before);
    w.unload_selected(1).unwrap();
    assert_eq!(w.magazine_load(3), Some((kind("9mm"), 6)));
}

/// A bow's reload command chooses the next arrow without drawing it. A tired
/// survivor still has to pay the draw cost and cannot bypass it with reload.
#[test]
fn manual_bow_reload_cannot_bypass_the_draw() {
    let mut w = armed(&["shortbow", "arrow_wood", "arrow_wood"]);
    let shot = Point { x: 3, y: 2 };
    let before = w.shot_preview(shot).unwrap();
    let arrows = w.loose_rounds(3);
    assert!(w.reload_offers(1).iter().all(|o| o.moves == 0));
    assert_eq!(w.reload_selected(1, 3, None).unwrap(), 0);
    assert_eq!(w.preferred_ammo(1), Some(3));
    assert_eq!(w.loose_rounds(3), arrows);
    assert_eq!(w.wielded_ranged().unwrap().rounds, 0);
    assert_eq!(w.shot_preview(shot).unwrap(), before);
    w.survivor.as_mut().unwrap().stamina = 0;
    assert_eq!(w.reload_selected(1, 3, None).unwrap(), 0);
    assert_eq!(w.preferred_ammo(1), None);
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(w.shot_preview(shot), Err(Outcome::TooTired));
}

/// A stored magazine can only be inserted from a worn pouch. Check the
/// physical source, price and weight, then reject the stale id with no work.
#[test]
fn reload_from_a_manually_filled_pouch_requires_wearing_it() {
    let start = armed(&["usp_45", "legpouch_large", "usp45mag", "45_jhp", "glockmag"]);
    let mut w = start.clone();
    w.reload_selected(3, 4, Some(7)).unwrap();
    let raw = w
        .reload_offers(1)
        .into_iter()
        .find(|o| o.source.id == 3)
        .unwrap()
        .moves;
    let from_bag = w.handling_cost(3).unwrap();
    w.holster_item(2, 3).unwrap();
    w.holster_item(2, 5).unwrap();
    assert!(!w.reload_offers(1).iter().any(|o| o.source.id == 3));
    assert!(w.reload_selected(1, 3, None).is_err());
    assert_eq!(
        w.apply(Action::ToggleInstance(2)),
        Outcome::Worn(kind("legpouch_large"))
    );
    let mut w = resume(&start, &w);
    let mass = w.load().weight_mg;
    let choice = w
        .reload_offers(1)
        .into_iter()
        .find(|o| o.source.id == 3)
        .unwrap();
    assert_eq!(choice.source.holder, Some(kind("legpouch_large")));
    assert_eq!(choice.moves, raw - from_bag + 40);
    assert!(!w.ammo_targets().iter().any(|t| t.id == 3));
    let mut dropped = w.clone();
    assert_eq!(
        dropped.apply(Action::ToggleInstance(2)),
        Outcome::Removed(kind("legpouch_large"))
    );
    dropped.place_carried(2, 1, dropped.player());
    dropped.set_item_owner(2, Some("free_merchants")).unwrap();
    assert!(dropped.reload_selected(1, 3, None).is_err());
    assert_eq!(w.reload_selected(1, 3, None).unwrap(), choice.moves);
    let mut w = resume(&start, &w);
    assert_eq!(w.load().weight_mg, mass);
    let gun = w.wielded_ranged().unwrap();
    assert_eq!((gun.magazine_id, gun.rounds), (Some(3), 7));
    assert_eq!(w.nested(2).map(|it| it.id).collect::<Vec<_>>(), [5]);
    let before = saved(&w);
    for id in [3, 5] {
        assert!(w.reload_selected(1, id, None).is_err());
        assert_eq!(saved(&w), before);
    }
}

/// A nearby pile can be used only while it stays reachable and unclaimed.
/// Reload from the second physical pack; its neighbor and position survive.
#[test]
fn manual_reload_checks_floor_ownership_range_and_the_selected_pack() {
    let mut w = armed(&["remington_870"]);
    let near = Point { x: 2, y: 2 };
    let far = Point { x: 3, y: 2 };
    w.place_item(near, kind("shot_00"), 2).unwrap();
    let remote = w.place_single_by_id(far, "shot_00").unwrap();
    let all = w.loose_rounds(3).unwrap();
    assert_eq!(
        w.reload_offers(1)
            .iter()
            .map(|o| o.source.id)
            .collect::<Vec<_>>(),
        [2, 3]
    );
    w.set_item_owner(3, Some("free_merchants")).unwrap();
    let before = saved(&w);
    assert!(w.reload_selected(1, 3, None).is_err());
    assert!(w.reload_selected(1, remote, None).is_err());
    assert_eq!(saved(&w), before);
    w.set_item_owner(3, None).unwrap();
    assert_eq!(w.reload_selected(1, 3, None).unwrap(), 280);
    assert_eq!(w.loose_rounds(2), Some(all));
    assert_eq!(w.loose_rounds(3), Some(all - 1));
    assert_eq!(w.instance(3).unwrap().position, Some(near));
    assert_eq!(w.wielded_ranged().unwrap().rounds, 1);
}

/// Obtain a reachable floor magazine for loading, leave a distant one alone,
/// then eject the loaded magazine to the floor when inventory has no room.
#[test]
fn a_selected_floor_magazine_keeps_its_identity_and_contents() {
    let start = armed(&["glock_19", "9mm"]);
    let mut w = start.clone();
    let near = Point { x: 2, y: 2 };
    let far = Point { x: 3, y: 2 };
    let id = w.place_single_by_id(near, "glockmag").unwrap();
    let remote = w.place_single_by_id(far, "glockmag").unwrap();
    assert!(w.reload_selected(remote, 2, Some(2)).is_err());
    w.reload_selected(id, 2, Some(2)).unwrap();
    assert_eq!(w.instance(id).unwrap().position, None);
    assert_eq!(w.magazine_load(id), Some((kind("9mm"), 2)));
    let mut w = resume(&start, &w);
    w.reload_selected(1, id, None).unwrap();
    w.set_manual_pickup(true);
    w.unload_selected(1).unwrap();
    assert_eq!(w.instance(id).unwrap().position, Some(w.player()));
    assert_eq!(w.magazine_load(id), Some((kind("9mm"), 2)));
    assert_eq!(w.instance(remote).unwrap().position, Some(far));
    w.unload_selected(id).unwrap();
    assert_eq!(w.magazine_load(id), None);
    assert_eq!(w.instance(id).unwrap().position, Some(w.player()));
    assert!(w
        .ground_instances_at(w.player())
        .any(|it| w.loose_rounds(it.id) == Some(2)));
}

/// A real Masterkey accepts one shell per action. Charging or emptying its
/// own barrel must not change the installed rifle magazine or the fire mode.
#[test]
fn manual_reload_can_name_an_underbarrel_gun() {
    let mut start = armed(&["m4a1", "masterkey", "shot_00", "stanag30", "223"]);
    start.prepare_gun_mods().unwrap();
    start.prepare_advanced_gun_mods().unwrap();
    start.install_mod(1, 2);
    let mut w = start.clone();
    w.reload_selected(4, 5, Some(6)).unwrap();
    w.reload_selected(1, 4, None).unwrap();
    let rifle = w.wielded_ranged().unwrap();
    let mode = w.wielded_fire_mode().map(str::to_owned);
    let targets = w.ammo_targets();
    assert!(targets
        .iter()
        .any(|t| t.host == 1 && t.id == 2 && t.capacity == 4));
    let offers = w.reload_offers(2);
    assert_eq!(offers.len(), 1);
    assert_eq!((offers[0].source.id, offers[0].quantity), (3, 1));
    assert!(w.reload_selected(2, 3, Some(2)).is_err());
    w.reload_selected(2, 3, None).unwrap();
    assert_eq!(w.auxiliary_guns(1)[0].rounds, 1);
    let mut w = resume(&start, &w);
    w.unload_selected(2).unwrap();
    assert_eq!(w.auxiliary_guns(1)[0].rounds, 0);
    assert_eq!(w.wielded_ranged(), Some(rifle));
    assert_eq!(w.wielded_fire_mode(), mode.as_deref());
}

/// Install the second charged battery in a flashlight. An inactive tool must
/// use that cell first, keep its charge on reload and return the same id.
#[test]
fn manual_tool_reload_uses_the_real_nested_power_source() {
    let start = armed(&[
        "glock_19",
        "flashlight",
        "light_battery_cell",
        "light_battery_cell",
        "heavy_battery_cell",
    ]);
    let mut w = start.clone();
    w.set_initial_charge(3, 40).unwrap();
    w.set_initial_charge(4, 23).unwrap();
    assert!(w.can_load_tool_cell(2));
    assert!(w.tool_cell_offer(2, 5).is_none());
    let (charge, moves) = w.tool_cell_offer(2, 4).unwrap();
    assert_eq!(charge, 23);
    assert_eq!(w.load_tool_cell(2, 4).unwrap(), moves);
    assert!(!w.can_load_tool_cell(2));
    assert_eq!(w.power(2), Some((4, 23)));
    assert_eq!(w.instance(4), None);
    let mut w = resume(&start, &w);
    assert!(w.drain(4, 5));
    assert_eq!(w.removable_tool_cell(2).unwrap().0, 4);
    w.unload_tool_cell(2).unwrap();
    assert_eq!(w.battery(3).unwrap().charges, 40);
    assert_eq!(w.battery(4).unwrap().charges, 18);
    assert!(w.instance(4).is_some());
    assert_eq!(w.removable_tool_cell(2), None);
}

/// What: embedded-charge non-battery tools reload from both loose ammo packs
/// (`char_forge` + `charcoal`) and liquid containers (`gasoline_lantern` +
/// bottled `gasoline`), respect partial quantities, survive save/reload, and
/// stay gated before `ITEMS_EMBEDDED_TOOL_RELOAD` (`0.258.0`).
/// Why: BN `item::is_reloadable()` allows reloading `TOOL` / `TOOL_ARMOR`
/// items with `max_charges > 0` and non-battery `ammo`, covering 117 items
/// including Arcana's `revenant_crown` (`#529`).
/// How: give a `char_forge` and `gasoline_lantern` drained to 0, reload with
/// `charcoal` and bottled `gasoline`, check `Wave::of_release("0.258.0")`
/// refusal, and verify charges survive snapshot reload.
#[test]
fn embedded_non_battery_tools_reload_from_loose_and_liquid_ammo() {
    let start = armed(&[
        "glock_19",
        "char_forge",
        "charcoal",
        "gasoline_lantern",
        "bottle_plastic",
    ]);
    let mut w = start.clone();
    let forge = 2;
    let charcoal = 3;
    let lantern = 4;
    let bottle = 5;
    w.items.isolate(forge).stored_charges = Some(0);
    w.items.isolate(lantern).stored_charges = Some(0);
    let gas = w.map.catalog().item_kind("gasoline").unwrap();
    w.add_liquid(bottle, gas, 2).unwrap();
    assert!(w.can_reload_embedded_tool(forge));
    assert!(w.can_reload_embedded_tool(lantern));
    let (avail, max_load, _) = w.embedded_tool_offer(forge, charcoal).unwrap();
    assert!(avail > 1 && max_load >= 1);
    assert!(w.embedded_tool_offer(lantern, charcoal).is_none());
    w.reload_embedded_tool(forge, charcoal, Some(2)).unwrap();
    assert_eq!(w.tool_charges(forge), Some(2));
    assert_eq!(w.loose_rounds(charcoal), Some(avail - 2));

    let (l_avail, l_max, _) = w.embedded_tool_offer(lantern, bottle).unwrap();
    assert_eq!((l_avail, l_max), (2, 2));
    w.reload_embedded_tool(lantern, bottle, None).unwrap();
    assert_eq!(w.tool_charges(lantern), Some(2));
    assert!(w.contents(bottle).is_none());

    let snap = w.snapshot().unwrap();
    let mut copy = start;
    copy.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(copy.tool_charges(forge), Some(2));
    assert_eq!(copy.tool_charges(lantern), Some(2));

    // Pre-gate 0.258.0 stays closed (OPEN = 52 on 0.259.0).
    let mut old = w;
    old.wave = crate::Wave::of_release("0.258.0");
    assert!(!old.can_reload_embedded_tool(forge));
    assert!(old.embedded_tool_offer(forge, charcoal).is_none());
}

/// A spare in the bag cannot make room for its predecessor before ejection.
/// Fill 2460 of 2500 ml, then check refusal, cancellation and a ground swap.
#[test]
fn magazine_ejection_checks_space_before_taking_the_spare() {
    use crate::MagazineDisposition::{Cancel, Drop, Store};
    let mut start = armed(&[
        "usp_45",
        "usp45mag",
        "usp45mag",
        "pants_army",
        "police_belt",
        "knife_chef",
        "ear_plugs",
    ]);
    let mut w = start.clone();
    assert_eq!(
        w.apply(Action::ToggleInstance(4)),
        Outcome::Worn(kind("pants_army"))
    );
    w.reload_selected(1, 2, None).unwrap();
    // The setup starts over capacity until the first magazine is in the gun.
    w.set_manual_pickup(true);
    start.set_manual_pickup(true);
    assert_eq!((w.load().volume_ml, w.load().storage_ml), (2460, 2500));
    let old = saved(&w);
    let offer = w.magazine_ejection(1, 3).unwrap();
    assert_eq!((offer.id, offer.rounds, offer.store_moves), (2, 0, None));
    assert!(offer.can_drop);
    assert!(w.swap_magazine(1, 3, Store).is_err());
    assert!(w.swap_magazine(1, 2, Drop).is_err());
    assert!(w.swap_magazine(1, 4, Cancel).is_err());
    assert_eq!(saved(&w), old);
    let before = w.elapsed_moves();
    let expected = u64::from(w.elapsed_cost(offer.reload_moves));
    let mut cancelled = w.clone();
    assert_eq!(
        cancelled.swap_magazine(1, 3, Cancel).unwrap(),
        offer.reload_moves
    );
    assert_eq!(cancelled.elapsed_moves() - before, expected);
    assert_eq!(cancelled.wielded_ranged().unwrap().magazine_id, Some(2));
    assert_eq!(cancelled.instance(3).unwrap().position, None);
    assert_eq!(w.swap_magazine(1, 3, Drop).unwrap(), offer.reload_moves);
    assert_eq!(w.elapsed_moves() - before, expected);
    assert_eq!(w.wielded_ranged().unwrap().magazine_id, Some(3));
    assert_eq!(w.instance(2).unwrap().position, Some(w.player()));
    assert_eq!(w.load().volume_ml, 2210);
    assert_eq!(saved(&resume(&start, &w)), saved(&w));
}

/// With two loaded spares in a worn pouch, only the selected one moves.
/// Compare both destinations and the handling charge after a checkpoint.
#[test]
fn magazine_ejection_keeps_the_selected_pouch_and_round_ids() {
    use crate::MagazineDisposition::{Drop, Store};
    let start = armed(&[
        "usp_45",
        "usp45mag",
        "usp45mag",
        "usp45mag",
        "legpouch_large",
        "45_jhp",
        "45_jhp",
    ]);
    let mut w = start.clone();
    for (mag, pack, rounds) in [(2, 6, 11), (3, 6, 12), (4, 7, 12)] {
        w.reload_selected(mag, pack, Some(rounds)).unwrap();
    }
    let handling = w.handling_cost(2).unwrap();
    assert!(w.magazine_ejection(1, 2).is_none());
    w.reload_selected(1, 2, None).unwrap();
    for mag in [3, 4] {
        w.holster_item(5, mag).unwrap();
    }
    assert_eq!(
        w.apply(Action::ToggleInstance(5)),
        Outcome::Worn(kind("legpouch_large"))
    );
    let offer = w.magazine_ejection(1, 4).unwrap();
    assert_eq!(
        (offer.id, offer.rounds, offer.store_moves),
        (2, 11, Some(handling))
    );
    for (choice, cost, place) in [(Store, handling, None), (Drop, 0, Some(w.player()))] {
        let mut after = w.clone();
        let moves = offer.reload_moves + cost;
        assert_eq!(after.swap_magazine(1, 4, choice).unwrap(), moves);
        let after = resume(&start, &after);
        assert_eq!(
            after.elapsed_moves() - w.elapsed_moves(),
            u64::from(w.elapsed_cost(moves))
        );
        let gun = after.wielded_ranged().unwrap();
        assert_eq!((gun.magazine_id, gun.rounds), (Some(4), 12));
        assert_eq!(after.instance(2).unwrap().position, place);
        assert_eq!(after.magazine_load(2), Some((kind("45_jhp"), 11)));
        assert_eq!(after.magazine_load(3), Some((kind("45_jhp"), 12)));
        assert_eq!(after.nested(5).map(|it| it.id).collect::<Vec<_>>(), [3]);
    }
}

/// What: a worn `WORN_GUN` (`briefcase_smg`) can be aimed, fired, reloaded,
/// and have its preferred ammo selected with empty hands or while holding a
/// non-gun, yields to a wielded gun, reloads cleanly from snapshot, and stays
/// inert on pre-gate waves (`#227`).
/// Why: `firing_weapon_id`, `consume_round`, and `select_default_ammo` checked
/// only `weapon_instance()`, ignoring worn guns.
/// How: equip `briefcase_smg` with `mp5mag`/`9mm`, test reload, `shot_preview`,
/// `consume_round`, `select_default_ammo`, wielding `pockknife` vs `glock_19`,
/// snapshot restore, and `Wave::try_from(gates::WORN_GUN - 1)`.
#[test]
fn worn_gun_fires_reloads_and_respects_gate() {
    let build = |wave| {
        let floor = Cell {
            terrain: data().terrain("t_floor").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data(), 8, 5, vec![floor; 40]);
        let mut w = World::new(map, Point { x: 1, y: 2 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.seed_combat(42);
        for id in ["briefcase_smg", "mp5mag", "9mm", "pockknife", "glock_19"] {
            w.give_starting_item(kind(id)).unwrap();
        }
        w
    };

    let start = build(Wave::CURRENT);
    let mut w = start.clone();
    assert_eq!(
        w.apply(Action::Wear(1)),
        Outcome::Worn(kind("briefcase_smg"))
    );
    assert_eq!(w.firing_weapon_id(), Some(1));
    assert_eq!(w.wielded_ranged().unwrap().weapon, kind("briefcase_smg"));
    assert!(w.select_default_ammo(3).unwrap());
    w.reload_selected(2, 3, Some(10)).unwrap();
    assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
    assert_eq!(w.wielded_ranged().unwrap().rounds, 10);
    assert!(w.shot_preview(Point { x: 4, y: 2 }).is_ok());
    assert_eq!(w.consume_round(), Some(kind("9mm")));
    assert_eq!(w.wielded_ranged().unwrap().rounds, 9);

    let restored = resume(&start, &w);
    assert_eq!(restored.firing_weapon_id(), Some(1));
    assert_eq!(restored.wielded_ranged().unwrap().rounds, 9);

    assert_eq!(
        w.apply(Action::ToggleInstance(4)),
        Outcome::Wielded(kind("pockknife"))
    );
    assert_eq!(w.firing_weapon_id(), Some(1));
    assert_eq!(
        w.apply(Action::ToggleInstance(5)),
        Outcome::Wielded(kind("glock_19"))
    );
    assert_eq!(w.firing_weapon_id(), Some(5));

    let pre = Wave::try_from(crate::world::gates::WORN_GUN - 1).unwrap();
    let mut old = build(pre);
    assert_eq!(
        old.apply(Action::Wear(1)),
        Outcome::Worn(kind("briefcase_smg"))
    );
    assert_eq!(old.firing_weapon_id(), None);
    assert!(old.wielded_ranged().is_none());
}

/// What: quick reload (`:`) prices topping up an inserted magazine with
/// `firing_gun(weapon).reload_time` (adjusted by gunmods) instead of a
/// hardcoded 100 moves, and applies marksmanship (`gun`) to magazine loading
/// and weapon skill (`gun.skill`) to magazine insertion and integral reloads.
/// Why: issue #587 showed `tac50` topping up in 402 moves instead of 752 and
/// `gun:10` + weapon skill 10 giving no speedup on `tac50` or `glock_19`.
/// How: compare skill-0 and skill-10 quick-reload costs on `tac50` (top-up),
/// `glock_19` (empty-mag load + insert and top-up), and `remington_870`
/// (integral shotgun reload).
#[test]
fn quick_reload_uses_gun_reload_time_and_skills() {
    let make = |items: &[&str], skills: &[(&str, u8)]| {
        let mut w = armed(items);
        let mut profile = crate::character::CharacterProfile::valley(Survivor::new(data()), 0);
        for &(skill, level) in skills {
            profile.skills.insert(skill.into(), level);
        }
        w.enable_training(&profile).unwrap();
        w
    };

    // tac50 (`reload: 450`) + tac50mag (`reload_time: 200`): top up 1 round.
    for (skills, expected) in [(&[][..], 752_u32), (&[("gun", 10), ("rifle", 10)][..], 652)] {
        let mut w = make(&["tac50", "tac50mag", "50bmg"], skills);
        assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
        assert_eq!(w.apply(Action::Shoot(Point { x: 2, y: 2 })), Outcome::Fired);
        assert_eq!(w.reload_cost(), Some(expected));
        let before = w.elapsed_moves();
        assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
        assert_eq!(w.elapsed_moves() - before, u64::from(expected));
    }

    // glock_19 (`reload: 100`) + glockmag (`reload_time: 100`): full load + insert and top-up.
    for (skills, full, top_up) in [
        (&[][..], 1830_u32, 300_u32),
        (&[("gun", 10), ("pistol", 10)][..], 1030, 250),
    ] {
        let mut w = make(&["glock_19", "glockmag", "9mm"], skills);
        assert_eq!(w.reload_cost(), Some(full));
        assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
        assert_eq!(w.apply(Action::Shoot(Point { x: 2, y: 2 })), Outcome::Fired);
        assert_eq!(w.reload_cost(), Some(top_up));
    }

    // Integral gun uses weapon skill (`shotgun`) rather than skill 0.
    let base = make(&["remington_870", "shot_00"], &[]);
    let skilled = make(&["remington_870", "shot_00"], &[("shotgun", 10)]);
    let base_cost = base.reload_cost().unwrap();
    let skilled_cost = skilled.reload_cost().unwrap();
    assert!(
        skilled_cost < base_cost,
        "expected shotgun:10 ({skilled_cost}) < skill 0 ({base_cost})"
    );

    // Pre-gate saves keep the original hardcoded 100 and skill-0 replay timing.
    let pre = Wave::try_from(crate::world::gates::W_QUICK_RELOAD_COST - 1).unwrap();
    let mut old_tac = make(
        &["tac50", "tac50mag", "50bmg"],
        &[("gun", 10), ("rifle", 10)],
    );
    old_tac.wave = Some(pre);
    assert_eq!(old_tac.apply(Action::Reload), Outcome::Reloaded);
    assert_eq!(
        old_tac.apply(Action::Shoot(Point { x: 2, y: 2 })),
        Outcome::Fired
    );
    assert_eq!(old_tac.reload_cost(), Some(402));

    let mut old_glock = make(
        &["glock_19", "glockmag", "9mm"],
        &[("gun", 10), ("pistol", 10)],
    );
    old_glock.wave = Some(pre);
    assert_eq!(old_glock.reload_cost(), Some(1830));
}
