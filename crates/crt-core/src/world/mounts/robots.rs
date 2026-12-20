//! BN robots change sides through monexamine. A runtime allegiance keeps
//! the BN `friendly` value and `pet` effect beside the fingerprinted
//! native record, so a later rule can also take friendship away again.
use super::{Fingerprint, Monster, World};
use crate::{Direction, MonsterAttitude, Outcome, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// The flags that select a monexamine branch before mfriend_menu.
pub(in crate::world) const ROBOT_FLAGS: [&str; 3] = ["RIDEABLE_MECH", "CARD_OVERRIDE", "PAY_BOT"];
const MILITARY_CARD: &str = "id_military";
const INDUSTRIAL_CARD: &str = "id_industrial";

/// Replaces the imported BN friendliness and `pet` effect. Stored only
/// while it differs from the native record.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Allegiance {
    pub(in crate::world) friendly: bool,
    /// The accumulated seconds of the permanent BN `pet` effect. The
    /// effect never decays, so this total only grows while it exists.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) pet: Option<u64>,
}

/// monexamine::mech_hack. The card is consumed only when it is swiped.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct RobotCard {
    /// `id_military` for MILITARY_MECH, otherwise `id_industrial`.
    pub card: &'static str,
    /// The copy a swipe consumes: the wielded card first, then the
    /// carried card with the lowest physical id. None without a card.
    pub item: Option<u64>,
    /// A RIDEABLE_MECH waits for a pilot. Other robots follow the survivor.
    pub mech: bool,
}

impl Monster<'_> {
    fn native_allegiance(&self) -> Allegiance {
        self.native
            .as_ref()
            .map_or(Allegiance::default(), |n| Allegiance {
                friendly: n.mood.friendly,
                pet: n
                    .evolution
                    .is_some_and(|e| e.effect_pet)
                    .then(|| u64::from(n.pet_duration.unwrap_or(1))),
            })
    }

    pub(in crate::world) fn allegiance(&self) -> Allegiance {
        self.timers
            .allegiance
            .unwrap_or_else(|| self.native_allegiance())
    }

    /// BN `friendly != 0` for an imported creature, including later changes.
    pub fn bn_friendly(&self) -> bool {
        self.allegiance().friendly
    }

    /// Whether the creature currently has the BN `pet` effect.
    pub fn bn_pet_effect(&self) -> bool {
        self.allegiance().pet.is_some()
    }

    /// The accumulated duration of the BN `pet` effect in seconds.
    pub fn pet_effect_seconds(&self) -> Option<u64> {
        self.allegiance().pet
    }

    /// Keep the actor's timers empty when the native record already agrees.
    pub(in crate::world) fn set_allegiance(&mut self, state: Allegiance) {
        self.timers.allegiance = (state != self.native_allegiance()).then_some(state);
    }

    fn robot_controls(&self) -> bool {
        self.definition
            .is_some_and(|d| ROBOT_FLAGS.iter().any(|f| d.flags.contains(*f)))
    }
}

impl World<'_> {
    /// Keep the original v0.199.0 robot behavior for old missions, even
    /// after saving them in a newer format.
    pub fn enable_native_robot_controls(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.native_companion_actions_enabled()
                && !self.native_robot_controls_enabled(),
            "robot controls require a new native campaign with companion actions"
        );
        let mut hash = Fingerprint::new();
        let data = self.map.catalog();
        let flags = ROBOT_FLAGS
            .into_iter()
            .chain(["MILITARY_MECH", "INTERIOR_AMMO"]);
        for d in data.monster_definitions() {
            let marked: Vec<_> = flags.clone().filter(|f| d.flags.contains(*f)).collect();
            if marked.is_empty() && d.revert_to_itype.is_none() {
                continue;
            }
            let revert = d
                .revert_to_itype
                .as_deref()
                .map(|id| (id, data.item_definition(id).map(|it| &it.kind)));
            hash.record(&(&d.id, marked, revert, &d.starting_ammo))?;
        }
        for id in [MILITARY_CARD, INDUSTRIAL_CARD, "cash_card"] {
            hash.record(&(
                id,
                data.item_definition(id)
                    .map(|it| (&it.kind, it.count_by_charges, it.tool_capacity)),
            ))?;
        }
        self.mounts.as_mut().expect("mount rules").robot_controls = Some(hash.finish());
        Ok(())
    }

    pub fn native_robot_controls_enabled(&self) -> bool {
        self.mounts.is_some_and(|s| s.robot_controls.is_some())
    }

    /// BN examines an adjacent monster even while the survivor rides.
    fn robot_target(&self, dir: Direction) -> Option<usize> {
        if !self.native_robot_controls_enabled()
            || self.hp == 0
            || self.animal_work.is_some()
            || self.pet_stash_activity().is_some()
        {
            return None;
        }
        let at = self.player.neighbor(dir)?;
        self.map.step_cost(self.player, at, self.distance)?;
        self.can_see(at).then_some(())?;
        let index = self.zombies.iter().position(|m| m.position == at)?;
        let m = &self.zombies[index];
        (m.summon.is_none() && m.robot_controls()).then_some(index)
    }

    fn security_card(&self, id: &str) -> Option<u64> {
        let wielded = self.weapon_instance();
        self.instances()
            .filter(|it| {
                it.position.is_none()
                    && self.conjuration(it.id).is_none()
                    && self.item_id(it.kind) == id
            })
            .min_by_key(|it| (Some(it.id) != wielded, it.id))
            .map(|it| it.id)
    }

    /// game::examine offers the card only to a robot without the `pet`
    /// effect that is not hostile. BN says nothing for a hostile one.
    pub fn robot_card(&self, dir: Direction) -> Option<RobotCard> {
        let m = &self.zombies[self.robot_target(dir)?];
        let def = m.definition?;
        if !["RIDEABLE_MECH", "CARD_OVERRIDE"]
            .iter()
            .any(|f| def.flags.contains(*f))
            || m.bn_pet_effect()
            || m.attitude(self.player) == MonsterAttitude::Attack
        {
            return None;
        }
        let card = if def.flags.contains("MILITARY_MECH") {
            MILITARY_CARD
        } else {
            INDUSTRIAL_CARD
        };
        Some(RobotCard {
            card,
            item: self.security_card(card),
            mech: def.flags.contains("RIDEABLE_MECH"),
        })
    }

    /// The robot becomes a permanent pet. The faction, anger and any
    /// battery stay unchanged, and a mech still waits for its pilot.
    pub fn swipe_robot_card(&mut self, dir: Direction) -> Result<RobotCard> {
        let card = self.robot_card(dir).context("no robot to activate")?;
        let item = card
            .item
            .with_context(|| format!("{} required", card.card))?;
        let index = self.robot_target(dir).context("missing robot")?;
        let load = self.load();
        let elapsed = self.elapsed_cost(MOVES_PER_TURN);
        self.zombies[index].set_allegiance(Allegiance {
            friendly: true,
            pet: Some(1),
        });
        self.consume_trap_tool(item);
        self.clear_action_feedback();
        self.reset_aim();
        self.advance_clock(Outcome::Waited, MOVES_PER_TURN, elapsed, load);
        Ok(card)
    }

    pub(in crate::world) fn validate_allegiance(&self, m: &Monster<'_>) -> Result<()> {
        if let Some(state) = m.timers.allegiance {
            ensure!(
                self.native_robot_controls_enabled()
                    && self.elapsed_moves > 0
                    && m.summon.is_none()
                    && m.robot_controls()
                    && state != m.native_allegiance()
                    && state.friendly == state.pet.is_some()
                    && state
                        .pet
                        .map_or(true, |s| (1..=u64::from(u32::MAX)).contains(&s)),
                "invalid robot allegiance"
            );
        }
        Ok(())
    }
}
