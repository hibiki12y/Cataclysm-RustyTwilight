//! Things that happen to the survivor on their own and need one line for the
//! player: an achievement, a phase of a trip, a slimespring. The client takes
//! them after each recorded action, so none of them is part of a save.

use super::World;
use crate::{BodyPart, Definition, FieldKind, Item};

/// Lines that nobody takes, as in a test of the rules, stop here.
const MOST: usize = 128;

/// One thing to tell the player.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorldNews {
    /// The id of an achievement that was just completed.
    Achievement(String),
    /// A dose granted a mutation. A predecessor may be an innate trait.
    Mutation {
        id: String,
        previous: Option<(String, bool)>,
    },
    /// A phase of BN's `eff_fun_hallu`.
    Hallu(HalluNews),
    /// A hallucination struck and did no harm (the id of its species).
    PhantomHit(String),
    /// A hit split a slimespring off.
    SlimeTorn,
    /// The survivor split a slimespring off on purpose.
    SlimeBorn,
    /// There was no room for one.
    SlimeHemmed,
    /// The survivor flung quills.
    Barbs,
    /// Ground that BN never saved, of a terrain that CRT cannot draw (its BN id).
    OpenGround(String),
    /// A shot left more than its damage on the survivor.
    Shot(ShotEffect),
    /// BN `parrot` while it shrieks.
    Wail,
    /// A field touched the survivor or a resident that they see.
    Field(FieldNews),
    /// Hypothermia or frostbite dealt HP damage to a body part.
    ColdHarm { part: BodyPart, frostbite: bool },
    /// Initial water fish-grade observation when casting a fishing rod.
    FishingGrade(u8),
    /// BN `npc::stow_weapon`: somebody in sight put this open vessel away.
    PutAway { who: String, item: Item },
    /// A thrown vessel broke where it landed, in sight: glass shatters and a
    /// full balloon bursts.
    Broke { item: Item, burst: bool },
    /// More than the survivor can carry well, since this pickup.
    Overburdened,
    /// BN `drop_invalid_inventory`: the pack did not close over new goods.
    Tumbled,
    /// A step with too much weight, without breath or with a bad back.
    Strained,
    /// The survivor was knocked to the floor.
    Downed,
    /// Somebody lost their balance while being hit on skates or an unstable seat.
    LostBalance { who: Option<String> },
    /// A friend stood where the survivor wanted to go.
    Friend(FriendNews),
    /// What happened to the furniture in the hands of the survivor.
    Furniture(FurnitureNews),
    /// The survivor let go because they mounted, or left the floor.
    HandsOff,
    /// The held furniture is not there any more, or out of reach.
    HeldGone,
}

/// One line of BN `grab`, `game::grabbed_furn_move` or `map::move_furn`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FurnitureNews {
    /// The id of the piece.
    pub furniture: String,
    pub how: FurnitureMove,
}

impl FurnitureNews {
    pub(in crate::world) fn new(def: &Definition, how: FurnitureMove) -> Self {
        Self {
            furniture: def.id.clone(),
            how,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FurnitureMove {
    Grabbed,
    /// The survivor is weaker than the piece asks for.
    GrabbedHeavy,
    Released,
    Shifted,
    Collided,
    Strained,
    StuffInTheWay,
    Heavy,
    Failed,
    TooHeavy,
    Slow,
    RatherSlow,
    /// The contents of an open piece stay on the old square.
    Spilled,
    /// It was moved out of reach.
    LetGo,
    /// It left a square where the survivor cannot follow, and stands on the
    /// terrain with this id.
    SlidPast(String),
    Destroyed,
}

/// How BN `game::place_player` moves a friend.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FriendNews {
    /// The id of its species.
    pub id: String,
    /// The name that somebody gave it.
    pub name: Option<String>,
    pub how: FriendMove,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FriendMove {
    Displaced,
    Stuck,
    /// The same two for a rider.
    Pushed,
    Hemmed,
}

/// One line of BN `map::player_in_field` or `map::creature_in_field`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FieldNews {
    pub line: FieldLine,
    /// The name of the resident, or nothing for the survivor.
    pub who: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FieldLine {
    Sap,
    Soda,
    Syrup,
    Glue,
    StickyFuel,
    Sludge,
    Oil,
    CookingOil,
    Lubricant,
    SoapyWater,
    Static,
    Pollen,
    Torched,
    FlameProof,
    Teleported,
    Stung,
    IncendiaryBurn,
    IncendiaryMelt,
    GasSick,
}

impl FieldLine {
    pub(in crate::world) fn sticks(kind: FieldKind) -> Option<Self> {
        match kind {
            FieldKind::Sap => Some(Self::Sap),
            FieldKind::Soda => Some(Self::Soda),
            FieldKind::Syrup => Some(Self::Syrup),
            FieldKind::Glue => Some(Self::Glue),
            FieldKind::StickyFuel => Some(Self::StickyFuel),
            _ => None,
        }
    }

    pub(in crate::world) fn slips(kind: FieldKind) -> Option<Self> {
        match kind {
            FieldKind::Oil => Some(Self::Oil),
            FieldKind::CookingOil => Some(Self::CookingOil),
            FieldKind::IndustrialLubricant => Some(Self::Lubricant),
            FieldKind::SoapyWater => Some(Self::SoapyWater),
            _ => None,
        }
    }
}

/// The lines of BN `Creature::deal_projectile_attack`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShotEffect {
    Tangled,
    Paralyzing,
    Envenomed,
    Venom,
    Stunned,
}

/// The lines of BN's `eff_fun_hallu`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HalluNews {
    Strange,
    Dreamlike,
    Nostalgic,
    Breathing,
    Wrong,
    Fractals,
    Boring,
    Normal,
    /// The upset stomach on the way up.
    Sick,
    /// One of BN's four NPC hallucination speech lines (`0..4`).
    NpcSay(u8),
}

impl World<'_> {
    pub(in crate::world) fn drop_news(&mut self, news: &WorldNews) {
        self.news.retain(|(_, line)| line != news);
    }

    pub(in crate::world) fn tell_news(&mut self, news: WorldNews) {
        self.tell_news_at(self.elapsed_moves, news);
    }

    /// Some rules process several turns together after the clock has advanced.
    pub(in crate::world) fn tell_news_at(&mut self, at: u64, news: WorldNews) {
        if self.news.len() < MOST {
            self.news.push((at, news));
        }
    }

    /// Whether this line already waits for the client.
    pub(in crate::world) fn has_news(&self, news: &WorldNews) -> bool {
        self.news.iter().any(|(_, line)| line == news)
    }

    /// Hand over only what happened to the held furniture, oldest first.
    pub fn take_furniture_news(&mut self) -> Vec<FurnitureNews> {
        let mut furniture = Vec::new();
        self.news.retain(|(_, news)| match news {
            WorldNews::Furniture(news) => {
                furniture.push(news.clone());
                false
            }
            _ => true,
        });
        furniture
    }

    /// Hand over what happened since the last call, oldest first.
    pub fn take_news(&mut self) -> Vec<WorldNews> {
        self.take_timed_news()
            .into_iter()
            .map(|(_, line)| line)
            .collect()
    }

    /// As in [`Self::take_news`], with the elapsed moves at the time of each event.
    pub fn take_timed_news(&mut self) -> Vec<(u64, WorldNews)> {
        let news = std::mem::take(&mut self.news);
        for (_, line) in &news {
            if let WorldNews::OpenGround(id) = line {
                self.told_open_ground(id);
            }
        }
        news
    }
}
