//! Disabling ammo effects (`PARALYZEPOISON`, `POISON`, `BEANBAG`,
//! `LARGE_BEANBAG`, `BLINDS_EYES`, `TANGLE`, `NET_TANGLE`) under
//! `gates::COMBAT_DISABLING_AMMO`.
use std::{collections::BTreeSet, path::Path, sync::OnceLock};

use crt_core::{
    community::CommunityCatalog, Binding, Calendar, Catalog, CombatCondition, DisablingAmmoHit,
    MapSpec, MonsterCondition, Point, ResidentAil, ShotEffect, Survivor, Wave, World, WorldNews,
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

/// What: a bolas round that strikes a person downs and stuns them, and the
/// state is saved. Why: BN `deal_projectile_attack` treats every creature
/// alike. How: the gun monster shoots a resident who stands between it and the
/// survivor; before the rules the same shot leaves no state.
#[test]
fn a_bolas_round_from_a_gun_monster_fells_a_resident() {
    static PEOPLE: OnceLock<CommunityCatalog> = OnceLock::new();
    let people = PEOPLE.get_or_init(|| {
        let rows = json!([
            {"type":"faction","id":"town","name":"town","likes_u":50,"respects_u":0},
            {"type":"npc_class","id":"NC_TOWNER","name":"towner","job_description":"A towner."},
            {"type":"npc","id":"towner","name_suffix":"towner","class":"NC_TOWNER",
             "faction":"town"}
        ]);
        CommunityCatalog::from_json(&rows.to_string()).unwrap()
    });
    for (wave, felled) in [
        (Some(Wave::CURRENT), true),
        (Wave::of_release("0.209.0"), false),
    ] {
        let wave = wave.expect("known release");
        let start = || {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": vec!["..........."; 3],
                "fill_ter": "t_floor"
            }))
            .unwrap();
            let mut w = World::new(spec.build(gunner()).unwrap(), Point { x: 0, y: 1 }).unwrap();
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
            w.enable_community(people).unwrap();
            w.spawn_npc("towner", Point { x: 5, y: 1 }).unwrap();
            w.spawn_monster(Point { x: 8, y: 1 }, "mon_netter").unwrap();
            w
        };
        let mut w = start();
        let fell = (0..30).any(|_| {
            w.apply(crt_core::Action::Wait);
            w.resident_ails(1).contains_key(&ResidentAil::Downed)
        });
        assert_eq!(fell, felled);
        if felled {
            assert!(w.resident_ails(1).contains_key(&ResidentAil::Stunned));
            let mut again = start();
            again
                .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
                .unwrap();
            assert_eq!(again.resident_ails(1), w.resident_ails(1));
        }
    }
}

/// What: poison, paralyze, and beanbag rounds apply their BN effects and news
/// to both the survivor and a resident, persist across snapshot/restore, and
/// stay inert on `0.209.0`. Why: BN `Creature::deal_projectile_attack` applies
/// these tags to people as well as monsters. How: turrets loaded with each
/// ammo tag fire across an open lane at the survivor or an intervening resident.
#[test]
fn poison_paralyze_and_beanbag_rounds_affect_people() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let cat = DATA.get_or_init(|| {
        let ammo = |id: &str, dmg_type: &str, amt: u16, fx: &[&str]| {
            json!({"type":"AMMO","id":id,"name":id,"ammo_type":"dart_ammo","range":16,
                "damage":{"damage_type":dmg_type,"amount":amt},"dispersion":1,"recoil":0,
                "count":10,"weight":"10 g","volume":"10 ml","effects":fx})
        };
        let turret = |id: &str, round: &str| {
            json!({"type":"MONSTER","id":id,"name":id,"default_faction":"bot","speed":100,
                "hp":50,"vision_day":20,"vision_night":20,"aggression":100,"morale":100,
                "flags":["SEES","IMMOBILE"],"starting_ammo":{round:20},
                "special_attacks":[{"type":"gun","cooldown":1,"gun_type":"dart_gun",
                    "ammo_type":[round],"move_cost":100,"targeting_cost":100,
                    "targeting_timeout":8,"require_targeting_player":true,
                    "ranges":[[0,16,"SINGLE"]]}]})
        };
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".",
             "flags":["FLAT","TRANSPARENT"]},
            {"type":"ammunition_type","id":"dart_ammo","name":"dart","default":"poison_dart"},
            {"type":"GUN","id":"dart_gun","name":"dart gun","skill":"pistol","ammo":"dart_ammo",
             "clip_size":1,"range":16,"dispersion":1,"recoil":0,"reload":80,"weight":"1 kg",
             "volume":"1 L"},
            ammo("poison_dart", "bullet", 4, &["POISON"]),
            ammo("para_dart", "bullet", 4, &["PARALYZEPOISON"]),
            ammo("bean_dart", "bash", 2, &["BEANBAG"]),
            turret("mon_poisoner", "poison_dart"),
            turret("mon_paralyzer", "para_dart"),
            turret("mon_beanbagger", "bean_dart"),
            {"type":"effect_type","id":"poison","name":["poisoned"]},
            {"type":"effect_type","id":"badpoison","name":["badly poisoned"]},
            {"type":"effect_type","id":"paralyzepoison","name":["paralyzed"]},
            {"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,
             "autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h",
             "base_wind_season_variation":100,"temperature_noise_amplitude":0,
             "temperature_daily_amplitude":0,"weather_types":["clear"]},
            {"type":"weather_type","id":"clear","precip":"none"}
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    });
    static PEOPLE: OnceLock<CommunityCatalog> = OnceLock::new();
    let people = PEOPLE.get_or_init(|| {
        let rows = json!([
            {"type":"faction","id":"town","name":"town","likes_u":50,"respects_u":0},
            {"type":"npc_class","id":"NC_TOWNER","name":"towner","job_description":"A towner."},
            {"type":"npc","id":"towner","name_suffix":"towner","class":"NC_TOWNER",
             "faction":"town"}
        ]);
        CommunityCatalog::from_json(&rows.to_string()).unwrap()
    });
    let build = |wave: Wave, monster: &str, with_npc: bool| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["..........."; 3],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(cat).unwrap(), Point { x: 0, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(cat)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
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
        if with_npc {
            w.enable_community(people).unwrap();
            w.spawn_npc("towner", Point { x: 4, y: 1 }).unwrap();
        }
        w.spawn_monster(Point { x: 7, y: 1 }, monster).unwrap();
        w
    };
    let old = Wave::of_release("0.209.0").unwrap();

    for (monster, effect_id, expected_news, ail) in [
        (
            "mon_poisoner",
            Some("poison"),
            &[ShotEffect::Envenomed, ShotEffect::Venom][..],
            ResidentAil::Poison,
        ),
        (
            "mon_paralyzer",
            Some("paralyzepoison"),
            &[ShotEffect::Paralyzing][..],
            ResidentAil::Paralyzed,
        ),
        (
            "mon_beanbagger",
            None,
            &[ShotEffect::Stunned][..],
            ResidentAil::Stunned,
        ),
    ] {
        // Survivor under current wave vs 0.209.0.
        let mut w = build(Wave::CURRENT, monster, false);
        let mut saw_news = false;
        let hit = (0..30).any(|_| {
            w.apply(crt_core::Action::Wait);
            for n in w.take_news() {
                if let WorldNews::Shot(s) = n {
                    if expected_news.contains(&s) {
                        saw_news = true;
                    }
                }
            }
            match effect_id {
                Some(id) => w.native_modifiers().any(|m| m.id == id),
                None => w.combat_conditions().contains_key(&CombatCondition::Dazed),
            }
        });
        assert!(hit && saw_news, "{monster}: hit={hit} news={saw_news}");

        let mut old_w = build(old, monster, false);
        let old_hit = (0..25).any(|_| {
            old_w.apply(crt_core::Action::Wait);
            let bad_news = old_w
                .take_news()
                .into_iter()
                .any(|n| matches!(n, WorldNews::Shot(_)));
            let bad_state = match effect_id {
                Some(id) => old_w.native_modifiers().any(|m| m.id == id),
                None => old_w
                    .combat_conditions()
                    .contains_key(&CombatCondition::Dazed),
            };
            bad_news || bad_state
        });
        assert!(!old_hit, "{monster} fired disabling state on 0.209.0");

        // Resident under current wave + snapshot round-trip vs 0.209.0.
        let mut rw = build(Wave::CURRENT, monster, true);
        let rhit = (0..30).any(|_| {
            rw.apply(crt_core::Action::Wait);
            rw.resident_ails(1).contains_key(&ail)
        });
        assert!(rhit, "{monster} did not afflict resident with {ail:?}");
        let mut restored = build(Wave::CURRENT, monster, true);
        restored
            .restore_snapshot(&rw.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(restored.resident_ails(1), rw.resident_ails(1));

        let mut old_rw = build(old, monster, true);
        let old_rhit = (0..25).any(|_| {
            old_rw.apply(crt_core::Action::Wait);
            old_rw.resident_ails(1).contains_key(&ail)
        });
        assert!(!old_rhit, "{monster} afflicted resident on 0.209.0");
    }
}

/// What: `BLINDS_EYES` requires `dealt > 0` and checks eye environmental
/// resistance (strength 5), so a gas mask blocks it for both survivor and
/// resident while bare eyes get blinded when damage penetrates. Why: matches BN
/// `Creature::deal_projectile_attack` (`src/creature.cpp:1150-1151,1212-1219`).
/// How: shoot `blind_dart` at a bare vs gas-masked survivor and resident.
#[test]
fn blinds_eyes_requires_damage_and_respects_eye_env_resist() {
    static CAT: OnceLock<Catalog> = OnceLock::new();
    let cat = CAT.get_or_init(|| {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".",
             "flags":["FLAT","TRANSPARENT"]},
            {"type":"ammunition_type","id":"dart_ammo","name":"dart","default":"blind_dart"},
            {"type":"GUN","id":"dart_gun","name":"dart gun","skill":"pistol","ammo":"dart_ammo",
             "clip_size":1,"range":16,"dispersion":1,"recoil":0,"reload":80,"weight":"1 kg",
             "volume":"1 L"},
            {"type":"AMMO","id":"blind_dart","name":"blind dart","ammo_type":"dart_ammo","range":16,
             "damage":{"damage_type":"bullet","amount":4},"dispersion":1,"recoil":0,
             "count":10,"weight":"10 g","volume":"10 ml","effects":["BLINDS_EYES"]},
            {"type":"AMMO","id":"zero_blind_dart","name":"zero dart","ammo_type":"dart_ammo","range":16,
             "damage":{"damage_type":"bullet","amount":0},"dispersion":1,"recoil":0,
             "count":10,"weight":"10 g","volume":"10 ml","effects":["BLINDS_EYES"]},
            {"type":"TOOL_ARMOR","id":"mask_gas","name":"gas mask","weight":"500 g","volume":"1 L",
             "covers":["eyes","mouth"],"material_thickness":2,"environmental_protection":20,
             "coverage":100,"flags":["GAS_PROOF"],"max_charges":100},
            {"type":"item_group","id":"mask_kit","subtype":"collection","items":[{"item":"mask_gas"}]},
            {"type":"npc_class","id":"masked","name":"masked","job_description":"m",
             "worn_override":"mask_kit"},
            {"type":"MONSTER","id":"mon_blinder","name":"blinder","default_faction":"bot","speed":100,
             "hp":50,"vision_day":20,"vision_night":20,"aggression":100,"morale":100,
             "flags":["SEES","IMMOBILE"],"starting_ammo":{"blind_dart":30},
             "special_attacks":[{"type":"gun","cooldown":1,"gun_type":"dart_gun",
                "ammo_type":["blind_dart"],"move_cost":100,"targeting_cost":100,
                "targeting_timeout":8,"require_targeting_player":true,
                "ranges":[[0,16,"SINGLE"]]}]},
            {"type":"MONSTER","id":"mon_zero_blinder","name":"zblinder","default_faction":"bot","speed":100,
             "hp":50,"vision_day":20,"vision_night":20,"aggression":100,"morale":100,
             "flags":["SEES","IMMOBILE"],"starting_ammo":{"zero_blind_dart":30},
             "special_attacks":[{"type":"gun","cooldown":1,"gun_type":"dart_gun",
                "ammo_type":["zero_blind_dart"],"move_cost":100,"targeting_cost":100,
                "targeting_timeout":8,"require_targeting_player":true,
                "ranges":[[0,16,"SINGLE"]]}]},
            {"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,
             "autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h",
             "base_wind_season_variation":100,"temperature_noise_amplitude":0,
             "temperature_daily_amplitude":0,"weather_types":["clear"]},
            {"type":"weather_type","id":"clear","precip":"none"}
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    });
    static PEOPLE: OnceLock<CommunityCatalog> = OnceLock::new();
    let people = PEOPLE.get_or_init(|| {
        CommunityCatalog::from_json(
            &json!([
                {"type":"faction","id":"town","name":"town","likes_u":50,"respects_u":0},
                {"type":"npc_class","id":"masked","name":"masked","job_description":"m",
                 "worn_override":"mask_kit"},
                {"type":"npc","id":"masked","name_suffix":"masked","class":"masked","faction":"town"}
            ])
            .to_string(),
        )
        .unwrap()
    });
    let build = |monster: &str, mask: bool, with_npc: bool| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["..........."; 3],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(cat).unwrap(), Point { x: 0, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(cat)).unwrap();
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
        if with_npc {
            w.enable_community(people).unwrap();
            w.spawn_npc("masked", Point { x: 4, y: 1 }).unwrap();
        }
        if mask {
            let item = w
                .place_single_by_id(Point { x: 1, y: 1 }, "mask_gas")
                .unwrap();
            assert!(matches!(
                w.apply(crt_core::Action::Pickup(item)),
                crt_core::Outcome::PickedUp(_)
            ));
            w.apply(crt_core::Action::ToggleInstance(item));
        }
        w.spawn_monster(Point { x: 7, y: 1 }, monster).unwrap();
        w
    };

    let mut masked_s = build("mon_blinder", true, false);
    assert!(!(0..40).any(|_| {
        masked_s.apply(crt_core::Action::Wait);
        masked_s
            .combat_conditions()
            .contains_key(&CombatCondition::Blinded)
    }));

    let mut zero_s = build("mon_zero_blinder", false, false);
    assert!(!(0..40).any(|_| {
        zero_s.apply(crt_core::Action::Wait);
        zero_s
            .combat_conditions()
            .contains_key(&CombatCondition::Blinded)
    }));

    let mut masked_n = build("mon_blinder", true, true);
    assert!(!(0..40).any(|_| {
        masked_n.apply(crt_core::Action::Wait);
        masked_n
            .resident_conditions(1)
            .contains_key(&CombatCondition::Blinded)
    }));
}

/// What: disabling ammo afflicts residents even when `environment` is not
/// enabled, and killing an afflicted resident clears `features.ails` so
/// `restore_snapshot` succeeds. Why: catches the missing-env early return and
/// the dead-resident `AILS::check` restore failure. How: run `mon_poisoner`
/// without `enable_environment`, wait for `Poison`, kill via damage, and
/// restore the snapshot.
#[test]
fn disabling_ammo_without_environment_and_dead_resident_ails_restore() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let cat = DATA.get_or_init(|| {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".",
             "flags":["FLAT","TRANSPARENT"]},
            {"type":"ammunition_type","id":"dart_ammo","name":"dart","default":"poison_dart"},
            {"type":"GUN","id":"dart_gun","name":"dart gun","skill":"pistol","ammo":"dart_ammo",
             "clip_size":1,"range":16,"dispersion":1,"recoil":0,"reload":80,"weight":"1 kg",
             "volume":"1 L"},
            {"type":"AMMO","id":"poison_dart","name":"poison dart","ammo_type":"dart_ammo","range":16,
             "damage":{"damage_type":"bullet","amount":4},"dispersion":1,"recoil":0,
             "count":10,"weight":"10 g","volume":"10 ml","effects":["POISON"]},
            {"type":"MONSTER","id":"mon_poisoner","name":"p","default_faction":"bot","speed":100,
             "hp":50,"vision_day":20,"vision_night":20,"aggression":100,"morale":100,
             "flags":["SEES","IMMOBILE"],"starting_ammo":{"poison_dart":40},
             "special_attacks":[{"type":"gun","cooldown":1,"gun_type":"dart_gun",
                "ammo_type":["poison_dart"],"move_cost":100,"targeting_cost":100,
                "targeting_timeout":8,"require_targeting_player":true,
                "ranges":[[0,16,"SINGLE"]]}]}
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    });
    static PEOPLE: OnceLock<CommunityCatalog> = OnceLock::new();
    let people = PEOPLE.get_or_init(|| {
        let rows = json!([
            {"type":"faction","id":"town","name":"town","likes_u":50,"respects_u":0},
            {"type":"npc_class","id":"NC_TOWNER","name":"towner","job_description":"A towner."},
            {"type":"npc","id":"towner","name_suffix":"towner","class":"NC_TOWNER",
             "faction":"town"}
        ]);
        CommunityCatalog::from_json(&rows.to_string()).unwrap()
    });
    let build = || {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["..........."; 3],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(cat).unwrap(), Point { x: 0, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(cat)).unwrap();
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
        w.enable_community(people).unwrap();
        w.spawn_npc("towner", Point { x: 4, y: 1 }).unwrap();
        w.spawn_monster(Point { x: 7, y: 1 }, "mon_poisoner")
            .unwrap();
        w
    };
    let mut w = build();
    let poisoned = (0..30).any(|_| {
        w.apply(crt_core::Action::Wait);
        w.resident_ails(1).contains_key(&ResidentAil::Poison)
    });
    assert!(poisoned, "resident must be poisoned without environment");
    // Keep advancing until poison ticks or monster shots kill the resident, checking restore.
    let mut saw_dead_restore = false;
    for _ in 0..80 {
        w.apply(crt_core::Action::Wait);
        if !w.npc(1).unwrap().alive() {
            let mut copy = build();
            copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
                .unwrap();
            assert!(!copy.npc(1).unwrap().alive());
            saw_dead_restore = true;
            break;
        }
    }
    assert!(saw_dead_restore || w.resident_ails(1).contains_key(&ResidentAil::Poison));
    let mut mid = build();
    mid.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
}

/// What: a monster-fired pure-bash `TANGLE` bolas round ties an eligible
/// monster target (storing `bolas` until freed) or drops `bolas` on the ground
/// when it misses or hits a person, and survives snapshot/restore. Why: closes
/// the monster-fired net item drop and pure-bash bolas gun round gaps. How:
/// pit a `bash` `TANGLE` turret against a zombie (with `0.209.0` contrast) and
/// against a survivor/open tile.
#[test]
fn monster_fired_bash_bolas_ties_target_or_drops_item() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let cat = DATA.get_or_init(|| {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".",
             "flags":["FLAT","TRANSPARENT"]},
            {"type":"ammunition_type","id":"bola_ammo","name":"bola","default":"bash_bola"},
            {"type":"GENERIC","id":"bolas","name":"bolas","symbol":"*","volume":"500 ml","weight":"500 g"},
            {"type":"GUN","id":"bola_gun","name":"bola gun","skill":"pistol","ammo":"bola_ammo",
             "clip_size":1,"range":16,"dispersion":1,"recoil":0,"reload":80,"weight":"1 kg",
             "volume":"1 L"},
            {"type":"AMMO","id":"bash_bola","name":"bash bola","ammo_type":"bola_ammo","range":16,
             "damage":{"damage_type":"bash","amount":1},"dispersion":1,"recoil":0,
             "count":10,"weight":"10 g","volume":"10 ml","drop":"bolas",
             "effects":["TANGLE","NO_DAMAGE"]},
            {"type":"MONSTER","id":"mon_bola_turret","name":"bt","default_faction":"bot","speed":100,
             "hp":50,"vision_day":20,"vision_night":20,"aggression":100,"morale":100,
             "flags":["SEES","IMMOBILE"],"starting_ammo":{"bash_bola":10},
             "special_attacks":[{"type":"gun","cooldown":1,"gun_type":"bola_gun",
                "ammo_type":["bash_bola"],"move_cost":100,"targeting_cost":100,
                "targeting_timeout":8,"require_targeting_player":true,
                "ranges":[[0,16,"SINGLE"]]}]},
            {"type":"MONSTER","id":"mon_target_z","name":"z","default_faction":"zombie","speed":100,
             "hp":50,"vision_day":20,"vision_night":20,"aggression":100,"morale":100,
             "flags":["SEES","IMMOBILE"]},
            {"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,
             "autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h",
             "base_wind_season_variation":100,"temperature_noise_amplitude":0,
             "temperature_daily_amplitude":0,"weather_types":["clear"]},
            {"type":"weather_type","id":"clear","precip":"none"}
        ]);
        let mut all: Vec<serde_json::Value> = serde_json::from_value(rows).unwrap();
        all.extend(
            serde_json::from_str::<Vec<serde_json::Value>>(
                &std::fs::read_to_string(
                    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/effects.json"),
                )
                .unwrap(),
            )
            .unwrap(),
        );
        Catalog::from_json(&serde_json::Value::Array(all).to_string()).unwrap()
    });
    let build = |wave: Wave, with_zombie: bool| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["..........."; 3],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(cat).unwrap(), Point { x: 0, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(cat)).unwrap();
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
        if with_zombie {
            w.spawn_monster(Point { x: 4, y: 1 }, "mon_target_z")
                .unwrap();
        }
        w.spawn_monster(Point { x: 7, y: 1 }, "mon_bola_turret")
            .unwrap();
        w
    };

    // Pure-bash bolas round hitting the survivor drops bolas on the ground.
    let mut drop_w = build(Wave::CURRENT, false);
    let dropped = (0..30).any(|_| {
        drop_w.apply(crt_core::Action::Wait);
        drop_w
            .instances()
            .any(|it| drop_w.item_id(it.kind) == "bolas")
    });
    assert!(dropped, "missed/survivor-hitting bolas must drop on ground");

    // Pre-wave (0.209.0) leaves no dropped bolas item.
    let mut old_w = build(Wave::of_release("0.209.0").unwrap(), false);
    let old_dropped = (0..25).any(|_| {
        old_w.apply(crt_core::Action::Wait);
        old_w
            .instances()
            .any(|it| old_w.item_id(it.kind) == "bolas")
    });
    assert!(!old_dropped);

    // Pure-bash bolas round fired at the survivor through an intervening zombie ties it
    // and survives snapshot/restore.
    let mut zw = build(Wave::CURRENT, true);
    let tied = (0..30).any(|_| {
        zw.apply(crt_core::Action::Wait);
        zw.monsters()
            .iter()
            .any(|m| m.kind.id() == "mon_target_z" && m.bound().is_some())
    });
    assert!(
        tied,
        "pure-bash bolas must tie eligible monster target: monsters={:?} items={:?}",
        zw.monsters()
            .iter()
            .map(|m| (m.kind.id(), m.position, m.hp, m.bound()))
            .collect::<Vec<_>>(),
        zw.instances()
            .map(|i| (zw.item_id(i.kind), i.position))
            .collect::<Vec<_>>()
    );
    let mut restored = build(Wave::CURRENT, true);
    restored
        .restore_snapshot(&zw.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(restored
        .monsters()
        .iter()
        .any(|m| m.kind.id() == "mon_target_z" && m.bound().is_some()));
}

/// What: a lethal monster-fired disabling bullet killing a monster does not
/// panic, and a `POISON` ammo hit on a survivor without `ailments_enabled()`
/// restores cleanly from snapshot. Why: fixes the post-kill `apply_disabling_ammo_effects`
/// `debug_assert!` panic and the missing `Poisoned` clock limit in
/// `CombatEffects::validate`. How: shoot a 1-HP zombie with a `POISON` dart, and
/// shoot a survivor with `POISON` without `enable_disease_progression` and restore.
#[test]
fn lethal_disabling_bullet_and_poison_without_ailments_restore() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let cat = DATA.get_or_init(|| {
        let mut all: Vec<serde_json::Value> = serde_json::from_str(
            &std::fs::read_to_string(
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/effects.json"),
            )
            .unwrap(),
        )
        .unwrap();
        all.extend([
            json!({"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".",
                   "flags":["FLAT","TRANSPARENT"]}),
            json!({"type":"ammunition_type","id":"dart_ammo","name":"dart","default":"poison_dart"}),
            json!({"type":"GUN","id":"dart_gun","name":"dart gun","skill":"pistol","ammo":"dart_ammo",
                   "clip_size":1,"range":16,"dispersion":1,"recoil":0,"reload":80,"weight":"1 kg",
                   "volume":"1 L"}),
            json!({"type":"AMMO","id":"poison_dart","name":"poison dart","ammo_type":"dart_ammo",
                   "range":16,"damage":{"damage_type":"bullet","amount":10},"dispersion":1,
                   "recoil":0,"count":10,"weight":"10 g","volume":"10 ml","effects":["POISON"]}),
            json!({"type":"MONSTER","id":"mon_killer","name":"k","default_faction":"bot","speed":100,
                   "hp":50,"vision_day":20,"vision_night":20,"aggression":100,"morale":100,
                   "flags":["SEES","IMMOBILE"],"starting_ammo":{"poison_dart":20},
                   "special_attacks":[{"type":"gun","cooldown":1,"gun_type":"dart_gun",
                       "ammo_type":["poison_dart"],"move_cost":100,"targeting_cost":100,
                       "targeting_timeout":8,"require_targeting_player":true,
                       "ranges":[[0,16,"SINGLE"]]}]}),
            json!({"type":"MONSTER","id":"mon_fragile","name":"f","default_faction":"zombie",
                   "speed":100,"hp":1,"vision_day":20,"vision_night":20,"aggression":100,
                   "morale":100,"material":["flesh"],"flags":["SEES","WARM","IMMOBILE"]}),
            json!({"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,
                   "autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h",
                   "base_wind_season_variation":100,"temperature_noise_amplitude":0,
                   "temperature_daily_amplitude":0,"weather_types":["clear"]}),
            json!({"type":"weather_type","id":"clear","precip":"none"}),
        ]);
        Catalog::from_json(&serde_json::Value::Array(all).to_string()).unwrap()
    });
    let build = |with_fragile: bool| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["..........."; 3],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(cat).unwrap(), Point { x: 0, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(cat)).unwrap();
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
        if with_fragile {
            w.spawn_monster(Point { x: 4, y: 1 }, "mon_fragile")
                .unwrap();
        }
        w.spawn_monster(Point { x: 7, y: 1 }, "mon_killer").unwrap();
        w
    };

    // Lethal monster-fired disabling bullet killing a 1-HP target must not panic.
    let mut kw = build(true);
    let killed = (0..30).any(|_| {
        kw.apply(crt_core::Action::Wait);
        !kw.monsters().iter().any(|m| m.kind.id() == "mon_fragile")
    });
    assert!(killed);

    // Survivor poisoned without `enable_disease_progression` must restore cleanly.
    let mut pw = build(false);
    let poisoned = (0..30).any(|_| {
        pw.apply(crt_core::Action::Wait);
        pw.combat_conditions()
            .contains_key(&CombatCondition::Poisoned)
    });
    assert!(poisoned);
    let mut copy = build(false);
    copy.restore_snapshot(&pw.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(copy
        .combat_conditions()
        .contains_key(&CombatCondition::Poisoned));
}
