//! What a species is like outside its combat numbers. Each group belongs to
//! the rules that read it, so a rule takes `def.traits.healing` and leaves the
//! rest alone. Traits that BN gives as flags, such as VENOM, ACIDTRAIL or
//! NIGHT_INVISIBILITY, stay in `MonsterDefinition::flags`.
//!
//! combat-attack-registry fills the groups while the catalog loads, with
//! inheritance and the triggers of the species resolved. They stay out of
//! the hash of the definition and get one of their own.

//!
//! A new field changes the hash of every saved campaign. It needs
//! `skip_serializing_if` for its default and a hash of its own wave.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use crate::{catalog::food::duration, fingerprint::Fingerprint, Catalog};

/// The names of `mon_trigger` as JSON writes them.
const TRIGGERS: [&str; 12] = [
    "STALK",
    "MEAT",
    "PLAYER_WEAK",
    "PLAYER_CLOSE",
    "HURT",
    "FIRE",
    "FRIEND_DIED",
    "FRIEND_ATTACKED",
    "SOUND",
    "PLAYER_NEAR_BABY",
    "MATING_SEASON",
    "NETHER_ATTENTION",
];

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct MonsterTraits {
    pub(crate) temper: Temper,
    pub(crate) healing: Healing,
    pub(crate) remains: Remains,
    /// BN `luminance`. The brightness of its own square, 0 for none.
    pub(crate) glow: u16,
    /// BN `emit_fields`. Emission id and the seconds between two of them.
    pub(crate) emissions: BTreeMap<String, u32>,
    pub(crate) young: Young,
    pub(crate) matter: Matter,
}

/// BN trigger names, for example HURT, FRIEND_DIED or PLAYER_CLOSE. The
/// triggers of fear are in `MonsterDefinition::fear_triggers`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Temper {
    pub(crate) anger: BTreeSet<String>,
    pub(crate) placate: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Healing {
    /// BN `regenerates`, in health per second.
    pub(crate) per_second: u16,
    /// BN `regenerates_in_dark`.
    pub(crate) in_dark: bool,
    /// BN `regen_morale`.
    pub(crate) restores_morale: bool,
    /// BN `regeneration_modifiers` by effect id.
    pub(crate) modifiers: BTreeMap<String, HealingModifier>,
}

/// In thousandths, because the catalog compares and hashes its values.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct HealingModifier {
    pub(crate) base: i32,
    /// For each level of the effect after the first.
    pub(crate) scaling: i32,
}

/// BN `reproduction.baby_monster` and `baby_flags`. The mating trigger
/// itself, MATING_SEASON, is one of [`Temper::anger`].
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Young {
    pub(crate) baby: Option<String>,
    /// The seasons, as BN writes them, in which the species breeds.
    pub(crate) seasons: BTreeSet<String>,
}

/// The materials that BN's `monster::on_load` heals while away.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Matter {
    pub(crate) flesh: bool,
    pub(crate) veggy: bool,
    /// Every material, which decides how fire takes the body.
    #[serde(skip)]
    pub(crate) all: BTreeSet<String>,
}

/// The species that a body becomes.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Remains {
    pub(crate) zombify_into: Option<String>,
    pub(crate) burn_into: Option<String>,
}

/// The strings of a member that is one string or an array of them.
fn strings(value: &Value) -> impl Iterator<Item = &str> {
    let rows = value.as_array().into_iter().flatten();
    value
        .as_str()
        .into_iter()
        .chain(rows.filter_map(Value::as_str))
}

/// One member that generic_factory reads as a set: a direct member replaces
/// the inherited set, and only without it `extend` and `delete` change it.
fn tag_set(
    row: &Value,
    key: &str,
    inherited: bool,
    check: fn(&str) -> Result<()>,
    out: &mut BTreeSet<String>,
) -> Result<()> {
    if let Some(value) = row.get(key) {
        out.clear();
        for name in strings(value) {
            check(name)?;
            out.insert(name.to_owned());
        }
    } else if inherited {
        for name in strings(&row["extend"][key]) {
            check(name)?;
            out.insert(name.to_owned());
        }
        for name in strings(&row["delete"][key]) {
            check(name)?;
            out.remove(name);
        }
    }
    Ok(())
}

/// Trigger names as in JSON. An unknown name is an error, also in `delete`.
pub(super) fn triggers(
    row: &Value,
    key: &str,
    inherited: bool,
    out: &mut BTreeSet<String>,
) -> Result<()> {
    let known = |name: &str| {
        ensure!(TRIGGERS.contains(&name), "unknown monster trigger {name}");
        Ok(())
    };
    tag_set(row, key, inherited, known, out)
}

/// BN `optional` of a number: the direct value, or else a factor above zero
/// and not one, or else an amount to add.
fn number(row: &Value, key: &str, current: f64) -> Result<f64> {
    if let Some(value) = row.get(key) {
        return value.as_f64().with_context(|| format!("invalid {key}"));
    }
    if let Some(factor) = row["proportional"][key].as_f64() {
        if factor > 0.0 && factor != 1.0 {
            return Ok(current * factor);
        }
    }
    Ok(current + row["relative"][key].as_f64().unwrap_or(0.0))
}

/// Cut a fraction as BN does for an integer, and keep the value in range.
/// A negative amount is read as none.
fn whole(value: f64) -> u16 {
    value.trunc().clamp(0.0, f64::from(u16::MAX)) as u16
}

fn flag(row: &Value, key: &str, out: &mut bool) -> Result<()> {
    if let Some(value) = row.get(key) {
        *out = value.as_bool().with_context(|| format!("invalid {key}"))?;
    }
    Ok(())
}

/// A species id. BN's null id is none.
fn species(row: &Value, key: &str, out: &mut Option<String>) -> Result<()> {
    if let Some(value) = row.get(key) {
        let id = value.as_str().with_context(|| format!("invalid {key}"))?;
        *out = (!matches!(id, "" | "mon_null")).then(|| id.to_owned());
    }
    Ok(())
}

/// `mtype::add_regeneration_modifiers`, in thousandths. The last row of an
/// effect wins.
fn modifiers(rows: &Value, out: &mut BTreeMap<String, HealingModifier>) -> Result<()> {
    let thousandths = |v: &Value| (v.as_f64().unwrap_or(0.0) * 1000.0).round() as i32;
    for row in rows.as_array().into_iter().flatten() {
        let effect = row["effect"]
            .as_str()
            .context("regeneration modifier without an effect")?;
        let modifier = HealingModifier {
            base: thousandths(&row["base_mod"]),
            scaling: thousandths(&row["scaling_mod"]),
        };
        out.insert(effect.to_owned(), modifier);
    }
    Ok(())
}

impl MonsterTraits {
    /// One row of `mtype::load` onto the traits of the parent.
    pub(super) fn apply(&mut self, row: &Value) -> Result<()> {
        let inherited = row.get("copy-from").is_some();
        triggers(row, "anger_triggers", inherited, &mut self.temper.anger)?;
        triggers(row, "placate_triggers", inherited, &mut self.temper.placate)?;
        let healing = &mut self.healing;
        healing.per_second = whole(number(row, "regenerates", healing.per_second.into())?);
        flag(row, "regenerates_in_dark", &mut healing.in_dark)?;
        flag(row, "regen_morale", &mut healing.restores_morale)?;
        let key = "regeneration_modifiers";
        if let Some(rows) = row.get(key) {
            healing.modifiers.clear();
            modifiers(rows, &mut healing.modifiers)?;
        } else if inherited {
            modifiers(&row["extend"][key], &mut healing.modifiers)?;
            for effect in strings(&row["delete"][key]) {
                healing.modifiers.remove(effect);
            }
        }
        self.glow = whole(number(row, "luminance", self.glow.into())?);
        species(row, "zombify_into", &mut self.remains.zombify_into)?;
        species(row, "burn_into", &mut self.remains.burn_into)?;
        self.emit(row)?;
        let materials = &mut self.matter;
        let mut names = materials.all.clone();
        tag_set(row, "material", inherited, |_| Ok(()), &mut names)?;
        materials.flesh = names.contains("flesh");
        materials.veggy = names.contains("veggy");
        materials.all = names;
        if let Some(repro) = row.get("reproduction") {
            // The breeding reader names a row that is left out here.
            if repro.get("baby_monster").map_or(true, Value::is_string) {
                species(repro, "baby_monster", &mut self.young.baby)?;
            }
        }
        if let Some(seasons) = row.get("baby_flags") {
            self.young.seasons = strings(seasons).map(str::to_owned).collect();
        }
        Ok(())
    }

    /// BN never clears `emit_fields` and keeps the delay of an id that the
    /// parent has, so a child only adds.
    fn emit(&mut self, row: &Value) -> Result<()> {
        let Some(rows) = row["emit_fields"].as_array() else {
            return Ok(());
        };
        let plain = rows.first().is_some_and(Value::is_string);
        for entry in rows {
            let (id, delay) = if plain {
                (entry.as_str(), 1)
            } else {
                // A bare number would be hours. BN wants a string here.
                let delay = entry["delay"]
                    .as_str()
                    .and_then(|_| duration(&entry["delay"]));
                let delay = delay.context("invalid emit_fields delay")?;
                (
                    entry["emit_id"].as_str(),
                    delay.clamp(1, u32::MAX.into()) as u32,
                )
            };
            let id = id.context("invalid emit_fields entry")?;
            self.emissions.entry(id.to_owned()).or_insert(delay);
        }
        Ok(())
    }
}

impl Catalog {
    /// Species, traits and declared attacks. Not part of any older hash.
    /// Declared guns and future-wave summons (`later_monsters`) are left out:
    /// the gun rules have a hash of their own, and adding a later-wave summon
    /// must not change earlier save fingerprints.
    pub(crate) fn monster_traits_hash(&self) -> Result<u64> {
        let mut rules = Fingerprint::new();
        for d in self.monster_definitions() {
            let attacks: Vec<_> = d
                .tactics
                .declared
                .values()
                .filter(|a| a.actor.as_deref() != Some("gun"))
                .collect();
            rules.record(&(&d.id, &d.traits, attacks))?;
        }
        Ok(rules.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{checkout, mods::ModIndex, AttackDeclaration};
    use serde_json::json;

    fn traits<'a>(data: &'a Catalog, id: &str) -> &'a MonsterTraits {
        &data.monster_definition(id).unwrap().traits
    }

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    /// The traits of real species, with inheritance and species triggers, are
    /// those of the JSON as BN reads it. The totals were counted from the
    /// data by hand, so a wrong inheritance rule changes them.
    #[test]
    fn real_species_have_their_traits() {
        let data = checkout::data();
        let count = |f: &dyn Fn(&MonsterTraits) -> bool| {
            data.monster_definitions().filter(|d| f(&d.traits)).count()
        };
        assert_eq!(count(&|t| t.healing.per_second > 0), 36);
        assert_eq!(count(&|t| t.healing.in_dark), 5);
        assert_eq!(count(&|t| t.healing.restores_morale), 7);
        assert_eq!(count(&|t| !t.healing.modifiers.is_empty()), 24);
        assert_eq!(count(&|t| t.glow > 0), 49);
        assert_eq!(count(&|t| t.remains.zombify_into.is_some()), 45);
        assert_eq!(count(&|t| t.remains.burn_into.is_some()), 99);
        assert_eq!(count(&|t| !t.emissions.is_empty()), 22);
        assert_eq!(count(&|t| !t.temper.anger.is_empty()), 189);
        assert_eq!(count(&|t| !t.temper.placate.is_empty()), 73);
        let rad = traits(data, "mon_zombie_radiation_1");
        assert_eq!((rad.healing.per_second, rad.glow), (1, 8));
        let brute = traits(data, "mon_zombie_radiation_2");
        assert_eq!((brute.healing.per_second, brute.glow), (5, 24));
        assert_eq!(brute.emissions["emit_toxic_stream_small"], 1);
        assert_eq!(
            traits(data, "mon_signal_maw").emissions["emit_physical_static"],
            4
        );
        assert_eq!(
            traits(data, "mon_breather_hub").emissions["emit_hot_air4_blast"],
            8
        );
        let smoker = &traits(data, "mon_zombie_smoker_evolved_toxic").emissions;
        assert_eq!(smoker.len(), 2);
        assert_eq!(
            (smoker["emit_smoke_stream"], smoker["emit_toxic_stream"]),
            (1, 1)
        );
        let burnt = &traits(data, "mon_zombie").remains.burn_into;
        assert_eq!(burnt.as_deref(), Some("mon_zombie_scorched"));
        let pipe = traits(data, "mon_feral_human_pipe");
        assert_eq!(pipe.remains.zombify_into.as_deref(), Some("mon_zombie"));
        assert_eq!(
            pipe.temper.anger,
            set(&["FRIEND_ATTACKED", "FRIEND_DIED", "HURT"])
        );
        assert_eq!(traits(data, "mon_dog").temper.placate, set(&["MEAT"]));
    }

    /// A child copies its parent and edits it: `delete` of triggers that the
    /// species gives back, a proportional number, added modifiers, an added
    /// emission that keeps the parent's delay and a null id. The expected
    /// numbers follow `mtype::load` and `mtype::finalize`.
    #[test]
    fn traits_follow_their_parent() {
        let rows = json!([
            {"type":"SPECIES","id":"beast","anger_triggers":["HURT"]},
            {"type":"MONSTER","id":"x","hp":1},
            {"type":"MONSTER","id":"parent","hp":8,"species":["beast"],
             "anger_triggers":["STALK","PLAYER_WEAK"],"regenerates":10,"luminance":7,
             "regeneration_modifiers":[{"effect":"onfire","base_mod":-0.3,"scaling_mod":-0.15}],
             "emit_fields":[{"emit_id":"emit_a","delay":"4 seconds"}],"zombify_into":"x",
             "material":["flesh"],"reproduction":{"baby_monster":"x"},
             "baby_flags":["SPRING"]},
            {"type":"MONSTER","id":"child","copy-from":"parent",
             "delete":{"anger_triggers":["HURT","STALK"]},
             "proportional":{"regenerates":0.75},
             "extend":{"regeneration_modifiers":
                 [{"effect":"dazed","base_mod":-0.25,"scaling_mod":-0.125}]},
             "emit_fields":["emit_a","emit_b"],"zombify_into":"mon_null"},
            {"type":"MONSTER","id":"slow","hp":8,
             "emit_fields":[{"emit_id":"emit_a","delay":"30 m"}],"material":"veggy",
             "extend":{"anger_triggers":["HURT"]}}
        ]);
        let data = Catalog::from_json(&rows.to_string()).unwrap();
        let child = traits(&data, "child");
        assert_eq!(child.temper.anger, set(&["HURT", "PLAYER_WEAK"]));
        assert_eq!((child.healing.per_second, child.glow), (7, 7));
        let modifiers: Vec<_> = child
            .healing
            .modifiers
            .iter()
            .map(|(id, m)| (id.as_str(), m.base, m.scaling))
            .collect();
        assert_eq!(modifiers, [("dazed", -250, -125), ("onfire", -300, -150)]);
        assert_eq!(
            (child.emissions["emit_a"], child.emissions["emit_b"]),
            (4, 1)
        );
        assert_eq!(child.remains.zombify_into, None);
        assert_eq!(child.young.baby.as_deref(), Some("x"));
        assert_eq!(child.young.seasons, set(&["SPRING"]));
        assert!(child.matter.flesh && !child.matter.veggy);
        let slow = traits(&data, "slow");
        assert_eq!(slow.emissions["emit_a"], 1800);
        assert!(slow.matter.veggy && !slow.matter.flesh);
        // Without a parent BN reads nothing from `extend`.
        assert!(slow.temper.anger.is_empty());
        for row in [
            json!({"type":"MONSTER","id":"bad","hp":1,"anger_triggers":["FOO"]}),
            json!({"type":"MONSTER","id":"bad","hp":1,"copy-from":"x",
                   "delete":{"placate_triggers":["FOO"]}}),
        ] {
            let rows = json!([{"type":"MONSTER","id":"x","hp":1}, row]);
            let error = Catalog::from_json(&rows.to_string()).unwrap_err();
            assert!(format!("{error:#}").contains("unknown monster trigger FOO"));
        }
    }

    /// The traits and the declared attacks are in no older hash, so earlier
    /// campaigns load, and the new hash sees a change of either.
    #[test]
    fn traits_have_a_hash_of_their_own() {
        let load = |glow: u16, cooldown: u32| {
            let rows = json!([{"type":"MONSTER","id":"m","hp":8,"luminance":glow,
                               "special_attacks":[["PARROT",cooldown]]}]);
            Catalog::from_json(&rows.to_string()).unwrap()
        };
        let base = load(5, 3);
        for other in [load(6, 3), load(5, 4)] {
            assert_eq!(base.tactics_hash().unwrap(), other.tactics_hash().unwrap());
            assert_eq!(
                base.advanced_tactics_hash().unwrap(),
                other.advanced_tactics_hash().unwrap()
            );
            assert_eq!(
                base.combat_effects_hash().unwrap(),
                other.combat_effects_hash().unwrap()
            );
            let definition = |d: &Catalog| serde_json::to_value(d.monster_definition("m").unwrap());
            assert_eq!(definition(&base).unwrap(), definition(&other).unwrap());
            assert_ne!(
                base.monster_traits_hash().unwrap(),
                other.monster_traits_hash().unwrap()
            );
        }
        let attack: &AttackDeclaration =
            &base.monster_definition("m").unwrap().tactics.declared["PARROT"];
        assert_eq!(attack.cooldown, 3);
    }

    /// The mod No_Zombify takes `zombify_into` from every species through
    /// `monster_adjustment`, and leaves the older tactics hash alone.
    #[test]
    fn no_zombify_reaches_the_traits() {
        let mods = ModIndex::discover(&checkout::data_root().join("mods")).unwrap();
        let load = |ids: &[&str]| mods.resolve(ids).unwrap().load_for_mission().unwrap();
        let with = load(&["bn", "no_zombify"]);
        let without = load(&["bn"]);
        let zombifies = |d: &Catalog| {
            d.monster_definitions()
                .filter(|m| m.traits.remains.zombify_into.is_some())
                .count()
        };
        assert_eq!(zombifies(&with), 0);
        assert!(zombifies(&without) > 0);
        assert_eq!(
            with.tactics_hash().unwrap(),
            without.tactics_hash().unwrap()
        );
    }

    /// What: adding a creature to `later_monsters` leaves `monster_traits_hash`
    /// unchanged. Why: future-wave summons must not break older save
    /// fingerprints. How: compare a catalog before and after inserting a
    /// `monsters.later` entry.
    #[test]
    fn monster_traits_hash_ignores_later_monsters() {
        let json =
            r#"[{"type":"MONSTER","id":"base_m","name":"m","symbol":"m","hp":10,"speed":100}]"#;
        let base = Catalog::from_json(json).unwrap();
        let before = base.monster_traits_hash().unwrap();
        let mut with_later = Catalog::from_json(json).unwrap();
        let extra = base.monster_definition("base_m").unwrap().clone();
        std::sync::Arc::make_mut(&mut with_later.monsters)
            .later
            .insert("future_m".into(), extra);
        assert_eq!(with_later.monster_traits_hash().unwrap(), before);
    }
}
