//! The state of a resident that BN writes and CRT keeps, also where nothing
//! uses it yet. These are pure readers of the NPC record. A strange entry
//! costs that entry and not the whole save, and every limit of
//! `World::install_profile` is met here.

use super::super::Inventory;
use crate::world::bn_save::actors::BODY;
use crate::world::community::{
    Affliction, Aim, AllyRule, Ammo, Engagement, Errand, Parts, PickupRule, Power, Profile,
    ResidentImplant, ResidentPart, ResidentTrait, Rules,
};
use crate::{catalog::EffectKind, Catalog, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The main parts of BN, in the order of `BodyPart::MAIN`.
const MAIN: [&str; 6] = ["torso", "head", "arm_l", "arm_r", "leg_l", "leg_r"];
/// The place of those parts in the old arrays, which begin with the head.
const IN_ARRAYS: [usize; 6] = [1, 0, 2, 3, 4, 5];
const MAX_ROWS: usize = 4096;
/// BN waits at most three days at ten times the normal delay.
const MAX_WAIT: i64 = 30 * 86_400;

/// The names of `ally_rule_strs` in BN.
const RULES: [(&str, AllyRule); 17] = [
    ("use_guns", AllyRule::UseGuns),
    ("use_grenades", AllyRule::UseGrenades),
    ("use_silent", AllyRule::UseSilent),
    ("avoid_friendly_fire", AllyRule::AvoidFriendlyFire),
    ("allow_pick_up", AllyRule::AllowPickUp),
    ("allow_bash", AllyRule::AllowBash),
    ("allow_sleep", AllyRule::AllowSleep),
    ("allow_complain", AllyRule::AllowComplain),
    ("allow_pulp", AllyRule::AllowPulp),
    ("close_doors", AllyRule::CloseDoors),
    ("follow_close", AllyRule::FollowClose),
    ("avoid_doors", AllyRule::AvoidDoors),
    ("hold_the_line", AllyRule::HoldTheLine),
    ("ignore_noise", AllyRule::IgnoreNoise),
    ("forbid_engage", AllyRule::ForbidEngage),
    ("follow_distance_2", AllyRule::FollowDistance2),
    ("move_own_pace", AllyRule::MoveOwnPace),
];

pub(in crate::world::bn_save::nearby) struct Health {
    pub torso: [u16; 2],
    /// In the order of `MAIN`. `None` when BN did not save all six.
    parts: Option<[[u16; 2]; 6]>,
}

/// `None` for the dead: the flag, or a torso or head without health. Fails
/// only without any torso.
pub(in crate::world::bn_save::nearby) fn health(n: &Value) -> Result<Option<Health>> {
    let number = |v: &Value| v.as_i64();
    let mut parts = MAIN.map(|name| {
        let part = &n["body"][name];
        number(&part["hp_cur"]).zip(number(&part["hp_max"]))
    });
    // The arrays of old saves are read after `body` and replace it.
    let array = |key: &str| {
        let values = n[key].as_array().filter(|a| a.len() == 6)?;
        values.iter().map(number).collect::<Option<Vec<_>>>()
    };
    if let Some((cur, max)) = array("hp_cur").zip(array("hp_max")) {
        parts = IN_ARRAYS.map(|i| Some((cur[i], max[i])));
    }
    let torso = parts[0].context("invalid BN resident health")?;
    if n["dead"] == true || torso.0 <= 0 || parts[1].is_some_and(|head| head.0 <= 0) {
        return Ok(None);
    }
    let fit = |(cur, max): (i64, i64)| {
        let max = max.clamp(1, 9999);
        [cur.clamp(0, max) as u16, max as u16]
    };
    let all = parts.iter().all(Option::is_some);
    Ok(Some(Health {
        torso: fit(torso),
        parts: all.then(|| parts.map(|p| fit(p.expect("all six")))),
    }))
}

/// What the record of a resident becomes.
pub(super) struct Imported {
    pub profile: Option<Box<Profile>>,
    pub webbed: u8,
    pub asked_until: u64,
    /// Seconds left of `npc_run_away` and `npc_fire_bad`. They are states of
    /// the combat AI and no effects on the body.
    pub flee_seconds: u8,
    pub fire_seconds: u8,
}

#[derive(Default)]
struct Effects {
    afflictions: Vec<Affliction>,
    broken: [bool; 6],
    webbed: u8,
    asked_seconds: Option<u64>,
    flee_seconds: u8,
    fire_seconds: u8,
}

fn plain(text: &str) -> bool {
    (1..=256).contains(&text.len()) && !text.chars().any(char::is_control)
}

fn coordinates([x, y, z]: [i32; 3]) -> bool {
    let flat = 1 << 30;
    (-flat..=flat).contains(&x) && (-flat..=flat).contains(&y) && (-10..=10).contains(&z)
}

/// Seconds since the game last simulated this resident.
fn missed(n: &Value, turn: u32) -> u64 {
    let last = n["last_updated"].as_i64();
    last.map_or(0, |last| (i64::from(turn) - last).max(0) as u64)
}

/// BN `npc::batch_turns` moves a permanent effect only in steps of 30 and 5
/// minutes, and a step longer than what is left leaves one second.
fn coarse(left: u64, missed: u64) -> (u64, bool) {
    let mut dt = missed;
    let (mut left, mut moved) = (left, false);
    for (step, least) in [(1800, 1860), (300, 360)] {
        if dt < least {
            continue;
        }
        let count = (dt - least) / step + 1;
        dt -= count * step;
        if left > 1 {
            moved = true;
            left = left
                .checked_sub(count.saturating_mul(step))
                .unwrap_or(if left % step == 0 { 0 } else { 1 });
        }
    }
    (left, moved)
}

/// Seconds left and level after the missed time. `None` when the effect has
/// ended. BN sets the level from the time left whenever that time changes.
fn left(
    kind: &EffectKind,
    duration: i64,
    intensity: i64,
    permanent: bool,
    missed: u64,
) -> Option<(u32, u16)> {
    let duration = u64::try_from(duration).ok().filter(|&d| d > 0)?;
    let (left, changed) = if permanent {
        coarse(duration, missed)
    } else {
        (duration.saturating_sub(missed), missed > 0)
    };
    let left = u32::try_from(left.min(i32::MAX as u64)).expect("limited");
    if left == 0 {
        return None;
    }
    let level = if changed && kind.period > 0 {
        (left / kind.period + 1).min(u32::from(kind.max_intensity)) as u16
    } else {
        intensity.clamp(1, i64::from(u16::MAX)) as u16
    };
    Some((left, level))
}

/// Joules. BN writes `J` or `kJ`, and very old saves `mJ` for the same number
/// as `J`. Zero when it cannot be read.
fn energy(value: &Value) -> u64 {
    let parts = value.as_str().and_then(|s| s.split_once(' '));
    parts.map_or(0, |(amount, unit)| {
        let factor = match unit {
            "kJ" => 1000,
            "J" | "mJ" => 1,
            _ => 0,
        };
        let amount = amount.parse::<i64>().unwrap_or(0).max(0) as u64;
        amount.saturating_mul(factor)
    })
}

fn power(n: &Value) -> Option<Power> {
    let limit = energy(&n["max_power_level"]);
    let joules = energy(&n["power_level"]).min(limit);
    (limit > 0).then_some(Power { joules, limit })
}

struct Reader<'a> {
    data: &'a Catalog,
    turn: u32,
    warnings: &'a mut BTreeSet<String>,
}

impl Reader<'_> {
    fn omitted(&mut self) {
        self.warnings
            .insert("Some effects, bionics, mutations or orders of residents were omitted.".into());
    }

    fn list<'v>(&mut self, rows: &'v Value) -> &'v [Value] {
        let rows = rows.as_array().map_or(&[][..], Vec::as_slice);
        if rows.len() > MAX_ROWS {
            self.omitted();
        }
        &rows[..rows.len().min(MAX_ROWS)]
    }

    fn effects(&mut self, n: &Value) -> Result<Effects> {
        let missed = missed(n, self.turn);
        let mut out = Effects::default();
        let mut found = BTreeMap::new();
        let mut rows = 0;
        for (id, parts) in n["effects"].as_object().into_iter().flatten() {
            for (key, row) in parts.as_object().into_iter().flatten() {
                rows += 1;
                let part = key.parse::<usize>().ok().and_then(|i| {
                    let name = BODY.get(i)?;
                    Some((i, *name))
                });
                let kind = self.data.effect_kind(id);
                let numbers = row["duration"].as_i64().zip(row["intensity"].as_i64());
                let (Some((index, part)), Some(kind), Some((duration, intensity)), true) =
                    (part, kind, numbers, rows <= MAX_ROWS)
                else {
                    self.omitted();
                    continue;
                };
                // The ground decides this again when BN loads the resident.
                if id == "bouldering" {
                    continue;
                }
                if id == "infection" {
                    self.omitted();
                    continue;
                }
                let permanent = row["permanent"] == true || kind.permanent;
                let Some((seconds, level)) = left(kind, duration, intensity, permanent, missed)
                else {
                    continue;
                };
                match id.as_str() {
                    // The rules of webs take no other value.
                    "webbed" => {
                        ensure!(
                            part == "num_bp" && level <= 3,
                            "invalid BN webbed effect"
                        );
                        out.webbed = level as u8;
                    }
                    "asked_to_train" => {
                        let seconds = if permanent {
                            u64::MAX
                        } else {
                            u64::from(seconds)
                        };
                        out.asked_seconds = out.asked_seconds.max(Some(seconds));
                    }
                    "npc_run_away" => out.flee_seconds = seconds.min(10) as u8,
                    "npc_fire_bad" => out.fire_seconds = seconds.min(5) as u8,
                    "disabled" => {
                        // The arms and legs among the parts of BN.
                        let limb = match index {
                            4 => Some(2),
                            5 => Some(3),
                            8 => Some(4),
                            9 => Some(5),
                            _ => None,
                        };
                        if let Some(limb) = limb {
                            out.broken[limb] = true;
                        }
                    }
                    _ => {
                        found.insert(
                            (id.clone(), part),
                            Affliction {
                                id: id.clone(),
                                part: part.into(),
                                start: 0,
                                seconds,
                                intensity: level,
                                permanent,
                            },
                        );
                    }
                }
            }
        }
        out.afflictions = found.into_values().collect();
        Ok(out)
    }

    fn implants(&mut self, n: &Value) -> Vec<ResidentImplant> {
        let mut out = Vec::new();
        for row in self.list(&n["my_bionics"]) {
            let Some(id) = row["id"]
                .as_str()
                .filter(|id| plain(id) && self.data.bionic(id).is_some())
            else {
                self.omitted();
                continue;
            };
            let number = |key: &str| row[key].as_i64().unwrap_or(0);
            let ammo = row["ammo_loaded"]
                .as_str()
                .filter(|&a| a != "null" && plain(a))
                .map(|a| Ammo {
                    id: a.into(),
                    count: number("ammo_count").clamp(0, i64::from(u32::MAX)) as u32,
                });
            let disabled = number("incapacitated_time").max(0) as u64;
            let auto_start = row["auto_start_threshold"]
                .as_f64()
                .filter(|&t| t > -1.)
                .map(|t| (t * 100.).round().clamp(0., 100.) as u8);
            out.push(ResidentImplant {
                id: id.into(),
                powered: row["powered"] == true,
                charge: number("charge").clamp(i32::MIN.into(), i32::MAX.into()) as i32,
                ammo,
                disabled_until: disabled.saturating_mul(u64::from(MOVES_PER_TURN)),
                auto_start,
                energy: energy(&row["energy_stored"]),
            });
        }
        out
    }

    /// BN `mutations` is what the character has, `traits` the base traits.
    /// A base trait that is not in the first was lost.
    fn mutations(&mut self, n: &Value) -> BTreeMap<String, ResidentTrait> {
        let base: BTreeSet<&str> = n["traits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let mut out = BTreeMap::new();
        for (id, row) in n["mutations"].as_object().into_iter().flatten() {
            // The webs of this trait have a place of their own.
            if id == "WEB_WALKER" {
                continue;
            }
            if out.len() == MAX_ROWS || !plain(id) || self.data.mutation(id).is_none() {
                self.omitted();
                continue;
            }
            let charge = row["charge"].as_i64().unwrap_or(0);
            out.insert(
                id.clone(),
                ResidentTrait {
                    base: base.contains(id.as_str()),
                    current: true,
                    active: row["powered"] == true,
                    charge: charge.clamp(i32::MIN.into(), i32::MAX.into()) as i32,
                },
            );
        }
        out
    }

    /// BN `npc_follower_rules::deserialize`. `None` for the defaults.
    fn rules(&mut self, n: &Value) -> Option<Rules> {
        let sources: Vec<&Value> = if n["rules"].is_object() {
            vec![&n["rules"]]
        } else {
            vec![&n["misc_rules"], &n["combat_rules"]]
        };
        let mut rules = None;
        for source in sources.into_iter().filter(|v| v.is_object()) {
            let pickup = rules.take().map_or_else(Vec::new, |r: Rules| r.pickup);
            rules = Some(self.one_rules(source, pickup));
        }
        rules.filter(|r| *r != Rules::default())
    }

    fn one_rules(&mut self, v: &Value, pickup: Vec<PickupRule>) -> Rules {
        let mut reset = false;
        let mut number = |key: &str, missing: i64, most: i64, other: i64| {
            let n = v[key].as_i64().unwrap_or(missing);
            if (0..=most).contains(&n) {
                n
            } else {
                reset = true;
                if other < 0 {
                    n.clamp(0, most)
                } else {
                    other
                }
            }
        };
        let engagement = [
            Engagement::None,
            Engagement::Close,
            Engagement::Weak,
            Engagement::Hit,
            Engagement::All,
            Engagement::FreeFire,
            Engagement::NoMove,
        ][number("engagement", 0, 6, 4) as usize];
        let aim = [
            Aim::WhenConvenient,
            Aim::Spray,
            Aim::Precise,
            Aim::StrictlyPrecise,
        ][number("aim", 0, 3, 0) as usize];
        let reserve = number("cbm_reserve", 50, 100, -1) as u8;
        let recharge = number("cbm_recharge", 50, 100, -1) as u8;
        if reset {
            self.warnings
                .insert("Follower rules outside the BN range were changed to valid ones.".into());
        }
        let (mut on, mut forced) = (BTreeSet::new(), BTreeSet::new());
        let mut values = BTreeSet::new();
        let set = |into: &mut BTreeSet<AllyRule>, rule, value: bool| {
            if value {
                into.insert(rule);
            } else {
                into.remove(&rule);
            }
        };
        for (name, rule) in RULES {
            // One value runs through the four reads, so a missing member
            // takes the one before it.
            let mut value = false;
            let mut read = |key: &str| {
                value = v[key].as_bool().unwrap_or(value);
                value
            };
            set(&mut on, rule, read(name));
            set(&mut on, rule, read(&format!("rule_{name}")));
            set(&mut forced, rule, read(&format!("override_enable_{name}")));
            set(&mut values, rule, read(&format!("override_{name}")));
            // The old name of `follow_close` is read again after every rule.
            for (key, into) in [
                ("rule_avoid_combat", &mut on),
                ("override_enable_avoid_combat", &mut forced),
                ("override_avoid_combat", &mut values),
            ] {
                if v.get(key).is_some() {
                    value = v[key].as_bool().unwrap_or(value);
                    set(into, AllyRule::FollowClose, value);
                }
            }
        }
        let pickup = match v["pickup_whitelist"].as_array() {
            None => pickup,
            Some(_) => self.pickup(&v["pickup_whitelist"]),
        };
        Rules {
            engagement,
            aim,
            reserve,
            recharge,
            on,
            // The value of an override that is off means nothing.
            forced: forced
                .into_iter()
                .map(|rule| (rule, values.contains(&rule)))
                .collect(),
            pickup,
        }
    }

    fn pickup(&mut self, rows: &Value) -> Vec<PickupRule> {
        let mut out = Vec::new();
        for row in self.list(rows) {
            match row["rule"].as_str().filter(|r| plain(r)) {
                Some(rule) => out.push(PickupRule {
                    rule: rule.into(),
                    active: row["active"] == true,
                    exclude: row["exclude"] == true,
                }),
                None => self.omitted(),
            }
        }
        out
    }

    /// The guard post. BN writes the smallest integer when there is none.
    fn post(&mut self, n: &Value) -> Option<[i32; 3]> {
        let mut at = [0; 3];
        for (value, key) in at.iter_mut().zip(["guardx", "guardy", "guardz"]) {
            let saved = n[key].as_i64()?;
            if saved == i64::from(i32::MIN) {
                return None;
            }
            *value = i32::try_from(saved).unwrap_or(i32::MAX);
        }
        if !coordinates(at) {
            self.omitted();
            return None;
        }
        Some(at)
    }

    /// Moves until the shop stocks up. BN stores the turn.
    fn restock(&self, n: &Value) -> Option<u64> {
        let wait = n["restock"]
            .as_i64()?
            .saturating_sub(i64::from(self.turn))
            .min(MAX_WAIT);
        (wait > 0).then(|| wait as u64 * u64::from(MOVES_PER_TURN))
    }

    fn errand(&mut self, n: &Value) -> Option<Errand> {
        let mission = n["comp_mission_id"].as_str().filter(|m| !m.is_empty())?;
        let role = n["comp_mission_role"].as_str().unwrap_or("");
        let tile = &n["comp_mission_pt"];
        let place = if tile.is_null() {
            Some([0; 3])
        } else {
            serde_json::from_value::<[i32; 3]>(tile.clone()).ok()
        };
        match place.filter(|&p| coordinates(p)) {
            Some(place) if plain(mission) && (role.is_empty() || plain(role)) => Some(Errand {
                mission: mission.into(),
                role: role.into(),
                place,
            }),
            _ => {
                self.omitted();
                None
            }
        }
    }
}

/// Everything of the record that the other fields of the import do not hold.
pub(super) fn read(
    n: &Value,
    health: &Health,
    inventory: &mut Inventory<'_>,
) -> Result<Imported> {
    let mut reader = Reader {
        data: inventory.data,
        turn: inventory.turn,
        warnings: inventory.warnings,
    };
    let effects = reader.effects(n)?;
    let parts = health.parts.map(|parts| {
        Parts::new(std::array::from_fn(|i| {
            let [hp, max] = parts[i];
            // The torso and the head come first and do not break.
            let broken = i >= 2 && (hp == 0 || effects.broken[i] && hp < max);
            ResidentPart { hp, max, broken }
        }))
    });
    if parts.is_none() {
        reader
            .warnings
            .insert("Residents saved without all six body parts use torso health.".into());
    }
    let profile = Profile {
        parts,
        afflictions: effects.afflictions,
        implants: reader.implants(n),
        power: power(n),
        mutations: reader.mutations(n),
        rules: reader.rules(n),
        post: reader.post(n),
        restock: reader.restock(n),
        errand: reader.errand(n),
    };
    // Marks that only steer conversations are on nearly every resident.
    let shown = |id: &String| reader.data.mutation(id).is_some_and(|m| m.player_display);
    if !profile.afflictions.is_empty()
        || !profile.implants.is_empty()
        || profile.mutations.keys().any(shown)
    {
        reader.warnings.insert(
            "Effects, bionics and mutations of residents are kept but do not act yet.".into(),
        );
    }
    if profile.rules.is_some()
        || profile.post.is_some()
        || profile.restock.is_some()
        || profile.errand.is_some()
    {
        reader.warnings.insert(
            "Follower rules, guard posts, restock times and companion missions of residents are kept but not followed yet.".into(),
        );
    }
    if n["companion_mission_inv"]
        .as_array()
        .is_some_and(|items| !items.is_empty())
    {
        reader
            .warnings
            .insert("Items that residents carry on companion missions were omitted.".into());
    }
    let asked_until = effects.asked_seconds.map_or(0, |seconds| {
        seconds.saturating_mul(u64::from(MOVES_PER_TURN))
    });
    Ok(Imported {
        profile: (profile != Profile::default()).then(|| Box::new(profile)),
        webbed: effects.webbed,
        asked_until,
        flee_seconds: effects.flee_seconds,
        fire_seconds: effects.fire_seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// BN `batch_turns` shortens a permanent effect only in its coarse steps.
    /// Checks the sum of those steps, because an infection is permanent. The
    /// numbers follow the two loops of `npc::batch_turns`.
    #[test]
    fn coarse_steps_follow_batch_turns() {
        // Under six minutes only single seconds pass.
        assert_eq!(coarse(3600, 359), (3600, false));
        // One hour: one step of 30 minutes and five of 5 minutes.
        assert_eq!(coarse(3600, 3600), (300, true));
        assert_eq!(coarse(30_000, 3600), (26_700, true));
        // A step longer than the rest leaves one second, an equal one none.
        assert_eq!(coarse(100, 3600), (1, true));
        assert_eq!(coarse(3300, 3600), (0, true));
        // One second is never shortened.
        assert_eq!(coarse(1, 86_400), (1, false));
    }

    /// The arrays of old saves begin with the head. Checks that they replace
    /// `body` and land on the parts of CRT, which begin with the torso, and
    /// that values outside the pool are limited.
    #[test]
    fn health_reads_both_forms_and_limits_them() {
        let h = health(&json!({
            "body": {"torso": {"hp_cur": 10, "hp_max": 84}},
            "hp_cur": [84, 43, -5, 90, 12, 84],
            "hp_max": [84, 84, 84, 84, 84, 84],
        }))
        .unwrap()
        .unwrap();
        assert_eq!(h.torso, [43, 84]);
        assert_eq!(
            h.parts.unwrap(),
            [[43, 84], [84, 84], [0, 84], [84, 84], [12, 84], [84, 84]]
        );
        let torso = |cur| json!({"body": {"torso": {"hp_cur": cur, "hp_max": 84}}});
        assert!(health(&torso(1)).unwrap().unwrap().parts.is_none());
        assert!(health(&torso(-3)).unwrap().is_none());
        assert!(health(&json!({"body": {}})).is_err());
    }

    /// Energy text of BN, with the old unit, and text that cannot be read.
    #[test]
    fn energy_reads_the_units_of_bn() {
        for (text, joules) in [
            ("500 J", 500),
            ("200 kJ", 200_000),
            ("7 mJ", 7),
            ("-4 kJ", 0),
            ("x", 0),
        ] {
            assert_eq!(energy(&json!(text)), joules, "{text}");
        }
    }
}
