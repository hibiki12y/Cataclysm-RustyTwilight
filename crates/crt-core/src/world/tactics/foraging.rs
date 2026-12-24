//! BN `mattack::eat_crop` and `mattack::eat_food` (`src/monattack.cpp`).
//! Foraging monsters eat edible ground food one unit/charge at a time and
//! destroy adjacent planted crops along with their crop records, without
//! touching quest items or the survivor's inventory.

use super::named::{always, declared, AttackText, Handles, NamedAttack, Performed, Plan, Turn};
use super::{distance, World};
use crate::world::{community::QuestEvidence, gates};
use crate::{MonsterAttitude, Point};

/// BN `mattack::eat_crop`: one adjacent `PLANT` square has a 1-in-4 chance to
/// be eaten down to `plant_data.base`, clearing its crop record and any loose
/// non-quest ground items on that square.
pub(super) const EAT_CROP: NamedAttack = NamedAttack {
    handles: Handles::Id("EAT_CROP"),
    wave: gates::COMBAT_FORAGING,
    name: AttackText::new("작물 먹기", "Eat crop"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_crop,
    perform: perform_crop,
    memory: None,
};

/// BN `mattack::eat_food`: eats one unit or charge of an edible ground food
/// (`FOOD`/`DRINK`, `fun >= -20`, not own egg, not on a `PLANT` tile, and for
/// friendly monsters not within distance 2 of the survivor).
pub(super) const EAT_FOOD: NamedAttack = NamedAttack {
    handles: Handles::Id("EAT_FOOD"),
    wave: gates::COMBAT_FORAGING,
    name: AttackText::new("먹이 먹기", "Eat food"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_food,
    perform: perform_food,
    memory: None,
};

fn adjacent_squares(center: Point) -> impl Iterator<Item = Point> {
    (-1_i16..=1).flat_map(move |dy| {
        (-1_i16..=1).filter_map(move |dx| {
            Some(Point {
                x: center.x.checked_add_signed(dx)?,
                y: center.y.checked_add_signed(dy)?,
            })
        })
    })
}

fn is_plant_tile(world: &World<'_>, p: Point) -> bool {
    world
        .map
        .at(p)
        .and_then(|c| c.furniture)
        .is_some_and(|f| f.flags.contains("PLANT"))
}

fn is_protected_item(world: &World<'_>, id: u64) -> bool {
    if world
        .items
        .analysis_files
        .as_ref()
        .is_some_and(|files| files.contains_key(&id))
    {
        return true;
    }
    if world
        .convoy_status()
        .is_some_and(|s| id == s.kit || id == s.issued_card || s.card == Some(id))
    {
        return true;
    }
    world.npcs().any(|npc| {
        npc.quests().any(|q| {
            matches!(
                q.evidence.as_ref(),
                Some(QuestEvidence::Delivery { instance, .. }) if *instance == id
            )
        })
    })
}

fn find_edible_food(world: &World<'_>, slot: usize) -> Option<u64> {
    let index = world.monster_index(slot)?;
    let actor = &world.zombies[index];
    let friendly = actor.attitude(world.player) == MonsterAttitude::Friend;
    let own_egg = world
        .monster_definition(actor.kind)
        .and_then(|def| def.life.breeding.egg.as_deref());
    let data = world.map.catalog();
    for p in adjacent_squares(actor.position) {
        if world.map.at(p).is_none() || is_plant_tile(world, p) {
            continue;
        }
        if friendly && distance(world.player, p) <= 2 {
            continue;
        }
        if let Some(item) = world
            .instances()
            .filter(|it| it.position == Some(p))
            .find(|it| {
                if is_protected_item(world, it.id) {
                    return false;
                }
                let Some(details) = data.food_details(it.kind) else {
                    return false;
                };
                if !matches!(details.category.as_str(), "FOOD" | "DRINK") || details.fun < -20 {
                    return false;
                }
                own_egg.map_or(true, |egg| world.item_id(it.kind) != egg)
            })
        {
            return Some(item.id);
        }
    }
    None
}

fn prepare_crop(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let index = world.monster_index(turn.slot)?;
    let pos = world.zombies[index].position;
    adjacent_squares(pos)
        .into_iter()
        .any(|p| is_plant_tile(world, p))
        .then(Plan::default)
}

fn perform_crop(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[index].position;
    for p in adjacent_squares(pos) {
        if !is_plant_tile(world, p) {
            continue;
        }
        if world.combat_state().rolls.below(4) == 0 {
            world.clear_crop(p);
            let loose: Vec<u64> = world
                .instances()
                .filter(|it| it.position == Some(p) && !is_protected_item(world, it.id))
                .map(|it| it.id)
                .collect();
            for id in loose {
                world.dismiss_item(id);
            }
            return Performed::Yes;
        }
    }
    Performed::No
}

fn prepare_food(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    find_edible_food(world, turn.slot).map(|_| Plan::default())
}

fn perform_food(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some(id) = find_edible_food(world, turn.slot) else {
        return Performed::No;
    };
    world.spend_portion(id);
    world.invalidate_visibility();
    Performed::Yes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::community::{CommunityCatalog, Quest, QuestStatus};
    use crate::{Action, Calendar, Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn catalog() -> Catalog {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2,"flags":["TRANSPARENT","PLOWABLE","PLANTABLE"]},
            {"type":"terrain","id":"t_dirtmound","name":"dirt mound","symbol":"#","move_cost":3,"flags":["TRANSPARENT","PLANTABLE"]},
            {"type":"furniture","id":"f_plant_seed","name":"seed","symbol":".","move_cost_mod":0,
             "flags":["PLANT","GROWTH_SEED"],"plant_data":{"transform":"f_plant_seedling","base":"f_null"}},
            {"type":"furniture","id":"f_plant_seedling","name":"seedling","symbol":",","move_cost_mod":0,
             "flags":["PLANT","GROWTH_SEEDLING"],"plant_data":{"transform":"f_plant_mature","base":"f_null"}},
            {"type":"furniture","id":"f_plant_mature","name":"mature","symbol":"f","move_cost_mod":0,
             "flags":["PLANT","GROWTH_MATURE"],"plant_data":{"transform":"f_plant_harvest","base":"f_null"}},
            {"type":"furniture","id":"f_plant_harvest","name":"harvest","symbol":"F","move_cost_mod":0,
             "flags":["PLANT","GROWTH_HARVEST"],"plant_data":{"transform":"f_null","base":"f_null"}},
            {"type":"COMESTIBLE","id":"apple","name":"apple","symbol":"%","comestible_type":"FOOD",
             "weight":"100 g","volume":"100 ml","calories":100,"quench":10,"fun":5},
            {"type":"COMESTIBLE","id":"corn_seed","name":"corn seed","symbol":",","comestible_type":"FOOD",
             "weight":"10 g","volume":"10 ml","calories":10,"fun":0,
             "seed_data":{"plant_name":"corn","fruit":"apple","grow":"1 day","required_flag":"PLANTABLE"}},
            {"type":"MONSTER_FACTION","name":"","by_mood":""},
            {"type":"MONSTER_FACTION","name":"forager","by_mood":"forager"},
            {"type":"MONSTER","id":"mon_eater","name":"eater","default_faction":"forager",
             "hp":50,"speed":100,"aggression":-100,"morale":100,"vision_day":10,"vision_night":10,
             "melee_dice":0,"volume":"1000 ml","flags":["SEES"],
             "special_attacks":[["EAT_FOOD",1]]},
            {"type":"MONSTER","id":"mon_cropper","name":"cropper","default_faction":"forager",
             "hp":50,"speed":100,"aggression":-100,"morale":100,"vision_day":10,"vision_night":10,
             "melee_dice":0,"volume":"1000 ml","flags":["SEES"],
             "special_attacks":[["EAT_CROP",1]]},
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    }

    fn setup(data: &Catalog) -> World<'_> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".........."; 10],
            "fill_ter": "t_dirt",
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), at(0, 0)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.seed_combat(7);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_lifecycle(7).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_monster_tactics().unwrap();
        w
    }

    /// Checks that a friendly `EAT_FOOD` monster ignores food within distance
    /// 2 of the survivor, but eats food farther away.
    #[test]
    fn friendly_eater_skips_food_near_survivor() {
        let data = catalog();
        let mut w = setup(&data);
        w.spawn_monster(at(1, 0), "mon_eater").unwrap();
        w.zombies[0].timers.friendly_until = Some(u64::MAX);
        let near = w.place_single_by_id(at(2, 0), "apple").unwrap();
        for _ in 0..3 {
            w.apply(Action::Wait);
        }
        assert!(w.instance(near).is_some());

        w.spawn_monster(at(5, 5), "mon_eater").unwrap();
        w.zombies[1].timers.friendly_until = Some(u64::MAX);
        let far = w.place_single_by_id(at(6, 5), "apple").unwrap();
        w.apply(Action::Wait);
        assert!(w.instance(far).is_none());
    }

    /// Checks that a `QuestEvidence::Delivery` food item is never eaten by
    /// `EAT_FOOD` and never cleared by `EAT_CROP`, while survivor inventory
    /// stays untouched.
    #[test]
    fn foraging_protects_quest_delivery_items() {
        let data = catalog();
        let mut w = setup(&data);
        let comm = CommunityCatalog::from_json(
            &json!([
                {"type":"faction","id":"camp","name":"camp","likes_u":0,"respects_u":0,"known_by_u":true,"size":10,"power":10,"food_supply":100,"wealth":100},
                {"type":"npc_class","id":"helper","name":"helper","job_description":"helper"},
                {"type":"npc","id":"test","name_suffix":"test","class":"helper","faction":"camp"},
                {"type":"MISSION_DEFINITION","id":"MISSION_FOOD_TEST","name":"Food",
                 "goal":"MGOAL_FIND_ITEM","item":"apple","difficulty":1}
            ])
            .to_string(),
        )
        .unwrap();
        w.enable_community(&comm).unwrap();
        let giver = w.spawn_npc("test", at(0, 1)).unwrap();

        let quest_apple = w.place_single_by_id(at(6, 5), "apple").unwrap();
        w.npc_mut(giver).quest = Some(Quest {
            native_uid: None,
            followup_of: None,
            id: "MISSION_FOOD_TEST".to_owned(),
            status: QuestStatus::Active,
            kills: 0,
            deadline: None,
            accepted_at: None,
            evidence: Some(QuestEvidence::Delivery {
                zone: w.active_zone().to_owned(),
                position: at(6, 5),
                instance: quest_apple,
            }),
        });
        w.spawn_monster(at(5, 5), "mon_eater").unwrap();
        for _ in 0..5 {
            w.apply(Action::Wait);
        }
        assert!(w.instance(quest_apple).is_some());

        // Also check EAT_CROP leaves a delivery item resting on the plant tile.
        let crop_pos = at(1, 0);
        let seed = w.place_single_by_id(at(1, 1), "corn_seed").unwrap();
        w.apply(Action::Pickup(seed));
        w.sow(crop_pos, seed).unwrap();
        let quest_on_crop = w.place_single_by_id(crop_pos, "apple").unwrap();
        w.npc_mut(giver).quest = Some(Quest {
            native_uid: None,
            followup_of: None,
            id: "MISSION_FOOD_TEST".to_owned(),
            status: QuestStatus::Active,
            kills: 0,
            deadline: None,
            accepted_at: None,
            evidence: Some(QuestEvidence::Delivery {
                zone: w.active_zone().to_owned(),
                position: crop_pos,
                instance: quest_on_crop,
            }),
        });
        w.spawn_monster(at(2, 0), "mon_cropper").unwrap();
        let mut eaten = false;
        for _ in 0..40 {
            w.apply(Action::Wait);
            if w.crop_at(crop_pos).is_none() {
                eaten = true;
                break;
            }
        }
        assert!(eaten, "crop should be eaten");
        assert!(w.instance(quest_on_crop).is_some());
    }
}
