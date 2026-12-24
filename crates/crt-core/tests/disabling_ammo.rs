//! Disabling ammo effects (`PARALYZEPOISON`, `POISON`, `BEANBAG`,
//! `LARGE_BEANBAG`, `BLINDS_EYES`, `TANGLE`, `NET_TANGLE`) under
//! `gates::COMBAT_DISABLING_AMMO`.
use std::{collections::BTreeSet, path::Path, sync::OnceLock};

use crt_core::{
    Binding, Calendar, Catalog, CombatCondition, DisablingAmmoHit, MapSpec, MonsterCondition,
    Point, Survivor, Wave, World,
};
use serde_json::json;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&dir).unwrap()
    })
}

fn effects(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| (*s).to_owned()).collect()
}

fn arena() -> (World<'static>, usize) {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec!["......."; 7],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 3 }).unwrap();
    w.seed_combat(42);
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w.enable_ranged().unwrap();
    w.spawn_monster(Point { x: 3, y: 3 }, "mon_zombie").unwrap();
    (w, 0)
}

/// Checks that `PARALYZEPOISON`, `POISON` (plus critical `BadlyPoisoned`),
/// `BLINDS_EYES`, and `BEANBAG` apply the expected BN states when damage > 0,
/// and that zero-damage poison/paralyze/blind hits do not apply status.
#[test]
fn disabling_ammo_applies_states_and_requires_damage_for_poison_and_blind() {
    let (mut w, slot) = arena();

    // Zero damage never applies PARALYZEPOISON, POISON, or BLINDS_EYES.
    let zero_fx = effects(&["PARALYZEPOISON", "POISON", "BLINDS_EYES"]);
    w.apply_disabling_ammo_effects(
        slot,
        DisablingAmmoHit {
            effects: &zero_fx,
            damage_dealt: 0,
            critical: true,
            head_shot: true,
            drop_item: None,
        },
    )
    .unwrap();
    assert!(w.monster_conditions(&w.monsters()[0]).is_empty());

    // Positive damage applies PARALYZEPOISON, POISON, BadlyPoisoned (crit), and Blind (head).
    w.apply_disabling_ammo_effects(
        slot,
        DisablingAmmoHit {
            effects: &zero_fx,
            damage_dealt: 5,
            critical: true,
            head_shot: true,
            drop_item: None,
        },
    )
    .unwrap();
    let kinds: BTreeSet<MonsterCondition> = w
        .monster_conditions(&w.monsters()[0])
        .into_iter()
        .map(|c| c.kind)
        .collect();
    assert!(kinds.contains(&MonsterCondition::Paralyzed));
    assert!(kinds.contains(&MonsterCondition::Poisoned));
    assert!(kinds.contains(&MonsterCondition::BadlyPoisoned));
    assert!(kinds.contains(&MonsterCondition::Blind));

    // BEANBAG stuns the monster.
    let stun_fx = effects(&["BEANBAG"]);
    let before = w.monsters()[0].stunned_until();
    w.apply_disabling_ammo_effects(
        slot,
        DisablingAmmoHit {
            effects: &stun_fx,
            damage_dealt: 0,
            critical: false,
            head_shot: false,
            drop_item: None,
        },
    )
    .unwrap();
    assert!(w.monsters()[0].stunned_until() > before);
}

/// Checks that `TANGLE` and `NET_TANGLE` respect `can_be_tangled_by_net`
/// (rejecting robots), persist `tied_item` across `snapshot()` /
/// `restore_snapshot()`, and return the net item when released.
#[test]
fn net_tangle_respects_species_and_returns_item_on_release() {
    let (mut w, zombie_slot) = arena();
    w.spawn_monster(Point { x: 4, y: 3 }, "mon_secubot")
        .unwrap();
    let tied = w.apply_net_tangle_aoe(Point { x: 3, y: 3 }, Some("net"));
    assert_eq!(tied, 1);
    assert_eq!(
        w.monsters()
            .iter()
            .find(|m| m.kind.id() == "mon_zombie")
            .unwrap()
            .bound(),
        Some(Binding::Net)
    );
    assert_eq!(
        w.monsters()
            .iter()
            .find(|m| m.kind.id() == "mon_secubot")
            .unwrap()
            .bound(),
        None
    );

    // Snapshot round-trip keeps the tied state and stored net item.
    let snap = w.snapshot().unwrap();
    let (mut restored, _) = arena();
    restored
        .spawn_monster(Point { x: 4, y: 3 }, "mon_secubot")
        .unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();

    // Releasing drops the net back on the zombie's square.
    assert!(restored.release_monster(zombie_slot));
    let ground = restored.items_at(Point { x: 3, y: 3 });
    assert!(ground.iter().any(|it| restored.item_id(it.0) == "net"));
}

/// A turret that loads bolas cartridges, in a catalog of its own.
fn gunner() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".",
             "flags":["FLAT","TRANSPARENT"]},
            {"type":"ammunition_type","id":"bola_launcher","name":"bola","default":"bola_cartridge"},
            {"type":"GENERIC","id":"bolas","name":"bolas","symbol":"*","volume":"500 ml","weight":"500 g"},
            {"type":"GUN","id":"t_net","name":"net gun","skill":"pistol","ammo":"bola_launcher",
             "clip_size":1,"range":16,"dispersion":1,"recoil":0,"reload":80,"weight":"1 kg",
             "volume":"1 L"},
            {"type":"AMMO","id":"bola_cartridge","name":"bola cartridge","ammo_type":"bola_launcher",
             "range":16,"damage":{"damage_type":"bullet","amount":1},"dispersion":1,"recoil":0,
             "count":10,"weight":"10 g","volume":"10 ml","drop":"bolas",
             "effects":["TANGLE","NO_DAMAGE"]},
            {"type":"MONSTER","id":"mon_netter","name":"netter","default_faction":"bot","speed":100,
             "hp":50,"vision_day":20,"vision_night":20,"aggression":100,"morale":100,
             "flags":["SEES","IMMOBILE"],"starting_ammo":{"bola_cartridge":10},
             "special_attacks":[{"type":"gun","cooldown":1,"gun_type":"t_net",
                "ammo_type":["bola_cartridge"],"move_cost":100,"targeting_cost":100,
                "targeting_timeout":8,"require_targeting_player":true,
                "ranges":[[0,16,"SINGLE"]]}]},
            {"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,
             "autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h",
             "base_wind_season_variation":100,"temperature_noise_amplitude":0,
             "temperature_daily_amplitude":0,"weather_types":["clear"]},
            {"type":"weather_type","id":"clear","precip":"none"}
        ]);
        Catalog::from_json(&things.to_string()).unwrap()
    })
}

/// A gun monster with bolas rounds shoots the waiting survivor, who falls and
/// is dazed as BN `deal_projectile_attack` does. Before the disabling ammo
/// rules the same shot only hurts.
#[test]
fn a_bolas_round_from_a_gun_monster_fells_the_survivor() {
    for (wave, felled) in [
        (Some(Wave::CURRENT), true),
        (Wave::of_release("0.209.0"), false),
    ] {
        let wave = wave.expect("known release");
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["........"; 4],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(gunner()).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(gunner())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.seed_combat(7);
        w.prepare_gun_mods().unwrap();
        w.enable_ranged().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w.enable_monster_guns().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 1)
            .unwrap();
        w.spawn_monster(Point { x: 5, y: 1 }, "mon_netter").unwrap();
        let fell = (0..20).any(|_| {
            w.apply(crt_core::Action::Wait);
            w.combat_conditions().contains_key(&CombatCondition::Downed)
        });
        assert_eq!(fell, felled);
    }
}
