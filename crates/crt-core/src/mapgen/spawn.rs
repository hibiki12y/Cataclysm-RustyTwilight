//! Single-item and single-monster placements at BN's default spawn rates.

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Deserializer, Serialize};

use super::{
    item_state::{placement_seed, FoundState, Layer},
    known::Known,
    spawn_rates::{Rate, RateRule},
    weights::{Selection, Weighted},
};
use crate::{overmap::SECTOR_SIZE, present, random::Random, Catalog, Point};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpawnKind {
    Item,
    Monster,
}

/// One successful placement. Several placements may share a square.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Spawn {
    /// Generated independently of placement draws so legacy maps keep their layout.
    pub firearm: Option<Box<super::FoundFirearm>>,
    pub kind: SpawnKind,
    pub id: String,
    pub position: Point,
    pub count: u32,
    /// Mapgen `"friendly": true` monster placement (`#726`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub friendly: bool,
    /// Damage, charges and packaging, which only later campaigns use.
    #[serde(skip)]
    pub state: Option<Box<FoundState>>,
}

impl Spawn {
    /// A placement of bare items or of monsters.
    pub fn new(kind: SpawnKind, id: impl Into<String>, position: Point, count: u32) -> Self {
        Self {
            firearm: None,
            kind,
            id: id.into(),
            position,
            count,
            friendly: false,
            state: None,
        }
    }
}

/// A record may repeat a rule at every square. Bound the work even for empty groups
/// or failed chance rolls that never add a placement to the output.
pub(crate) struct SpawnRolls {
    pub(crate) spawns: Vec<Spawn>,
    attempts: u16,
    pub(super) group_budget: usize,
}

impl Default for SpawnRolls {
    fn default() -> Self {
        // A group may inspect many candidates before producing a placement.
        Self {
            spawns: Vec::new(),
            attempts: 0,
            group_budget: 1 << 20,
        }
    }
}

impl SpawnRolls {
    pub(super) fn reserve(&mut self, attempts: u16) -> Result<()> {
        self.attempts = self
            .attempts
            .checked_add(attempts)
            .context("too many mapgen placement attempts")?;
        Ok(())
    }
}

/// The endpoints of a BN jmapgen_int are inclusive. A scalar requires no random draw.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
pub(super) enum Range {
    Fixed(u16),
    Single([u16; 1]),
    Pair([u16; 2]),
}

impl Range {
    pub(super) fn bounds(self) -> (u16, u16) {
        match self {
            Self::Fixed(value) | Self::Single([value]) => (value, value),
            Self::Pair([a, b]) => (a.min(b), a.max(b)),
        }
    }

    pub(super) fn pick(self, rng: &mut Random) -> u16 {
        let (lo, hi) = self.bounds();
        if lo == hi {
            return lo;
        }
        lo + rng.below(u64::from(hi - lo) + 1) as u16
    }

    pub(super) fn check_axis(self, axis: &str, size: u16) -> Result<()> {
        let (lo, hi) = self.bounds();
        ensure!(
            hi < size,
            "{axis} coordinate {hi} outside map of size {size}"
        );
        ensure!(
            lo / SECTOR_SIZE == hi / SECTOR_SIZE,
            "{axis} coordinate range crosses a mapgen section boundary"
        );
        Ok(())
    }
}

/// Unlike coordinates, BN fields with defaults replace only the endpoints supplied
/// by an array. For example, chance [60] means [60, 100], and chance [] means 100.
pub(super) fn defaulted<'de, D: Deserializer<'de>, const DEFAULT: u16>(
    de: D,
) -> Result<Option<Range>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Input {
        Empty([u16; 0]),
        Value(Range),
    }

    Ok(Some(match Input::deserialize(de)? {
        Input::Empty([]) => Range::Fixed(DEFAULT),
        Input::Value(Range::Single([n])) => Range::Pair([n, DEFAULT]),
        Input::Value(value) => value,
    }))
}

/// BN loads a bare monster list with default weight 100. The regular mapgen
/// "distribution" form has a different default weight (one).
fn monster<'de, D: Deserializer<'de>>(de: D) -> Result<Option<Selection>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Source {
        Id(Selection),
        List(#[serde(deserialize_with = "super::weights::weighted_ids")] Weighted<String>),
    }

    Ok(Some(match Source::deserialize(de)? {
        Source::Id(id) => id,
        Source::List(distribution) => Selection::Choice { distribution },
    }))
}

/// Wide liquid amount range (`u32` endpoints) used only by gated rules (`#457`).
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
pub(super) enum LiquidRange {
    Fixed(u32),
    Single([u32; 1]),
    Pair([u32; 2]),
}

impl LiquidRange {
    pub(super) fn bounds(self) -> (u32, u32) {
        match self {
            Self::Fixed(value) | Self::Single([value]) => (value, value),
            Self::Pair([a, b]) => (a.min(b), a.max(b)),
        }
    }

    pub(super) fn pick(self, rng: &mut Random) -> u32 {
        let (lo, hi) = self.bounds();
        if lo == hi {
            return lo;
        }
        lo + rng.below(u64::from(hi - lo) + 1) as u32
    }
}

/// Like [`defaulted`], for `u32` liquid quantities.
pub(super) fn defaulted_liquid<'de, D: Deserializer<'de>>(
    de: D,
) -> Result<Option<LiquidRange>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Input {
        Empty([u32; 0]),
        Value(LiquidRange),
    }

    Ok(Some(match Input::deserialize(de)? {
        Input::Empty([]) => LiquidRange::Fixed(0),
        Input::Value(LiquidRange::Single([n])) => LiquidRange::Pair([n, 0]),
        Input::Value(value) => value,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SpawnRule {
    #[serde(default)]
    friendly: bool,
    /// Accepted only when `codex_template` rewrites `"name"` for `W_CODEX_MAPGEN_W2_B1` (`#458`).
    #[serde(default, rename = "\0codex_name")]
    _name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    item: Option<Selection>,
    #[serde(default, deserialize_with = "monster")]
    monster: Option<Selection>,
    #[serde(default, deserialize_with = "present")]
    group: Option<String>,
    #[serde(default, deserialize_with = "present")]
    x: Option<Range>,
    #[serde(default, deserialize_with = "present")]
    y: Option<Range>,
    #[serde(default, deserialize_with = "defaulted::<_, 100>")]
    chance: Option<Range>,
    #[serde(default, deserialize_with = "defaulted::<_, 1>")]
    repeat: Option<Range>,
    #[serde(default, deserialize_with = "defaulted::<_, 1>")]
    amount: Option<Range>,
    #[serde(default, deserialize_with = "defaulted::<_, 1>")]
    pack_size: Option<Range>,
    // Charge state (e.g. a hand flare) does not multiply the number of loose items.
    #[serde(default, deserialize_with = "present")]
    charges: Option<Range>,
}

impl SpawnRule {
    /// Validate every alternative before any chance, range or weighted roll.
    pub(super) fn validate(
        &self,
        kind: SpawnKind,
        size: Option<(u16, u16)>,
        catalog: Known,
    ) -> Result<()> {
        match size {
            Some((width, height)) => {
                self.x
                    .context("missing x coordinate")?
                    .check_axis("x", width)?;
                self.y
                    .context("missing y coordinate")?
                    .check_axis("y", height)?;
            }
            None => ensure!(
                self.x.is_none() && self.y.is_none(),
                "coordinates in a symbol rule"
            ),
        }
        if let Some(chance) = self.chance {
            ensure!(
                chance.bounds().1 <= 100,
                "chance must be a percentage from 0 to 100"
            );
        }
        match kind {
            SpawnKind::Item => {
                ensure!(
                    !self.friendly
                        && self.monster.is_none()
                        && self.group.is_none()
                        && self.pack_size.is_none(),
                    "monster fields in an item rule"
                );
                for id in self.item.as_ref().context("missing item")?.values() {
                    ensure!(id == "null" || catalog.has_item(id), "unknown item {id}");
                }
            }
            SpawnKind::Monster => {
                ensure!(
                    self.item.is_none() && self.amount.is_none() && self.charges.is_none(),
                    "item fields in a monster rule"
                );
                match (&self.monster, &self.group) {
                    (Some(ids), None) => {
                        for id in ids.values() {
                            ensure!(
                                id == "mon_null" || catalog.has_monster(id),
                                "unknown monster {id}"
                            );
                        }
                    }
                    (None, Some(id)) => catalog.groups.validate_single(id)?,
                    _ => bail!("expected exactly one of monster or group"),
                }
            }
        }
        Ok(())
    }

    pub(super) fn roll(
        &self,
        at: Option<Point>,
        catalog: &Catalog,
        rng: &mut Random,
        out: &mut SpawnRolls,
    ) -> Result<()> {
        // jmapgen_objects::apply takes the larger of the location and piece rolls.
        // Only explicit coordinates have a location repeat and only items have a piece repeat.
        let repeat = self.repeat.unwrap_or(Range::Fixed(1));
        let location = if at.is_none() { repeat.pick(rng) } else { 1 };
        let piece = if self.item.is_some() {
            repeat.pick(rng)
        } else {
            1
        };
        let chances = self.chance.unwrap_or(Range::Fixed(100));
        if chances.bounds().1 == 0 {
            return Ok(());
        }
        let attempts = location.max(piece);
        out.reserve(attempts)?;
        for n in 0..attempts {
            let chance = chances.pick(rng);
            if chance == 0 || (chance < 100 && rng.below(100) >= u64::from(chance)) {
                continue;
            }
            let (kind, id) = if let Some(item) = &self.item {
                let id = item.pick(rng);
                if id == "null" {
                    continue;
                }
                (SpawnKind::Item, id)
            } else if let Some(monster) = &self.monster {
                let id = monster.pick(rng);
                if id == "mon_null" {
                    continue;
                }
                (SpawnKind::Monster, id)
            } else {
                let group = self.group.as_deref().context("missing monster group")?;
                let Some(id) = catalog.groups.pick(group, rng, &mut out.group_budget)? else {
                    continue;
                };
                (SpawnKind::Monster, id)
            };
            let count = self
                .amount
                .or(self.pack_size)
                .unwrap_or(Range::Fixed(1))
                .pick(rng);
            if count == 0 {
                continue;
            }
            let position = match at {
                Some(point) => point,
                None => Point {
                    x: self.x.context("missing x coordinate")?.pick(rng),
                    y: self.y.context("missing y coordinate")?.pick(rng),
                },
            };
            // A stream of its own keeps the draws of old maps in place.
            let seed = placement_seed(rng, id, position, n);
            let state = (kind == SpawnKind::Item).then(|| {
                let certain = chance == 100;
                let rate = Rate::new(seed, RateRule::Item { certain });
                Box::new(FoundState::new(seed, vec![Layer::Package], rate))
            });
            out.spawns.push(Spawn {
                friendly: self.friendly && kind == SpawnKind::Monster,
                state,
                ..Spawn::new(kind, id, position, u32::from(count))
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;

    const AT: Point = Point { x: 4, y: 9 };

    fn catalog() -> Catalog {
        Catalog::from_json(
            r#"[
                {"type":"terrain","id":"t","name":"tile","symbol":".","move_cost":2},
                {"type":"GENERIC","id":"wood"},
                {"type":"MONSTER","id":"mon_demo"},
                {"type":"MONSTER","id":"mon_other"},
                {"type":"monstergroup","name":"G","monsters":[
                    {"monster":"mon_demo","freq":1000,"pack_size":[9,9]}
                ]}
            ]"#,
        )
        .unwrap()
    }

    fn sample(value: Value, kind: SpawnKind, at: Option<Point>, seed: u64) -> Result<Vec<Spawn>> {
        let data = catalog();
        let rule: SpawnRule = serde_json::from_value(value)?;
        rule.validate(kind, at.is_none().then_some((48, 24)), (&data).into())?;
        let mut out = SpawnRolls::default();
        rule.roll(at, &data, &mut Random(seed), &mut out)?;
        Ok(out.spawns)
    }

    /// Check one exact SplitMix64 ticket on either side of a percentage boundary for both layers.
    #[test]
    fn chance_is_a_percentage_on_every_attempt() {
        for (kind, value) in [
            (SpawnKind::Item, json!({"item":"wood"})),
            (SpawnKind::Monster, json!({"monster":"mon_demo"})),
        ] {
            let mut rule = value;
            rule["x"] = json!(4);
            rule["y"] = json!([9]);
            rule["repeat"] = json!(3);
            // Seed zero rolls 35, 0 and 79 on the three attempts.
            for (chance, count) in [(0, 0), (35, 1), (36, 2), (100, 3)] {
                rule["chance"] = json!(chance);
                let result = sample(rule.clone(), kind, None, 0).unwrap();
                assert_eq!(result.len(), count);
                assert!(result
                    .iter()
                    .all(|s| s.position == AT && s.kind == kind && s.count == 1));
            }
        }
    }

    /// BN fills missing array endpoints from field defaults, except for required coordinates.
    #[test]
    fn short_arrays_preserve_the_default_endpoints() {
        let rule: SpawnRule = serde_json::from_value(json!({
            "item":"wood", "x":[17], "y":[9], "chance":[60], "amount":[6], "repeat":[3]
        }))
        .unwrap();
        assert_eq!(rule.x.unwrap().bounds(), (17, 17));
        assert_eq!(rule.y.unwrap().bounds(), (9, 9));
        assert_eq!(rule.chance.unwrap().bounds(), (60, 100));
        assert_eq!(rule.amount.unwrap().bounds(), (1, 6));
        assert_eq!(rule.repeat.unwrap().bounds(), (1, 3));
        let rule: SpawnRule = serde_json::from_value(json!({
            "monster":"mon_demo", "chance":[], "repeat":[], "pack_size":[5]
        }))
        .unwrap();
        assert_eq!(rule.chance.unwrap().bounds(), (100, 100));
        assert_eq!(rule.repeat.unwrap().bounds(), (1, 1));
        assert_eq!(rule.pack_size.unwrap().bounds(), (1, 5));
    }

    /// Empty results still cost work. Leave one attempt and use a null item to exhaust it.
    #[test]
    fn record_limit_includes_failed_attempts() {
        let data = catalog();
        let disabled: SpawnRule = serde_json::from_value(json!({
            "item":"wood", "chance":0, "repeat":65535
        }))
        .unwrap();
        let empty: SpawnRule = serde_json::from_value(json!({"item":"null"})).unwrap();
        let mut out = SpawnRolls {
            attempts: u16::MAX - 1,
            ..SpawnRolls::default()
        };
        let mut rng = Random(0);
        disabled.roll(Some(AT), &data, &mut rng, &mut out).unwrap();
        empty.roll(Some(AT), &data, &mut rng, &mut out).unwrap();
        let error = empty.roll(Some(AT), &data, &mut rng, &mut out).unwrap_err();
        assert!(error
            .to_string()
            .contains("too many mapgen placement attempts"));
        assert!(out.spawns.is_empty());
    }

    /// BN reads an explicit item's repeat into both the placement and the piece. A symbol
    /// supplies only the piece, so the same first roll can produce fewer placements.
    #[test]
    fn explicit_item_keeps_the_larger_repeat_roll() {
        let mut value = json!({"item":"wood","amount":4,"repeat":[1,3]});
        let symbol = sample(value.clone(), SpawnKind::Item, Some(AT), 2).unwrap();
        assert_eq!(symbol.len(), 2);
        value["x"] = json!([24, 26]);
        value["y"] = json!([0, 2]);
        let explicit = sample(value, SpawnKind::Item, None, 2).unwrap();
        assert_eq!(explicit.len(), 3);
        assert!(explicit.iter().all(|s| s.count == 4 && s.id == "wood"));
        assert_eq!(explicit[0].position, Point { x: 24, y: 0 });
        assert_eq!(explicit[1].position, Point { x: 25, y: 0 });
        assert_eq!(explicit[2].position, Point { x: 26, y: 2 });
    }

    /// A bare monster has 100 tickets even when the next entry supplies an explicit weight.
    #[test]
    fn mixed_monster_weights_and_pack_size() {
        let rule = json!({"monster":["mon_demo",["mon_other",1]],"pack_size":5});
        for (seed, id) in [(0, "mon_demo"), (69, "mon_other")] {
            let pack = sample(rule.clone(), SpawnKind::Monster, Some(AT), seed).unwrap();
            assert_eq!(pack, [Spawn::new(SpawnKind::Monster, id, AT, 5)]);
        }
    }

    /// A single mapgen monster uses its own pack size even if the group usually draws nine.
    #[test]
    fn group_supplies_only_the_monster_id() {
        let rule = json!({"group":"G","pack_size":3});
        let result = sample(rule, SpawnKind::Monster, Some(AT), 42).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id, "mon_demo");
        assert_eq!(result[0].count, 3);
    }

    /// Zero-sized packs and the BN null ids must not leave empty markers in a preview.
    #[test]
    fn no_op_placements_are_absent() {
        for (kind, value) in [
            (SpawnKind::Item, json!({"item":"null"})),
            (SpawnKind::Item, json!({"item":"wood","amount":0})),
            (SpawnKind::Monster, json!({"monster":"mon_null"})),
            (
                SpawnKind::Monster,
                json!({"monster":"mon_demo","pack_size":0}),
            ),
        ] {
            assert!(sample(value, kind, Some(AT), 0).unwrap().is_empty());
        }
    }

    /// Reject invalid ids and shapes even if a zero chance or low weight would hide them.
    #[test]
    fn validation_does_not_depend_on_the_draw() {
        for value in [
            json!({"monster":"mon_demo","amount":3}),
            json!({"monster":"mon_demo","group":"absent"}),
            json!({"monster":"mon_demo","chance":[0,101]}),
            json!({"monster":"mon_demo","chance":null}),
            json!({"monster":"mon_demo","group":null}),
            json!({"monster":"mon_demo","repeat":65536}),
            json!({"monster":"mon_demo","pack_size":-1}),
            json!({"monster":["mon_demo",["mon_other",0]]}),
            json!({"monster":["mon_demo",["absent",1]],"chance":0}),
            json!({"monster":[]}),
            json!({"item":"wood"}),
            json!({"group":"absent"}),
            json!({"monster":"mon_demo","x":0,"y":0}),
        ] {
            assert!(
                sample(value.clone(), SpawnKind::Monster, Some(AT), 0).is_err(),
                "{value}"
            );
        }
        for value in [
            json!({"item":"missing","x":1,"y":1,"chance":0}),
            json!({"item":"wood","x":2}),
            json!({"item":"wood","x":48,"y":0}),
            json!({"item":"wood","x":[23,24],"y":0}),
            json!({"item":"wood","x":2,"y":[0,24]}),
            json!({"item":"wood","x":[],"y":2}),
            json!({"item":"wood","x":2,"y":[0,1,2]}),
            json!({"item":"wood","x":2,"y":2,"pack_size":1}),
        ] {
            assert!(
                sample(value.clone(), SpawnKind::Item, None, 0).is_err(),
                "{value}"
            );
        }
    }

    /// Mapgen `"friendly": true` monster placements propagate their allegiance flag
    /// so friendly guards and turrets (such as Aftershock's Strange LMOE Shelter)
    /// spawn on the player's side in `World::from_populated` and nearby generation.
    #[test]
    fn friendly_monster_rule_spawns_friendly_monster() {
        let friendly = sample(
            json!({"monster":"mon_demo","friendly":true}),
            SpawnKind::Monster,
            Some(AT),
            0,
        )
        .unwrap();
        assert_eq!(friendly.len(), 1);
        assert!(friendly[0].friendly);
        let hostile = sample(
            json!({"monster":"mon_demo"}),
            SpawnKind::Monster,
            Some(AT),
            0,
        )
        .unwrap();
        assert_eq!(hostile.len(), 1);
        assert!(!hostile[0].friendly);
        assert!(sample(
            json!({"item":"wood","friendly":true}),
            SpawnKind::Item,
            Some(AT),
            0,
        )
        .is_err());

        let data = Catalog::from_json(
            r#"[
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
                {"type":"MONSTER","id":"mon_guard","name":"guard","hp":50,"speed":100,"aggression":100,"morale":100,"melee_dice":1,"melee_dice_sides":4}
            ]"#,
        )
        .unwrap();
        let mut spawn = Spawn::new(SpawnKind::Monster, "mon_guard", Point { x: 1, y: 1 }, 1);
        spawn.friendly = true;
        let spec: crate::MapSpec = serde_json::from_value(json!({
            "rows": ["....", "....", "....", "...."],
            "fill_ter": "t_floor",
        }))
        .unwrap();
        let map = spec.build(&data).unwrap();
        let world = crate::World::from_sector(
            crate::GeneratedMap {
                map,
                spawns: vec![spawn],
            },
            42,
        )
        .unwrap();
        assert_eq!(world.monsters().len(), 1);
        assert!(world.monsters()[0].bn_friendly());
        assert_eq!(
            world.monster_attitude(&world.monsters()[0]),
            crate::MonsterAttitude::Friend
        );
    }
}
