//! Cover the BN lead across an imported pair of stairs. Running the same
//! moves after restoring each intermediate world checks physical identity.
use super::*;
use crt_core::{
    overmap::Vertical::{self, Down, Up},
    Action::Step,
    Direction::{East, West},
    LeashAction::{Attach, Lead, Remove, Tie},
    Outcome, PetBagAction, PetBagSlot,
};
fn effect(id: &str) -> Value {
    json!({"12":{"eff_type":id,"bp":"num_bp","duration":1,"permanent":true,"intensity":1}})
}
fn dog() -> Value {
    json!({"typeid":"mon_dog","pos_abs":[-6,-7,0],"unique_name":"Cedar",
        "hp":19,"speed":100,"friendly":-1,"tied_item":{"typeid":"rope_6"},
        "effects":{"pet":effect("pet"),"leashed":effect("leashed"),"led_by_leash":effect("led_by_leash")}})
}
fn column(dir: Vertical, mut pet: Value) -> Files {
    let files = native_column();
    let level = if dir == Down { 0 } else { -1 };
    let cellar = files.0.join("maps/-1.-1.-1/-1.-1.-1.map");
    fs::write(
        cellar,
        json!([{"version":30,"coordinates":[-1,-1,-1],
        "terrain":[["t_floor",65],"t_stairs_up",["t_floor",78]]}])
        .to_string(),
    )
    .unwrap();
    pet["pos_abs"][2] = json!(level);
    actors(&files, json!([pet]));
    edit_native(&files, "test.sav", |b| {
        b["player"]["abs_pos"][2] = json!(level);
        b["player"]["worn"] = json!([{"typeid":"backpack"}]);
        b["player"]["inv"] = json!([{"typeid":"rope_6_plastic"},{"typeid":"rock","charges":1}]);
    });
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["abs_pos"] = json!([-10, -10, -1])
    });
    files
}
fn legacy(s: &BnSave) -> World<'static> {
    let mut w = trained(s);
    w.enable_native_animal_followers().unwrap();
    w.enable_native_pet_leashes().unwrap();
    w.enable_native_pet_orders().unwrap();
    w.enable_native_pet_bags().unwrap();
    w.enable_native_pet_storage().unwrap();
    w
}
fn game(s: &BnSave) -> World<'static> {
    let mut w = legacy(s);
    w.enable_native_pet_stairs().unwrap();
    w
}
fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn copy(s: &BnSave, w: &World<'_>) -> World<'static> {
    let mut next = game(s);
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(w), state(&next));
    next
}
fn walk(w: &mut World<'_>) {
    assert_eq!(w.apply(Step(West)), Outcome::Moved);
}
fn parked(w: &World<'_>) -> Point {
    let data = state(w);
    let area = data["zones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "valley")
        .unwrap();
    let actor = &area["monsters"][0];
    assert_ne!(actor["position"], area["player"]);
    serde_json::from_value(actor["position"].clone()).unwrap()
}

/// Neither a reversal nor a long wait can bring the pet through the
/// owner. Step away twice and verify each stair endpoint in both directions.
#[test]
fn led_pet_crosses_only_after_the_survivor_clears_the_stair() {
    for dir in [Down, Up] {
        let s = column(dir, dog()).load().unwrap();
        let mut w = game(&s);
        let at = w.player();
        let start = w.monsters()[0].position;
        assert_eq!(w.native_stair_animals_staying(), Some(1));
        w.travel_native(dir).unwrap();
        assert!(w.monsters().is_empty());
        w.advance_time(400).unwrap();
        let mut w = copy(&s, &w);
        assert_eq!(parked(&w), start);
        walk(&mut w);
        let mut w = copy(&s, &w);
        assert_eq!(parked(&w), at);
        w.advance_time(400).unwrap();
        assert_eq!(parked(&w), at);
        walk(&mut w);
        let w = copy(&s, &w);
        assert_eq!(w.monsters().len(), 1);
        let pet = &w.monsters()[0];
        assert_eq!(pet.position, at);
        assert_eq!(w.monster_origin(pet), ("valley", 0));
        assert_eq!(w.pet_display_name(pet), Some("Cedar"));
        assert!(w.pet_leash(pet).unwrap().leading);
        assert_eq!(w.kills(), 0);
    }
}

/// A player-fitted leash and a stowed stone stay with one animal while
/// the source map is parked. Each item can be recovered exactly once.
#[test]
fn led_pet_carries_its_real_equipment_and_name_across_floors() {
    let mut pet = dog();
    pet["storage_item"] = json!({"typeid":"fanny"});
    let s = column(Down, pet).load().unwrap();
    let mut w = game(&s);
    w.rename_pet(East, "보리").unwrap();
    w.interact_pet_leash(East, Remove).unwrap();
    let rope = held(&w, "rope_6_plastic");
    let rock = held(&w, "rock");
    w.interact_pet_leash(East, Attach(rope)).unwrap();
    w.interact_pet_leash(East, Lead).unwrap();
    w.interact_pet_bag(East, PetBagAction::Store(rock)).unwrap();
    w.travel_native(Down).unwrap();
    walk(&mut w);
    let mut w = copy(&s, &w);
    assert!(w.cargo_item(rope).is_some() && w.cargo_item(rock).is_some());
    walk(&mut w);
    w.advance_time(100).unwrap();
    let mut w = copy(&s, &w);
    let actor = &w.monsters()[0];
    assert_eq!(w.pet_display_name(actor), Some("보리"));
    assert_eq!(w.mission_monster_name(actor), Some("Cedar"));
    assert_eq!(w.pet_leash(actor).unwrap().rope, Some(rope));
    assert_eq!(
        w.pet_bag(actor).unwrap().contents[0].slot,
        PetBagSlot::Stored(rock)
    );
    w.interact_pet_bag(East, PetBagAction::Take(PetBagSlot::Stored(rock)))
        .unwrap();
    w.interact_pet_leash(East, Remove).unwrap();
    let w = copy(&s, &w);
    assert_eq!(held(&w, "rock"), rock);
    assert_eq!(held(&w, "rope_6_plastic"), rope);
    assert!(w.cargo_item(rope).is_none() && w.cargo_item(rock).is_none());
}

/// A rope alone, a tied lead and the old campaign rules all leave the
/// dog on the departure floor. Mixed versions fail without moving it.
#[test]
fn led_pet_stairs_require_a_held_free_lead_and_matching_rules() {
    for tied in [false, true] {
        let mut actor = dog();
        if !tied {
            actor["effects"]
                .as_object_mut()
                .unwrap()
                .remove("led_by_leash");
        }
        let s = column(Down, actor).load().unwrap();
        let mut w = game(&s);
        let mut old = legacy(&s);
        assert!(w.native_pet_stairs_enabled() && !old.native_pet_stairs_enabled());
        assert!(w.enable_native_pet_stairs().is_err());
        assert!(old
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .is_err());
        assert!(w
            .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
            .is_err());
        if tied {
            w.interact_pet_leash(East, Tie).unwrap();
        }
        for mut world in [w, old] {
            let start = world.monsters()[0].position;
            world.travel_native(Down).unwrap();
            walk(&mut world);
            walk(&mut world);
            world.advance_time(400).unwrap();
            assert!(world.monsters().is_empty());
            assert_eq!(parked(&world), start);
        }
    }
}

/// An enclosed departure stair has no valid path. The animal stays on
/// its side of the wall even after the owner walks away and waits.
#[test]
fn led_pet_cannot_walk_through_a_wall_to_the_stairs() {
    let mut pet = dog();
    pet["pos_abs"][0] = json!(-5);
    let files = column(Down, pet);
    let mut cells = vec!["t_floor"; 144];
    for y in 4..=6 {
        for x in 4..=6 {
            cells[12 * y + x] = "t_wall";
        }
    }
    cells[65] = "t_stairs_down";
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],"terrain":cells}]));
    let s = files.load().unwrap();
    let mut w = game(&s);
    let start = w.monsters()[0].position;
    w.travel_native(Down).unwrap();
    walk(&mut w);
    walk(&mut w);
    w.advance_time(400).unwrap();
    let w = copy(&s, &w);
    assert!(w.monsters().is_empty());
    assert_eq!(parked(&w), start);
}

/// Imported stairs bring the hauled items to the other floor.
#[test]
fn a_haul_goes_down_imported_stairs() {
    for dir in [Down, Up] {
        let s = column(dir, dog()).load().unwrap();
        let mut w = game(&s);
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        let rock = held(&w, "rock");
        let here = w.player();
        w.apply(crt_core::Action::Drop {
            id: rock,
            count: 1,
            position: here,
        });
        assert!(w.toggle_haul().unwrap());
        w.travel_native(dir).unwrap();
        assert_eq!(w.instance(rock).unwrap().position, Some(w.player()));
        assert!(w.hauling());
    }
}
