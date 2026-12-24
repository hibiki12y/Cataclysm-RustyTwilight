//! Private lessons share study and interruption rules with rewards. A
//! conversation can authorize one ally lesson. The fee belongs to the
//! instructor and is due at enrollment, even if the first tick is lost.
use super::super::{Community, Npc, State, TrainingOffer, TrainingRoute};
use super::tuition::{FOOD_TRAIN_FAILURE, FOOD_TRAIN_SUCCESS, IMPRESSED, SHARING, UYEN_TEACH};
use super::{Enrollment, EventState, Phase, Step, World};
use crate::MOVES_PER_TURN;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const HOUR: u64 = 3600 * MOVES_PER_TURN as u64;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::world::community) enum Booking {
    Request {
        route: TrainingRoute,
        chance: u8,
        success: bool,
        elapsed: u32,
    },
    Start {
        route: TrainingRoute,
        price: u32,
        elapsed: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        resume: bool,
        /// The value of the goods that were traded in the same action, less
        /// what was lost. Without goods the fee comes from the credit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        goods: Option<i64>,
    },
}

impl Booking {
    pub(super) fn end(self, at: u64) -> Result<u64> {
        let elapsed = match self {
            Self::Start { elapsed, .. } | Self::Request { elapsed, .. } => elapsed,
        };
        // A loaded survivor can have a base speed below the usual 100.
        ensure!(
            (1..=MOVES_PER_TURN * MOVES_PER_TURN).contains(&elapsed),
            "invalid conversation duration"
        );
        at.checked_add(u64::from(elapsed))
            .context("invalid conversation time")
    }
}

/// The last result is also the short-lived permission to pick an ally's
/// lesson. Opening or closing a menu does not advance the clock or reroll it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TrainingRequest {
    pub at: u64,
    pub end: u64,
    pub route: TrainingRoute,
    pub chance: u8,
    pub success: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TrainingAccount {
    pub attempts: u32,
    pub blocked_until: u64,
    pub lessons: u32,
    pub spent: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_request: Option<TrainingRequest>,
}

impl TrainingAccount {
    fn approved(&self, at: u64) -> bool {
        self.last_request
            .is_some_and(|r| r.end == at && r.success && r.route == TrainingRoute::Ally)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PrivateTraining {
    rules: u64,
    accounts: BTreeMap<u32, TrainingAccount>,
}

/// More than any two balances differ by is no value of goods.
fn accounts_hold(goods: i64) -> bool {
    goods.unsigned_abs() <= 2 * u64::from(u32::MAX)
}

impl Step {
    pub(super) fn independent(&self) -> bool {
        self.uid.is_none() && self.mission.is_empty() && !self.unpaid && self.pet_zone.is_none()
    }

    pub(super) fn conversation(
        at: u64,
        giver: u32,
        phase: Phase,
        lesson: Option<Enrollment>,
    ) -> Self {
        Self {
            at,
            giver,
            phase,
            claim: None,
            lesson,
            mission: String::new(),
            uid: None,
            pet_zone: None,
            unpaid: false,
        }
    }
}

impl EventState {
    pub(super) fn training_cooldown(&mut self, id: u32, at: u64) -> Result<()> {
        if let Some(state) = &mut self.private {
            state.accounts.entry(id).or_default().blocked_until =
                at.checked_add(6 * HOUR).context("invalid training time")?;
        }
        Ok(())
    }

    /// Used both live and while replaying the compact conversation history.
    /// Needs, clothing, speech and duty can change after a request. Recheck
    /// the stable parts of the route here and the live prerequisites on entry.
    pub(super) fn book(
        &mut self,
        step: &Step,
        booking: Booking,
        n: &mut Npc,
        seed: u64,
        chat: &str,
        faction: &str,
    ) -> Result<()> {
        let id = step.giver;
        let at = step.at;
        let free = self.allies.contains(&id) || faction == "your_followers";
        let pending = self
            .lessons
            .as_ref()
            .context("lessons disabled")?
            .get(&id)
            .filter(|l| l.finished_at.is_none());
        ensure!(
            step.independent() && pending.map_or(true, |l| l.paused),
            "another lesson is still active"
        );
        if let Booking::Start { resume, .. } = booking {
            ensure!(resume == pending.is_some(), "wrong lesson enrollment");
        }
        let account = self
            .private
            .as_mut()
            .context("private lessons disabled")?
            .accounts
            .entry(id)
            .or_default();
        let route = match booking {
            Booking::Request { route, .. } | Booking::Start { route, .. } => route,
        };
        let yes = |key: &str| {
            self.variables
                .residents
                .get(&id)
                .and_then(|v| v.get(key))
                .is_some_and(|v| v == "yes")
        };
        let request = matches!(booking, Booking::Request { .. });
        let admitted = match route {
            TrainingRoute::Ally => {
                free && account.blocked_until <= at && (account.approved(at) != request)
            }
            TrainingRoute::Uyen => !request && super::tuition::uyen_topic(chat),
            TrainingRoute::Foodperson => {
                matches!(chat, "TALK_TRUE_FOODPERSON" | "TALK_FOODPERSON_MAIN")
                    && !yes(FOOD_TRAIN_FAILURE)
                    && if request {
                        !yes(FOOD_TRAIN_SUCCESS) && !yes(IMPRESSED)
                    } else {
                        yes(FOOD_TRAIN_SUCCESS) || yes(IMPRESSED) || yes(SHARING)
                    }
            }
        };
        ensure!(admitted, "teacher did not approve private instruction");
        match booking {
            Booking::Request {
                chance, success, ..
            } => {
                ensure!(
                    step.lesson.is_none()
                        && chance <= 100
                        && TrainingRoute::roll(seed, id, account.attempts, chance) == success,
                    "invalid training request"
                );
                let end = booking.end(at)?;
                account.attempts = account
                    .attempts
                    .checked_add(1)
                    .context("too many training requests")?;
                account.last_request = Some(TrainingRequest {
                    at,
                    end,
                    route,
                    chance,
                    success,
                });
                if route == TrainingRoute::Foodperson {
                    let key = if success {
                        FOOD_TRAIN_SUCCESS
                    } else {
                        FOOD_TRAIN_FAILURE
                    };
                    self.variables
                        .residents
                        .entry(id)
                        .or_default()
                        .insert(key.to_owned(), "yes".to_owned());
                } else if !success {
                    account.blocked_until = at.checked_add(HOUR).context("invalid cooldown")?;
                }
            }
            Booking::Start {
                price,
                resume,
                goods,
                ..
            } => {
                let choice = step.lesson.as_ref().context("missing subject")?;
                ensure!(price == choice.price(free), "incorrect tuition");
                match goods {
                    None => {
                        n.credit = n
                            .credit
                            .checked_sub(price)
                            .context("insufficient trade credit")?;
                    }
                    Some(goods) => {
                        ensure!(
                            price > 0 && !free && accounts_hold(goods),
                            "invalid goods for tuition"
                        );
                        let balance = n.balance() + goods - i64::from(price);
                        n.credit = u32::try_from(balance.max(0))?;
                        n.debt = u32::try_from((-balance).max(0))?;
                    }
                }
                account.spent = account
                    .spent
                    .checked_add(u64::from(price))
                    .context("excessive tuition")?;
                account.lessons = account.lessons.checked_add(1).context("too many lessons")?;
                if route == TrainingRoute::Uyen {
                    self.variables
                        .player
                        .insert(UYEN_TEACH.into(), "yes".into());
                }
                if resume {
                    self.lessons
                        .as_mut()
                        .and_then(|rows| rows.get_mut(&id))
                        .context("missing suspended lesson")?
                        .resume_booking(choice)?;
                    self.training_cooldown(id, at)?;
                } else {
                    self.begin_lesson(step, choice, None)?;
                }
            }
        }
        Ok(())
    }

    /// Reconstruct the balance from the imported amount, ordinary trades,
    /// mission payments and tuition. Ordinary study ticks never charge again.
    pub(super) fn replay_trade(&self, step: &Step, n: &mut Npc, change: i64) -> Result<()> {
        ensure!(
            self.private.is_some() && step.independent() && step.lesson.is_none() && change != 0,
            "invalid training account trade"
        );
        if change > 0 {
            n.earn(u32::try_from(change)?)?;
        } else {
            n.credit = n
                .credit
                .checked_sub(u32::try_from(change.unsigned_abs())?)
                .context("invalid trade balance")?;
        }
        Ok(())
    }

    /// The balance also shows what a mission payment or a sale has repaid.
    pub(super) fn replay_loan(&self, step: &Step, n: &mut Npc, amount: u32) -> Result<()> {
        ensure!(
            self.private.is_some() && step.independent() && step.lesson.is_none() && amount > 0,
            "invalid loan"
        );
        n.borrow(amount)
    }
}

impl State {
    /// Whether a lesson of the history was paid with goods.
    pub(in crate::world::community) fn paid_with_goods(&self) -> bool {
        let history = self.events.iter().flat_map(|e| &e.history);
        let mut phases = history.map(|step| step.phase);
        phases.any(|phase| matches!(phase, Phase::Private(Booking::Start { goods: Some(_), .. })))
    }

    /// All that a resident ever lent to the player.
    pub(in crate::world::community) fn lent(&self, id: u32) -> u64 {
        let history = self.events.iter().flat_map(|e| &e.history);
        let loans = history.filter(|step| step.giver == id);
        loans
            .map(|step| match step.phase {
                Phase::Loan(amount) => u64::from(amount),
                // Tuition that the goods did not cover can be a debt.
                Phase::Private(Booking::Start {
                    price,
                    goods: Some(goods),
                    ..
                }) => u64::try_from(i64::from(price).saturating_sub(goods)).unwrap_or(0),
                _ => 0,
            })
            .sum()
    }
}

impl World<'_> {
    pub fn enable_private_training(&mut self) -> Result<()> {
        let rules = self.training_rules_hash()?;
        let accounts = self
            .initial_training_cooldowns()
            .into_iter()
            .map(|(id, blocked_until)| {
                (
                    id,
                    TrainingAccount {
                        blocked_until,
                        ..TrainingAccount::default()
                    },
                )
            })
            .collect();
        let c = self.community.as_mut().context("missing community")?;
        let events = c.state.events.as_mut().context("missing mission events")?;
        ensure!(
            self.elapsed_moves == 0
                && c.teacher_seed.is_some()
                && events.history.is_empty()
                && events.private.is_none(),
            "private lessons require a new campaign"
        );
        if events.taught_styles.is_some() {
            events.private = Some(PrivateTraining { rules, accounts });
        }
        Ok(())
    }

    fn class_events(&self) -> Option<&EventState> {
        self.community.as_ref()?.state.events.as_ref()
    }

    pub fn private_training_enabled(&self) -> bool {
        self.class_events().is_some_and(|s| s.private.is_some())
    }

    pub fn training_accounts(&self) -> Option<&BTreeMap<u32, TrainingAccount>> {
        let rows = &self.class_events()?.private.as_ref()?.accounts;
        (!rows.is_empty()).then_some(rows)
    }

    /// A successful ally trial is valid for this conversation only. Named
    /// tutors use their own dialogue variables and ignore the ally cooldown.
    pub fn private_training(&self, id: u32) -> Option<TrainingOffer> {
        let state = self.class_events()?.private.as_ref()?;
        if let Some(lesson) = self.pending_lesson(id) {
            if !lesson.paused {
                return None;
            }
            if lesson.is_spell() {
                self.spell_subject(id, lesson.subject_id()).ok()?;
            } else if lesson.is_style() {
                self.style_subject(id, lesson.subject_id()).ok()?;
            } else {
                self.skill_subject(id, lesson.subject_id()).ok()?;
            }
        } else if !self.has_teachable_subject(id) {
            return None;
        }
        let account = state.accounts.get(&id);
        let mut offer = self.training_offer(id, account.map_or(0, |a| a.blocked_until))?;
        if offer.route == TrainingRoute::Ally
            && account.is_some_and(|a| a.approved(self.elapsed_moves))
        {
            offer.chance = None;
        }
        Some(offer)
    }

    pub(in crate::world::community) fn request_training(&mut self, id: u32) -> Result<()> {
        let offer = self.private_training(id).context("no private instructor")?;
        ensure!(offer.blocked.is_none(), "training unavailable");
        let chance = offer.chance.context("no persuasion required")?;
        let seed = self
            .community
            .as_ref()
            .and_then(|c| c.teacher_seed)
            .context("missing teachers")?;
        let attempt = self
            .training_accounts()
            .and_then(|m| m.get(&id))
            .map_or(0, |a| a.attempts);
        let success = offer.resolve(seed, id, attempt);
        let request = Booking::Request {
            route: offer.route,
            chance,
            success,
            elapsed: self.elapsed_cost(MOVES_PER_TURN),
        };
        self.record_booking(id, request, None)?;
        let practice = offer.practice(success);
        if practice > 0 {
            self.practice("speech", practice, 10);
        }
        Ok(())
    }

    /// What the instructor asks for this subject now.
    pub(in crate::world::community) fn tuition_for(
        &self,
        id: u32,
        subject: &Enrollment,
    ) -> Result<u32> {
        let offer = self.private_training(id).context("no private instructor")?;
        Ok(subject.price(offer.free))
    }

    pub(in crate::world::community) fn buy_lesson(
        &mut self,
        id: u32,
        subject: Enrollment,
        goods: Option<i64>,
    ) -> Result<()> {
        let offer = self.private_training(id).context("no private instructor")?;
        ensure!(
            offer.blocked.is_none() && offer.chance.is_none(),
            "ask the instructor first"
        );
        let price = subject.price(offer.free);
        self.record_booking(
            id,
            Booking::Start {
                route: offer.route,
                resume: self.pending_lesson(id).is_some(),
                price,
                elapsed: self.elapsed_cost(MOVES_PER_TURN),
                goods,
            },
            Some(subject),
        )
    }

    fn record_booking(
        &mut self,
        id: u32,
        booking: Booking,
        lesson: Option<Enrollment>,
    ) -> Result<()> {
        let step = Step::conversation(self.elapsed_moves, id, Phase::Private(booking), lesson);
        let Community {
            state,
            data,
            teacher_seed,
            ..
        } = self.community.as_mut().context("missing community")?;
        let events = state.events.as_mut().context("missing mission events")?;
        let n = &mut state.npcs[id as usize - 1];
        let chat = &data.templates()[&n.template].chat;
        let faction = n.faction.clone();
        events.book(
            &step,
            booking,
            n,
            teacher_seed.context("missing teachers")?,
            chat,
            &faction,
        )?;
        events.history.push(step);
        Ok(())
    }

    pub(in crate::world::community) fn record_trade(&mut self, id: u32, change: i64) {
        if change != 0 {
            self.record_payment(id, Phase::Trade(change));
        }
    }

    pub(in crate::world::community) fn record_loan(&mut self, id: u32, amount: u32) {
        self.record_payment(id, Phase::Loan(amount));
    }

    /// Without the accounts of private lessons nobody could check a loan.
    pub(in crate::world::community) fn keeps_accounts(&self) -> bool {
        let events = self
            .community
            .as_ref()
            .and_then(|c| c.state.events.as_ref());
        events.is_some_and(|events| events.private.is_some())
    }

    /// Whether the history already has an entry for this moment.
    pub(in crate::world::community) fn just_booked(&self) -> bool {
        let events = self
            .community
            .as_ref()
            .and_then(|c| c.state.events.as_ref());
        let last = events.and_then(|events| events.history.last());
        last.is_some_and(|step| step.at == self.elapsed_moves)
    }

    fn record_payment(&mut self, id: u32, phase: Phase) {
        if self.keeps_accounts() {
            let step = Step::conversation(self.elapsed_moves, id, phase, None);
            let c = self.community.as_mut().expect("enabled");
            c.state.events.as_mut().expect("kept").history.push(step);
        }
    }

    /// The last request cannot be relabeled as a sale or an ordinary chat.
    pub fn just_requested_training(&self) -> bool {
        self.class_events().and_then(|s|s.history.last()).is_some_and(|event|{
            matches!(event.phase,Phase::Private(booking @ Booking::Request{..}) if booking.end(event.at).ok()==Some(self.elapsed_moves))
        })
    }

    /// A request only takes conversation time. A purchase may also include
    /// the first study interval, unless contact was lost during payment.
    pub fn confirms_private_training(&self, id: u32, at: u64, request: bool) -> bool {
        let Some(events) = self.class_events() else {
            return false;
        };
        let mut recent = events.history.iter().rev();
        let Some(mut event) = recent.next() else {
            return false;
        };
        let mut end = self.elapsed_moves;
        if let Phase::Study(work) = event.phase {
            if request || !work.after_private || event.giver != id || !self.just_studied() {
                return false;
            }
            end = event.at;
            let Some(previous) = recent.next() else {
                return false;
            };
            event = previous;
        }
        let Phase::Private(booking) = event.phase else {
            return false;
        };
        event.giver == id
            && event.at == at
            && booking.end(at).ok() == Some(end)
            && (request == matches!(booking, Booking::Request { .. }))
    }
}
