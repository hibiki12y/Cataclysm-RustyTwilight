//! BN's physical tile, appliance and seed slots. Keep them independent of
//! presentation and of the rules used by earlier snapshot formats.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

use super::{cover::Breakage, cutting::Cuts, duration, Catalog};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Seed {
    pub fruit: String,
    pub grow_seconds: u64,
    pub required_flag: String,
    pub byproducts: Vec<String>,
    pub spawn_seeds: bool,
    pub fruit_div: u16,
    /// The hidden flags of the seed that its fruit and seeds keep.
    #[serde(skip_serializing)]
    pub inherit_flags: Vec<String>,
    /// Whether they keep its poison.
    #[serde(skip_serializing)]
    pub inherit_poison: bool,
}

impl Seed {
    pub(super) fn read(v: &Value) -> Result<Self> {
        Self::read_over(v, None)
    }

    /// BN assigns each member of `seed_data` on the inherited slot, so a
    /// member that `v` leaves out comes from `base`.
    pub(super) fn read_over(v: &Value, base: Option<&Self>) -> Result<Self> {
        let grow_seconds = match (v.get("grow"), base) {
            (None, Some(base)) => base.grow_seconds,
            _ => duration(&v["grow"])
                .filter(|&n| n > 0)
                .context("invalid seed growth")? as u64,
        };
        let fruit_div = match v.get("fruit_div") {
            None => base.map_or(1, |base| base.fruit_div),
            Some(n) => n
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .filter(|&n| n > 0)
                .context("invalid fruit divisor")?,
        };
        let fruit = match (v.get("fruit"), base) {
            (None, Some(base)) => base.fruit.clone(),
            _ => v["fruit"]
                .as_str()
                .filter(|id| !id.is_empty())
                .context("missing fruit")?
                .to_owned(),
        };
        Ok(Self {
            fruit,
            grow_seconds,
            required_flag: v["required_terrain_flag"]
                .as_str()
                .or_else(|| base.map(|base| base.required_flag.as_str()))
                .unwrap_or("PLANTABLE")
                .to_owned(),
            byproducts: match v.get("byproducts") {
                Some(rows) => serde_json::from_value(rows.clone())?,
                None => base.map(|base| base.byproducts.clone()).unwrap_or_default(),
            },
            spawn_seeds: v["spawn_seeds"]
                .as_bool()
                .or_else(|| base.map(|base| base.spawn_seeds))
                .unwrap_or(true),
            fruit_div,
            inherit_flags: match v.get("harvest_inherit_flags") {
                None => base.map_or_else(Vec::new, |base| base.inherit_flags.clone()),
                Some(list) => {
                    serde_json::from_value(list.clone()).context("invalid inherited seed flags")?
                }
            },
            inherit_poison: v
                .get("harvest_inherit_poison")
                .and_then(Value::as_bool)
                .or_else(|| base.map(|base| base.inherit_poison))
                .unwrap_or(false),
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum Device {
    Battery {
        capacity: u32,
    },
    Solar {
        watts: u32,
    },
    Wind {
        watts: u32,
    },
    Charger {
        watts: u32,
    },
    Steady {
        kj: i32,
        period: u32,
        on_empty: Option<String>,
    },
    Watcher {
        min_kj: u32,
        powered: String,
    },
}

impl Device {
    fn read(active: &Value) -> Option<Self> {
        let v = &active[1];
        let power = |field: &str| u32::try_from(v[field].as_u64()?).ok();
        let transform = || v["transform"]["id"].as_str().map(str::to_owned);
        Some(match active[0].as_str()? {
            "battery" => Self::Battery {
                capacity: power("max_stored")?,
            },
            "solar" => Self::Solar {
                watts: power("power")?,
            },
            "wind" => Self::Wind {
                watts: power("power")?,
            },
            "charger" => Self::Charger {
                watts: power("power")?,
            },
            "charge_watcher" => Self::Watcher {
                min_kj: power("min_power")?,
                powered: transform()?,
            },
            "steady_consumer" => Self::Steady {
                kj: i32::try_from(v["power"].as_i64()?).ok()?,
                period: u32::try_from(duration(&v["consume_every"])?)
                    .ok()
                    .filter(|&n| n > 0)?,
                on_empty: transform(),
            },
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Bash {
    pub min: u16,
    pub max: u16,
    pub terrain: Option<String>,
    pub furniture: Option<String>,
    pub debris: Vec<Debris>,
    // Bound by `Catalog::smash_hash`, separately from the site rules.
    /// A floor, which an ordinary blow does not dig up.
    #[serde(skip)]
    pub(crate) below: bool,
    /// Lowest and highest force while furniture blocks a door, and on a floor
    /// with a support below. `None` keeps the ordinary value.
    #[serde(skip)]
    pub(crate) blocked: [Option<u16>; 2],
    #[serde(skip)]
    pub(crate) supported: [Option<u16>; 2],
    /// The drop group as written. `debris` keeps only the entries of a list, and mapgen needs
    /// named groups and charges too.
    #[serde(skip)]
    pub(crate) items: Option<Value>,
    /// BN `sound_fail_vol` in decibels, for a blow that breaks nothing.
    #[serde(skip)]
    pub(crate) fail_volume: Option<u8>,
    /// BN `sound` and `sound_fail`, the noise of a break and of a blow that
    /// breaks nothing, in the source language. Words only, no rule reads them.
    #[serde(skip)]
    pub(crate) sound: String,
    #[serde(skip)]
    pub(crate) fail_sound: String,
    /// BN `bash.explosive`, the strength of the blast that follows a break.
    #[serde(skip)]
    pub(crate) explosive: u16,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Debris {
    pub item: String,
    pub min: u16,
    pub max: u16,
    pub probability: u8,
}

impl Debris {
    fn read(v: &Value) -> Option<Self> {
        let quantity = &v["count"];
        let n = |i: usize| {
            u16::try_from(
                quantity[i]
                    .as_u64()
                    .or_else(|| quantity.as_u64())
                    .unwrap_or(1),
            )
            .ok()
        };
        let min = n(0)?;
        let max = n(1)?;
        (max >= min && max > 0).then_some(Self {
            item: v["item"].as_str()?.to_owned(),
            min,
            max,
            probability: v["prob"].as_u64().unwrap_or(100).min(100) as u8,
        })
    }
}

impl Bash {
    pub(super) fn read(v: &Value) -> Option<Self> {
        let min = u16::try_from(v["str_min"].as_u64()?).ok()?;
        let max = u16::try_from(v["str_max"].as_u64()?).ok()?;
        let force = |key: &str| v[key].as_u64().and_then(|n| u16::try_from(n).ok());
        let words = |key: &str| {
            let text = v[key].as_str().or_else(|| v[key]["str"].as_str());
            text.unwrap_or_default().to_owned()
        };
        (max >= min).then(|| Self {
            min,
            max,
            terrain: v["ter_set"].as_str().map(str::to_owned),
            furniture: v["furn_set"]
                .as_str()
                .filter(|&id| id != "f_null")
                .map(str::to_owned),
            debris: v["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Debris::read)
                .collect(),
            below: v["bash_below"].as_bool().unwrap_or(false),
            blocked: ["str_min_blocked", "str_max_blocked"].map(force),
            supported: ["str_min_supported", "str_max_supported"].map(force),
            items: v.get("items").cloned(),
            fail_volume: v["sound_fail_vol"]
                .as_str()
                .and_then(|text| text.split_whitespace().next()?.parse().ok()),
            sound: words("sound"),
            fail_sound: words("sound_fail"),
            explosive: force("explosive").unwrap_or(0),
        })
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub(super) struct Source {
    examine_action: Option<Value>,
    curtain_transform: Option<String>,
    deployed_item: Option<String>,
    provides_liquids: Option<String>,
    fluid_grid: Option<Value>,
    keg_capacity: Option<Value>,
    required_str: Option<i32>,
    active: Option<Value>,
    bash: Option<Value>,
    transforms_into: Option<String>,
    prompt: Option<Value>,
    message: Option<Value>,
    hacksaw: Option<Value>,
    boltcut: Option<Value>,
    oxytorch: Option<Value>,
    plant_data: Option<Value>,
    flammable: Option<bool>,
    deconstruct: Option<Value>,
    crafting_pseudo_item: Option<Value>,
    pub(super) pry: Option<Value>,
    pub(super) lockpick_result: Option<Value>,
    pub(super) lockpick_message: Option<Value>,
    pub(super) nail_pull_result: Option<Value>,
    pub(super) nail_pull_items: Option<Value>,
    harvest_by_season: Option<Vec<Value>>,
    fill_result: Option<String>,
    fill_minutes: Option<u32>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct SiteRules {
    pub liquid_source: Option<String>,
    /// Bound by the opt-in trap effects hash, separately from the site rules.
    #[serde(skip)]
    pub(crate) tank_ml: Option<u32>,
    /// A plumbed fixture, machine or rain collector. Like `tank_ml`, outside
    /// the hash of the site rules.
    #[serde(skip)]
    pub(crate) fluid: Option<Box<super::fluid::FluidRule>>,
    pub required_strength: Option<u16>,
    pub device: Option<Device>,
    pub bash: Option<Bash>,
    pub transforms_into: Option<String>,
    /// Display text belongs to the original tile, outside the site rules hash.
    #[serde(skip)]
    pub(crate) prompt: Option<String>,
    #[serde(skip)]
    pub(crate) message: Option<String>,
    /// The `bash` block as BN inherits it, member by member.
    #[serde(skip)]
    bash_members: serde_json::Map<String, Value>,
    /// The rule of those members, where it differs from `bash`, which takes
    /// each block whole as released saves record it. Bound by
    /// `Catalog::lock_hash`.
    #[serde(skip)]
    pub(crate) whole_bash: Option<Bash>,
    /// BN `examine_action`, which tells a job what it can do here. Bound by the
    /// rules of the job, outside the hash of the site rules.
    #[serde(skip)]
    pub examine: Option<String>,
    /// Window left after removing curtains. Only scenario worlds bind this rule.
    #[serde(skip)]
    pub(crate) curtain_transform: Option<String>,
    /// BN `deployed_item`, folded back when examining deployed furniture/tents.
    #[serde(skip)]
    pub(crate) deployed_item: Option<String>,
    /// `bash` with every member inherited on its own, as BN reads it, and
    /// what a shot reads from it. Bound by `Catalog::cover_hash`.
    #[serde(skip)]
    pub(super) source: Value,
    #[serde(skip)]
    pub(crate) whole: Breakage,
    /// What a saw, bolt cutters and a torch do here. Bound by
    /// `Catalog::cutting_hash`.
    #[serde(skip)]
    pub(crate) cuts: Cuts,
    /// BN `plant_data`. Bound by `Catalog::plant_hash`, separately from the
    /// site rules.
    #[serde(skip)]
    pub(crate) plant: Option<Plant>,
    /// The JSON member `flammable`, which overrides the flags. Bound by
    /// `Catalog::burn_hash`, outside the hash of the site rules.
    #[serde(skip)]
    pub(crate) flammable: Option<bool>,
    /// A bit for each season, spring first, in which a harvest is listed.
    /// Only the nectar of the body powers reads it.
    #[serde(skip)]
    pub(crate) nectar: u8,
    /// The raw BN block of a tile that can be taken apart, bound by
    /// `Catalog::takedown_hash`.
    #[serde(skip)]
    pub(crate) deconstruct: Option<Value>,
    /// Any `active` data. BN gives electronics practice for taking it apart.
    #[serde(skip)]
    pub(crate) powered: bool,
    /// Active furniture that has no device. Bound by `Catalog::tile_hash`,
    /// outside the hash of the site rules.
    #[serde(skip)]
    pub(crate) special: Option<ActiveSpecial>,
    /// BN `crafting_pseudo_item`: the tools that the furniture stands for.
    #[serde(skip)]
    pub pseudo_tools: Vec<String>,
    /// What tools can do to it. Bound by `Catalog::lock_hash`, separately from
    /// the site rules.
    #[serde(skip)]
    pub(crate) lock: super::locks::Lock,
    /// BN `harvest_by_season`. Bound by `Catalog::forage_hash`.
    #[serde(skip)]
    pub(crate) harvest: super::forage::Seasons,
    /// Digging and filling.
    #[serde(skip)]
    pub(crate) earth: super::earth::Earth,
}

/// What BN's `plant_data` says about the next growth step of a plant.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Plant {
    /// `None` for `f_null`.
    pub next: Option<String>,
    /// `None` for `f_null` or omitted.
    pub base: Option<String>,
    /// A growth or harvest multiplier other than 1.0, which CRT cannot play.
    pub scaled: bool,
}

impl Plant {
    fn read(v: &Value) -> Self {
        Self {
            next: v["transform"]
                .as_str()
                .filter(|&id| id != "f_null")
                .map(str::to_owned),
            base: v["base"]
                .as_str()
                .filter(|&id| id != "f_null")
                .map(str::to_owned),
            scaled: ["growth_multiplier", "harvest_multiplier"]
                .iter()
                .any(|&key| v.get(key).is_some_and(|n| n.as_f64() != Some(1.))),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) enum ActiveSpecial {
    Connector,
    /// A missing next furniture removes the square's furniture.
    Countdown {
        seconds: u32,
        next: Option<String>,
    },
    GridLink,
    /// What BN clones for a new portal. It starts without a target.
    Portal {
        bionic_tap: bool,
        one_way: bool,
        load_radius: i32,
        item_flag: Option<String>,
        special: Option<String>,
    },
}

impl ActiveSpecial {
    fn read(active: &Value) -> Option<Self> {
        let v = &active[1];
        Some(match active[0].as_str()? {
            "vehicle_connector" => Self::Connector,
            "countdown" => Self::Countdown {
                // BN reads a plain number as turns, not as hours.
                seconds: v
                    .get("timer")
                    .map_or(Some(5), |t| t.as_i64().or_else(|| duration(t)))
                    .and_then(|n| u32::try_from(n).ok())?,
                next: v["transform"]["id"]
                    .as_str()
                    .filter(|&id| !id.is_empty() && id != "f_null")
                    .map(str::to_owned),
            },
            "grid_link" => Self::GridLink,
            "portal" => {
                let text = |key: &str| v[key].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
                Self::Portal {
                    bionic_tap: v["allow_bionic_tap"] == true,
                    one_way: v["one_way"] == true,
                    load_radius: v["load_radius"]
                        .as_i64()
                        .and_then(|n| i32::try_from(n).ok())
                        .unwrap_or(0),
                    item_flag: text("linkable_item_flag"),
                    special: text("dynamic_special"),
                }
            }
            _ => return None,
        })
    }
}

impl SiteRules {
    /// The BN type name of the active data of this furniture.
    pub(crate) fn active_kind(&self) -> Option<&'static str> {
        Some(match (&self.device, &self.special) {
            (Some(Device::Battery { .. }), _) => "battery",
            (Some(Device::Solar { .. }), _) => "solar",
            (Some(Device::Wind { .. }), _) => "wind",
            (Some(Device::Charger { .. }), _) => "charger",
            (Some(Device::Steady { .. }), _) => "steady_consumer",
            (Some(Device::Watcher { .. }), _) => "charge_watcher",
            (None, Some(ActiveSpecial::Connector)) => "vehicle_connector",
            (None, Some(ActiveSpecial::Countdown { .. })) => "countdown",
            (None, Some(ActiveSpecial::GridLink)) => "grid_link",
            (None, Some(ActiveSpecial::Portal { .. })) => "portal",
            (None, None) => return None,
        })
    }
}

impl SiteRules {
    pub(super) fn apply(&mut self, s: &Source) {
        self.earth
            .read_fill(s.fill_result.as_deref(), s.fill_minutes);
        if let Some(tools) = &s.crafting_pseudo_item {
            let list = tools
                .as_array()
                .map_or_else(|| std::slice::from_ref(tools), Vec::as_slice);
            self.pseudo_tools = list
                .iter()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect();
        }
        // BN resets the blocks on every record.
        self.cuts = Cuts::read(s.hacksaw.as_ref(), s.boltcut.as_ref(), s.oxytorch.as_ref());
        if let Some(grid) = &s.fluid_grid {
            self.fluid = super::fluid::FluidRule::read(grid).map(Box::new);
            self.tank_ml = (grid["role"] == "tank"
                && grid["allow_input"] == true
                && grid["allow_output"] == true
                && grid["use_keg_capacity"] == true
                && grid["allowed_liquids"] == "universal")
                .then(|| {
                    s.keg_capacity
                        .as_ref()
                        .and_then(super::weapon::volume_ml)
                        .and_then(|n| u32::try_from(n).ok())
                })
                .flatten();
        }
        if let Some(item) = &s.deployed_item {
            self.deployed_item = Some(item.clone());
        }
        if let Some(window) = &s.curtain_transform {
            self.curtain_transform =
                (!matches!(window.as_str(), "" | "t_null")).then(|| window.clone());
        }
        if let Some(action) = &s.examine_action {
            let name = action.as_str().or_else(|| action["type"].as_str());
            self.examine = name.filter(|&name| name != "none").map(str::to_owned);
            self.liquid_source = match action.as_str() {
                Some("water_source") => Some("water".to_owned()),
                Some("clean_water_source") => Some("water_clean".to_owned()),
                Some("liquid_source") => s.provides_liquids.clone(),
                _ => None,
            };
        }
        if let Some(list) = &s.harvest_by_season {
            let names = ["spring", "summer", "autumn", "winter"];
            self.nectar = list
                .iter()
                .flat_map(|row| row["seasons"].as_array().into_iter().flatten())
                .filter_map(|s| names.iter().position(|name| s == name))
                .fold(0, |mask, season| mask | 1 << season);
        }
        if let Some(strength) = s.required_str {
            self.required_strength = u16::try_from(strength).ok();
        }
        if let Some(active) = &s.active {
            self.device = Device::read(active);
            self.powered = active[0].is_string();
            self.special = ActiveSpecial::read(active);
        }
        if let Some(bash) = &s.bash {
            self.bash = Bash::read(bash);
            // One level only: a written `ranged` or `items` replaces the
            // inherited one as a whole.
            if let Some(members) = bash.as_object() {
                if !self.source.is_object() {
                    self.source = Value::Object(Default::default());
                }
                let source = self.source.as_object_mut().expect("object");
                source.extend(members.clone());
                self.whole = Breakage::read(&self.source);
            }
            let members = bash.as_object().into_iter().flatten();
            self.bash_members
                .extend(members.map(|(key, v)| (key.clone(), v.clone())));
            let whole = Bash::read(&Value::Object(self.bash_members.clone()));
            self.whole_bash = whole.filter(|whole| self.bash.as_ref() != Some(whole));
        }
        if let Some(block) = &s.deconstruct {
            self.deconstruct = Some(block.clone());
        }
        if let Some(next) = &s.transforms_into {
            self.transforms_into = Some(next.clone());
        }
        for (source, text) in [
            (&s.prompt, &mut self.prompt),
            (&s.message, &mut self.message),
        ] {
            if let Some(value) = source {
                *text = value
                    .as_str()
                    .or_else(|| value["str"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
            }
        }
        if let Some(plant) = &s.plant_data {
            self.plant = Some(Plant::read(plant));
        }
        self.flammable = s.flammable.or(self.flammable);
        self.lock.apply(s);
        if let Some(rows) = &s.harvest_by_season {
            self.harvest.apply(rows);
        }
    }
}

/// A single-floor construction. Operations requiring special C++ handlers
/// are excluded rather than turning them into free terrain changes.
#[derive(Clone, Debug, Serialize)]
pub struct Construction {
    pub id: String,
    pub duration_moves: u32,
    pub skills: BTreeMap<String, u8>,
    pub pre_terrain: Option<String>,
    pub pre_furniture: Option<String>,
    pub flags: BTreeSet<String>,
    pub check_empty: bool,
    pub post_terrain: Option<String>,
    pub post_furniture: Option<String>,
    pub requirements: Value,
    /// Read by newer games only. `site_hash` must not record it.
    #[serde(skip)]
    pub rules: super::BuildRules,
}

impl Construction {
    pub(super) fn read(raw: Value) -> Result<Option<Self>> {
        if raw.get("abstract").is_some()
            || raw.get("post_special").is_some()
            || !matches!(raw["pre_special"].as_str(), None | Some("check_empty"))
            || raw
                .get("post_terrain")
                .or_else(|| raw.get("post_furniture"))
                .is_none()
        {
            return Ok(None);
        }
        let check_empty = raw["pre_special"] == "check_empty";
        ensure!(
            raw["post_terrain"].is_string() || raw["post_furniture"].is_string(),
            "invalid construction target"
        );
        Self::parse(raw, check_empty).map(Some)
    }

    /// The members that every construction has. A handler can do all the
    /// work, so the result may be missing.
    pub(super) fn parse(mut raw: Value, check_empty: bool) -> Result<Self> {
        let id = raw["id"]
            .as_str()
            .context("construction without id")?
            .to_owned();
        let duration_moves = duration(&raw["time"])
            .and_then(|n| u32::try_from(n).ok())
            .and_then(|n| n.checked_mul(crate::MOVES_PER_TURN))
            .with_context(|| format!("invalid duration in {id}"))?;
        let mut skills = BTreeMap::new();
        for row in raw["required_skills"].as_array().into_iter().flatten() {
            skills.insert(
                row[0].as_str().context("invalid skill")?.to_owned(),
                u8::try_from(
                    row[1]
                        .as_u64()
                        .context("invalid construction skill level")?,
                )?,
            );
        }
        let flags = raw
            .get("pre_flags")
            .map(super::string_set)
            .transpose()?
            .unwrap_or_default();
        let rules = super::BuildRules::read(&raw);
        let mut field = |key: &str| raw[key].take().as_str().map(str::to_owned);
        let pre_terrain = field("pre_terrain");
        let post_terrain = field("post_terrain");
        let pre_furniture = field("pre_furniture");
        let post_furniture = field("post_furniture");
        raw.as_object_mut()
            .expect("construction")
            .retain(|k, _| matches!(k.as_str(), "using" | "tools" | "components" | "qualities"));
        Ok(Self {
            id,
            duration_moves,
            skills,
            pre_terrain,
            pre_furniture,
            flags,
            check_empty,
            post_terrain,
            post_furniture,
            requirements: raw,
            rules,
        })
    }
}

impl Catalog {
    pub(super) fn index_constructions(&mut self) {
        let this = &mut **self;
        this.builds_by_group.clear();
        this.builds_by_post_terrain.clear();
        this.builds_by_post_furniture.clear();
        for (id, plan) in &this.builds {
            if plan.rules.group.is_empty() {
                continue;
            }
            this.builds_by_group
                .entry(plan.rules.group.clone())
                .or_default()
                .push(id.clone());
            if let Some(ter) = &plan.post_terrain {
                this.builds_by_post_terrain
                    .entry(ter.clone())
                    .or_default()
                    .push(id.clone());
            }
            if let Some(furn) = &plan.post_furniture {
                this.builds_by_post_furniture
                    .entry(furn.clone())
                    .or_default()
                    .push(id.clone());
            }
        }
    }

    pub fn construction(&self, id: &str) -> Option<&Construction> {
        self.builds.get(id)
    }
    pub fn constructions(&self) -> impl Iterator<Item = &Construction> {
        self.builds.values()
    }
    pub(crate) fn constructions_in_group(
        &self,
        group: &str,
    ) -> impl Iterator<Item = &Construction> {
        self.builds_by_group
            .get(group)
            .into_iter()
            .flat_map(|ids| ids.iter().filter_map(|id| self.builds.get(id)))
    }
    pub(crate) fn constructions_with_post_terrain(
        &self,
        terrain: &str,
    ) -> impl Iterator<Item = &Construction> {
        self.builds_by_post_terrain
            .get(terrain)
            .into_iter()
            .flat_map(|ids| ids.iter().filter_map(|id| self.builds.get(id)))
    }
    pub(crate) fn constructions_with_post_furniture(
        &self,
        furniture: &str,
    ) -> impl Iterator<Item = &Construction> {
        self.builds_by_post_furniture
            .get(furniture)
            .into_iter()
            .flat_map(|ids| ids.iter().filter_map(|id| self.builds.get(id)))
    }
}

impl Catalog {
    pub(crate) fn fluid_tanks(&self) -> impl Iterator<Item = (&str, u32)> {
        self.furniture
            .entries
            .iter()
            .filter_map(|(k, f)| Some((k.as_str(), f.site.tank_ml?)))
    }
    pub(crate) fn site_hash(&self, clock: crate::Calendar) -> Result<u64> {
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&clock)?;
        hash.record(&self.builds)?;
        for table in [&self.terrain, &self.furniture] {
            for (name, entry) in &table.entries {
                hash.record(&(name, &entry.site, &entry.roof, entry.cost, &entry.flags))?;
            }
        }
        for def in self.item_definitions() {
            if let Some(seed) = &def.seed {
                hash.record(&(&def.id, seed))?;
            }
        }
        Ok(hash.finish())
    }
}

impl Catalog {
    /// Extend the site rules by the active furniture without a device.
    pub(crate) fn tile_hash(&self, site: u64) -> Result<u64> {
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&("active_tiles", site))?;
        for (name, entry) in &self.furniture.entries {
            if let Some(special) = &entry.site.special {
                hash.record(&(name, special))?;
            }
        }
        Ok(hash.finish())
    }

    /// Extend the site rules by what rule wave 2 reads of a tile that breaks.
    /// Older games neither use nor record it.
    pub(crate) fn smash_hash(&self, site: u64) -> Result<u64> {
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&("smash", site))?;
        for table in [&self.terrain, &self.furniture] {
            for (name, entry) in &table.entries {
                if let Some(b) = &entry.site.bash {
                    hash.record(&(name, b.below, b.blocked, b.supported))?;
                }
            }
        }
        Ok(hash.finish())
    }

    /// Extend the site rules by the drops that a wall under a mapgen vehicle leaves.
    pub(crate) fn clearing_hash(&self, site: u64) -> Result<u64> {
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&("clearing", site))?;
        for table in [&self.terrain, &self.furniture] {
            for (name, entry) in &table.entries {
                if let Some(items) = entry.site.bash.as_ref().and_then(|b| b.items.as_ref()) {
                    hash.record(&(name, items))?;
                }
            }
        }
        Ok(hash.finish())
    }
}

impl Catalog {
    /// Extend the site rules by the growth chains of plant furniture and the
    /// seeds that are not food. Older games neither use nor record them.
    pub(crate) fn plant_hash(&self, site: u64) -> Result<u64> {
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&("plant", site))?;
        for (name, entry) in &self.furniture.entries {
            if let Some(plant) = &entry.site.plant {
                hash.record(&(name, &plant.next, plant.scaled))?;
            }
        }
        for def in self.item_definitions() {
            if let Some(seed) = &def.ammo_seed {
                hash.record(&(&def.id, seed))?;
            }
        }
        Ok(hash.finish())
    }
}

impl Catalog {
    /// Extend the site rules by what an unfinished construction of BN reads
    /// when it is taken down: where its materials can lie, and which of them
    /// spill.
    pub(crate) fn unfinished_hash(&self, site: u64) -> Result<u64> {
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&("unfinished", site))?;
        self.bind_drop_sites(&mut hash)?;
        for def in self.item_definitions() {
            if let Some(field) = def.spill_field {
                hash.record(&(&def.id, field.id()))?;
            }
        }
        Ok(hash.finish())
    }
}

/// A straight gate starts one tile beyond a wall adjacent to its control.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Gate {
    pub id: String,
    #[serde(default, deserialize_with = "super::string_set")]
    pub alias: BTreeSet<String>,
    pub door: String,
    pub floor: String,
    #[serde(deserialize_with = "super::string_set")]
    pub walls: BTreeSet<String>,
    #[serde(default)]
    pub moves: u32,
    #[serde(default)]
    pub complex_shape: bool,
    #[serde(default)]
    pub bashing_damage: i32,
}

#[cfg(test)]
mod special_tests {
    use super::ActiveSpecial;

    /// BN reads a plain number as a time in turns. A mod can write the timer
    /// of a countdown so, and it must not count as hours.
    #[test]
    fn a_number_as_timer_counts_turns() {
        for timer in [serde_json::json!(5), serde_json::json!("5 s")] {
            let active = serde_json::json!(["countdown", { "timer": timer }]);
            assert!(matches!(
                ActiveSpecial::read(&active),
                Some(ActiveSpecial::Countdown { seconds: 5, .. })
            ));
        }
    }
}
