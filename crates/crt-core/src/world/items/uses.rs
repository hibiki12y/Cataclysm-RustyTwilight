//! What a survivor can do with a carried item by using it.
//!
//! `catalog::items::actions` keeps every `use_action` of BN. This module has
//! the one list of those that CRT can perform. To add one, write its rule in
//! a file below `uses/`, add a line to [`RULES`] and a branch to
//! `World::attempt`. The use menu, the save and the history then know it.
//!
//! State that a use leaves on the item goes into `NativeItemState`. It has
//! the physical id as its key and follows the item everywhere.
mod bombs;
mod care;
mod contacts;
mod delayed;
pub(in crate::world) mod devices;
pub use devices::{DeviceDenial, DeviceLine};
mod packs;
pub(in crate::world) mod robots;
pub use robots::{RobotDenial, RobotLine, RobotTarget};
mod heating;
mod instruments;
mod lures;
mod media;
mod packages;
mod personal;
pub use care::CAMERA_WIPE_SLOT;
pub use personal::{BloodDraw, TowelOutcome};
mod surface;
pub(in crate::world) use surface::SurfaceMarks;
pub use surface::{Inscription, PaintLayer, TileMark};
mod survey;
mod tools;
pub use tools::{ToolUse, TOOL_ACTIONS};
mod transform;
mod trinkets;
use trinkets::ARROW;
pub(in crate::world) mod wiring;

use anyhow::{bail, ensure, Context, Result};

use super::{combat_tools, has_flag, Item, World};
use crate::{
    fingerprint::Fingerprint,
    world::{
        carriers, community::SPLICER, gates, items::active::ToolEffect,
        worksite::machines::sampler::SAMPLER,
    },
    BodyPart, CareReport, CarrierDenial, Leavings, Point, UseAction, UseActions, UseRule,
};
pub use combat_tools::{combat_tool_needs_square, CombatToolOutcome, CombatToolReport};

/// One action type of BN that has a rule here.
struct Rule {
    action: &'static str,
    /// The wave whose games have the rule.
    wave: u16,
    /// Name in data/json/item_actions.json, for an entry without `menu_text`.
    label: &'static str,
}

const RULES: &[Rule] = &[
    Rule {
        action: "ARTIFACT",
        wave: gates::ITEMS_RELIC_ACTIVE,
        label: "Activate",
    },
    Rule {
        action: "reveal_map",
        wave: gates::W_ATLAS,
        label: "Read",
    },
    Rule {
        action: "transform",
        wave: 2,
        label: "Transform",
    },
    Rule {
        action: "delayed_transform",
        wave: gates::ITEMS_FURNACES_DELAYED,
        label: "Transform",
    },
    Rule {
        action: "set_transform",
        wave: gates::ITEMS_ACTIVE_TOOLS,
        label: "Activate",
    },
    Rule {
        action: "set_transformed",
        wave: gates::ITEMS_ACTIVE_TOOLS,
        label: "Activate",
    },
    Rule {
        action: "CONTACTS",
        wave: gates::SM_SENSES,
        label: "Put in the lenses",
    },
    Rule {
        action: "heal",
        wave: gates::SM_TREATMENT,
        label: "Heal",
    },
    Rule {
        action: "cauterize",
        wave: gates::SM_TREATMENT,
        label: "Cauterize",
    },
    Rule {
        action: "fireweapon_off",
        wave: gates::COMBAT_FLAMING_WEAPONS,
        label: "Ignite",
    },
    Rule {
        action: "fireweapon_on",
        wave: gates::COMBAT_FLAMING_WEAPONS,
        label: "Extinguish",
    },
    Rule {
        action: "FIRECRACKER",
        wave: gates::COMBAT_INCENDIARIES,
        label: "Light up",
    },
    Rule {
        action: "FIRECRACKER_PACK",
        wave: gates::COMBAT_INCENDIARIES,
        label: "Light up",
    },
    Rule {
        action: "MOLOTOV_LIT",
        wave: gates::COMBAT_INCENDIARIES,
        label: "Detonate",
    },
    Rule {
        action: carriers::CAPTURE,
        wave: gates::ANIMAL_CARRIER,
        label: "Capture/place",
    },
    Rule {
        action: "unpack",
        wave: gates::ITEMS_PACKAGES,
        label: "Unpack",
    },
    Rule {
        action: "ammobelt",
        wave: gates::ITEMS_PACKAGES,
        label: "Assemble ammo belt",
    },
    Rule {
        action: combat_tools::TAZER,
        wave: gates::COMBAT_TOOLS,
        label: "Tazer",
    },
    Rule {
        action: combat_tools::TAZER2,
        wave: gates::COMBAT_TOOLS,
        label: "Tazer",
    },
    Rule {
        action: combat_tools::EXTINGUISHER,
        wave: gates::COMBAT_TOOLS,
        label: "Extinguish",
    },
    Rule {
        action: combat_tools::PHEROMONE,
        wave: gates::COMBAT_TOOLS,
        label: "Release pheromones",
    },
    Rule {
        action: combat_tools::EHANDCUFFS,
        wave: gates::COMBAT_TOOLS,
        label: "Electronic handcuffs",
    },
    Rule {
        action: combat_tools::MANUAL_NOISE,
        wave: gates::COMBAT_TOOLS,
        label: "Make noise",
    },
    Rule {
        action: combat_tools::PASSIVE_NOISE,
        wave: gates::COMBAT_TOOLS,
        label: "Make noise",
    },
    Rule {
        action: "TOGGLE_UPS_CHARGING",
        wave: gates::ITEMS_UPS,
        label: "Toggle UPS charging",
    },
    Rule {
        action: "unfold_vehicle",
        wave: gates::VEH_WORKSHOP,
        label: "Unfold",
    },
    Rule {
        action: "deploy_furn",
        wave: gates::ITEMS_DEPLOYABLES,
        label: "Deploy",
    },
    Rule {
        action: "place_trap",
        wave: gates::ITEMS_PLACE_TRAP,
        label: "Place",
    },
    Rule {
        action: "deploy_tent",
        wave: gates::ITEMS_DEPLOYABLES,
        label: "Put up",
    },
    Rule {
        action: "place_npc",
        wave: gates::ITEMS_PLACE_NPC,
        label: "Activate",
    },
    Rule {
        action: "HOTPLATE",
        wave: gates::ITEMS_FOOD_HEATING,
        label: "Toggle food heating",
    },
    Rule {
        action: "HEATPACK",
        wave: gates::ITEMS_FOOD_HEATING,
        label: "Toggle food heating",
    },
    Rule {
        action: "gps_device",
        wave: gates::MISC_INSTRUMENTS_SURVEY,
        label: "Use GPS",
    },
    Rule {
        action: "prospect_pick",
        wave: gates::MISC_INSTRUMENTS_SURVEY,
        label: "Prospect",
    },
    Rule {
        action: "sonar_scan",
        wave: gates::MISC_INSTRUMENTS_SURVEY,
        label: "Sonar scan",
    },
    Rule {
        action: "WEATHER_TOOL",
        wave: gates::MISC_INSTRUMENTS_METERS,
        label: "Check weather",
    },
    Rule {
        action: "RADGLOVE",
        wave: gates::MISC_INSTRUMENTS_METERS,
        label: "Check radiation",
    },
    Rule {
        action: "weigh_self",
        wave: gates::MISC_INSTRUMENTS_METERS,
        label: "Weigh yourself",
    },
    Rule {
        action: "reveal_contents",
        wave: gates::MISC_INSTRUMENTS_METERS,
        label: "Open",
    },
    Rule {
        action: "RADIO_MOD",
        wave: gates::ITEMS_RADIO_CONTROL,
        label: "Attach radio mod",
    },
    Rule {
        action: "RADIOCONTROL",
        wave: gates::ITEMS_RADIO_CONTROL,
        label: "Use remote control",
    },
    Rule {
        action: "RADIOCAR",
        wave: gates::ITEMS_RADIO_CONTROL,
        label: "Use RC car",
    },
    Rule {
        action: "RADIOCARON",
        wave: gates::ITEMS_RADIO_CONTROL,
        label: "Turn off RC car",
    },
    Rule {
        action: "consume_drug",
        wave: gates::SM_DRUGS,
        label: "Consume",
    },
    Rule {
        action: "INHALER",
        wave: gates::SM_DRUGS,
        label: "Inhale",
    },
    Rule {
        action: "JET_INJECTOR",
        wave: gates::SM_DRUGS,
        label: "Inject",
    },
    Rule {
        action: "STIMPACK",
        wave: gates::SM_DRUGS,
        label: "Inject",
    },
    Rule {
        action: "CAMERA",
        wave: gates::MISC_INSTRUMENTS_CAMERA,
        label: "Take a photo",
    },
    Rule {
        action: "PLAY_GAME",
        wave: gates::SM_RECREATION,
        label: "Play a game",
    },
    Rule {
        action: "train_skill",
        wave: gates::SM_EXERCISE,
        label: "Practise",
    },
    Rule {
        action: "PORTABLE_GAME",
        wave: gates::SM_RECREATION,
        label: "Play a video game",
    },
    Rule {
        action: "pocket_dimension",
        wave: gates::ITEMS_POCKET_DIMENSION,
        label: "Open pocket dimension",
    },
    Rule {
        action: "cast_spell",
        wave: gates::ITEMS_CAST_SPELL,
        label: "Cast spell",
    },
    Rule {
        action: "musical_instrument",
        wave: gates::SM_RECREATION,
        label: "Play music",
    },
    Rule {
        action: "MP3_ON",
        wave: gates::SM_RECREATION,
        label: "Use music player",
    },
    Rule {
        action: "MEDITATE",
        wave: gates::SM_RECREATION,
        label: "Meditate",
    },
    Rule {
        action: "SHAVEKIT",
        wave: gates::SM_HYGIENE,
        label: "Shave",
    },
    Rule {
        action: "HAIRKIT",
        wave: gates::SM_HYGIENE,
        label: "Trim the hair",
    },
    Rule {
        action: "MA_MANUAL",
        wave: gates::SM_MANUALS,
        label: "Read",
    },
    Rule {
        action: "install_bionic",
        wave: gates::SM_MANUALS,
        label: "Install bionic",
    },
    Rule {
        action: "UNPACK_ITEM",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Unpack",
    },
    Rule {
        action: "PACK_ITEM",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Pack an item",
    },
    Rule {
        action: "SOLARPACK",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Unfold",
    },
    Rule {
        action: "SOLARPACK_OFF",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Fold",
    },
    Rule {
        action: "COIN_FLIP",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Flip",
    },
    Rule {
        action: "MAGIC_8_BALL",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Ask",
    },
    Rule {
        action: "RPGDIE",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Roll die",
    },
    Rule {
        action: "DOLLCHAT",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Make it talk",
    },
    Rule {
        action: "BELL",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Ring",
    },
    Rule {
        action: "DISASSEMBLE",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Get content",
    },
    Rule {
        action: "TOWEL",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Use towel",
    },
    Rule {
        action: "DIVE_TANK",
        wave: gates::SM_DIVING,
        label: "Switch regulator",
    },
    Rule {
        action: "OXYGEN_BOTTLE",
        wave: gates::SM_DIVING,
        label: "Breathe from it",
    },
    Rule {
        action: "BLOOD_DRAW",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Draw blood",
    },
    Rule {
        action: "PETFOOD",
        wave: gates::PET_HABITS,
        label: "Feed it to a person",
    },
    Rule {
        action: "MOP",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Mop",
    },
    Rule {
        action: "inscribe",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Write",
    },
    Rule {
        action: "paint_stuff",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Paint",
    },
    Rule {
        action: "paint_stuff_cfg",
        wave: gates::PAINTER_SETTINGS,
        label: "Configure Painter",
    },
    Rule {
        action: "LADDER",
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Set down",
    },
    Rule {
        action: "change_scent",
        wave: gates::SM_FOOD_ACTIONS,
        label: "Mask scent",
    },
    Rule {
        action: lures::HOLOGRAM,
        wave: gates::MISC_SURFACE_TOOLS,
        label: "Create a moving hologram",
    },
    Rule {
        action: SAMPLER,
        wave: gates::W_MACHINES,
        label: "Take specimen sample",
    },
    Rule {
        action: ARROW,
        wave: gates::COMBAT_INCENDIARIES,
        label: "Light up",
    },
    Rule {
        action: SPLICER,
        wave: gates::W_MACHINES,
        label: "Extract data from memory banks",
    },
    Rule {
        action: "CORRUPTED_FILE",
        wave: gates::LUA_CORE_DEVICES,
        label: "Open",
    },
    Rule {
        action: "countdown",
        wave: gates::ITEMS_RUNNING_EFFECTS,
        label: "Arm grenade",
    },
    Rule {
        action: "explosion",
        wave: gates::COMBAT_ARMED_BOMBS,
        label: "Activate",
    },
    Rule {
        action: "FISH_ROD",
        wave: gates::ANIMAL_FISHING,
        label: "Fish",
    },
];

/// Actions that got their rule after 0.210.0. A save records the others, so an
/// action that is missing here makes older saves with such an item unreadable.
const LATE: &[&str] = &[
    "BELL",
    "COIN_FLIP",
    "CORRUPTED_FILE",
    lures::HOLOGRAM,
    "DISASSEMBLE",
    "DOLLCHAT",
    "FISH_ROD",
    "HAIRKIT",
    "JET_INJECTOR",
    "MAGIC_8_BALL",
    "MA_MANUAL",
    "PACK_ITEM",
    "RPGDIE",
    "SHAVEKIT",
    "SOLARPACK",
    "SOLARPACK_OFF",
    "UNPACK_ITEM",
    "explosion",
    "place_trap",
    "place_npc",
    "change_scent",
    SAMPLER,
    ARROW,
    SPLICER,
    "install_bionic",
    "pocket_dimension",
    "cast_spell",
    "paint_stuff_cfg",
];

/// One line of the use menu.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemUse<'a> {
    /// Identical items share a line. This is the first of them.
    pub item: u64,
    pub kind: Item,
    pub count: u16,
    pub equipped: bool,
    /// Place of the action among all actions of the item type.
    pub slot: usize,
    pub action: &'a UseAction,
    pub label: &'a str,
    /// Why it cannot be used now.
    pub denial: Option<UseDenial>,
    /// BN can turn the result back into this item, but no use here can.
    pub one_way: bool,
}

/// BN's reasons to refuse, and those that only CRT has.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UseDenial {
    NotWorn,
    NotWielded,
    /// A towel that is wet or soiled.
    TooWet,
    /// The test tube of a blood draw kit holds something.
    Full,
    /// The item holds fewer charges than one use of it takes.
    NeedsCharges(u32),
    /// Too few charges for this action.
    Empty,
    NoFire,
    Underwater,
    /// Tool qualities and their levels that are not in reach.
    Tools(Vec<(String, i16)>),
    /// The new item cannot be worn or held in the place of the old one.
    Equipped,
    /// The new item needs more room than the pockets have.
    NoRoom,
    /// The new type cannot keep what this copy carries, for example its
    /// contents, its attachments or its damage.
    KeepsState,
    /// A conjured item stays what the spell made.
    Conjured,
    /// A part of a set that only its main piece switches.
    MainPiece,
    /// Items that must be carried and are not.
    MissingItems(Vec<String>),
    /// A carrier for a creature.
    Carrier(CarrierDenial),
    /// A drug or remedy tool refused before anything was spent.
    Dose(crate::world::consumption::DoseDenial),
    /// The running tool would do something that CRT cannot do yet.
    Unsupported(ToolEffect),
    /// The eyes need no lenses.
    VisionFine,
    Mounted,
    /// Nothing bleeds and nothing is bitten.
    NoWound,
    NoPartHelped,
    Incompatible,
    /// Waiting until a `delayed_transform` item reaches its age (seconds left).
    NotReady(u32),
    /// A map is read on the surface.
    Underground,
    /// Too dark to read.
    TooDark,
    /// This map showed all that it has.
    NothingNew,
    /// The fuse of this bomb burns already.
    Ticking,
    /// The solar array has no cable system to feed.
    NoCableSystem,
    /// Another solar array is unfolded already.
    SecondSolarArray,
    /// It must come off before it can be packed.
    StillWorn,
    /// There is no way to take it apart now.
    CannotDismantle,
    /// A manual of a martial art that the survivor knows.
    KnownStyle,
    /// Nothing on this square is fit for the item.
    NothingHere,
    /// A bionic from a corpse that was not cleaned.
    NotSterile,
    /// The body cannot take this bionic.
    NoImplant,
    /// A fishing rod cannot be cast here.
    Fishing(crate::world::FishingDenial),
}

/// What a use did to the item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UseReport {
    pub before: Item,
    pub after: Item,
    /// BN moves, before the speed of the survivor.
    pub moves: u32,
    /// What a remedy did to a body part.
    pub care: Option<CareReport>,
}

/// The world after the use, before its time passes.
pub(in crate::world::items) struct Used<'a> {
    pub(in crate::world::items) world: World<'a>,
    pub(in crate::world::items) report: UseReport,
}

impl<'a> World<'a> {
    pub(in crate::world) fn uses_of(&self, kind: Item) -> Option<&'a UseActions> {
        Some(&self.map.catalog().definition_for_item(kind)?.uses)
    }

    fn use_rule(&self, action: &UseAction) -> Option<&'static Rule> {
        RULES.iter().find(|rule| {
            rule.action == action.action
                && self.in_wave(rule.wave)
                && (rule.action != carriers::CAPTURE || self.carriers_possible())
                && (rule.action != "FISH_ROD" || self.fishing_enabled())
        })
    }

    /// Whether an item that was `origin` can be `kind` now, because uses change
    /// the type of an item and keep its id. A record that names an item by its
    /// id and its first type must ask this instead of comparing the types.
    pub(in crate::world) fn can_become(&self, origin: Item, kind: Item) -> bool {
        origin == kind
            || self.in_wave(2)
                && self.map.catalog().transforms_into(
                    self.item_id(origin),
                    self.item_id(kind),
                    self.active_tools_enabled(),
                )
    }

    /// Perform one action on a copy of the world. None means that CRT has no
    /// rule for it, so the menu does not offer it.
    fn attempt(&self, id: u64, action: &'a UseAction) -> Option<Result<Used<'a>, UseDenial>> {
        self.use_rule(action)?;
        if action.action == "ARTIFACT" {
            return self.activate_artifact(id, None);
        }
        // Lenses are medical supplies that are not swallowed.
        if action.action == "CONTACTS" {
            return self.wear_contacts(id);
        }
        if combat_tools::is_combat_tool(&action.action) {
            return self.use_combat_tool(id, action);
        }
        if matches!(action.action.as_str(), "HOTPLATE" | "HEATPACK") {
            return self.toggle_heats_food(id);
        }
        if action.action == "TOGGLE_UPS_CHARGING" {
            return self.toggle_ups_use(id);
        }
        if action.action == "CAMERA" {
            return self.use_camera(id);
        }
        if action.action == "countdown" {
            return self.arm_canister(id);
        }
        if trinkets::is_trinket(&action.action) {
            return self.use_trinket(id, &action.action);
        }
        match action.action.as_str() {
            "gps_device" => return self.use_gps_device(id),
            "prospect_pick" => return self.use_prospect_pick(id),
            "sonar_scan" => return self.use_sonar_scan(id),
            "WEATHER_TOOL" => return self.weather_tool_use(id),
            "RADGLOVE" => return self.radglove_use(id),
            "weigh_self" => return self.weigh_self_use(id),
            "reveal_contents" => return self.reveal_contents_use(id),
            "FIRECRACKER" | "FIRECRACKER_PACK" => {
                let lit = self.map.catalog().lit_by_hand(&action.action)?;
                let spend_fire = action.action == "FIRECRACKER";
                let from = self.items.batch(id)?.1.kind;
                return Some(
                    self.light_firecracker(id, lit, spend_fire)
                        .map(|world| Used {
                            world,
                            report: UseReport {
                                before: from,
                                after: lit,
                                moves: 0,
                                care: None,
                            },
                        }),
                );
            }
            "MOLOTOV_LIT" => {
                let from = self.items.batch(id)?.1.kind;
                return Some(Ok(Used {
                    world: self.smash_molotov(id),
                    report: UseReport {
                        before: from,
                        after: from,
                        moves: 0,
                        care: None,
                    },
                }));
            }
            _ => {}
        }
        if self
            .instance(id)
            .is_some_and(|i| self.taken_by_mouth(i.kind))
        {
            return None;
        }
        match &action.rule {
            UseRule::Transform(rule) => self.transform(id, rule, None),
            UseRule::DelayedTransform(rule) => self.delayed_transform(id, rule),
            UseRule::Drug(_) => self
                .attempt_drug_use(id, action)
                .map(|res| res.map(|(world, report)| Used { world, report })),
            UseRule::Practice(_) | UseRule::Instrument(_) => None,
            UseRule::SetTransform(rule) => self.set_transform(id, rule),
            UseRule::SetTransformed(rule) => self.set_transformed(id, rule),
            UseRule::Unpack(rule) => self.unpack(id, rule),
            UseRule::AmmoBelt(rule) => self.assemble_ammobelt(id, rule),
            // [`World::use_remedy`] performs these.
            UseRule::Heal(_)
            | UseRule::Cauterize(_)
            | UseRule::DeployFurn { .. }
            | UseRule::DeployTent(_)
            | UseRule::PlaceNpc(_) => None,
            UseRule::RevealMap(rule) => {
                let kind = self.instance(id)?.kind;
                Some(self.read_map(id, rule).map(|world| Used {
                    world,
                    report: UseReport {
                        before: kind,
                        after: kind,
                        moves: 0,
                        care: None,
                    },
                }))
            }
            UseRule::FireweaponOff(rule) => self.fireweapon_off(id, rule),
            UseRule::FireweaponOn(rule) => self.fireweapon_on(id, rule),
            UseRule::ManualNoise(_) | UseRule::PassiveNoise(_) => None,
            UseRule::ChangeScent(rule) => self.mask_scent(id, rule),
            UseRule::Untyped if self.in_wave(gates::SM_DRUGS) => self
                .attempt_drug_use(id, action)
                .map(|res| res.map(|(world, report)| Used { world, report })),
            UseRule::Bomb(_) => self.fuse_burning(id).then_some(Err(UseDenial::Ticking)),
            UseRule::PocketDimension(spec) => {
                if self.pocket_dimension_collapsed(id) {
                    Some(Err(UseDenial::Incompatible))
                } else if spec.need_charges > 0
                    && self.power(id).map_or(0, |(_, level)| level) < spec.need_charges
                {
                    Some(Err(UseDenial::NeedsCharges(spec.need_charges)))
                } else {
                    None
                }
            }
            UseRule::CastSpell(_)
            | UseRule::Multicooker { .. }
            | UseRule::ConfigurePaint { .. } => None,
            UseRule::Firestarter(_) | UseRule::Untyped | UseRule::Invalid(_) => None,
        }
    }

    pub(in crate::world) fn place_npc_spec(&self, id: u64) -> Option<&crate::catalog::PlaceNpc> {
        let it = self.instance(id).filter(|it| it.position.is_none())?;
        self.uses_of(it.kind)?
            .values()
            .find_map(|action| match &action.rule {
                UseRule::PlaceNpc(spec) => Some(spec.as_ref()),
                _ => None,
            })
    }

    /// Whether a `place_npc` item asks the player to choose an adjacent square.
    pub fn place_npc_needs_square(&self, id: u64) -> bool {
        self.place_npc_spec(id).is_some_and(|s| !s.place_randomly)
    }

    /// Reason a `place_npc` item cannot currently be used, if any.
    pub fn place_npc_denial(&self, id: u64) -> Option<UseDenial> {
        if !self.in_wave(gates::ITEMS_PLACE_NPC) {
            return Some(UseDenial::Incompatible);
        }
        let spec = self.place_npc_spec(id)?;
        if !self.has_npc_template(&spec.npc_class_id) {
            return Some(UseDenial::Incompatible);
        }
        if self.is_riding() {
            return Some(UseDenial::Mounted);
        }
        None
    }

    /// Consume a `place_npc` item (such as Aftershock's `inactive_frankenstein`),
    /// spawn the named NPC template on an adjacent free square, advance `moves`,
    /// and return its optional summon message.
    pub fn place_npc_item(&mut self, id: u64, target: Option<Point>) -> Result<Option<String>> {
        ensure!(
            self.in_wave(gates::ITEMS_PLACE_NPC),
            "place_npc is not enabled"
        );
        ensure!(self.hp > 0 && !self.is_riding(), "cannot place NPC now");
        let spec = self
            .place_npc_spec(id)
            .context("item cannot place an NPC")?
            .clone();
        ensure!(
            self.has_npc_template(&spec.npc_class_id),
            "unknown NPC template {}",
            spec.npc_class_id
        );
        let at = match target {
            Some(at) if !spec.place_randomly => {
                ensure!(
                    at != self.player
                        && at
                            .x
                            .abs_diff(self.player.x)
                            .max(at.y.abs_diff(self.player.y))
                            <= 1,
                    "place NPC on an adjacent square"
                );
                ensure!(self.npc_square_free(at), "blocked NPC position");
                at
            }
            _ => crate::Direction::ALL
                .into_iter()
                .filter_map(|d| self.player.neighbor(d))
                .find(|&p| self.npc_square_free(p))
                .context("no free adjacent square for NPC")?,
        };
        let mut next = self.clone();
        next.spawn_npc(&spec.npc_class_id, at)?;
        next.dismiss_item(id);
        let cost = next.elapsed_cost(spec.moves);
        if cost > 0 {
            next.advance_time(cost)?;
        }
        *self = next;
        Ok(spec.summon_msg)
    }

    /// The light of an item before and after a use that does nothing but
    /// switch it. A fuse or a flare cannot be put out again and is none.
    pub fn switched_light(&self, item: &ItemUse<'_>) -> Option<[u16; 2]> {
        let UseRule::Transform(rule) = &item.action.rule else {
            return None;
        };
        let to = self.transform_target(item.kind, rule)?;
        let returns = self.uses_of(to).into_iter().flatten().any(|(_, action)| {
            let UseRule::Transform(rule) = &action.rule else {
                return false;
            };
            self.transform_target(to, rule) == Some(item.kind)
        });
        let light = |kind| self.item_definition(kind).map(super::active::light);
        let levels = [light(item.kind)?, light(to)?];
        (returns && levels[0] != levels[1]).then_some(levels)
    }

    fn one_way(&self, from: Item, action: &UseAction) -> bool {
        let UseRule::Transform(rule) = &action.rule else {
            return false;
        };
        let Some(to) = self.transform_target(from, rule) else {
            return false;
        };
        let data = self.map.catalog();
        if !data.transforms_into(self.item_id(to), self.item_id(from), false) {
            return false;
        }
        // Follow the uses that are offered, as far as they lead.
        let mut reached = vec![to];
        let mut at = 0;
        while let Some(&kind) = reached.get(at) {
            at += 1;
            for (_, action) in self.uses_of(kind).into_iter().flatten() {
                let UseRule::Transform(rule) = &action.rule else {
                    continue;
                };
                let next = self.use_rule(action).and(self.transform_target(kind, rule));
                let next = next.filter(|&to| self.refused_effect(to, rule).is_none());
                match next {
                    Some(next) if next == from => return false,
                    Some(next) if !reached.contains(&next) => reached.push(next),
                    _ => {}
                }
            }
        }
        true
    }

    /// Every use that CRT knows of the carried items, in the order of their
    /// ids. One that is impossible now says why.
    pub fn item_uses(&self) -> Vec<ItemUse<'a>> {
        let carried = self.items.batches().filter(|(_, b)| b.position.is_none());
        let mut uses: Vec<_> = carried
            .flat_map(|(item, batch)| {
                let own = self.uses_of(batch.kind).into_iter().flatten().enumerate();
                let own = own.map(move |(slot, (_, action))| (batch.kind, slot, action));
                // A remedy in a bottle is used from the bottle.
                let liquid = batch.contents.map(|c| c.kind);
                let liquid = liquid.into_iter().flat_map(move |kind| {
                    let uses = self.uses_of(kind).into_iter().flatten().enumerate();
                    uses.filter(|(_, (_, a))| {
                        matches!(a.rule, UseRule::Heal(_))
                            || a.action == "PETFOOD"
                            || (self.in_wave(gates::ITEMS_CAST_SPELL)
                                && matches!(a.rule, UseRule::CastSpell(_)))
                    })
                    .map(move |(slot, (_, a))| (kind, LIQUID_SLOT + slot, a))
                });
                own.chain(liquid).filter_map(move |(kind, slot, action)| {
                    let rule = self.use_rule(action)?;
                    // Pet food is only offered to a person who is there.
                    if action.action == "PETFOOD" && !self.resident_beside() {
                        return None;
                    }
                    let denial = if is_remedy(action) {
                        self.remedy_denial(item, kind, action).err()
                    } else if action.action == carriers::CAPTURE {
                        // A carrier needs a square, so nothing is tried here.
                        self.carrier_targets(item).err().map(UseDenial::Carrier)
                    } else if action.action == "unfold_vehicle" {
                        self.unfold_denial(item).err()
                    } else if matches!(action.action.as_str(), "deploy_furn" | "deploy_tent") {
                        // It needs a square, so only the rider is asked here.
                        self.is_riding().then_some(UseDenial::Mounted)
                    } else if action.action == "place_npc" {
                        self.place_npc_denial(item)
                    } else if action.action == "place_trap" {
                        self.trap_listing(item)?
                    } else if action.action == "ARTIFACT" {
                        // Trying it would roll its effects.
                        self.artifact_denial(item)
                    } else if care::is_care(&action.action) {
                        self.care_denial(item, &action.action)
                    } else if trinkets::is_trinket(&action.action) {
                        // Trying it would roll the dice or make the noise.
                        self.trinket_denial(item, &action.action)
                    } else if let Some(denial) = self.tool_listing(item, action) {
                        denial
                    } else if combat_tools::combat_tool_needs_square(&action.action) {
                        self.combat_tool_denial(item, action)
                    } else if action.action == "FISH_ROD" {
                        if self.is_riding() {
                            Some(UseDenial::Mounted)
                        } else {
                            self.fishing_rod_spot().err().map(UseDenial::Fishing)
                        }
                    } else if action.action == "cast_spell" {
                        self.cast_spell_item_denial(item, slot)
                    } else if matches!(
                        action.action.as_str(),
                        "PLAY_GAME"
                            | "PORTABLE_GAME"
                            | "pocket_dimension"
                            | "musical_instrument"
                            | "MP3_ON"
                            | "MEDITATE"
                            | "train_skill"
                            | "SHAVEKIT"
                            | "HAIRKIT"
                            | "CORRUPTED_FILE"
                    ) {
                        None
                    } else if action.action == "MA_MANUAL" {
                        let style = self.martial_manual(item)?;
                        self.knows_style(&style.id).then_some(UseDenial::KnownStyle)
                    } else if action.action == lures::HOLOGRAM {
                        // It needs a square, so nothing is tried here.
                        self.hologram_denial(item)
                    } else if action.action == SAMPLER {
                        self.sampler_denial(item)
                    } else if action.action == SPLICER {
                        self.splicer_denial(item)
                    } else if action.action == "install_bionic" {
                        self.implant_denial(item)
                    } else {
                        self.attempt(item, action)?.err()
                    };
                    Some(ItemUse {
                        item,
                        kind,
                        // A bottle gives one dose for each charge in it.
                        count: match batch.contents {
                            Some(liquid) if slot >= LIQUID_SLOT => liquid.charges,
                            _ => batch.count,
                        },
                        equipped: self.items.equipped(item),
                        slot,
                        action,
                        label: action.label.as_deref().unwrap_or(rule.label),
                        denial,
                        one_way: self.one_way(kind, action),
                    })
                })
            })
            .collect();
        uses.extend(self.camera_wipe_rows());
        for (slot, (kind, action)) in self.remedy_implants().into_iter().enumerate() {
            let Some(rule) = self.use_rule(action) else {
                continue;
            };
            uses.push(ItemUse {
                item: 0,
                kind,
                count: 1,
                equipped: false,
                slot,
                action,
                label: action.label.as_deref().unwrap_or(rule.label),
                denial: self.remedy_denial(0, kind, action).err(),
                one_way: false,
            });
        }
        uses
    }

    /// Use one carried item. A refusal changes nothing. `item_uses` gives the
    /// reason for it.
    pub fn use_item(&mut self, id: u64, slot: usize) -> Result<UseReport> {
        self.use_item_on(id, slot, None)
    }

    /// As [`World::use_item`], with the body part that a remedy treats. None
    /// takes the part of [`World::remedy_choice`].
    pub fn use_item_on(
        &mut self,
        id: u64,
        slot: usize,
        part: Option<BodyPart>,
    ) -> Result<UseReport> {
        self.use_item_with(id, slot, part, None)
    }

    /// `timer` is the answer to BN's question for a `set_timer` action.
    fn use_item_with(
        &mut self,
        id: u64,
        slot: usize,
        part: Option<BodyPart>,
        timer: Option<u16>,
    ) -> Result<UseReport> {
        ensure!(self.hp > 0, "only the living use items");
        ensure!(
            !self.boarded_vehicle().is_some_and(|v| v.speed != 0),
            "stop the vehicle first"
        );
        if id != 0 {
            let item = self.instance(id).context("no such item")?;
            ensure!(item.position.is_none(), "pick the item up first");
        }
        let remedy = self
            .use_action(id, slot)
            .is_some_and(|(_, a)| is_remedy(a) && self.use_rule(a).is_some());
        if remedy {
            return self.use_remedy(id, slot, part);
        }
        ensure!(part.is_none(), "this use treats no body part");
        let item = self.instance(id).context("no such item")?;
        let action = self
            .uses_of(item.kind)
            .and_then(|uses| uses.values().nth(slot))
            .context("the item has no such action")?;
        let used = match (timer, &action.rule) {
            (None, _) => self.attempt(id, action),
            (Some(_), UseRule::Transform(rule)) if self.asks_timer(rule) => {
                self.transform(id, rule, timer)
            }
            (Some(_), _) => bail!("this use has no timer"),
        };
        let used = match used {
            Some(Ok(used)) => used,
            Some(Err(denial)) => bail!("the item cannot be used now: {denial:?}"),
            None => bail!("no rule for {}", action.action),
        };
        self.commit_use(used)
    }

    /// Activate an artifact whose fire or acid goes to `square`.
    pub fn use_artifact_at(&mut self, id: u64, square: Point) -> Result<UseReport> {
        ensure!(self.hp > 0, "only the living use items");
        ensure!(
            self.map.at(square).is_some(),
            "that square is not on the map"
        );
        let item = self.instance(id).context("no such item")?;
        ensure!(item.position.is_none(), "pick the item up first");
        match self.activate_artifact(id, Some(square)) {
            Some(Ok(used)) => self.commit_use(used),
            Some(Err(denial)) => bail!("the item cannot be used now: {denial:?}"),
            None => bail!("no artifact to activate"),
        }
    }

    /// Spend the time of a use and keep the world that it made.
    fn commit_use(&mut self, used: Used<'a>) -> Result<UseReport> {
        let moves = self.elapsed_cost(used.report.moves);
        let (mut next, report) = (used.world, used.report);
        next.device_notes.clear();
        if moves > 0 {
            if next.dose_notes.is_empty() {
                next.work(moves)?;
            } else {
                next.work_on(moves)?;
            }
        } else {
            next.reset_aim();
            // The last fight names worn and held items by their old types.
            let notes = std::mem::take(&mut next.dose_notes);
            next.clear_action_feedback();
            next.dose_notes = notes;
            next.invalidate_visibility();
            next.observe();
        }
        *self = next;
        Ok(report)
    }

    /// BN `toggle_ups_charging`: it takes no time.
    fn toggle_ups_use(&self, id: u64) -> Option<Result<Used<'a>, UseDenial>> {
        let kind = self.items.batch(id)?.1.kind;
        let mut world = self.clone();
        world.toggle_ups_charging(id).ok()?;
        Some(Ok(Used {
            world,
            report: UseReport {
                before: kind,
                after: kind,
                moves: 0,
                care: None,
            },
        }))
    }

    /// Bind the parameters of the usable actions of one item type to the save.
    /// Actions without a rule stay out, so a rule of a later wave does not
    /// change this number.
    pub(super) fn record_uses(&self, kind: Item, hash: &mut Fingerprint) -> Result<()> {
        for (key, action) in self.uses_of(kind).into_iter().flatten() {
            let usable = !matches!(action.rule, UseRule::Invalid(_));
            // A job can read actor parameters outside the ordinary use menu.
            let job = matches!(action.rule, UseRule::Firestarter(_))
                && self.in_wave(gates::ITEMS_FIRESTARTING)
                || matches!(action.rule, UseRule::Multicooker { .. })
                    && self.in_wave(gates::ITEMS_COOKER_VISIONS);
            // Skipping the late actions keeps the 0.210.0 saves that carry such
            // an item compatible with `item_rules`.
            // 0.257.0 shipped cast_spell before it was listed in LATE.
            // Those saves already bind the actor. Earlier waves never did.
            let recorded_cast = matches!(action.rule, UseRule::CastSpell(_))
                && self.in_wave(gates::ITEMS_CAST_SPELL);
            let painter =
                action.action == "paint_stuff_cfg" && self.in_wave(gates::PAINTER_SETTINGS);
            if usable
                && (painter || recorded_cast || !LATE.contains(&action.action.as_str()))
                && (job || self.use_rule(action).is_some())
            {
                hash.record(&("BN use action", key, &action.action, &action.rule))?;
                if matches!(action.rule, UseRule::ConfigurePaint { color_swap: true }) {
                    // A replay selects the RGBA value, independent of a translated name.
                    hash.record(&(
                        "painter colors",
                        self.map.catalog().paint_colors().keys().collect::<Vec<_>>(),
                    ))?;
                }
                if action.action == carriers::CAPTURE {
                    let def = self.map.catalog().definition_for_item(kind);
                    let capacity = def.and_then(|def| def.creature_capacity);
                    hash.record(&("creature capacity", capacity))?;
                }
            }
            // A lens also reads which weathers have a strong sun.
            if job && matches!(action.rule, UseRule::Firestarter(rule) if rule.need_sunlight) {
                let sunny = self.map.catalog().sunny_weathers();
                hash.record(&("BN lens weather", sunny))?;
            }
        }
        if self.in_wave(gates::SM_DRUGS) {
            self.record_remedy_uses(kind, hash)?;
        }
        Ok(())
    }

    /// Charges in the tool itself, in the cell that a running tool holds, or
    /// in the best carried cell that fits it.
    pub(in crate::world) fn power(&self, id: u64) -> Option<(u64, u32)> {
        if let Some(cell) = self.running_cell(id) {
            return Some((id, cell.1));
        }
        self.items.batch(id)?;
        self.power_from(id, self.tool_cells(id)?)
    }

    /// The same with the given cell types, for tools whose cells BN extends
    /// by `reloads_like`.
    pub(in crate::world) fn power_from(
        &self,
        id: u64,
        cells: &std::collections::BTreeSet<String>,
    ) -> Option<(u64, u32)> {
        if let Some(own) = self.tool_charges(id) {
            return Some((id, own));
        }
        // The cells inside go first, as BN has no other ones.
        if let Some(inner) = self.inner_power(id, cells, 1) {
            return Some(inner);
        }
        self.items
            .batches()
            .filter(|(_, b)| b.position.is_none() && cells.contains(self.item_id(b.kind)))
            .filter_map(|(cell, _)| {
                let level = self.battery(cell).map(|battery| battery.charges);
                Some((cell, level.or_else(|| self.fuel_level(cell))?))
            })
            .max_by_key(|&(cell, level)| (level, std::cmp::Reverse(cell)))
    }

    /// BN `bash_items` on an item on `at` that shatters: its liquid and its
    /// contents stay on the square. Taint stays when spill recovery is on.
    pub(in crate::world) fn shatter(&mut self, id: u64, at: Point) {
        self.open_vessel(id);
        let liquid = self
            .items
            .batch(id)
            .and_then(|(_, batch)| Some((batch.contents?, batch.born_at, batch.rot_delta)));
        let gone = self
            .map
            .at(at)
            .is_some_and(|c| has_flag(c, "DESTROY_ITEM") || has_flag(c, "SWIMMABLE"));
        self.spill(id, at);
        self.dismiss_item(id);
        if let Some((liquid, born_at, rot_delta)) = liquid.filter(|_| !gone) {
            // A liquid that cannot lie loose is gone with its vessel.
            if let Ok(packs) =
                self.place_loose_liquid(at, liquid.kind, liquid.charges, Some(born_at))
            {
                // BN moves the content itself, so it keeps what warmth and cold
                // did to its age.
                for id in packs.clone() {
                    if let Some(batch) = self.items.batches.get_mut(&id) {
                        batch.rot_delta = rot_delta;
                    }
                }
                self.spill_taint(packs, liquid.poison, liquid.marks);
            }
        }
    }

    /// Take charges that [`World::power`] has found.
    pub(in crate::world) fn drain(&mut self, holder: u64, charges: u32) -> bool {
        if self.running_cell(holder).is_some_and(|(_, n)| n >= charges) {
            self.drain_running(holder, charges);
            return true;
        }
        if self.tool_charges(holder).is_some_and(|n| n >= charges) {
            self.spend_tool_charges(holder, charges);
            return true;
        }
        self.draw_cell(holder, charges)
    }

    /// Character::has_fire and use_fire in one step. Only the first kind of
    /// source that is there counts, even if it is empty. False means that
    /// there was no fire, and nothing was spent.
    pub(in crate::world) fn take_fire(&mut self, charges: u32) -> bool {
        let carried = |flag: &str| -> Vec<u64> {
            let items = self.instances().filter(|it| it.position.is_none());
            items
                .filter(|it| {
                    self.item_definition(it.kind)
                        .is_some_and(|def| def.flags.contains(flag))
                })
                .map(|it| it.id)
                .collect()
        };
        if self.nearby_fire() || !carried("FIRE").is_empty() {
            return true;
        }
        let lighters = carried("FIRESTARTER");
        if !lighters.is_empty() {
            return lighters
                .into_iter()
                .any(|id| self.strike_light(id, charges));
        }
        let data = self.map.catalog();
        let implants = ["bio_tools", "bio_lighter", "bio_laser"];
        let cost = implants.into_iter().find_map(|id| {
            let joules = if id == "bio_tools" {
                self.bionic_active(id).then_some(5_000)?
            } else {
                let b = data.bionic(id).filter(|_| self.has_bionic(id))?;
                u64::from(b.activation_j)
            };
            let cost = joules * u64::from(charges);
            (self.bionic_power_j() >= cost).then_some(cost)
        });
        if let Some(cost) = cost {
            self.change_implant_power(-i64::try_from(cost).unwrap_or(i64::MAX));
        }
        cost.is_some()
    }

    /// `used_up_item` of a remedy, before the used item is taken away: into
    /// the pockets if weight and volume allow it, else on the ground. An
    /// unknown id leaves nothing.
    pub(in crate::world) fn leave_behind(&mut self, leaves: &Leavings, used: u64) -> Result<()> {
        let data = self.map.catalog();
        let Some(kind) = data.item_kind(&leaves.id) else {
            return Ok(());
        };
        let born_at = self.items.batch(used).map_or(0, |(_, b)| b.born_at);
        for _ in 0..leaves.quantity {
            let dangerous = self.dangerous_pickups;
            let fits = self.can_lift(kind, 1, dangerous) && self.can_store(kind, 1, dangerous);
            let position = (!fits && self.can_drop_at(self.player)).then_some(self.player);
            let new = self.insert_items(kind, 1, position)?;
            let def = self.item_definition(kind);
            if def.is_some_and(|d| d.count_by_charges) {
                let charges = u16::try_from(leaves.charges).unwrap_or(u16::MAX).max(1);
                self.set_conjured_count(new, charges);
            }
            self.items.isolate(new).born_at = born_at;
        }
        Ok(())
    }

    /// A tool without charges must work without the sun. The catalog knows no
    /// moves for the others.
    fn strike_light(&mut self, id: u64, charges: u32) -> bool {
        let kind = self.items.batch(id).expect("carried tool").1.kind;
        let def = self.item_definition(kind).expect("checked tool");
        if self
            .battery_cells(id)
            .map_or(true, |cells| cells.is_empty())
            && self.tool_capacity(id) == 0
        {
            // BN `Character::has_fire` asks `can_use`, also for a lens.
            if self.in_wave(gates::ITEMS_FIRESTARTING) {
                return self.fire_tool_ready(id);
            }
            return def.firestarter_moves.is_some();
        }
        self.power(id)
            .is_some_and(|(holder, level)| level >= charges && self.drain(holder, charges))
    }
}

/// The first slot of the actions of a liquid.
use crate::world::injuries::remedies::LIQUID_SLOT;

fn is_remedy(action: &UseAction) -> bool {
    matches!(action.rule, UseRule::Heal(_) | UseRule::Cauterize(_))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Wave;

    /// What: the number of actions that a save records. Why: a rule without a
    /// line in `LATE` changed that record, and the game refused every save with
    /// a tool that places a trap. How: count, so that each new rule is noticed.
    #[test]
    fn a_new_rule_does_not_change_the_record_of_older_saves() {
        let recorded = RULES.iter().filter(|rule| !LATE.contains(&rule.action));
        assert_eq!(recorded.count(), 61, "add the new action to `LATE`");
        for late in LATE {
            assert!(RULES.iter().any(|rule| rule.action == *late), "{late}");
        }
    }

    /// Changing a cooker's do_hallu setting affects only new campaigns.
    /// Compare the item rules of two one-tile worlds before and after the gate.
    #[test]
    fn cooker_visions_bind_the_actor_only_when_enabled() {
        let rules = |wave, enabled| {
            let data = crate::Catalog::from_json(&serde_json::json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"TOOL","id":"multi_cooker","name":"multi cooker","weight":"200 g","volume":"250 ml",
                 "use_action":{"type":"multicooker","do_hallu":enabled}}
            ]).to_string()).unwrap();
            let spec: crate::MapSpec =
                serde_json::from_value(serde_json::json!({"rows":["."],"fill_ter":"t_floor"}))
                    .unwrap();
            let mut world =
                World::new(spec.build(&data).unwrap(), crate::Point { x: 0, y: 0 }).unwrap();
            world.enable_wave(wave).unwrap();
            world
                .give_starting_item(data.item_kind("multi_cooker").unwrap())
                .unwrap();
            world.item_rules().unwrap()
        };
        let previous = Wave::of_release("0.284.0").unwrap();
        assert_eq!(rules(previous, false), rules(previous, true));
        assert_ne!(rules(Wave::CURRENT, false), rules(Wave::CURRENT, true));
    }

    /// A carried caster first entered item_rules in 0.257.0. The same
    /// one-tile world at 83a99619d5 and 3f37cda2b1 produced these hashes.
    #[test]
    fn a_caster_keeps_the_item_rules_of_both_releases() {
        use serde_json::json;
        let data = crate::Catalog::from_json(&json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"TOOL","id":"caster","name":"caster","weight":"200 g","volume":"250 ml",
             "initial_charges":10,"max_charges":10,"charges_per_use":5,
             "use_action":{"type":"cast_spell","spell_id":"potion_mana","no_fail":true,"need_wielding":true,"level":0}}
        ]).to_string()).unwrap();
        for (release, expected) in [
            ("0.256.0", 17_239_561_956_238_113_191_u64),
            ("0.257.0", 15_579_960_147_431_808_850_u64),
        ] {
            let spec: crate::MapSpec =
                serde_json::from_value(json!({"rows":["."],"fill_ter":"t_floor"})).unwrap();
            let mut w =
                World::new(spec.build(&data).unwrap(), crate::Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(Wave::of_release(release).unwrap()).unwrap();
            w.give_starting_item(data.item_kind("caster").unwrap())
                .unwrap();
            assert_eq!(w.item_rules().unwrap(), expected, "{release}");
            let mut old = serde_json::to_value(w.snapshot().unwrap()).unwrap();
            old["item_rules"] = expected.into();
            w.restore_snapshot(&serde_json::from_value(old).unwrap(), |_| unreachable!())
                .unwrap();
        }
    }

    /// A save names the rules that its work reads. A lens reads which weathers
    /// have a strong sun, so a change of that data changes the fingerprint.
    #[test]
    fn a_lens_binds_the_sunny_weathers() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let load = || crate::Catalog::load_for_mission(&root).unwrap();
        let record = |data: &crate::Catalog| {
            let spec: crate::MapSpec =
                serde_json::from_value(serde_json::json!({"rows": ["."], "fill_ter": "t_floor"}))
                    .unwrap();
            let at = crate::Point { x: 0, y: 0 };
            let mut w = World::new(spec.build(data).unwrap(), at).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            let mut hash = Fingerprint::new();
            let lens = data.item_kind("magnifying_glass").unwrap();
            w.record_uses(lens, &mut hash).unwrap();
            hash.finish()
        };
        let (data, mut cloudy) = (load(), load());
        cloudy.cloud_over("clear");
        assert_ne!(record(&data), record(&cloudy));
    }

    /// Two rules for one action would hide each other, and a rule of a wave
    /// that is not open could never be used.
    #[test]
    fn every_rule_is_unique_and_open() {
        for (i, rule) in RULES.iter().enumerate() {
            assert!(RULES[i + 1..].iter().all(|r| r.action != rule.action));
            assert!(Wave::CURRENT.reaches(rule.wave), "{}", rule.action);
            assert!(!rule.label.is_empty());
        }
    }

    /// `place_npc` item use action (e.g. Aftershock's `inactive_frankenstein`)
    /// spawns the named NPC template on an adjacent free square, consumes the
    /// item, advances the configured moves, and returns its summon message.
    #[test]
    fn place_npc_item_spawns_npc_consumes_item_and_advances_time() -> Result<()> {
        let records = serde_json::json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"faction","id":"no_faction","name":"Alone","likes_u":0,"respects_u":0,"known_by_u":true,"size":1,"power":100,"food_supply":0,"wealth":0,"relations":{}},
            {"type":"npc_class","id":"frankenstein","name":"Abomination","job_description":"Revived.","common":false},
            {"type":"npc","id":"frankenstein","name_suffix":"Cyborg Abomination","class":"frankenstein","attitude":1,"mission":0,"chat":"TALK_DONE","faction":"no_faction"},
            {"type":"TOOL","id":"inactive_frankenstein","name":"inactive frankenstein","weight":"68 kg","volume":"62 L",
             "use_action":{"type":"place_npc","npc_class_id":"frankenstein","summon_msg":"It's alive!","place_randomly":false,"moves":50}}
        ]);
        let data = crate::Catalog::from_json(&records.to_string())?;
        let spec: crate::MapSpec = serde_json::from_value(
            serde_json::json!({"rows":["...","...","..."],"fill_ter":"t_floor"}),
        )?;
        let mut w = World::new(spec.build(&data)?, crate::Point { x: 1, y: 1 })?;
        w.enable_wave(Wave::CURRENT)?;
        w.set_survivor(crate::Survivor::new(&data))?;
        let community = crate::community::CommunityCatalog::from_json(&records.to_string())?;
        w.enable_community(&community)?;
        let item = w.give_starting_item(data.item_kind("inactive_frankenstein").unwrap())?;
        assert!(w.place_npc_needs_square(item));
        assert!(w
            .item_uses()
            .iter()
            .any(|u| u.item == item && u.action.action == "place_npc" && u.denial.is_none()));
        let target = crate::Point { x: 2, y: 1 };
        let msg = w.place_npc_item(item, Some(target))?;
        assert_eq!(msg.as_deref(), Some("It's alive!"));
        assert!(w.instance(item).is_none());
        assert_eq!(w.elapsed_moves(), 50);
        assert!(w
            .npcs()
            .any(|n| n.template == "frankenstein" && n.position == target));
        Ok(())
    }
}
