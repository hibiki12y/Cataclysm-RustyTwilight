//! BN hallucination NPCs (`NC_HALLU`, `src/game.cpp:7813-7831`,
//! `src/npcmove.cpp:2351,3761,4099`) and NPC hallucination speech lines
//! (`src/player_hardcoded_effects.cpp:264-286`).
//!
//! A hallucination NPC never drops items, never deals real harm, and vanishes
//! quietly on interaction, strike, or when the survivor's `hallu` ends. Its
//! permanent NPC slot is kept dead (`hp = 0`) so existing IDs never shift.

use super::features::{Feature, Turn};
use super::{Duty, Features, Npc, World, MAX_NPCS};
use crate::{
    random::Random,
    world::{
        gates,
        news::{HalluNews, WorldNews},
        Needs,
    },
    Point, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const SECOND: u64 = MOVES_PER_TURN as u64;
/// Synthetic template id identifying a hallucination NPC in saves.
pub(super) const HALLU_NPC_TEMPLATE: &str = "hallu_npc";
/// BN `NC_HALLU` class id (`data/json/npcs/classes.json:445`).
pub(super) const HALLU_CLASS: &str = "NC_HALLU";
/// Default NPC intelligence used when estimating BN speech volume.
const DEFAULT_NPC_INT: i32 = 8;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Hallu {
    pub born_at: u64,
}

pub(super) const HALLU: Feature = Feature {
    name: "hallu",
    wave: gates::COMBAT_HALLUCINATIONS,
    check: Some(|case| {
        let Some(state) = &case.npc.features.hallu else {
            return Ok(());
        };
        ensure!(
            case.npc.template == HALLU_NPC_TEMPLATE
                && case.npc.alive()
                && state.born_at <= case.world.elapsed_moves,
            "invalid hallucination resident"
        );
        Ok(())
    }),
    pass: |w, id, since| w.hallu_pass(id, since),
    act: |w, actor| w.hallu_npc_act(actor.id),
    ..Feature::NONE
};

impl World<'_> {
    /// Whether resident `id` is a hallucination NPC.
    pub fn is_hallu_npc(&self, id: u32) -> bool {
        self.npc(id).is_some_and(|n| n.features.hallu.is_some())
    }

    /// Whether resident `id` uses the hallucination NPC template (live or vanished).
    pub(in crate::world) fn is_hallu_npc_id(&self, id: u32) -> bool {
        self.npc(id)
            .is_some_and(|n| n.template == HALLU_NPC_TEMPLATE)
    }

    /// Spawn a BN `NC_HALLU` hallucination NPC on `at`. Returns its NPC id.
    pub fn spawn_hallucination_npc(&mut self, at: Point) -> Result<u32> {
        ensure!(
            self.in_wave(gates::COMBAT_HALLUCINATIONS),
            "hallucination NPCs require a newer rule wave"
        );
        let zone = self.active_zone().to_owned();
        let c = self.community.as_ref().context("community disabled")?;
        ensure!(
            c.state.npcs.len() < MAX_NPCS && self.spawn_square_free(&zone, at),
            "blocked hallucination NPC position"
        );
        let class = c
            .data
            .classes()
            .get(HALLU_CLASS)
            .context("unknown NC_HALLU class")?;
        let faction = c.data.factions().keys().next().cloned().unwrap_or_default();
        let id = c.state.npcs.len() as u32 + 1;
        let mut rolls = Random(self.combat.0 ^ 0x6861_6c6c_755f_6e70 ^ u64::from(id));
        let [low, high] = class.strength.map(i32::from);
        let strength = (8 + low + rolls.below((high - low + 1) as u64) as i32).clamp(1, 40) as u16;
        let name = class.name.clone();
        let npc = Npc {
            #[cfg(feature = "lua")]
            rpg: None,
            id,
            template: HALLU_NPC_TEMPLATE.to_owned(),
            name,
            zone,
            faction,
            position: at,
            hp: 60 + 3 * strength,
            strength,
            webbed: 0,
            web_walker: false,
            hostile: false,
            field_role: None,
            duty: Duty::Guard,
            needs: Needs::new(rolls.next()),
            quest: None,
            other_quests: Vec::new(),
            native_contact: None,
            completed: BTreeSet::new(),
            credit: 0,
            debt: 0,
            gear: None,
            stock: BTreeMap::new(),
            stocked_items: Vec::new(),
            kills: 0,
            food_kcal: 0,
            water: 0,
            moves: 0,
            features: Features {
                hallu: Some(Hallu {
                    born_at: self.elapsed_moves,
                }),
                ..Features::default()
            },
            script_values: BTreeMap::new(),
        };
        self.community
            .as_mut()
            .expect("enabled")
            .state
            .npcs
            .push(npc);
        Ok(id)
    }

    /// Vanish a hallucination NPC cleanly: zero corpse, zero loot, zero kill
    /// credit or reputation penalty. Returns `true` if it was a live hallu NPC.
    pub(in crate::world) fn vanish_hallu_npc(&mut self, id: u32) -> bool {
        let Some(npc) = self.npc(id) else {
            return false;
        };
        if !npc.alive() || npc.features.hallu.is_none() {
            return false;
        }
        let npc = self.npc_mut(id);
        npc.hp = 0;
        npc.hostile = false;
        npc.moves = 0;
        npc.features = Features::default();
        true
    }

    fn hallu_npc_act(&mut self, id: u32) -> Option<Turn> {
        if !self.is_hallu_npc(id) {
            return None;
        }
        self.npc_mut(id).moves = 0;
        Some(Turn::Done)
    }

    /// BN `npcmove.cpp:2351` expiry + `player_hardcoded_effects.cpp:264-286`
    /// NPC hallucination speech during comeup (`0.8 * total < rem < 0.9 * total`).
    fn hallu_pass(&mut self, id: u32, since: u64) {
        if !self.in_wave(gates::COMBAT_HALLUCINATIONS) {
            return;
        }
        let Some(npc) = self.npc(id).filter(|n| n.alive()) else {
            return;
        };
        if npc.features.hallu.is_some() {
            let at = npc.position;
            let same_zone = npc.zone == self.active_zone();
            if !self.native_modifier_active("hallu") && same_zone && self.can_see(at) {
                self.vanish_hallu_npc(id);
            }
            return;
        }
        let Some((at, strength, zone, start, total)) = npc
            .features
            .profile
            .as_deref()
            .and_then(|p| p.afflictions.iter().find(|a| a.id == "hallu"))
            .map(|a| {
                (
                    npc.position,
                    npc.strength,
                    npc.zone.clone(),
                    a.start / SECOND,
                    u64::from(a.seconds),
                )
            })
        else {
            return;
        };
        if zone != self.active_zone() || total == 0 {
            return;
        }
        let peak = total * 8 / 10;
        let comeup = total * 9 / 10;
        let end = start.saturating_add(total);
        for second in since / SECOND + 1..=self.elapsed_moves / SECOND {
            let Some(rem) = end.checked_sub(second) else {
                break;
            };
            if rem <= peak || rem >= comeup {
                continue;
            }
            let mut rng = Random(
                Random(self.combat.0 ^ 0x6e70_635f_6861_6c6c).next()
                    ^ (u64::from(id) << 32)
                    ^ second,
            );
            if rng.below(1200) != 0 {
                continue;
            }
            let pick = rng.below(4) as u8;
            let loudness = (60 + i32::from(strength) - DEFAULT_NPC_INT).clamp(30, 90) as u8;
            self.noise(at, loudness, second * SECOND);
            let dist =
                at.x.abs_diff(self.player.x)
                    .max(at.y.abs_diff(self.player.y));
            if self.can_see(at) || dist <= u16::from(loudness) {
                self.tell_news_at(second * SECOND, WorldNews::Hallu(HalluNews::NpcSay(pick)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        world::community::body::{Affliction, Profile},
        Calendar, Catalog, MapSpec, Survivor, Wave,
    };
    use serde_json::json;
    use std::path::Path;

    /// What: a resident carrying BN's `hallu` affliction emits `HalluNews::NpcSay`
    /// during the comeup window (`0.8 * total < rem < 0.9 * total`). Why: matches
    /// BN `player_hardcoded_effects.cpp:264-286`. How: seed a resident profile
    /// with a 3600s `hallu` affliction starting at 0, advance across seeds to
    /// 720s, and assert `HalluNews::NpcSay` fires.
    #[test]
    fn resident_hallu_speech_fires_during_comeup() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": ["....."], "fill_ter": "t_floor"})).unwrap();
        let tpl = data
            .community_catalog()
            .unwrap()
            .templates()
            .keys()
            .next()
            .unwrap()
            .clone();
        let mut spoke = false;
        for seed in 1..=32 {
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.seed_combat(seed);
            let cal = Calendar::default();
            w.enable_senses(cal).unwrap();
            w.enable_environment(cal, seed).unwrap();
            w.enable_community(data.community_catalog().unwrap())
                .unwrap();
            let id = w.spawn_npc(&tpl, Point { x: 2, y: 0 }).unwrap();
            w.npc_mut(id).features.profile = Some(Box::new(Profile {
                afflictions: vec![Affliction {
                    id: "hallu".to_owned(),
                    part: "num_bp".to_owned(),
                    start: 0,
                    seconds: 3600,
                    intensity: 1,
                    permanent: false,
                }],
                ..Profile::default()
            }));
            w.advance_time(720 * 100).unwrap();
            if w.take_news()
                .into_iter()
                .any(|n| matches!(n, WorldNews::Hallu(HalluNews::NpcSay(_))))
            {
                spoke = true;
                break;
            }
        }
        assert!(spoke, "expected resident hallu speech line during comeup");
    }

    /// What: hallucination NPCs never enter webs, take boomer bile, gain
    /// moves, witness thefts, or inherit dead faction members' goods.
    #[test]
    fn hallu_npc_ignores_webs_bile_moves_and_ownership() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": ["....."], "fill_ter": "t_floor"})).unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.seed_combat(7);
        let cal = Calendar::default();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_combat().unwrap();
        w.enable_senses(cal).unwrap();
        w.enable_environment(cal, 7).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_community(data.community_catalog().unwrap())
            .unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_resident_webs().unwrap();
        assert!(w.ownership_enabled());

        let h = w.spawn_hallucination_npc(Point { x: 2, y: 0 }).unwrap();
        let faction = w.npc(h).unwrap().faction.clone();
        w.place_field(Point { x: 2, y: 0 }, "fd_web", 3).unwrap();
        w.enter_resident_web(h);
        w.soil_resident(h, crate::CombatCondition::Blinded);
        w.npc_mut(h).moves = 50;
        w.advance_npc_turn();
        let hallu = w.npc(h).unwrap();
        assert_eq!(hallu.webbed, 0);
        assert!(hallu.features.bile.is_none());
        assert_eq!(hallu.moves, 0);

        // `hallu_npc` must not witness theft or inherit goods from a dead ally.
        assert!(!w.witness_theft(&faction));
        let apple = data.item_kind("apple").unwrap();
        let item_id = w.give_starting_item(apple).unwrap();
        let victim = w
            .spawn_npc("survivor_camper", Point { x: 3, y: 0 })
            .unwrap();
        w.npc_mut(victim).faction = faction.clone();
        w.bequeath(victim, &[item_id]);
        assert!(w.item_owner(item_id).is_none());
    }

    /// What: a game opens again after the survivor met somebody whom they only
    /// imagined, and nobody can talk to them. Why: such a person has no
    /// template, and both the replay of the jobs and the first line of a talk
    /// looked for one and stopped the program. How: save with the person in
    /// view and again after they are gone.
    #[test]
    fn an_imagined_person_has_no_story() {
        let (data, _) = crate::catalog::checkout::checkout();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": ["....."], "fill_ter": "t_floor"})).unwrap();
        let mut fresh = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        fresh.enable_wave(Wave::CURRENT).unwrap();
        fresh.set_survivor(Survivor::new(data)).unwrap();
        fresh
            .enable_community(data.community_catalog().unwrap())
            .unwrap();
        fresh.enable_mission_events(None).unwrap();
        let mut w = fresh.clone();
        let id = w.spawn_hallucination_npc(Point { x: 1, y: 0 }).unwrap();
        assert!(w.talk_npc(id).is_err());
        for alive in [true, false] {
            if !alive {
                assert!(w.vanish_hallu_npc(id));
            }
            let saved = w.snapshot().unwrap();
            let mut back = fresh.clone();
            back.restore_snapshot(&saved, |_| unreachable!()).unwrap();
            assert_eq!(back.npc(id).unwrap().alive(), alive);
        }
    }
}
