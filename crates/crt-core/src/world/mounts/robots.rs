//! BN robots change sides through monexamine. A runtime allegiance keeps
//! the BN `friendly` value and `pet` effect beside the fingerprinted
//! native record, so a later rule can also take friendship away again.
use super::{Fingerprint, Monster, World};
use crate::{Direction, MonsterAttitude, Outcome, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
mod ammo;
mod shutdown;
pub use ammo::{RobotAmmo, RobotAmmoChange, RobotAmmoSlot, RobotReload};
pub use shutdown::RobotShutdown;

/// The flags that select a monexamine branch before mfriend_menu.
pub(in crate::world) const ROBOT_FLAGS: [&str; 3] = ["RIDEABLE_MECH", "CARD_OVERRIDE", "PAY_BOT"];
const MILITARY_CARD: &str = "id_military";
const INDUSTRIAL_CARD: &str = "id_industrial";
const CASH_CARD: &str = "cash_card";
/// monexamine::pay_bot sells one minute for ten cash-card charges (cents).
const CENTS_PER_MINUTE: u64 = 10;
const MINUTE_MOVES: u64 = 60 * MOVES_PER_TURN as u64;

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
    /// When the BN `paid` effect runs out, in elapsed moves. It counts down
    /// in world time, and the bot notices on its first turn after it.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) paid_until: Option<u64>,
}

/// BN's PAID_BOT special keeps its own clock. Only a running cooldown or a
/// disabled attack is saved.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct PaidBotClock {
    pub(in crate::world) cooldown: u32,
    pub(in crate::world) enabled: bool,
}

/// monexamine::pay_bot. A preview has `minutes == 0`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BotPayment {
    /// The cash-card charges (cents) the survivor carries in total.
    pub cents: u64,
    /// floor(cents / 10), the most minutes one payment can buy.
    pub max_minutes: u64,
    /// The accumulated BN `pet` effect. BN shows it as the friendship
    /// length although it never counts down.
    pub pet_seconds: Option<u64>,
    /// The paid time that is left, rounded up to whole seconds.
    pub paid_seconds: Option<u64>,
    /// The minutes the payment bought.
    pub minutes: u64,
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
        if self.starting_pet {
            return Allegiance {
                friendly: true,
                pet: Some(1),
                paid_until: None,
            };
        }
        if self.mapgen_friendly {
            return Allegiance {
                friendly: true,
                pet: None,
                paid_until: None,
            };
        }
        if let Some(origin) = self.offspring {
            return Allegiance {
                friendly: origin.friendly(),
                pet: origin.pet().then_some(1),
                ..Default::default()
            };
        }
        if let Some(origin) = &self.deployed {
            return origin.allegiance;
        }
        self.native
            .as_ref()
            .map_or(Allegiance::default(), |n| Allegiance {
                friendly: n.mood.friendly,
                pet: n
                    .evolution
                    .is_some_and(|e| e.effect_pet)
                    .then(|| u64::from(n.pet_duration.unwrap_or(1))),
                paid_until: n
                    .paid_duration
                    .map(|s| u64::from(s) * u64::from(MOVES_PER_TURN) + self.timers.held),
            })
    }

    pub(in crate::world) fn allegiance(&self) -> Allegiance {
        if self.timers.thrall {
            return Allegiance {
                friendly: true,
                pet: Some(1),
                paid_until: None,
            };
        }
        self.timers
            .allegiance
            .unwrap_or_else(|| self.native_allegiance())
    }

    /// Lasting BN allegiance (negative friendly value), including a card
    /// or paid contract. Temporary allies do not grant these permissions.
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
        if state.friendly {
            self.timers.friendly_until = None;
        }
        self.timers.allegiance = (state != self.native_allegiance()).then_some(state);
    }

    fn pay_bot(&self) -> bool {
        self.definition.is_some_and(|d| d.flags.contains("PAY_BOT"))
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
            // Deactivation drops count-by-charges ammo as a single stack.
            let ammo: Vec<_> = d
                .starting_ammo
                .iter()
                .map(|(id, n)| {
                    (
                        id,
                        n,
                        data.item_definition(id).map(|it| it.count_by_charges),
                    )
                })
                .collect();
            hash.record(&(&d.id, marked, revert, ammo))?;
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
    fn examined_robot(&self, dir: Direction) -> Option<usize> {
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
        self.zombies.iter().position(|m| m.position == at)
    }

    fn robot_target(&self, dir: Direction) -> Option<usize> {
        let index = self.examined_robot(dir)?;
        let m = &self.zombies[index];
        (!m.is_passing() && m.robot_controls()).then_some(index)
    }

    fn security_card(&self, id: &str) -> Option<u64> {
        let wielded = self.weapon_instance();
        self.instances()
            .filter(|it| {
                it.position.is_none()
                    && self.conjured_seconds(it.id).is_none()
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
            paid_until: None,
        });
        self.consume_trap_tool(item);
        self.clear_action_feedback();
        self.reset_aim();
        self.advance_clock(Outcome::Waited, MOVES_PER_TURN, elapsed, load);
        Ok(card)
    }

    pub(in crate::world) fn validate_allegiance(&self, m: &Monster<'_>) -> Result<()> {
        if let Some(state) = m.timers.allegiance {
            // BN `robot_control_finish` makes any robot a friend, and gives
            // only a mech the `pet` effect.
            let overridden = Allegiance {
                friendly: true,
                pet: m.has_monster_flag("RIDEABLE_MECH").then_some(1),
                paid_until: None,
            };
            if self.in_wave(crate::gates::F_SITE_WORK)
                && m.electronic()
                && m.summon.is_none()
                && state == overridden
            {
                return Ok(());
            }
            ensure!(
                self.native_robot_controls_enabled()
                    && m.summon.is_none()
                    && m.robot_controls()
                    && state != m.native_allegiance()
                    && state.friendly == state.pet.is_some()
                    && (state.paid_until.is_none() || state.pet.is_some() && m.pay_bot())
                    && state
                        .pet
                        .map_or(true, |s| (1..=u64::from(u32::MAX)).contains(&s)),
                "invalid robot allegiance"
            );
            // Every payment adds the same minutes to the `pet` total and to
            // the paid time, which starts no later than now or the imported
            // paid time. This bound also keeps the next payment from overflowing.
            let start = m
                .native_allegiance()
                .paid_until
                .unwrap_or(0)
                .max(self.elapsed_moves);
            let paid = state.pet.unwrap_or(0) * u64::from(MOVES_PER_TURN);
            ensure!(
                state
                    .paid_until
                    .map_or(true, |until| until <= start.saturating_add(paid)),
                "invalid robot allegiance"
            );
        }
        Ok(())
    }

    /// A grocery bot keeps its gear, bag and name after its paid friendship
    /// lapses, so the pet validators also accept it without the pet state.
    pub(in crate::world) fn lapsed_pay_bot(&self, m: &Monster<'_>) -> bool {
        self.native_robot_controls_enabled() && m.summon.is_none() && m.pay_bot()
    }

    /// Carried cash cards in debit order: the wielded card first, then the
    /// lowest physical id, as for security cards.
    fn cash_cards(&self) -> Vec<(u64, u32)> {
        let wielded = self.weapon_instance();
        let mut cards: Vec<_> = self
            .instances()
            .filter(|it| {
                it.position.is_none()
                    && self.conjured_seconds(it.id).is_none()
                    && self.item_id(it.kind) == CASH_CARD
            })
            .filter_map(|it| Some((it.id, self.tool_charges(it.id)?)))
            .collect();
        cards.sort_by_key(|&(id, _)| (Some(id) != wielded, id));
        cards
    }

    /// The paid time left on an imported or paid robot.
    pub fn paid_bot_seconds(&self, m: &Monster<'_>) -> Option<u64> {
        let until = m.allegiance().paid_until?;
        (until > self.elapsed_moves)
            .then(|| (until - self.elapsed_moves).div_ceil(u64::from(MOVES_PER_TURN)))
    }

    /// game::examine opens pay_bot for any adjacent PAY_BOT monster, with or
    /// without the `pet` effect, hostile or not, and while riding.
    pub fn bot_payment(&self, dir: Direction) -> Option<BotPayment> {
        let m = &self.zombies[self.robot_target(dir)?];
        if !m.pay_bot() {
            return None;
        }
        let cents = self
            .cash_cards()
            .iter()
            .map(|&(_, charges)| u64::from(charges))
            .sum::<u64>();
        // The accumulated `pet` total must stay a valid saved duration.
        let room = (u64::from(u32::MAX)
            - m.pet_effect_seconds().unwrap_or(0).min(u64::from(u32::MAX)))
            / 60;
        Some(BotPayment {
            cents,
            max_minutes: (cents / CENTS_PER_MINUTE).min(room),
            pet_seconds: m.pet_effect_seconds(),
            paid_seconds: self.paid_bot_seconds(m),
            minutes: 0,
        })
    }

    /// Buy `minutes` of friendship. Both the permanent `pet` total and the
    /// decaying `paid` time grow by the same amount. No time passes.
    pub fn pay_robot(&mut self, dir: Direction, minutes: u64) -> Result<BotPayment> {
        let preview = self.bot_payment(dir).context("no robot to pay")?;
        ensure!(
            (1..=preview.max_minutes).contains(&minutes),
            "invalid friendship amount"
        );
        let index = self.robot_target(dir).context("missing robot")?;
        let mut due = minutes * CENTS_PER_MINUTE;
        for (id, charges) in self.cash_cards() {
            if due == 0 {
                break;
            }
            let spent = u64::from(charges).min(due);
            self.spend_tool_charges(id, spent as u32);
            due -= spent;
        }
        let now = self.elapsed_moves;
        let m = &mut self.zombies[index];
        let old = m.allegiance();
        m.set_allegiance(Allegiance {
            friendly: true,
            pet: Some(old.pet.unwrap_or(0) + minutes * 60),
            paid_until: Some(old.paid_until.unwrap_or(now).max(now) + minutes * MINUTE_MOVES),
        });
        let m = &self.zombies[index];
        Ok(BotPayment {
            minutes,
            pet_seconds: m.pet_effect_seconds(),
            paid_seconds: self.paid_bot_seconds(m),
            cents: preview.cents - minutes * CENTS_PER_MINUTE,
            max_minutes: (preview.cents - minutes * CENTS_PER_MINUTE) / CENTS_PER_MINUTE,
        })
    }

    /// mattack::check_money_left on the bot's own turn. Once the paid time
    /// is gone, a friendly bot with the `pet` effect turns neutral. Only the
    /// bag contents drop on its square. The bag itself stays attached, and
    /// it loses its has_bag state only when there were contents.
    pub(in crate::world) fn lapse_paid_bot(&mut self, index: usize, now: u64) {
        if !self.native_robot_controls_enabled() {
            return;
        }
        let m = &self.zombies[index];
        if m.summon.is_some() || !m.pay_bot() {
            return;
        }
        let state = m.allegiance();
        let clock = m.native.as_ref().and_then(|n| n.paid_bot);
        // BN runs special attacks only while the monster has positive moves,
        // so a bot that still repays a push checks its money later.
        if m.move_debt_hundredths() > 0
            || !state.friendly
            || state.pet.is_none()
            || state.paid_until.is_some_and(|until| now <= until)
            || clock.is_some_and(|c| {
                !c.enabled || now < u64::from(c.cooldown) * u64::from(MOVES_PER_TURN)
            })
        {
            return;
        }
        let pet = m.clone();
        let mut next = self.clone();
        let mut change = pet.timers.bag.clone().unwrap_or_default();
        if next.drop_pet_bag_contents(&pet, &mut change).is_err() {
            return;
        }
        *self = next;
        let m = &mut self.zombies[index];
        m.timers.bag = (change != Default::default()).then_some(change);
        m.set_allegiance(Allegiance {
            friendly: false,
            pet: None,
            paid_until: None,
        });
    }
}
