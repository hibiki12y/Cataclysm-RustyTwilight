//! An area spell ends with its caster. The victims stand in one row behind a
//! raptor that explodes when it dies, so the order of the strikes is known.
use super::*;
use crate::{Calendar, Catalog, Cell, Map, Survivor, Wave};
use std::{path::Path, sync::OnceLock};

const RAPTOR: &str = "mon_spawn_raptor_unstable";
const CASTER: Point = Point { x: 5, y: 5 };

fn at(dx: u16) -> Point {
    Point {
        x: CASTER.x + dx,
        ..CASTER
    }
}

/// The spells without and with the extended pack.
fn data(extended: bool) -> &'static Catalog {
    static DATA: [OnceLock<Catalog>; 2] = [OnceLock::new(), OnceLock::new()];
    DATA[usize::from(extended)].get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let pack = root.join("mods/MagicalNights");
        let mut data = Catalog::load(&root.join("json")).unwrap();
        data.load_spells(&pack.join("Spells")).unwrap();
        if extended {
            data.enable_spell_effects(&pack).unwrap();
        } else {
            data.enable_arcana(&pack).unwrap();
        }
        data
    })
}

/// A raptor with one health point, two zombies behind it, and a caster who
/// has lost `wounds` in every body part.
fn row(extended: bool, wave: Option<&str>, seed: u64, wounds: i32) -> World<'static> {
    let data = data(extended);
    let dirt = Cell {
        terrain: data.terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let mut w = World::new(Map::from_cells(data, 15, 11, vec![dirt; 165]), CASTER).unwrap();
    if let Some(release) = wave {
        w.enable_wave(Wave::of_release(release).unwrap()).unwrap();
    }
    w.seed_combat(seed);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::new(0, 12, 30).unwrap(), 7)
        .unwrap();
    w.enable_lifecycle(5).unwrap();
    w.enable_death_effects().unwrap();
    w.enable_death_spawns().unwrap();
    w.enable_death_blasts().unwrap();
    let mut spells = vec![("magus_mana_blast", 15), ("fireball", 15)];
    if extended {
        spells.push(("traveling_strike", 10));
    }
    w.enable_magic(20, &spells).unwrap();
    for (dx, id) in [(1, RAPTOR), (2, "mon_zombie"), (3, "mon_zombie")] {
        w.spawn_monster(at(dx), id).unwrap();
    }
    w.zombies[0].hp = 1;
    w.hurt_all(wounds);
    assert!(w.hp > 0);
    w
}

/// The first seed whose cast does not fail.
fn cast(spell: &str, start: impl Fn(u64) -> World<'static>) -> (World<'static>, SpellReport) {
    (0..50)
        .find_map(|seed| {
            let mut w = start(seed);
            let report = w.cast_spell(spell, at(1)).unwrap();
            report.success.then_some((w, report))
        })
        .expect("no seed casts the spell")
}

/// The mana blast kills the raptor first, and its explosion kills a wounded
/// caster. Both zombies must then stay unharmed by the spell, with and
/// without the extended pack. A healthy caster hits all three, and a campaign
/// of an earlier release still hits all three in either case.
#[test]
fn a_fatal_blast_ends_an_area_spell() {
    for (extended, wave, wounds, strikes) in [
        (true, Some("0.208.0"), 0, 3),
        (true, Some("0.208.0"), 80, 1),
        (false, Some("0.208.0"), 0, 3),
        (false, Some("0.208.0"), 80, 1),
        (true, Some("0.207.0"), 80, 3),
        (false, None, 80, 3),
    ] {
        let case = format!("{extended} {wave:?} {wounds}");
        let (w, r) = cast("magus_mana_blast", |seed| row(extended, wave, seed, wounds));
        assert_eq!(w.hp == 0, wounds > 0, "{case}");
        assert_eq!(r.hits.len(), strikes, "{case}: {:?}", r.hits);
        assert_eq!(r.hits[0].monster, RAPTOR, "{case}");
    }
}

/// The caster stands at the west end of a fireball and is hit first. In every
/// game where that hit kills, nobody behind the caster may be hit.
#[test]
fn a_caster_killed_by_the_own_spell_hits_nobody_else() {
    let mut deaths = 0;
    for seed in 0..60 {
        let mut w = row(true, Some("0.208.0"), seed, 80);
        let r = w.cast_spell("fireball", at(1)).unwrap();
        if r.self_damage > 0 && w.hp == 0 && r.hits.is_empty() {
            deaths += 1;
        } else if r.success {
            // The hit landed on a limb, so the raptor was struck as well.
            assert_eq!(r.hits[0].monster, RAPTOR, "{seed}");
            assert!(w.zombies.iter().all(|m| m.kind.id() != RAPTOR));
        }
        if r.success && w.hp == 0 {
            assert!(r.hits.len() < 2, "{seed}: {:?}", r.hits);
        }
    }
    assert!(deaths > 5, "{deaths}");
}

/// A traveling strike moves its caster to the square of the victim. A caster
/// who dies in the explosion of the victim must stay where they fell. The
/// living still arrive, and so do the dead of an earlier release.
#[test]
fn a_dead_caster_does_not_trade_places() {
    let armed = |wave, seed, wounds| {
        let mut w = row(true, wave, seed, wounds);
        let blade = w.map.catalog().item_kind("machete").unwrap();
        let blade = w.give_starting_item(blade).unwrap();
        w.wield_starting_item(blade).unwrap();
        w
    };
    for (wave, wounds, moved) in [
        (Some("0.208.0"), 0, true),
        (Some("0.208.0"), 80, false),
        (Some("0.207.0"), 80, true),
        (None, 80, true),
    ] {
        let case = format!("{wave:?} {wounds}");
        let (w, r) = cast("traveling_strike", |seed| armed(wave, seed, wounds));
        assert!(r.hits[0].killed, "{case}");
        assert_eq!(w.hp == 0, wounds > 0, "{case}");
        assert_eq!(w.player == at(1), moved, "{case}");
    }
}
