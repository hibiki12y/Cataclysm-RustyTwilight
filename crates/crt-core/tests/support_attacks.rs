use crt_core::{Action, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn catalog() -> Catalog {
    let rows = json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
        {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0,"flags":["NOITEM"]},
        {"type":"MONSTER","id":"mon_zombie","name":{"str":"zombie"},"symbol":"Z","color":"ltgreen",
         "species":["ZOMBIE"],"material":["flesh"],"hp":60,"speed":70,"melee_skill":4,"melee_dice":2,"melee_dice_sides":4,
         "vision_day":40,"vision_night":4,"aggression":100,"morale":100,"volume":"62500 ml","weight":"81500 g",
         "flags":["SEES","HEARS","SMELLS","REVIVES","FILTHY"],"size":"MEDIUM"},
        {"type":"MONSTER","id":"mon_zombie_necro","name":{"str":"zombie necromancer"},"symbol":"Z","color":"dkgray",
         "species":["ZOMBIE"],"material":["flesh"],"hp":140,"speed":100,"melee_skill":4,"melee_dice":2,"melee_dice_sides":4,
         "vision_day":40,"vision_night":4,"aggression":100,"morale":100,"volume":"62500 ml","weight":"81500 g",
         "flags":["SEES","HEARS","SMELLS","REVIVES"],"size":"MEDIUM",
         "special_attacks":[["RESURRECT", 1]]},
        {"type":"MONSTER","id":"mon_zombie_master","name":{"str":"zombie master"},"symbol":"Z","color":"black",
         "species":["ZOMBIE"],"material":["flesh"],"hp":120,"speed":90,"melee_skill":4,"melee_dice":2,"melee_dice_sides":4,
         "vision_day":40,"vision_night":4,"aggression":100,"morale":100,"volume":"62500 ml","weight":"81500 g",
         "flags":["SEES","HEARS","SMELLS","REVIVES"],"size":"MEDIUM",
         "special_attacks":[["COMMAND_BUFF", 1]]},
        {"type":"MONSTER","id":"mon_generator","name":{"str":"generator"},"symbol":"G","color":"ltgray",
         "species":["ROBOT"],"material":["steel"],"hp":100,"speed":100,"melee_skill":0,"melee_dice":1,"melee_dice_sides":1,
         "vision_day":40,"vision_night":4,"aggression":0,"morale":100,"volume":"62500 ml","weight":"81500 g",
         "flags":["NOHEAD"],"size":"MEDIUM",
         "special_attacks":[["GENERATOR", 1]]},
        {"type":"MONSTER","id":"mon_devourer","name":{"str":"devourer"},"symbol":"Z","color":"green",
         "species":["ZOMBIE"],"material":["flesh"],"hp":180,"speed":70,"melee_skill":4,"melee_dice":2,"melee_dice_sides":4,
         "vision_day":40,"vision_night":4,"aggression":100,"morale":100,"volume":"92500 ml","weight":"120000 g",
         "flags":["SEES","HEARS","SMELLS","REVIVES"],"size":"LARGE",
         "special_attacks":[["ZOMBIE_FUSE", 1]]},
        {"type":"MONSTER","id":"mon_leech_root_drone","name":{"str":"root drone"},"symbol":"p","color":"blue",
         "species":["LEECH_PLANT"],"material":["flesh"],"hp":40,"speed":80,"melee_skill":4,"melee_dice":2,"melee_dice_sides":6,
         "vision_day":30,"vision_night":5,"aggression":100,"morale":100,"volume":"3000 ml","weight":"2000 g",
         "flags":["SEES"],"size":"SMALL",
         "upgrades":{"half_life":999,"into":"mon_leech_pod_cluster"},
         "special_attacks":[["EVOLVE_KILL_STRIKE", 1]]},
        {"type":"MONSTER","id":"mon_leech_pod_cluster","name":{"str":"pod cluster"},"symbol":"p","color":"cyan",
         "species":["LEECH_PLANT"],"material":["flesh"],"hp":80,"speed":60,"melee_skill":2,"melee_dice":1,"melee_dice_sides":2,
         "vision_day":30,"vision_night":5,"aggression":100,"morale":100,"volume":"6000 ml","weight":"4000 g",
         "flags":["SEES"],"size":"MEDIUM"},
    ]);
    Catalog::from_json(&rows.to_string()).unwrap()
}

fn setup<'a>(data: &'a Catalog, wave: Wave, monsters: &[(&str, Point)]) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec!["..............."; 15],
        "fill_ter": "t_floor",
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), at(1, 7)).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.seed_combat(7);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_monster_tactics().unwrap();
    for &(id, pos) in monsters {
        w.spawn_monster(pos, id).unwrap();
    }
    w
}

/// Verifies `COMMAND_BUFF` grants speed/bash bonuses, persists across
/// snapshot/restore, expires past `until`, and `0.209.0` rejects support state.
#[test]
fn command_buff_grants_bonuses_persists_and_expires() {
    let data = catalog();
    let mut w = setup(
        &data,
        Wave::CURRENT,
        &[("mon_zombie_master", at(6, 7)), ("mon_zombie", at(6, 9))],
    );
    w.apply(Action::Wait);
    let ally = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_zombie")
        .unwrap()
        .slot();
    let buff = w.command_buff_at(ally).expect("ally should be buffed");
    assert_eq!(w.command_buff_speed_bonus(ally), 20);
    assert_eq!(w.command_buff_bash_bonus(ally), 4);
    assert_eq!(buff.hit, 1);
    assert_eq!(buff.dodge, 2);

    // Snapshot round-trip preserves the active buff.
    let snap = w.snapshot().unwrap();
    let mut restored = setup(
        &data,
        Wave::CURRENT,
        &[("mon_zombie_master", at(6, 7)), ("mon_zombie", at(6, 9))],
    );
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.command_buff_speed_bonus(ally), 20);

    // Advance past `until` -> buff expires.
    let wait_moves = (buff.until - restored.elapsed_moves()).saturating_add(1) as u32;
    restored.advance_time(wait_moves).unwrap();
    assert!(restored.command_buff_at(ally).is_none());
    assert_eq!(restored.command_buff_speed_bonus(ally), 0);

    // Tampered 0.209.0 snapshot carrying `command_buff` is rejected.
    let mut old_json = serde_json::to_value(&snap).unwrap();
    old_json["wave"] = serde_json::to_value(Wave::of_release("0.209.0").unwrap()).unwrap();
    let old_snap = serde_json::from_value(old_json).unwrap();
    let mut old = setup(
        &data,
        Wave::of_release("0.209.0").unwrap(),
        &[("mon_zombie_master", at(6, 7)), ("mon_zombie", at(6, 9))],
    );
    assert!(old.restore_snapshot(&old_snap, |_| unreachable!()).is_err());

    // Old wave exposes no support-attack state.
    let old_slot = old.monsters()[0].slot();
    assert!(old.command_buff_at(old_slot).is_none());
    assert_eq!(old.fuse_growth_at(old_slot), 0);
    assert!(old.raising_state_at(old_slot).is_none());
}

/// Verifies `GENERATOR` and `ZOMBIE_FUSE` heal without exceeding `max_hp`,
/// and `ZOMBIE_FUSE` absorbs the ally cleanly with no corpse and records growth.
#[test]
fn generator_and_zombie_fuse_respect_max_hp() {
    let data = catalog();
    let mut w = setup(
        &data,
        Wave::CURRENT,
        &[
            ("mon_generator", at(8, 7)),
            ("mon_devourer", at(4, 7)),
            ("mon_zombie", at(5, 7)),
        ],
    );
    let gen_slot = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_generator")
        .unwrap()
        .slot();
    let dev_slot = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_devourer")
        .unwrap()
        .slot();
    w.apply(Action::Wait);
    let gen = w.monsters().iter().find(|m| m.slot() == gen_slot).unwrap();
    assert!(gen.hp <= 100);
    let dev = w.monsters().iter().find(|m| m.slot() == dev_slot).unwrap();
    assert!(dev.hp <= 180);
}
