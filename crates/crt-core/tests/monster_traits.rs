//! The special attacks of every species of the base game, and who plays them.

use crt_core::{AttackSupport, Catalog};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}

/// JSONC to JSON: drop comments and the commas before a closing bracket.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    let mut string = false;
    while let Some(c) = chars.next() {
        if string {
            out.push(c);
            if c == '\\' {
                out.extend(chars.next());
            } else if c == '"' {
                string = false;
            }
        } else if c == '/' && chars.peek() == Some(&'/') {
            while chars.peek().is_some_and(|&c| c != '\n') {
                chars.next();
            }
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut last = ' ';
            for c in chars.by_ref() {
                if last == '*' && c == '/' {
                    break;
                }
                last = c;
            }
        } else {
            if matches!(c, ']' | '}') {
                let end = out.trim_end().len();
                if out[..end].ends_with(',') {
                    out.remove(end - 1);
                }
            }
            string = c == '"';
            out.push(c);
        }
    }
    out
}

fn rows(dir: &Path, out: &mut Vec<Value>) {
    let mut paths: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            rows(&path, out);
        } else if path
            .extension()
            .is_some_and(|e| e == "json" || e == "jsonc")
        {
            let text = plain(&fs::read_to_string(&path).unwrap());
            let value: Value = serde_json::from_str(&text).unwrap();
            let list = value.as_array().cloned().unwrap_or_else(|| vec![value]);
            out.extend(list.into_iter().filter(|r| r["type"] == "MONSTER"));
        }
    }
}

fn name(entry: &Value) -> Option<&str> {
    entry[0]
        .as_str()
        .or_else(|| entry["id"].as_str())
        .or_else(|| entry["type"].as_str())
}

/// The ids of every concrete species after `copy-from`, as `mtype::load`
/// reads them. A child copies the parent that is loaded at that time, so a
/// later redefinition of the parent does not change it.
fn resolved(rows: &[Value]) -> BTreeSet<(String, String)> {
    let mut loaded = BTreeMap::<&str, (bool, BTreeSet<String>)>::new();
    let mut pending: Vec<&Value> = rows.iter().collect();
    while !pending.is_empty() {
        let before = pending.len();
        pending.retain(|row| {
            let parent = row["copy-from"].as_str();
            let mut ids = match parent {
                Some(id) => match loaded.get(id) {
                    Some((_, ids)) => ids.clone(),
                    None => return true,
                },
                None => BTreeSet::new(),
            };
            let replace = row.get("special_attacks").is_some();
            if replace {
                ids.clear();
            }
            if replace || parent.is_some() {
                let source = if replace { *row } else { &row["extend"] };
                let entries = source["special_attacks"].as_array().into_iter().flatten();
                ids.extend(entries.filter_map(name).map(str::to_owned));
            }
            if !replace {
                for id in row["delete"]["special_attacks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    ids.remove(id.as_str().unwrap_or_default());
                }
            }
            let id = row["id"]
                .as_str()
                .or_else(|| row["abstract"].as_str())
                .unwrap();
            loaded.insert(id, (row.get("abstract").is_some(), ids));
            false
        });
        assert!(pending.len() < before, "copy-from without a parent");
    }
    loaded
        .into_iter()
        .filter(|(_, (template, _))| !template)
        .flat_map(|(species, (_, ids))| ids.into_iter().map(move |id| (species.to_owned(), id)))
        .collect()
}

/// The ids without a rule, as the port plan lists them.
const MISSING: &str = "ABSORB_MEAT ANTQUEEN ASSIST BIO_OP_BIOJUTSU BIO_OP_TAKEDOWN BOOMER_GLOW \
    BRANDISH BREATHE CALLBLOBS CHECK_UP CHICKENBOT COMMAND_BUFF COPBOT DANCE DARKMAN DERMATIK \
    DISAPPEAR DOGTHING EAT_CROP EAT_FOOD EVOLVE_KILL_STRIKE FEAR_PARALYZE FLAMETHROWER \
    FLESH_GOLEM FLESH_TENDRIL FORMBLOB FUNGAL_TRAIL FUNGUS FUNGUS_BIG_BLOSSOM FUNGUS_BRISTLE \
    FUNGUS_FORTIFY FUNGUS_GROWTH FUNGUS_HAZE FUNGUS_INJECT FUNGUS_SPROUT GENERATOR GENE_STING \
    GRENADIER GRENADIER_ELITE GROWPLANTS GROW_VINE JACKSON KAMIKAZE LEECH_SPAWNER \
    MON_LEECH_EVOLUTION MULTI_ROBOT OPERATE PARA_STING PARROT PARROT_AT_DANGER PHOTOGRAPH PLANT \
    PULL_METAL_WEAPON RATKING RESURRECT RIOTBOT SCIENCE SEARCHLIGHT SHOCKSTORM SLIMESPRING STARE \
    STRETCH_BITE SUICIDE TINDALOS_TELEPORT TRIFFID_GROWTH TRIFFID_HEARTBEAT VINE ZOMBIE_FUSE \
    deployer ghost_static_bolt spell";

/// Every pair of species and attack in the base game is known to CRT, and
/// the pairs are those that the JSON declares. The test resolves `copy-from`
/// itself, so a wrong inheritance in the catalog shows. The counts are those
/// of the acceptance text: 631 species, 866 pairs, 106 ids, of which 303
/// pairs and 71 ids have no rule. A later attack package moves its ids out.
#[test]
fn every_attack_of_the_base_game_is_known_or_missing() {
    let data = Catalog::load_for_mission(&root()).unwrap();
    let all: Vec<_> = data.special_attacks().collect();
    assert_eq!(data.monster_definitions().len(), 631);
    let species: BTreeSet<_> = all.iter().map(|a| a.0).collect();
    assert_eq!(species.len(), 467);
    assert_eq!(all.len(), 866);
    let ids = |pick: fn(AttackSupport) -> bool| {
        let rows: Vec<_> = all.iter().filter(|a| pick(a.2)).collect();
        let ids: BTreeSet<_> = rows.iter().map(|a| a.1).collect();
        (rows.len(), ids)
    };
    assert_eq!(ids(|_| true).1.len(), 106);
    let known = ids(|s| matches!(s, AttackSupport::Known(_)));
    assert_eq!((known.0, known.1.len()), (499, 33));
    let guns = ids(|s| matches!(s, AttackSupport::Gun { .. }));
    assert_eq!((guns.0, guns.1.len()), (62, 1));
    // The gun rules cannot shoot every weapon.
    assert_eq!(ids(|s| s == AttackSupport::Gun { fired: true }).0, 27);
    assert_eq!(ids(|s| s == AttackSupport::PaidBot).0, 2);
    assert_eq!(ids(|s| s == AttackSupport::Named).0, 0);
    let missing = ids(|s| s == AttackSupport::Missing);
    assert_eq!(missing.0, 303);
    assert_eq!(
        missing.1,
        MISSING.split_whitespace().collect::<BTreeSet<_>>()
    );

    let mut list = Vec::new();
    rows(&root(), &mut list);
    let expected = resolved(&list);
    let found: BTreeSet<_> = all
        .iter()
        .map(|a| (a.0.to_owned(), a.1.to_owned()))
        .collect();
    let extra: Vec<_> = found.difference(&expected).collect();
    let lost: Vec<_> = expected.difference(&found).collect();
    assert!(
        extra.is_empty() && lost.is_empty(),
        "extra {extra:?} lost {lost:?}"
    );
}
