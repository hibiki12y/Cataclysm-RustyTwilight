//! The one registry of BN `use_action` entries, as in itype::use_methods.
//!
//! Every action of an item stays here under BN's key, whether CRT has a rule
//! for it or not. `world::items::uses` decides which of them can be used. A
//! new typed action is one variant of [`UseRule`] and one arm of `read_rule`.
//!
//! `ItemDefinition::use_actions` keeps only the plain strings of the item's
//! own list. Earlier rules and their fingerprints read it, so it must not
//! change.

mod bomb;
mod drug;
mod practice;

pub use bomb::BombActor;
pub use drug::{DrugUse, EffectDose};
pub use practice::{Instrument, SkillPractice};

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;

use super::Catalog;
use crate::{
    overmap::{OterMatch, TerrainTarget},
    Firestarter,
};

/// The actions of one item by their key: BN's `internal_name`, or the type.
pub type UseActions = BTreeMap<String, UseAction>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UseAction {
    /// The plain string, or the `type` of an object.
    pub action: String,
    /// BN `menu_text`.
    pub label: Option<String>,
    pub rule: UseRule,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum UseRule {
    Transform(Box<Transform>),
    DelayedTransform(Box<DelayedTransform>),
    /// `consume_drug`. No rule yet.
    Drug(Box<DrugUse>),
    /// `train_skill`. No rule yet.
    Practice(Box<SkillPractice>),
    /// `musical_instrument`. No rule yet.
    Instrument(Box<Instrument>),
    Firestarter(Firestarter),
    SetTransform(Box<SetTransform>),
    SetTransformed(Box<SetTransformed>),
    Heal(Box<crate::Heal>),
    Cauterize(crate::Cauterize),
    /// `unpack`: spawn item group contents and consume the package.
    Unpack(Unpack),
    /// `ammobelt`: assemble a loaded belt magazine from linkages and ammo.
    AmmoBelt(AmmoBelt),
    FireweaponOff(FireweaponOff),
    FireweaponOn(FireweaponOn),
    ManualNoise(ManualNoiseActor),
    PassiveNoise(PassiveNoiseActor),
    DeployFurn {
        furn_type: String,
    },
    DeployTent(Box<DeployTent>),
    /// `place_npc`: spawn an NPC template (e.g. Aftershock `inactive_frankenstein`).
    PlaceNpc(Box<PlaceNpc>),
    /// `reveal_map`: show a part of the overmap.
    RevealMap(Box<RevealMap>),
    /// `explosion`: what a lit bomb says while its fuse burns.
    Bomb(Box<BombActor>),
    /// `pocket_dimension`: opens or returns from a bounded pocket zone.
    PocketDimension(Box<PocketDimension>),
    /// `cast_spell`: casts a spell directly from an item (`#502`).
    CastSpell(Box<CastSpellActor>),
    /// `change_scent`: cover the own smell with another.
    ChangeScent(Box<ChangeScent>),
    /// `paint_stuff_cfg` always offers the layer. Some tools also mix paint.
    ConfigurePaint {
        color_swap: bool,
    },
    /// The portable cooker's screen can interrupt a hallucinating survivor.
    Multicooker {
        do_hallu: bool,
    },
    /// The registry keeps the action, but CRT does not know its parameters.
    Untyped,
    /// The data contradicts BN's format. This must not stop campaigns that
    /// never use the action.
    Invalid(String),
}

/// BN `place_npc_iuse` (`src/iuse_actor.cpp`), used e.g. by Aftershock's
/// `inactive_frankenstein` to summon an NPC from a template id.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PlaceNpc {
    pub npc_class_id: String,
    pub summon_msg: Option<String>,
    pub place_randomly: bool,
    pub moves: u32,
}

/// `iuse_pocket_dimension` (`src/iuse_actor.cpp:7516-7531`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PocketDimension {
    pub pocket_name: String,
    pub entry_mapgen: String,
    pub need_charges: u32,
    pub persistent: bool,
    pub lifetime_hours: Option<f64>,
    pub boundary_terrain: Option<String>,
}

impl Eq for PocketDimension {}

impl PocketDimension {
    fn read(value: &Value) -> Result<Self> {
        Ok(Self {
            pocket_name: field(value, "pocket_name")?.unwrap_or_default(),
            entry_mapgen: field(value, "entry_mapgen")?.unwrap_or_default(),
            need_charges: field(value, "need_charges")?.unwrap_or(0),
            persistent: field(value, "persistent")?.unwrap_or(false),
            lifetime_hours: value.get("lifetime_hours").and_then(Value::as_f64),
            boundary_terrain: field(value, "boundary_terrain")?,
        })
    }
}

/// `cast_spell_actor` (`src/iuse_actor.cpp:2894-2954`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CastSpellActor {
    pub spell_id: String,
    pub level: i32,
    pub no_fail: bool,
    pub need_worn: bool,
    pub need_wielding: bool,
}

impl CastSpellActor {
    fn read(value: &Value) -> Result<Self> {
        Ok(Self {
            spell_id: required(value, "spell_id")?,
            level: field(value, "level")?.unwrap_or(0),
            no_fail: field(value, "no_fail")?.unwrap_or(false),
            need_worn: field(value, "need_worn")?.unwrap_or(false),
            need_wielding: field(value, "need_wielding")?.unwrap_or(false),
        })
    }
}

/// `change_scent_iuse`. No item of BN has a waterproof scent or a strength of
/// its own.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ChangeScent {
    /// The BN scent type.
    pub scent: String,
    pub moves: u32,
    pub seconds: u32,
    /// Effects of the stuff on the skin and how many seconds they last.
    pub effects: Vec<(String, u32)>,
}

impl ChangeScent {
    fn read(value: &Value) -> Result<Self> {
        let seconds = |raw: &Value| super::super::status::seconds(raw);
        let effects = value["effects"].as_array().map_or(&[][..], Vec::as_slice);
        Ok(Self {
            scent: required(value, "scent_typeid")?,
            moves: field(value, "moves")?.unwrap_or(0),
            seconds: seconds(value.get("duration").context("missing duration")?)?,
            effects: effects
                .iter()
                .map(|effect| Ok((required(effect, "id")?, seconds(&effect["duration"])?)))
                .collect::<Result<_>>()?,
        })
    }
}

/// `unpack_actor`: consumes the package and drops its item group contents.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Unpack {
    pub group: String,
    pub items_fit: bool,
}

/// `ammobelt_actor`: assembles a loaded belt magazine from belt linkages and
/// matching loose ammunition.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AmmoBelt {
    pub belt: String,
}

/// fireweapon_off_actor. The texts are not part of the rules.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FireweaponOff {
    pub target_id: String,
    pub noise: u32,
    pub moves: u32,
    pub success_chance: i32,
}

/// fireweapon_on_actor. The texts are not part of the rules.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FireweaponOn {
    pub noise: u32,
    pub noise_chance: u32,
    pub auto_extinguish_chance: u32,
}

/// `manualnoise_actor`: direct-use sound emitter.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct ManualNoiseActor {
    pub moves: u32,
    pub noise: u8,
    #[serde(skip)]
    pub use_message: Option<String>,
    #[serde(skip)]
    pub no_charges_message: Option<String>,
    #[serde(skip)]
    pub noise_message: Option<String>,
    #[serde(skip)]
    pub noise_id: Option<String>,
    #[serde(skip)]
    pub noise_variant: Option<String>,
}

/// `passivenoise_actor`: periodic or direct-use sound emitter.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct PassiveNoiseActor {
    pub noise: u8,
    pub noise_chance: u32,
    #[serde(skip)]
    pub held_message: Option<String>,
    #[serde(skip)]
    pub noise_message: Option<String>,
    #[serde(skip)]
    pub noise_variant: Option<String>,
}

/// `deploy_tent_actor`: deploy a square tent with walls, floor and one door.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DeployTent {
    pub radius: u16,
    pub broken_type: Option<String>,
    pub wall: String,
    pub floor: String,
    pub floor_center: Option<String>,
    pub door_opened: String,
    pub door_closed: String,
}

/// `delayed_transform_iuse`: a transform that waits until the item reaches
/// `transform_age` turns of age. Texts are not part of the rules.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DelayedTransform {
    pub change: Transform,
    pub transform_age: i32,
    #[serde(skip)]
    pub not_ready_msg: Option<String>,
}

/// iuse_transform. The texts are not part of the rules.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Transform {
    pub target: String,
    pub container: Option<String>,
    pub target_ammo: Option<String>,
    pub target_charges: Option<u32>,
    pub random_charges: Vec<i32>,
    pub active: bool,
    pub set_timer: bool,
    pub countdown: i32,
    pub moves: u32,
    pub need_charges: u32,
    pub transform_charges: u32,
    pub need_fire: u32,
    pub need_worn: bool,
    pub need_wielding: bool,
    pub need_dry: bool,
    pub qualities: BTreeMap<String, i16>,
    /// `%s` stands for the name before the change.
    #[serde(skip)]
    pub message: Option<String>,
    #[serde(skip)]
    pub message_context: Option<String>,
    #[serde(skip)]
    pub need_charges_message: Option<String>,
    #[serde(skip)]
    pub need_fire_message: Option<String>,
}

/// set_transform_iuse: the main piece of a set also switches its worn parts.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SetTransform {
    pub change: Transform,
    /// The parts have this flag.
    pub flag: String,
    /// The action switches the set off.
    pub turn_off: bool,
    pub set_charges: u32,
}

/// set_transformed_iuse: a part of a set.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SetTransformed {
    pub change: Transform,
    /// Only the main piece switches it.
    pub restricted: bool,
    /// Flag of the main pieces that a restricted part needs.
    pub dependencies: String,
}

/// The effects of a running tool that no `use_action` or flag names: BN
/// `drop_action`, `emits` and enchantments that work only while active.
/// Returns `(effect, from_active_relic)` or `None` if the record says nothing
/// about them.
pub(super) fn hidden_effect(record: &Value) -> Option<(Option<crate::ToolEffect>, bool)> {
    use crate::ToolEffect;
    let relic = record.get("relic_data");
    // Whether an effect that needs the running item changes what it sees.
    let sight = relic.and_then(|relic| {
        let effects = relic["passive_effects"].as_array().into_iter().flatten();
        let active = effects.filter(|e| {
            let conditions = e.get("conditions").or_else(|| e.get("condition"));
            conditions.is_some_and(|c| {
                c.as_str() == Some("ACTIVE")
                    || c.as_array()
                        .is_some_and(|a| a.iter().any(|v| v == "ACTIVE"))
            })
        });
        // Warmth sight has a rule, so it does not stand for a missing effect.
        let infrared = |e: &&Value| {
            e["special_vision"]
                .as_array()
                .is_some_and(|a| a.iter().all(|v| v == "INFRARED"))
        };
        active
            .filter(|e| !infrared(e))
            .map(|e| e.get("special_vision").is_some())
            .max()
    });
    let emits = record["emits"].as_array().is_some_and(|a| !a.is_empty());
    let dropped = record.get("drop_action").is_some();
    let (effect, from_active_relic) = if emits {
        (Some(ToolEffect::Heat), false)
    } else if dropped {
        (Some(ToolEffect::Explosion), false)
    } else {
        match sight {
            Some(true) => (Some(ToolEffect::NightSight), false),
            Some(false) => (Some(ToolEffect::Other), true),
            None => (None, false),
        }
    };
    (effect.is_some() || relic.is_some() || record.get("emits").is_some())
        .then_some((effect, from_active_relic))
}

/// Apply one record to the inherited actions like set_use_methods_from_json.
/// The first of two actions with the same key wins.
pub(super) fn apply(record: &Value, uses: &mut UseActions) {
    let own = record.get("use_action");
    if own.is_some() {
        uses.clear();
    }
    let list = own.or_else(|| record["extend"].get("use_action"));
    let list = list.map_or(&[][..], |value| {
        value
            .as_array()
            .map_or(std::slice::from_ref(value), Vec::as_slice)
    });
    for (key, action) in list.iter().filter_map(read) {
        uses.entry(key).or_insert(action);
    }
    add_cauterize(uses);
}

/// BN's item factory gives every HOTPLATE item a `cauterize` action without
/// flame. The odd key keeps the places of the other actions, which old
/// histories name.
const HOTPLATE_CAUTERIZE: &str = "~cauterize";

fn add_cauterize(uses: &mut UseActions) {
    uses.remove(HOTPLATE_CAUTERIZE);
    if uses.contains_key("HOTPLATE") && !uses.contains_key("cauterize") {
        let action = UseAction {
            action: "cauterize".to_owned(),
            label: None,
            rule: UseRule::Cauterize(crate::Cauterize {
                cost: None,
                flame: false,
            }),
        };
        uses.insert(HOTPLATE_CAUTERIZE.to_owned(), action);
    }
}

fn read(value: &Value) -> Option<(String, UseAction)> {
    if let Some(id) = value.as_str() {
        let action = UseAction {
            action: id.to_owned(),
            label: None,
            rule: UseRule::Untyped,
        };
        return Some((id.to_owned(), action));
    }
    let mut kind = value["type"].as_str()?;
    // Both the actor and the key of a repair kit are its item_action_type.
    if kind == "repair_item" {
        kind = value["item_action_type"].as_str().unwrap_or(kind);
    }
    let action = UseAction {
        action: kind.to_owned(),
        label: text(value, "menu_text"),
        rule: read_rule(kind, value).unwrap_or_else(|e| UseRule::Invalid(format!("{e:#}"))),
    };
    let key = value["internal_name"].as_str().unwrap_or(kind);
    Some((key.to_owned(), action))
}

fn read_rule(kind: &str, value: &Value) -> Result<UseRule> {
    Ok(match kind {
        "transform" => UseRule::Transform(Box::new(Transform::read(value)?)),
        "delayed_transform" => UseRule::DelayedTransform(Box::new(DelayedTransform {
            change: Transform::read(value)?,
            transform_age: field(value, "transform_age")?.unwrap_or(0),
            not_ready_msg: text(value, "not_ready_msg"),
        })),
        "consume_drug" => UseRule::Drug(Box::new(DrugUse::read(value)?)),
        "train_skill" => UseRule::Practice(Box::new(SkillPractice::read(value)?)),
        "musical_instrument" => UseRule::Instrument(Box::new(Instrument::read(value)?)),
        "firestarter" => UseRule::Firestarter(Firestarter::read(value)?),
        "set_transform" => UseRule::SetTransform(Box::new(SetTransform {
            change: Transform::read(value)?,
            flag: field(value, "flag")?.unwrap_or_default(),
            turn_off: field(value, "turn_off")?.unwrap_or(false),
            set_charges: u32::try_from(field::<i32>(value, "set_charges")?.unwrap_or(0))
                .unwrap_or(0),
        })),
        "set_transformed" => UseRule::SetTransformed(Box::new(SetTransformed {
            change: Transform::read(value)?,
            restricted: field(value, "restricted")?.unwrap_or(true),
            dependencies: field(value, "dependencies")?.unwrap_or_default(),
        })),
        "heal" => UseRule::Heal(Box::new(crate::Heal::read(value)?)),
        "cauterize" => UseRule::Cauterize(crate::Cauterize::read(value)?),
        "unpack" => UseRule::Unpack(Unpack {
            group: required(value, "group")?,
            items_fit: field(value, "items_fit")?.unwrap_or(false),
        }),
        "ammobelt" => UseRule::AmmoBelt(AmmoBelt {
            belt: required(value, "belt")?,
        }),
        "fireweapon_off" => UseRule::FireweaponOff(FireweaponOff::read(value)?),
        "fireweapon_on" => UseRule::FireweaponOn(FireweaponOn::read(value)?),
        "manualnoise" => UseRule::ManualNoise(ManualNoiseActor {
            moves: u32::try_from(field::<i64>(value, "moves")?.unwrap_or(0)).unwrap_or(0),
            noise: field::<i64>(value, "noise")?.unwrap_or(0).clamp(0, 255) as u8,
            use_message: text(value, "use_message"),
            no_charges_message: text(value, "no_charges_message"),
            noise_message: text(value, "noise_message"),
            noise_id: text(value, "noise_id"),
            noise_variant: text(value, "noise_variant"),
        }),
        "passivenoise" => UseRule::PassiveNoise(PassiveNoiseActor {
            noise: field::<i64>(value, "noise")?.unwrap_or(0).clamp(0, 255) as u8,
            noise_chance: u32::try_from(field::<i64>(value, "noise_chance")?.unwrap_or(1))
                .unwrap_or(1)
                .max(1),
            held_message: text(value, "held_message"),
            noise_message: text(value, "noise_message"),
            noise_variant: text(value, "noise_variant"),
        }),
        "deploy_furn" => UseRule::DeployFurn {
            furn_type: required(value, "furn_type")?,
        },
        "deploy_tent" => UseRule::DeployTent(Box::new(DeployTent {
            radius: field::<u16>(value, "radius")?.unwrap_or(1),
            broken_type: field(value, "broken_type")?,
            wall: required(value, "wall")?,
            floor: required(value, "floor")?,
            floor_center: field(value, "floor_center")?,
            door_opened: required(value, "door_opened")?,
            door_closed: required(value, "door_closed")?,
        })),
        "place_npc" => UseRule::PlaceNpc(Box::new(PlaceNpc {
            npc_class_id: required(value, "npc_class_id")?,
            summon_msg: text(value, "summon_msg"),
            place_randomly: field(value, "place_randomly")?.unwrap_or(false),
            moves: u32::try_from(field::<i64>(value, "moves")?.unwrap_or(100)).unwrap_or(100),
        })),
        "change_scent" => UseRule::ChangeScent(Box::new(ChangeScent::read(value)?)),
        "reveal_map" => UseRule::RevealMap(Box::new(RevealMap::read(value)?)),
        "explosion" => UseRule::Bomb(Box::new(BombActor::read(value))),
        "pocket_dimension" => UseRule::PocketDimension(Box::new(PocketDimension::read(value)?)),
        "cast_spell" => UseRule::CastSpell(Box::new(CastSpellActor::read(value)?)),
        "multicooker" => UseRule::Multicooker {
            do_hallu: field(value, "do_hallu")?.unwrap_or(false),
        },
        "paint_stuff_cfg" => UseRule::ConfigurePaint {
            color_swap: field(value, "color_swap")?.unwrap_or(false),
        },
        _ => UseRule::Untyped,
    })
}

/// BN `reveal_map_actor`. Its `terrain_view` lists only choose what BN's menu
/// offers, which CRT draws on the map instead.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RevealMap {
    pub radius: u32,
    pub terrain: Vec<TerrainTarget>,
    pub message: String,
}

impl RevealMap {
    fn read(value: &Value) -> Result<Self> {
        let target = |entry: &Value| -> Result<TerrainTarget> {
            let (name, matching) = match entry.as_str() {
                Some(name) => (name.to_owned(), OterMatch::default()),
                None => (
                    required(entry, "om_terrain")?,
                    field(entry, "om_terrain_match_type")?.unwrap_or_default(),
                ),
            };
            ensure!(!name.is_empty(), "empty om_terrain");
            Ok(TerrainTarget { name, matching })
        };
        let terrain: Vec<Value> = required(value, "terrain")?;
        Ok(Self {
            radius: required(value, "radius")?,
            terrain: terrain.iter().map(target).collect::<Result<_>>()?,
            message: required(value, "message")?,
        })
    }
}

/// BN `time_duration`: a string with units, or a whole number of turns.
fn turns(value: &Value) -> Result<i64> {
    let turns = match value {
        Value::String(_) => crate::catalog::duration(value),
        _ => value.as_i64(),
    };
    turns
        .filter(|&n| i32::try_from(n).is_ok())
        .with_context(|| format!("invalid duration {value}"))
}

/// A member that BN requires.
fn required<T: DeserializeOwned>(value: &Value, key: &str) -> Result<T> {
    field(value, key)?.with_context(|| format!("missing {key}"))
}

/// A translation is a string or an object with the English text.
fn text(value: &Value, key: &str) -> Option<String> {
    let value = value.get(key)?;
    let text = value.as_str().or_else(|| value["str"].as_str())?;
    (!text.is_empty()).then(|| text.to_owned())
}

/// JsonObject::read: a missing member keeps the default, a wrong type fails.
fn field<T: DeserializeOwned>(value: &Value, key: &str) -> Result<Option<T>> {
    value
        .get(key)
        .map(|v| T::deserialize(v))
        .transpose()
        .with_context(|| format!("invalid {key}"))
}

impl FireweaponOff {
    fn read(value: &Value) -> Result<Self> {
        let target_id: String = required(value, "target_id")?;
        ensure!(!target_id.is_empty(), "empty target_id");
        let noise = u32::try_from(field::<i32>(value, "noise")?.unwrap_or(0)).unwrap_or(0);
        let moves = field::<i32>(value, "moves")?.unwrap_or(0);
        let moves = u32::try_from(moves).context("negative moves")?;
        let success_chance = field::<i32>(value, "success_chance")?.unwrap_or(i32::MIN);
        Ok(Self {
            target_id,
            noise,
            moves,
            success_chance,
        })
    }
}

impl FireweaponOn {
    fn read(value: &Value) -> Result<Self> {
        let noise = u32::try_from(field::<i32>(value, "noise")?.unwrap_or(0)).unwrap_or(0);
        let noise_chance = field::<i32>(value, "noise_chance")?.unwrap_or(1);
        let noise_chance = u32::try_from(noise_chance.max(1)).unwrap_or(1);
        let auto_extinguish_chance =
            u32::try_from(field::<i32>(value, "auto_extinguish_chance")?.unwrap_or(0)).unwrap_or(0);
        Ok(Self {
            noise,
            noise_chance,
            auto_extinguish_chance,
        })
    }
}

impl Transform {
    fn read(value: &Value) -> Result<Self> {
        let flag = |key| Ok::<_, anyhow::Error>(field(value, key)?.unwrap_or(false));
        // BN raises a negative need to zero.
        let need = |key| -> Result<u32> {
            let n = field::<i32>(value, key)?.unwrap_or(0);
            Ok(u32::try_from(n).unwrap_or(0))
        };
        let id = |key| -> Result<Option<String>> {
            Ok(field::<String>(value, key)?.filter(|id| !id.is_empty() && id != "null"))
        };
        ensure!(
            value.get("target_charges").is_none() || value.get("rand_target_charges").is_none(),
            "both fixed and random target charges"
        );
        let random_charges: Vec<i32> = field(value, "rand_target_charges")?.unwrap_or_default();
        ensure!(
            value.get("rand_target_charges").is_none() || random_charges.len() > 1,
            "random target charges need two values"
        );
        let moves = field::<i32>(value, "moves")?.unwrap_or(0);
        let rule = Self {
            target: id("target")?.context("missing target")?,
            container: id("container")?,
            target_ammo: id("target_ammo")?,
            // The default is -1, which leaves the charges alone.
            target_charges: field::<i32>(value, "target_charges")?
                .and_then(|n| u32::try_from(n).ok()),
            random_charges,
            active: flag("active")?,
            set_timer: flag("set_timer")?,
            countdown: field(value, "countdown")?.unwrap_or(0),
            moves: u32::try_from(moves).context("negative moves")?,
            need_charges: need("need_charges")?,
            transform_charges: need("transform_charges")?,
            need_fire: need("need_fire")?,
            need_worn: flag("need_worn")?,
            need_wielding: flag("need_wielding")?,
            need_dry: flag("need_dry")?,
            qualities: field(value, "qualities_needed")?.unwrap_or_default(),
            message: text(value, "msg"),
            message_context: value["msg"]["ctxt"].as_str().map(str::to_owned),
            need_charges_message: text(value, "need_charges_msg"),
            need_fire_message: text(value, "need_fire_msg"),
        };
        ensure!(
            rule.target_ammo.is_none() || rule.container.is_none(),
            "both ammunition and a container"
        );
        Ok(rule)
    }
}

/// The changes that BN's `iuse.cpp` makes by adding or taking `_on`.
pub(crate) fn renamed(id: &str, action: &str) -> Option<Transform> {
    let (on, moves, need_worn, need_dry) = match action {
        "UNPACK_ITEM" => (true, 1000, false, true),
        "PACK_ITEM" => (false, 1000, false, true),
        "SOLARPACK" => (true, 0, true, false),
        "SOLARPACK_OFF" => (false, 0, false, false),
        _ => return None,
    };
    let target = if on {
        format!("{id}_on")
    } else {
        id.strip_suffix("_on")?.to_owned()
    };
    Some(Transform {
        target,
        container: None,
        target_ammo: None,
        target_charges: None,
        random_charges: Vec::new(),
        active: false,
        set_timer: false,
        countdown: 0,
        moves,
        need_charges: 0,
        transform_charges: 0,
        need_fire: 0,
        need_worn,
        need_wielding: false,
        need_dry,
        qualities: BTreeMap::new(),
        message: None,
        message_context: None,
        need_charges_message: None,
        need_fire_message: None,
    })
}

impl Catalog {
    /// Whether one or more transformations turn the type `from` into `to`.
    /// With `switched`, sets and the end of a tool's power count too.
    pub(crate) fn transforms_into(&self, from: &str, to: &str, switched: bool) -> bool {
        let mut seen = BTreeSet::from([from]);
        let mut next = vec![from];
        while let Some(id) = next.pop() {
            let Some(def) = self.item_definition(id) else {
                continue;
            };
            let targets = def.uses.values().filter_map(|a| {
                if switched {
                    if let Some(lit) = self.lit_by_hand(&a.action) {
                        return Some(self.item_id(lit));
                    }
                    if let Some(rule) = renamed(id, &a.action) {
                        return self.item_kind(&rule.target).map(|to| self.item_id(to));
                    }
                }
                match &a.rule {
                    UseRule::Transform(rule) => Some(rule.target.as_str()),
                    UseRule::DelayedTransform(rule) => Some(
                        rule.change
                            .container
                            .as_deref()
                            .unwrap_or(&rule.change.target),
                    ),
                    UseRule::SetTransform(rule) if switched => Some(rule.change.target.as_str()),
                    UseRule::SetTransformed(rule) if switched => Some(rule.change.target.as_str()),
                    UseRule::FireweaponOff(rule) if switched => Some(rule.target_id.as_str()),
                    _ => None,
                }
            });
            let reverted = def.revert_to.as_deref().into_iter().filter(|_| switched);
            for target in targets.chain(reverted) {
                if target == to {
                    return true;
                }
                if seen.insert(target) {
                    next.push(target);
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::Path;

    fn uses(rows: Value, id: &str) -> UseActions {
        let data = Catalog::from_json(&rows.to_string()).unwrap();
        data.item_definition(id).unwrap().uses.clone()
    }

    fn keys(uses: &UseActions) -> Vec<&str> {
        uses.keys().map(String::as_str).collect()
    }

    fn row(id: &str, fields: Value) -> Value {
        let mut row = json!({
            "type": "TOOL", "id": id, "name": id, "symbol": "/", "weight": "1 kg", "volume": "1 L"
        });
        row.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        row
    }

    fn rule(uses: &UseActions, key: &str) -> Transform {
        let UseRule::Transform(rule) = &uses[key].rule else {
            panic!("{:?}", uses[key]);
        };
        (**rule).clone()
    }

    /// An item can name its actions by a string, by an object and by a list of
    /// both. A child without actions keeps all of them, a child with its own
    /// loses them, and `extend` adds to them. Two actions of one type need an
    /// `internal_name`, otherwise the first one stays.
    #[test]
    fn strings_and_objects_survive_inheritance() {
        let rows = json!([
            row(
                "parent",
                json!({"use_action": ["HAMMER",
                {"type": "transform", "target": "child", "menu_text": "Open", "moves": 5},
                {"type": "transform", "target": "own", "internal_name": "second"},
                {"type": "transform", "target": "lost"},
                {"type": "repair_item", "item_action_type": "repair_metal"},
                {"type": "firestarter", "moves": 9}]})
            ),
            row("child", json!({"copy-from": "parent"})),
            row(
                "own",
                json!({"copy-from": "parent", "use_action": "CROWBAR"})
            ),
            row(
                "more",
                json!({"copy-from": "own", "extend": {"use_action": [
                "CROWBAR", {"type": "transform", "target": "own", "menu_text": {"str": "Close"}}]}})
            ),
        ]);
        let child = uses(rows.clone(), "child");
        assert_eq!(child, uses(rows.clone(), "parent"));
        let all = [
            "HAMMER",
            "firestarter",
            "repair_metal",
            "second",
            "transform",
        ];
        assert_eq!(keys(&child), all);
        assert_eq!(child["HAMMER"].rule, UseRule::Untyped);
        assert_eq!(child["transform"].label.as_deref(), Some("Open"));
        assert_eq!(rule(&child, "transform").target, "child");
        assert_eq!(rule(&child, "transform").moves, 5);
        assert_eq!(rule(&child, "second").target, "own");
        assert_eq!(keys(&uses(rows.clone(), "own")), ["CROWBAR"]);
        let more = uses(rows, "more");
        assert_eq!(keys(&more), ["CROWBAR", "transform"]);
        assert_eq!(more["transform"].label.as_deref(), Some("Close"));
    }

    /// BN refuses these values while it loads the item. The catalog must
    /// still load here for older campaigns, but no wrong rule may be used.
    #[test]
    fn a_wrong_transform_is_kept_as_invalid() {
        for (field, value) in [
            ("moves", json!(-1)),
            ("moves", json!("fast")),
            ("need_worn", json!(1)),
            ("target", json!(null)),
            ("rand_target_charges", json!([3])),
            ("qualities_needed", json!(["SCREW"])),
        ] {
            let mut action = json!({"type": "transform", "target": "tool"});
            action[field] = value;
            let uses = uses(
                json!([row("tool", json!({ "use_action": action }))]),
                "tool",
            );
            let kept = &uses["transform"].rule;
            assert!(matches!(kept, UseRule::Invalid(_)), "{field}: {kept:?}");
        }
        let low = json!({"type": "transform", "target": "tool", "need_fire": -2,
            "need_charges": -1, "target_charges": -1});
        let uses = uses(json!([row("tool", json!({ "use_action": low }))]), "tool");
        let low = rule(&uses, "transform");
        assert_eq!((low.need_fire, low.need_charges), (0, 0));
        assert_eq!(low.target_charges, None);
    }

    /// Read every item of BN. All transformations must parse and name an
    /// existing type, and the plain strings that older rules read must all be
    /// in the registry too. Three items show the parameters, the inheritance
    /// and the second key.
    #[test]
    fn every_action_of_bn_is_in_the_registry() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let mut transforms = 0;
        let (mut drugs, mut practices, mut instruments) = (0, 0, 0);
        let (mut heals, mut burns, mut hot_plates) = (0, 0, 0);
        for id in data.item_ids() {
            let def = data.item_definition(id).unwrap();
            for name in &def.use_actions {
                assert!(def.uses.contains_key(name), "{id}: {name}");
            }
            for (key, action) in &def.uses {
                match &action.rule {
                    UseRule::Transform(rule) => {
                        assert!(data.item_kind(&rule.target).is_some(), "{id}: {rule:?}");
                        transforms += 1;
                    }
                    UseRule::DelayedTransform(rule) => {
                        assert!(
                            data.item_kind(&rule.change.target).is_some(),
                            "{id}: {rule:?}"
                        );
                    }
                    UseRule::Drug(_) => drugs += 1,
                    UseRule::Practice(_) => practices += 1,
                    UseRule::Instrument(_) => instruments += 1,
                    UseRule::SetTransform(rule) => {
                        assert!(data.item_kind(&rule.change.target).is_some(), "{id}");
                    }
                    UseRule::SetTransformed(rule) => {
                        assert!(data.item_kind(&rule.change.target).is_some(), "{id}");
                    }
                    // No heal item of BN cures an infection or gives HP at once.
                    UseRule::Heal(heal) => {
                        heals += 1;
                        assert_eq!(heal.infect.ppm, 0, "{id}");
                        for level in 0..=10 {
                            for now in [heal.head, heal.torso, heal.limb] {
                                assert_eq!(now.at(level), 0, "{id}");
                            }
                        }
                    }
                    UseRule::Cauterize(rule) => {
                        assert_eq!((rule.flame, rule.cost), (false, None), "{id}");
                        if key == "~cauterize" {
                            hot_plates += 1;
                        } else {
                            burns += 1;
                        }
                    }
                    UseRule::Unpack(rule) => {
                        assert!(data.has_cargo_group(&rule.group), "{id}: {}", rule.group);
                    }
                    UseRule::AmmoBelt(rule) => {
                        assert!(
                            data.item_kind(&rule.belt)
                                .and_then(|k| data.magazine_stats(k))
                                .is_some(),
                            "{id}: {}",
                            rule.belt
                        );
                    }
                    UseRule::FireweaponOff(rule) => {
                        assert!(data.item_kind(&rule.target_id).is_some(), "{id}: {rule:?}");
                    }
                    UseRule::FireweaponOn(_) => {}
                    UseRule::Untyped
                    | UseRule::Bomb(_)
                    | UseRule::PocketDimension(_)
                    | UseRule::CastSpell(_)
                    | UseRule::Multicooker { .. }
                    | UseRule::ConfigurePaint { .. }
                    | UseRule::Firestarter(_)
                    | UseRule::ManualNoise(_)
                    | UseRule::PassiveNoise(_)
                    | UseRule::DeployFurn { .. }
                    | UseRule::DeployTent(_)
                    | UseRule::PlaceNpc(_) => {}
                    UseRule::ChangeScent(rule) => {
                        assert!(data.scent_types.contains_key(&rule.scent), "{id}");
                    }
                    UseRule::RevealMap(rule) => assert!(!rule.terrain.is_empty(), "{id}"),
                    UseRule::Invalid(why) => panic!("{id} {key}: {why}"),
                }
            }
        }
        assert!(transforms > 250, "{transforms}");
        assert_eq!((drugs, practices, instruments), (60, 24, 15));
        assert_eq!((heals, burns, hot_plates), (17, 7, 15));
        let of = |id: &str| &data.item_definition(id).unwrap().uses;
        assert_eq!(rule(of("roller_shoes_off"), "transform").moves, 500);
        assert_eq!(keys(of("compbow")), ["loosen_limbs", "transform"]);
        let needs = rule(of("compbow"), "loosen_limbs").qualities;
        assert_eq!(needs, BTreeMap::from([("SCREW_FINE".to_owned(), 1)]));
        assert!(data.transforms_into("compbow_low", "compbow_high", false));
        assert!(!data.transforms_into("compbow", "baton", false));
    }

    /// What: each heal item keeps its own chances, levels and time. Why: the
    /// levels grow with first aid from the item's own power. How: read three
    /// real items.
    #[test]
    fn heal_items_keep_their_own_numbers() {
        let of = |id: &str| {
            let data = crate::catalog::checkout::data();
            let uses = &data.item_definition(id).unwrap().uses;
            let found = uses.values().find_map(|a| match &a.rule {
                UseRule::Heal(heal) => Some(heal.clone()),
                _ => None,
            });
            found.unwrap()
        };
        let levels = |s: crate::Strength| [s.at(0), s.at(3), s.at(10)];
        assert_eq!(levels(of("bandages").bandage), [4, 7, 14]);
        assert_eq!(levels(of("disinfectant").disinfect), [4, 7, 14]);
        assert_eq!(levels(of("disinfectant_makeshift").disinfect), [3, 5, 10]);
        assert_eq!(of("bandages").bleed.ppm, 900_000);
        assert_eq!(of("disinfectant").bite.ppm, 950_000);
        assert_eq!(of("disinfectant").bandage.at(10), 0);
        // Every heal item of BN: moves, both levels and both chances.
        for (id, moves, bandage, disinfect, bleed, bite) in [
            ("rag", 200, 0, 0, 500000, 0),
            ("bandages", 300, 4, 0, 900000, 0),
            ("bandages_makeshift", 300, 2, 0, 750000, 0),
            ("bandages_makeshift_bleached", 300, 3, 0, 750000, 0),
            ("bandages_makeshift_boiled", 300, 3, 0, 750000, 0),
            ("bfipowder", 100, 0, 4, 0, 950000),
            ("chem_hydrogen_peroxide", 100, 0, 4, 0, 950000),
            ("cotton_ball", 300, 2, 0, 500000, 0),
            ("disinfectant", 100, 0, 4, 0, 950000),
            ("disinfectant_makeshift", 100, 0, 3, 0, 800000),
            ("medical_gauze", 200, 4, 0, 500000, 0),
            ("quikclot", 100, 0, 0, 990000, 0),
            ("saline", 200, 0, 0, 0, 500000),
            ("thyme_oil", 100, 0, 3, 0, 800000),
            ("disinrag", 200, 0, 2, 0, 500000),
            ("disincotton_ball", 200, 0, 1, 0, 500000),
            ("cattail_jelly", 100, 0, 3, 0, 800000),
        ] {
            let heal = of(id);
            let found = (heal.moves, heal.bandage.at(0), heal.disinfect.at(0));
            assert_eq!(found, (moves, bandage, disinfect), "{id}");
            assert_eq!((heal.bleed.ppm, heal.bite.ppm), (bleed, bite), "{id}");
        }
    }

    /// What: a heal action with a wrong value is a data error, and the item
    /// still loads. Why: BN refuses it while loading. How: one bad field each.
    #[test]
    fn a_wrong_heal_value_is_invalid() {
        for (field, value) in [
            ("move_cost", json!(null)),
            ("bleed", json!("much")),
            ("bleed", json!(-1)),
            ("used_up_item", json!(5)),
            ("long_action", json!(true)),
        ] {
            let mut action = json!({"type": "heal", "move_cost": 100});
            action[field] = value;
            let uses = uses(
                json!([row("tool", json!({ "use_action": action }))]),
                "tool",
            );
            let kept = &uses["heal"].rule;
            assert!(matches!(kept, UseRule::Invalid(_)), "{field}: {kept:?}");
        }
    }

    fn parameters(id: &str, key: &str) -> UseRule {
        let data = crate::catalog::checkout::data();
        data.item_definition(id).unwrap().uses[key].rule.clone()
    }

    fn drug(id: &str) -> DrugUse {
        let UseRule::Drug(drug) = parameters(id, "consume_drug") else {
            panic!("{id}");
        };
        *drug
    }

    fn map(rows: &[(&str, i32)]) -> BTreeMap<String, i32> {
        rows.iter().map(|&(id, n)| (id.to_owned(), n)).collect()
    }

    /// The parameters of `consume_drug` are BN's numbers. Read four real drugs
    /// and compare them with their records and with the defaults of
    /// iuse_actor.h.
    #[test]
    fn drug_parameters_of_bn_items() {
        let heroin = drug("heroin");
        assert_eq!(heroin.tools_needed, map(&[("syringe", 1)]));
        let effects: Vec<_> = heroin.effects.iter().map(|e| (&*e.id, e.seconds)).collect();
        assert_eq!(
            effects,
            [("pkill3", 480), ("pkill2", 1200), ("cough_suppress", 1000)]
        );
        assert_eq!((heroin.moves, heroin.snippet_chance), (100, 5));
        assert_eq!(
            (heroin.tolerance_factor, heroin.lightweight_factor),
            (1.2, 0.8)
        );
        assert!(heroin.tolerance_applies && heroin.too_much_minutes == 10.);
        let crack = drug("crack");
        assert_eq!(crack.effects.len(), 3);
        assert_eq!(crack.effects[0], crack.effects[2]);
        assert_eq!(crack.effects[0].seconds, 6000);
        assert_eq!(crack.stats, map(&[("hunger", -10)]));
        assert_eq!(crack.fields, map(&[("fd_cracksmoke", 2)]));
        assert_eq!(crack.charges_needed, map(&[("fire", 1)]));
        assert_eq!(crack.tools_needed, map(&[("apparatus", -1)]));
        let joint = drug("joint");
        assert_eq!(joint.lit_item.as_deref(), Some("joint_lit"));
        assert_eq!(joint.smoking_minutes, 4);
        let pills = drug("vitamins");
        assert_eq!(pills.vitamins.len(), 5);
        assert!(pills.vitamins.values().all(|&range| range == (24, 48)));
        assert_eq!(pills.message.as_deref(), Some("You take the %s."));
    }

    /// `train_skill` and `musical_instrument` take whole numbers, a skill id
    /// and texts. A laptop and a banjo show them.
    #[test]
    fn practice_and_instrument_parameters_of_bn_items() {
        let UseRule::Practice(laptop) = parameters("laptop", "train_skill") else {
            panic!("laptop");
        };
        assert_eq!(laptop.skill, "computer");
        let levels = (laptop.min_level, laptop.max_level);
        assert_eq!((levels, laptop.xp, laptop.xp_chance), ((0, 3), 8, 90));
        assert_eq!(laptop.interval_minutes, 12);
        let UseRule::Instrument(banjo) = parameters("banjo", "musical_instrument") else {
            panic!("banjo");
        };
        assert_eq!((banjo.volume, banjo.fun, banjo.fun_bonus), (18, -3, 2));
        assert_eq!((banjo.speed_penalty, banjo.description_seconds), (18, 20));
        assert_eq!((banjo.player_texts.len(), banjo.npc_texts.len()), (3, 0));
    }

    /// Small fixtures for the cases that no item of BN shows: the defaults,
    /// the first row of a vitamin, the two spellings of a body part, a number
    /// of turns, and data that BN refuses.
    #[test]
    fn defaults_edges_and_wrong_values() {
        let rule = |action: Value| {
            let uses = uses(json!([row("tool", json!({"use_action": action}))]), "tool");
            uses.into_values().next().unwrap().rule
        };
        let UseRule::Drug(drug) = rule(json!({"type": "consume_drug",
            "vitamins": [["iron", 1], ["iron", 5, 9]],
            "effects": [{"id": "a", "duration": 480, "bp": "ARM_L"},
                {"id": "b", "duration": "2 minutes", "bp": "arm_l"},
                {"id": "c", "bp": "NUM_BP"}, {"id": "d", "bp": "tail", "permanent": true}],
            "addiction_type_too_much": [["short"], ["cig", "nicotine"]]}))
        else {
            panic!("no drug");
        };
        assert_eq!(drug.vitamins, BTreeMap::from([("iron".to_owned(), (1, 1))]));
        let doses: Vec<_> = drug
            .effects
            .iter()
            .map(|e| (e.seconds, e.part.as_deref(), e.permanent))
            .collect();
        assert_eq!(
            doses,
            [
                (480, Some("arm_l"), false),
                (120, Some("arm_l"), false),
                (0, None, false),
                (0, None, true)
            ]
        );
        assert_eq!(drug.too_much, [("cig".to_owned(), "nicotine".to_owned())]);
        let UseRule::Instrument(flute) = rule(json!({"type": "musical_instrument",
            "volume": 1, "fun": 2, "description_frequency": 90}))
        else {
            panic!("no instrument");
        };
        assert_eq!((flute.speed_penalty, flute.description_seconds), (10, 90));
        for wrong in [
            json!({"type": "train_skill", "training_msg": "x"}),
            json!({"type": "train_skill", "training_skill": "computer"}),
            json!({"type": "musical_instrument", "volume": 1, "fun": 1}),
            json!({"type": "consume_drug", "moves": "fast"}),
            json!({"type": "consume_drug", "effects": [{"duration": 1}]}),
            json!({"type": "consume_drug", "effects": [{"id": "a", "duration": "5 parsecs"}]}),
            json!({"type": "consume_drug", "effects": [{"id": "a", "duration": 3000000000_u64}]}),
            json!({"type": "consume_drug", "vitamins": [["iron"]]}),
        ] {
            let kept = rule(wrong.clone());
            assert!(matches!(kept, UseRule::Invalid(_)), "{wrong}: {kept:?}");
        }
    }
}
