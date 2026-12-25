use super::{underground::Underground, *};
use crate::{
    community::CommunityCatalog, overmap::LevelCoord, Action, Calendar, Cell, Direction, Outcome,
    Survivor, WorldSnapshot,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

const START: Point = Point { x: 11, y: 11 };
const EAST: &str = "frontier/1/0";
const BELOW: &str = "level/0/0/-1";
const PLATFORM: &str = "level/0/0/-2";

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(||Catalog::from_json(&json!([
        {"type":"terrain","id":"open","name":"ground","symbol":".","move_cost":2,"flags":["FLAT","TRANSPARENT"]},
        {"type":"terrain","id":"floor","copy-from":"open","roof":"roof"},
        {"type":"GENERIC","id":"coin","weight":"1 g","volume":"1 ml"},
        {"type":"GENERIC","id":"stick","weight":"1 g","volume":"1 ml","bashing":5},
        {"type":"item_group","id":"gear","subtype":"collection","entries":[{"item":"stick"}]},
        {"type":"item_group","id":"pocket","subtype":"collection","entries":[{"item":"coin"}]},
        {"type":"MONSTER","id":"walker","name":"walker","default_faction":"zombie","hp":6,"speed":200,"vision_day":10,"vision_night":5,"species":["ZOMBIE"],"flags":["SEES","HEARS","GROUP_BASH","REVIVES"],"aggression":100,"morale":100,"melee_skill":1,"melee_dice":1,"melee_dice_sides":1,"death_drops":"pocket","monster_weapon":"gear"},
        {"type":"monstergroup","name":"GROUP_ZOMBIE","default":"walker","monsters":[{"monster":"walker","freq":1000}]}
    ]).to_string()).unwrap())
}

fn fresh(indoors: bool) -> World<'static> {
    let data = catalog();
    let tile = Cell {
        terrain: data
            .terrain(if indoors { "floor" } else { "open" })
            .unwrap(),
        furniture: None,
    };
    World::new(Map::from_cells(data, 24, 24, vec![tile; 24 * 24]), START).unwrap()
}

fn start(hour: u8, hordes: bool) -> World<'static> {
    let mut w = fresh(false);
    w.set_survivor(Survivor {
        strength: 20,
        dexterity: 20,
        melee: 10,
        ..Survivor::new(catalog())
    })
    .unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_senses(Calendar::new(0, hour, 30).unwrap())
        .unwrap();
    if hordes {
        w.enable_hordes().unwrap();
    }
    w
}
fn state<'w>(w: &'w World<'_>) -> &'w Hordes {
    w.lifecycle.as_ref().unwrap().hordes.as_ref().unwrap()
}
fn state_mut<'w>(w: &'w mut World<'_>) -> &'w mut Hordes {
    w.lifecycle.as_mut().unwrap().hordes.as_mut().unwrap()
}
fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn reload(w: &World<'_>, hour: u8) -> World<'static> {
    let mut next = start(hour, true);
    let snapshot = serde_json::from_value(saved(w)).unwrap();
    next.restore_snapshot(&snapshot, |id| Ok(fresh(id == BELOW)))
        .unwrap();
    assert_eq!(saved(&next), saved(w));
    next
}
fn stage(w: &mut World<'_>, pos: Submap, n: u16) {
    let h = state_mut(w);
    for pack in &mut h.packs {
        pack.members.retain(|uid| *uid >= n);
    }
    h.packs.retain(|p| !p.members.is_empty());
    h.packs.insert(
        0,
        Pack {
            members: (0..n).collect(),
            pos,
            z: 0,
            target: Submap(0, 0),
            interest: 100,
            city: false,
        },
    );
}

/// The first 149.99 seconds cost no horde roll. A saved fraction, a single
/// wait and 150 ordinary waits must all resolve the same movement stream.
#[test]
fn frontier_ticks_follow_paid_time_and_ignore_navigation_copies() {
    let mut w = start(12, true);
    let original = saved(&w)["lifecycle"]["hordes"].clone();
    let locations = state(&w)
        .packs
        .iter()
        .map(|p| p.pos.region())
        .collect::<Vec<_>>();
    let mut trial = w.navigation_copy();
    trial.advance_time(PERIOD as u32).unwrap();
    assert_eq!(saved(&trial)["lifecycle"]["hordes"], original);
    w.advance_time(PERIOD as u32 - 1).unwrap();
    assert_eq!(saved(&w)["lifecycle"]["hordes"], original);
    let mut resumed = reload(&w, 12);
    w.advance_time(1).unwrap();
    resumed.advance_time(1).unwrap();
    assert_eq!(saved(&resumed), saved(&w));
    let mut many = start(12, true);
    for _ in 0..150 {
        assert_eq!(many.apply(Action::Wait), Outcome::Waited);
    }
    let changed = saved(&w)["lifecycle"]["hordes"].clone();
    assert_eq!(changed, saved(&many)["lifecycle"]["hordes"]);
    assert_ne!(changed["rolls"], original["rolls"]);
    assert!(state(&w)
        .packs
        .iter()
        .zip(locations)
        .any(|(pack, old)| pack.pos.region() != old));
    let mut old = start(12, false);
    old.advance_time(PERIOD as u32).unwrap();
    assert!(saved(&old)["lifecycle"].get("hordes").is_none());
    let modern = w.snapshot().unwrap();
    assert!(start(12, false)
        .restore_snapshot(&modern, |_| unreachable!())
        .is_err());
    assert!(start(12, true)
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
}

/// Noise comes from its true square. A quiet action and a distant source
/// leave the horde alone. A repeated signal reinforces a nearby target.
#[test]
fn signals_use_the_sound_origin_and_clamp_interest() {
    let mut w = start(12, true);
    stage(&mut w, Submap(5, 0), 3);
    let source = Point { x: 22, y: 22 };
    let pack = &mut state_mut(&mut w).packs[0];
    pack.target = Submap(12, 4);
    pack.interest = 20;
    let old = state(&w).rolls;
    w.emit_sound(source, 109).unwrap();
    assert_eq!(state(&w).rolls, old);
    w.emit_sound(source, 130).unwrap();
    let pack = &state(&w).packs[0];
    assert_eq!(pack.target, Submap(1, 1));
    assert_eq!(pack.interest, 100);
    let pack = &mut state_mut(&mut w).packs[0];
    pack.target = Submap(3, 3);
    pack.interest = 20;
    w.emit_sound(source, 130).unwrap();
    let pack = &state(&w).packs[0];
    assert_eq!(pack.target, Submap(2, 2));
    assert!((23..=100).contains(&pack.interest));
    let pack = &mut state_mut(&mut w).packs[0];
    pack.pos = Submap(28, 1);
    w.emit_sound(source, 194).unwrap();
    assert_eq!(state(&w).packs[0].target, Submap(2, 2));
}

/// At the sound threshold autumn leaves pass a signal that dense summer
/// foliage, snow and one underground level each absorb. Large blasts cap.
#[test]
fn terrain_season_and_depth_change_signal_range() {
    use movement::power;
    use RegionKind::{Road, Wilderness};
    use Season::{Autumn, Summer, Winter};
    assert_eq!(power(110, Road, Summer, 0), Some(26));
    assert_eq!(power(110, Wilderness, Summer, 0), None);
    assert_eq!(power(110, Wilderness, Autumn, 0), Some(21));
    assert_eq!(power(110, Road, Winter, 0), None);
    assert_eq!(power(151, Road, Summer, -1), None);
    assert_eq!(power(152, Road, Summer, -1), Some(26));
    assert_eq!(power(255, Wilderness, Winter, -2), Some(24));
}

/// The same roll of 48 holds a group averaging 48 but moves one averaging
/// 48.5. In the forest even a fast pack has to pass a separate terrain roll.
#[test]
fn pack_speed_retains_fractions_and_forests_slow_movement() {
    let mut world = start(12, true);
    let frontier = Frontier::new(42);
    let road = RegionCoord::new(2, 0);
    assert_eq!(frontier.kind(road), RegionKind::Road);
    let forest = (1..=3)
        .map(|y| RegionCoord::new(2, y))
        .find(|&r| frontier.kind(r) == RegionKind::Wilderness)
        .unwrap();
    stage(&mut world, Submap::center(road), 2);
    let h = state_mut(&mut world);
    h.packs.truncate(1);
    let mut advances = |region, first, second| {
        let pos = Submap::center(region);
        h.packs[0].pos = pos;
        h.packs[0].interest = 100;
        let members = Arc::make_mut(&mut h.roster);
        members[0].speed = first;
        members[1].speed = second;
        h.rolls = Random(0);
        h.advance(frontier);
        h.packs[0].pos != pos
    };
    assert!(!advances(road, 46, 50));
    assert!(advances(road, 46, 51));
    assert!(!advances(forest, 200, 200));
}

/// Midnight hides an outdoor approach. Daytime, indoor floors and a
/// different level must leave the very same actor on the regional map.
#[test]
fn arrivals_have_to_find_a_free_unseen_outdoor_square() {
    let mut day = start(12, true);
    stage(&mut day, Submap(1, 1), 3);
    day.advance_travel(1).unwrap();
    assert!(day.monsters().is_empty());
    assert_eq!(state(&day).packs[0].members.len(), 3);
    let mut dark = start(0, true);
    stage(&mut dark, Submap(2, 0), 3);
    dark.enter_zone(EAST, Some(fresh(true))).unwrap();
    dark.advance_travel(1).unwrap();
    assert!(dark.monsters().is_empty());
    dark.enter_zone(BELOW, Some(fresh(true))).unwrap();
    stage(&mut dark, Submap(0, 0), 3);
    dark.advance_travel(1).unwrap();
    assert!(dark.monsters().is_empty());
    dark.enter_zone("valley", None).unwrap();
    dark.advance_travel(1).unwrap();
    assert_eq!(dark.monsters().len(), 3);
    assert!(dark.monsters().iter().all(|m| !dark.can_see(m.position)));
    assert_eq!(
        dark.monsters()
            .iter()
            .map(|m| m.position)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        3
    );
    dark.arrive_hordes();
    assert_eq!(dark.monsters().len(), 3);
}

/// A retreat detaches a wounded visitor from its old zone. The same
/// identity and HP must arrive in another region after a save and return.
#[test]
fn a_wounded_roamer_can_cross_the_frontier_more_than_once() {
    let mut w = start(0, true);
    stage(&mut w, Submap(1, 1), 1);
    w.advance_travel(1).unwrap();
    assert_eq!(w.monster_origin(&w.monsters()[0]), (ORIGIN, 0));
    w.zombies[0].hp = 2;
    w.enter_zone(EAST, Some(fresh(false))).unwrap();
    w.advance_time(PERIOD as u32 - 1).unwrap();
    assert!(w.zones.parked["valley"].monsters.is_empty());
    assert_eq!(state(&w).wounded[&0], 2);
    let mut w = reload(&w, 0);
    let pack = state_mut(&mut w)
        .packs
        .iter_mut()
        .find(|p| p.members.contains(&0))
        .unwrap();
    assert_eq!(pack.pos, Submap(1, 1));
    pack.target = Submap(3, 1);
    pack.interest = 100;
    for _ in 0..3 {
        w.advance_time(PERIOD as u32).unwrap();
        if !w.monsters().is_empty() {
            break;
        }
    }
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.monster_origin(&w.monsters()[0]), (ORIGIN, 0));
    assert_eq!(w.monsters()[0].hp, 2);
    assert!(state(&w).wounded.is_empty());
    let mut w = reload(&w, 0);
    w.enter_zone("valley", None).unwrap();
    w.advance_time(PERIOD as u32).unwrap();
    assert!(w.zones.parked[EAST].monsters.is_empty());
    assert_eq!(state(&w).wounded[&0], 2);
    reload(&w, 0);
}

/// Normal combat drops gear on the first kill. A six-hour revival and
/// a second kill cannot respawn the creature in its original moving pack.
#[test]
fn horde_deaths_reuse_the_same_body_and_never_reroll_equipment() {
    let mut w = start(0, true);
    stage(&mut w, Submap(1, 1), 1);
    w.advance_travel(1).unwrap();
    w.zombies[0].position = START.neighbor(Direction::East).unwrap();
    for _ in 0..4 {
        if w.apply(Action::Step(Direction::East)) == Outcome::Killed {
            break;
        }
    }
    assert_eq!(w.kills(), 1);
    assert_eq!(w.instances().count(), 2);
    let mut w = reload(&w, 0);
    w.enter_zone(BELOW, Some(fresh(true))).unwrap();
    w.advance_time(6 * 360_000).unwrap();
    w.enter_zone("valley", None).unwrap();
    let mut w = reload(&w, 0);
    assert_eq!(w.monster_origin(&w.monsters()[0]), (ORIGIN, 0));
    assert!(!w.monsters()[0].armed());
    assert!(w.monsters()[0].death_loot().is_empty());
    for _ in 0..4 {
        if w.apply(Action::Step(Direction::East)) == Outcome::Killed {
            break;
        }
    }
    assert_eq!(w.kills(), 2);
    assert_eq!(w.instances().count(), 2);
    assert!(!state(&w).packs.iter().any(|p| p.members.contains(&0)));
    reload(&w, 0);
}

/// Reject forged groups, missing members and duplicate roaming/live
/// identities without changing the initially generated world.
#[test]
fn invalid_horde_snapshots_fail_atomically() {
    let mut w = start(0, true);
    stage(&mut w, Submap(1, 1), 1);
    w.advance_travel(1).unwrap();
    let original = saved(&w);
    let mut fresh = start(0, true);
    let before = saved(&fresh);
    for error in 0..11 {
        let mut input = original.clone();
        let h = &mut input["lifecycle"]["hordes"];
        match error {
            0 => h["packs"][0]["members"][0] = json!(0),
            1 => h["packs"][0]["members"][0] = json!(u16::MAX),
            2 => h["rules"] = json!(1),
            3 => h["packs"][0]["pos"][0] = json!(i64::MIN),
            4 => h["packs"][0]["interest"] = json!(101),
            5 => h["packs"][0]["members"] = json!([]),
            6 => h["wounded"] = json!({"0":2}),
            7 => h["wounded"] = json!({"1":1024}),
            8 => {
                h["packs"].as_array_mut().unwrap().remove(0);
            }
            9 => h["packs"][0]["target"] = json!([4096, 4096]),
            _ => {
                input["lifecycle"]["zones"]["valley"]["visitors"][VISITOR.to_string()]["born"] =
                    json!(1)
            }
        }
        let snapshot: WorldSnapshot = serde_json::from_value(input).unwrap();
        assert!(
            fresh
                .restore_snapshot(&snapshot, |_| unreachable!())
                .is_err(),
            "case {error}"
        );
        assert_eq!(saved(&fresh), before);
    }
}

/// A visible band of three uses the small marker and seven the large
/// marker. A neighbor's nighttime report omits the count and far groups.
#[test]
fn overmap_information_is_limited_to_sight_or_one_local_rumor() {
    let mut w = start(12, true);
    stage(&mut w, Submap(2, 0), 2);
    assert!(w.horde_sightings().is_empty());
    stage(&mut w, Submap(2, 0), 3);
    let east = RegionCoord::new(1, 0);
    assert_eq!(
        w.horde_sightings(),
        [HordeSighting {
            region: east,
            large: Some(false)
        }]
    );
    stage(&mut w, Submap(2, 0), 7);
    assert_eq!(
        w.horde_sightings(),
        [HordeSighting {
            region: east,
            large: Some(true)
        }]
    );
    let mut night = start(0, true);
    stage(&mut night, Submap(4, 0), 7);
    assert!(night.horde_sightings().is_empty());
    let community = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    night.enable_community(&community).unwrap();
    night
        .spawn_npc("guard", START.neighbor(Direction::East).unwrap())
        .unwrap();
    assert_eq!(
        night.horde_sightings(),
        [HordeSighting {
            region: RegionCoord::new(2, 0),
            large: None
        }]
    );
    stage(&mut night, Submap(8, 0), 7);
    assert!(night.horde_sightings().is_empty());
}

/// A new game of this release, with packs below ground as well.
fn modern(hour: u8) -> World<'static> {
    let mut w = start(hour, false);
    w.enable_wave(crate::Wave::CURRENT).unwrap();
    w.enable_hordes().unwrap();
    w
}
fn dug(id: &str) -> World<'static> {
    let mut floor = fresh(true);
    floor
        .map
        .set_elevation(LevelCoord::from_zone_id(id).unwrap().z);
    floor
}
fn descend(w: &mut World<'_>, id: &str) {
    let floor = w.zone_map(id).is_none().then(|| dug(id));
    w.enter_zone(id, floor).unwrap();
}
fn restored(snapshot: Value, hour: u8) -> Result<World<'static>> {
    let mut next = modern(hour);
    let snapshot: WorldSnapshot = serde_json::from_value(snapshot)?;
    next.restore_snapshot(&snapshot, |id| Ok(dug(id)))?;
    Ok(next)
}
fn resumed(w: &World<'_>, hour: u8) -> World<'static> {
    let next = restored(saved(w), hour).unwrap();
    assert_eq!(saved(&next), saved(w));
    next
}
fn deep<'w>(w: &'w mut World<'_>) -> &'w mut Underground {
    state_mut(w).underground.as_mut().unwrap()
}
fn dug_out(w: &World<'_>) -> Tunnels {
    let life = w.lifecycle.as_ref().unwrap();
    Tunnels::new(Frontier::new(life.seed), life.zones.keys())
}
/// Keep the first pack of a floor and put it somewhere else.
fn alone(w: &mut World<'_>, z: i8, pos: Submap) -> Vec<u16> {
    let pack = deep(w).packs.iter_mut().find(|p| p.z == z).unwrap();
    (pack.pos, pack.target, pack.interest) = (pos, pos, 100);
    pack.city = false;
    pack.members.clone()
}

/// The packs above ground must not notice the ones below. Play the same six
/// hours and shots by the rules of an earlier release and by the new ones.
/// The old save has no new field, and neither game accepts the other's.
#[test]
fn packs_below_ground_leave_the_surface_hordes_alone() {
    let mut old = start(12, true);
    let mut new = modern(12);
    let count = state(&old).roster.len();
    assert!(state(&new).roster.len() > count);
    let surface = |w: &World<'_>| {
        let mut hordes = saved(w)["lifecycle"]["hordes"].clone();
        let fields = hordes.as_object_mut().unwrap();
        fields.remove("rules");
        fields.remove("underground");
        (hordes, saved(w)["monsters"].clone())
    };
    for shot in 0..6 {
        for w in [&mut old, &mut new] {
            w.emit_sound(Point { x: 3, y: 20 }, 110 + 16 * shot)
                .unwrap();
            w.advance_time(24 * PERIOD as u32).unwrap();
        }
        assert_eq!(surface(&old), surface(&new));
    }
    let hordes = &saved(&old)["lifecycle"]["hordes"];
    assert!(hordes.get("underground").is_none());
    assert!(!hordes.to_string().contains("\"z\""));
    let packs = &saved(&new)["lifecycle"]["hordes"]["underground"]["packs"];
    for pack in packs.as_array().unwrap() {
        assert!([-1, -2].contains(&pack["z"].as_i64().unwrap()), "{pack}");
    }
    reload(&old, 12);
    resumed(&new, 12);
    assert!(restored(saved(&old), 12).is_err());
    let snapshot = serde_json::from_value(saved(&new)).unwrap();
    assert!(start(12, true)
        .restore_snapshot(&snapshot, |_| unreachable!())
        .is_err());
}

/// Let every pack wander for five days. It has to travel, but each square it
/// passes lies in the tunnels of its own floor, and it never slips between
/// two closed regions. The sewer ends at the edge of its city.
#[test]
fn tunnel_packs_walk_on_their_floor_and_never_enter_the_rock() {
    let mut w = modern(12);
    let frontier = Frontier::new(42);
    let tunnels = dug_out(&w);
    let forest = (1..=3)
        .map(|y| RegionCoord::new(2, y))
        .find(|&r| frontier.kind(r) == RegionKind::Wilderness)
        .unwrap();
    assert!(!tunnels.open(forest, -1) && !tunnels.open(forest, -2));
    assert!(!tunnels.open(RegionCoord::VALLEY, -1) && tunnels.open(RegionCoord::VALLEY, -2));
    assert!(!tunnels.open(RegionCoord::VALLEY, -3));
    let starts = deep(&mut w)
        .packs
        .iter()
        .map(|p| (p.members.clone(), p.z, p.pos))
        .collect::<Vec<_>>();
    let mut far = BTreeMap::<i8, u64>::new();
    let roster = Arc::clone(&state(&w).roster);
    for _ in 0..2880 {
        let before = deep(&mut w).packs.iter().map(|p| p.pos).collect::<Vec<_>>();
        deep(&mut w).advance(&tunnels, &roster);
        for ((pack, old), (members, z, home)) in deep(&mut w).packs.iter().zip(before).zip(&starts)
        {
            assert_eq!((&pack.members, pack.z), (members, *z));
            let now = pack.pos;
            assert!(now.0.abs_diff(old.0) <= 1 && now.1.abs_diff(old.1) <= 1);
            for at in [now, pack.target, Submap(now.0, old.1), Submap(old.0, now.1)] {
                assert!(tunnels.open(at.region(), *z), "{pack:?} from {old:?}");
            }
            let trip = far.entry(*z).or_default();
            *trip = home.distance(now).max(*trip);
        }
    }
    assert!((3..=5).contains(&far[&-1]), "{far:?}");
    assert!(far[&-2] > 14, "{far:?}");
}

/// A shot on the platform reaches the pack in the same subway, which turns
/// two corners to get there. Neither the sewer above nor the ground hears
/// it. A shot in the open reaches the sewer, but not the floor below that.
#[test]
fn a_tunnel_pack_follows_a_sound_on_its_own_floor() {
    let mut w = modern(12);
    let hub = Frontier::new(42).city_center(RegionCoord::new(7, 7));
    let city = Submap::center(hub);
    alone(&mut w, -2, Submap(city.0, 6));
    alone(&mut w, -1, city);
    stage(&mut w, Submap(4, 0), 3);
    descend(&mut w, PLATFORM);
    let surface = |w: &World<'_>| {
        let hordes = &saved(w)["lifecycle"]["hordes"];
        (hordes["packs"].clone(), hordes["rolls"].clone())
    };
    let old = (surface(&w), saved(&w));
    w.emit_sound(START, 109).unwrap();
    assert_eq!(old.1["lifecycle"], saved(&w)["lifecycle"]);
    w.emit_sound(START, 130).unwrap();
    assert_eq!(old.0, surface(&w));
    let targets = |w: &mut World<'_>| {
        [-1, -2].map(|z| {
            let pack = deep(w).packs.iter().find(|p| p.z == z).unwrap();
            pack.target
        })
    };
    assert_eq!(targets(&mut w), [city, Submap(0, 0)]);
    // Stop halfway and compare the resumed walk with the uninterrupted one.
    let walk = |w: &mut World<'_>, ticks| w.advance_time(ticks * PERIOD as u32).unwrap();
    walk(&mut w, 8);
    let pack = deep(&mut w).packs.iter().find(|p| p.z == -2).unwrap();
    assert!(pack.pos != Submap(city.0, 6) && pack.pos != Submap(0, 0));
    let mut next = resumed(&w, 12);
    for w in [&mut w, &mut next] {
        walk(w, 60);
    }
    assert_eq!(saved(&next), saved(&w));
    assert!(w.monsters().iter().any(|m| w.from_horde(m)));

    let mut w = modern(12);
    let near = Submap::center(RegionCoord::new(1, 1));
    alone(&mut w, -1, near);
    alone(&mut w, -2, Submap(6, 0));
    w.emit_sound(START, 180).unwrap();
    let [sewer, subway] = targets(&mut w);
    assert_eq!(subway, Submap(6, 0));
    // The valley has no sewer. The pack comes as close as the pipes allow.
    assert_ne!(sewer, near);
    assert!(dug_out(&w).open(sewer.region(), -1));
}

/// Sounds cross floors at 42 dB each and meet no snow inside a tunnel.
#[test]
fn sound_loses_its_strength_between_floors() {
    use movement::{power, power_below};
    use RegionKind::{Road, Wilderness};
    use Season::{Summer, Winter};
    assert_eq!(power_below(110, Wilderness, Winter, -2, -2), Some(23));
    assert_eq!(power_below(109, Road, Summer, -2, -2), None);
    assert_eq!(power_below(151, Road, Summer, -2, -1), None);
    assert_eq!(power_below(152, Road, Summer, -2, -1), Some(23));
    for volume in 0..=255 {
        for z in [-1, -2] {
            assert_eq!(
                power_below(volume, Wilderness, Winter, 0, z),
                power(volume, Wilderness, Winter, z)
            );
        }
    }
}

/// A pack appears only on its own floor and out of sight. Leave the platform
/// and return: BN lets nobody below ground rejoin a horde, so the wounded
/// zombie waits there, and a save in between keeps it.
#[test]
fn a_tunnel_pack_arrives_on_its_floor_and_stays_there() {
    let mut w = modern(12);
    let members = alone(&mut w, -2, Submap(1, 1));
    w.advance_travel(1).unwrap();
    assert!(w.monsters().is_empty());
    descend(&mut w, BELOW);
    w.advance_travel(1).unwrap();
    assert!(w.monsters().is_empty());
    descend(&mut w, PLATFORM);
    let rolls = state(&w).rolls;
    w.arrive_hordes();
    assert_eq!(state(&w).rolls, rolls);
    assert_eq!(w.monsters().len(), members.len());
    for (m, uid) in w.monsters().iter().zip(&members) {
        assert_eq!(w.monster_origin(m), (ORIGIN, usize::from(*uid)));
        assert!(m.position.x >= 12 && m.position.y >= 12);
        assert!(!w.can_see(m.position));
    }
    assert!(!deep(&mut w).packs.iter().any(|p| p.members == members));
    assert!(w.horde_sightings().is_empty());
    w.zombies[0].hp = 2;
    let mut w = resumed(&w, 12);
    w.enter_zone("valley", None).unwrap();
    w.advance_time(3 * PERIOD as u32).unwrap();
    assert!(state(&w).wounded.is_empty());
    let left = &w.zones.parked[PLATFORM].monsters;
    assert_eq!(left.len(), members.len());
    assert_eq!(left[0].hp, 2);
    resumed(&w, 12);
}

/// A pack near the surface city must not betray itself on the map of the
/// surface, where a horde of the same size would be marked.
#[test]
fn the_region_map_does_not_show_packs_below_ground() {
    let mut w = modern(12);
    let members = alone(&mut w, -2, Submap(2, 0));
    let pack = deep(&mut w).packs.iter_mut().find(|p| p.members == members);
    pack.unwrap().members = (0..9).collect();
    assert!(w.horde_sightings().is_empty());
    stage(&mut w, Submap(2, 0), 9);
    assert_eq!(w.horde_sightings().len(), 1);
}

/// Refuse a pack in the rock, on another floor or among the packs above
/// ground, a lost or doubled member and a missing tunnel section.
#[test]
fn invalid_underground_packs_are_refused() {
    let mut w = modern(12);
    w.advance_time(PERIOD as u32).unwrap();
    let original = saved(&w);
    restored(original.clone(), 12).unwrap();
    let packs = original["lifecycle"]["hordes"]["underground"]["packs"].clone();
    let at = |z: i64| {
        let mut rows = packs.as_array().unwrap().iter();
        rows.position(|p| p["z"] == z).unwrap()
    };
    let (sewer, subway) = (at(-1), at(-2));
    for error in 0..11 {
        let mut input = original.clone();
        let hordes = &mut input["lifecycle"]["hordes"];
        let below = &mut hordes["underground"]["packs"];
        match error {
            0 => below[sewer]["pos"] = json!([0, 0]),
            1 => below[subway]["pos"] = json!([4, 4]),
            2 => below[subway]["target"] = json!([4, 4]),
            3 => below[subway]["target"] = json!([0, 4096]),
            4 => below[sewer]["z"] = json!(-2),
            5 => below[sewer]["z"] = json!(-3),
            6 => {
                below[sewer].as_object_mut().unwrap().remove("z");
            }
            7 => {
                let pack = below.as_array_mut().unwrap().remove(subway);
                hordes["packs"].as_array_mut().unwrap().push(pack);
            }
            8 => {
                below.as_array_mut().unwrap().remove(subway);
            }
            9 => below[subway]["interest"] = json!(14),
            _ => {
                hordes.as_object_mut().unwrap().remove("underground");
            }
        }
        assert!(restored(input, 12).is_err(), "case {error}");
    }
    let mut early = saved(&modern(12));
    let pack = &mut early["lifecycle"]["hordes"]["underground"]["packs"][subway];
    pack["pos"] = pack["target"].clone();
    assert!(restored(early, 12).is_err());
}
