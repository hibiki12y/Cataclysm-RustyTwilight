//! What the pictures of the survivor and the residents show, by BN
//! `Character::get_overlay_ids`.
use std::collections::BTreeSet;

use crt_core::{Catalog, CombatCondition, Posture};

use super::{
    scene::{Figure, Id, Ids},
    sight::Seen,
};

/// Effects that some tileset of BN draws over a person. The others stay out:
/// a picture cannot tell of them.
const DRAWN: [&str; 52] = [
    "asthma",
    "attention",
    "badpoison",
    "bleed",
    "blisters",
    "boomered",
    "bouldering",
    "cold",
    "common_cold",
    "dazed",
    "deaf",
    "docile",
    "downed",
    "drunk",
    "earphones",
    "evil",
    "fetid_goop",
    "flu",
    "foodpoison",
    "frostbite",
    "fungus",
    "glare",
    "glowing",
    "grabbed",
    "happy",
    "high",
    "hot",
    "laserlocked",
    "milked",
    "morale_wet",
    "nausea",
    "onfire",
    "pacified",
    "paralyzepoison",
    "pet",
    "playing_instrument",
    "poison",
    "sad",
    "shrieking",
    "sleep",
    "slimed",
    "snow_glare",
    "spores",
    "stunned",
    "tapeworm",
    "teargas",
    "teleglow",
    "visuals",
    "webbed",
    "weed_high",
    "winded",
    "zapped",
];

/// For a resident whose belongings nobody wrote down.
const PLAIN_CLOTHES: [&str; 2] = ["pants", "tshirt"];

fn drawn(id: &str) -> Option<&str> {
    // BN `effect_type::looks_like` of the moods in talks.
    let id = id.strip_suffix("_emote").unwrap_or(id);
    DRAWN.contains(&id).then_some(id)
}

/// A combat condition by the name of its effect in BN.
fn condition(kind: CombatCondition) -> Option<&'static str> {
    use CombatCondition::*;
    Some(match kind {
        Downed => "downed",
        Dazed => "dazed",
        Poisoned => "poison",
        BadlyPoisoned => "badpoison",
        Blinded => "boomered",
        Glowing => "glowing",
        Weakened | Unsteady | Sapped => return None,
    })
}

/// Effects by name and then mutations and implants from the skin outwards.
fn overlays<'a>(
    data: &Catalog,
    effects: BTreeSet<&str>,
    body: impl Iterator<Item = (&'a str, bool)>,
    ids: &mut Ids,
) -> Vec<Id> {
    let mut body: Vec<_> = body
        .map(|(id, active)| {
            if active {
                format!("active_{id}")
            } else {
                id.to_owned()
            }
        })
        .collect();
    body.sort_by_key(|id| data.overlay_order(id));
    let effects = effects.into_iter().map(|id| format!("effect_{id}"));
    let body = body.into_iter().map(|id| format!("mutation_{id}"));
    effects.chain(body).map(|id| ids.id(&id)).collect()
}

impl Seen<'_, '_> {
    pub(super) fn own_figure(&self, ids: &mut Ids) -> Figure<Id> {
        let world = self.world();
        let conditions = world.combat_conditions();
        let modifiers: Vec<_> = world.native_modifiers().map(|e| e.id).collect();
        let bleeds = world
            .injuries()
            .is_some_and(|inj| inj.parts().any(|(_, part)| part.bleeding > 0));
        let effects = conditions
            .keys()
            .filter_map(|&kind| condition(kind))
            .chain(modifiers.into_iter().filter_map(drawn))
            .chain(bleeds.then_some("bleed"))
            .chain(world.grabbed().then_some("grabbed"))
            .collect();
        let traits = world.training().into_iter().flat_map(|t| t.traits());
        let grown = world.mutations().map(|m| m.id.as_str());
        let grown: BTreeSet<_> = traits.chain(grown).collect();
        let implants = world
            .installed_bionics()
            .filter(|(b, _)| world.bionic_sprite_visible(&b.id))
            .map(|(b, _)| b.id.as_str());
        let body = grown
            .into_iter()
            .map(|id| (id, world.mutation_powered(id)))
            .chain(implants.map(|id| (id, world.bionic_active(id))));
        Figure {
            female: self
                .mission()
                .character()
                .is_some_and(|profile| profile.female),
            overlays: overlays(world.map().catalog(), effects, body, ids),
            worn: world
                .worn_armor_ids()
                .filter(|&id| !super::layers::sort::hidden(world, id))
                .filter_map(|id| world.instance(id))
                .map(|it| ids.id(world.item_id(it.kind)))
                .collect(),
            wielded: world.weapon().map(|item| ids.id(world.item_id(item))),
            pace: match world.posture() {
                Posture::Crouching => Some("crouch"),
                Posture::Prone => Some("prone"),
                Posture::Standing => world.is_running().then_some("run"),
            },
        }
    }

    /// The looks of a resident who is in sight.
    pub(super) fn resident_figure(&self, id: u32, ids: &mut Ids) -> Figure<Id> {
        let world = self.world();
        let Some(npc) = world.npc(id) else {
            return Figure {
                female: false,
                overlays: Vec::new(),
                worn: Vec::new(),
                wielded: None,
                pace: None,
            };
        };
        let effects = world.resident_effects(id);
        let mut effects: BTreeSet<_> = effects.iter().filter_map(|e| drawn(e.id)).collect();
        if npc.webbed > 0 {
            effects.insert("webbed");
        }
        let profile = npc.profile().into_iter();
        let implants = profile
            .clone()
            .flat_map(|p| p.implants.iter().map(|b| (b.id.as_str(), b.powered)));
        let data = world.map().catalog();
        // A trait that nobody can see from outside is not for the player. The
        // color of the hair has no picture of its own.
        let shows = |id: &str| {
            data.overlay_order(id) != crt_core::Catalog::TOP_OVERLAY
                || data.mutation(id).is_some_and(|m| {
                    m.traits.values.visibility > 0 || m.types.contains("hair_color")
                })
        };
        let born = world.resident_traits(npc);
        let body = profile
            .flat_map(|p| p.mutations.iter())
            .filter(|(_, m)| m.current)
            .map(|(id, m)| (id.as_str(), m.active))
            .chain(implants)
            .chain(born.iter().map(|id| (id.as_str(), false)))
            .filter(|(id, _)| shows(id));
        let overlays = overlays(data, effects, body, ids);
        let mut owned = |id| Some(ids.id(world.item_id(world.cargo_item(id)?.kind)));
        let (worn, wielded) = match &npc.gear {
            Some(gear) => (
                gear.worn.iter().filter_map(|&id| owned(id)).collect(),
                gear.weapon.and_then(owned),
            ),
            None => (PLAIN_CLOTHES.iter().map(|id| ids.id(id)).collect(), None),
        };
        Figure {
            female: !world.resident_is_man(npc),
            overlays,
            worn,
            wielded,
            pace: None,
        }
    }
}
