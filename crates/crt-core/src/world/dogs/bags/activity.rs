//! Continue the already ordered suffix of an active BN ACT_STASH. Handling
//! charges belong to the queue, not the live menu or the dummy progress bar.
mod restore;
use super::{BagChange, PetStashChoice, World, MOVES_PER_TURN};
use crate::{fingerprint::Fingerprint, world::gates, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

const SECOND: u64 = MOVES_PER_TURN as u64;

/// One unprocessed physical stack in BN execution order.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PetStashEntry {
    pub id: u64,
    pub kind: String,
    pub quantity: u16,
    pub moves: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PetStashActivity {
    pub at: [i32; 3],
    pub credit: i32,
    pub remaining_moves: u32,
    pub waiting_seconds: u64,
    pub items: Vec<PetStashEntry>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct PetStashReport {
    pub moves: u32,
    pub elapsed_moves: u32,
    pub stored: u32,
    pub dropped: u32,
    pub finished: bool,
    pub cancelled: bool,
    /// Something disturbed the survivor. The queue waits for an answer.
    pub interrupted: bool,
    pub remaining_moves: u32,
    pub credit: i32,
}

#[derive(Debug, Serialize)]
pub(in crate::world) struct StashSource {
    player: Point,
    at: Point,
    slot: usize,
    credit: i32,
    items: Vec<PetStashEntry>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    next: usize,
    credit: i32,
    granted: u64,
    wait: u64,
    // Whole transfers keep their source id. A partial transfer creates
    // a second physical item which can be in the bag or on the ground.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    split_ids: Vec<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct StashRules {
    rules: u64,
    pending: Option<Cursor>,
}

impl StashSource {
    pub(in crate::world) fn bind(
        w: &World<'_>,
        at: Point,
        credit: i32,
        entries: impl Iterator<Item = (u64, u16, u32)>,
    ) -> Result<Self> {
        let partner = w
            .zombies
            .iter()
            .find(|m| m.position == at && m.leash_pet() && m.bag_equipped())
            .context("missing original BN stash partner")?;
        let items = entries
            .map(|(id, quantity, moves)| {
                let it = w.instance(id).context("missing BN stash instance")?;
                let entry = PetStashEntry {
                    id,
                    kind: w.item_id(it.kind).into(),
                    quantity,
                    moves,
                };
                ensure!(entry.available(w), "unavailable BN stash instance");
                Ok(entry)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            at,
            player: w.player,
            slot: partner.spawn_index,
            credit,
            items,
        })
    }

    fn partner(&self, w: &World<'_>) -> Option<usize> {
        if w.hp == 0 || w.active_zone() != "valley" || w.player != self.player {
            return None;
        }
        w.zombies.iter().position(|m| {
            m.position == self.at
                && w.monster_origin(m) == ("valley", self.slot)
                && m.leash_pet()
                && m.native
                    .as_ref()
                    .and_then(|a| a.storage_index)
                    .is_some_and(|i| m.owns_native_slot(i))
        })
    }
}

impl PetStashEntry {
    fn available(&self, w: &World<'_>) -> bool {
        let Some(it) = w.instance(self.id) else {
            return false;
        };
        let amount = w.pack_charges_for(it).unwrap_or(it.count);
        it.position.is_none()
            && w.item_id(it.kind) == self.kind
            && w.pet_supply(it)
            && w.conjured_seconds(self.id).is_none()
            && (self.quantity == amount || w.validate_cargo_split(self.id, self.quantity).is_ok())
            && (!it.equipped || w.can_drop_at(w.player))
    }
}

impl World<'_> {
    pub fn enable_native_pet_stash_activity(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.native_pet_stash_enabled()
                && !self.native_pet_stash_activity_enabled(),
            "pet stash activity requires a new native campaign with pet stash"
        );
        let mut hash = Fingerprint::new();
        hash.record(&self.native_stash.as_deref())?;
        let pending = self
            .native_stash
            .as_ref()
            .map(|source| {
                let index = source.partner(self).context("missing BN stash partner")?;
                Ok::<_, anyhow::Error>(Cursor {
                    next: 0,
                    credit: source.credit,
                    granted: 0,
                    split_ids: Vec::new(),
                    wait: self.zombies[index].wait_until(),
                })
            })
            .transpose()?;
        self.pet_stash_activity = Some(StashRules {
            rules: hash.finish(),
            pending,
        });
        Ok(())
    }

    pub fn native_pet_stash_activity_enabled(&self) -> bool {
        self.pet_stash_activity.is_some()
    }

    pub fn pet_stash_activity(&self) -> Option<PetStashActivity> {
        let cursor = self.pending_pet_stash()?;
        let source = self.native_stash.as_ref()?;
        let items = source.items[cursor.next..].to_vec();
        Some(PetStashActivity {
            at: self.map.absolute_position(source.at)?,
            credit: cursor.credit,
            remaining_moves: items.iter().map(|i| i.moves).sum(),
            waiting_seconds: cursor
                .wait
                .saturating_sub(self.elapsed_moves)
                .div_ceil(SECOND),
            items,
        })
    }

    pub(in crate::world) fn interrupt_pet_stash(&mut self) {
        if let Some(rules) = &mut self.pet_stash_activity {
            rules.pending = None;
        }
    }

    /// Cancelling leaves the timed ai_waiting effect to expire naturally.
    pub fn cancel_pet_stash(&mut self) -> Result<()> {
        ensure!(
            self.pet_stash_activity
                .as_ref()
                .is_some_and(|r| r.pending.is_some()),
            "no active pet stash"
        );
        self.interrupt_pet_stash();
        Ok(())
    }

    /// A positive imported balance can pay the first batch immediately.
    /// A negative balance carries into each following turn at current speed.
    pub fn continue_pet_stash(&mut self, turns: u32) -> Result<PetStashReport> {
        ensure!(turns != 0, "empty stash interval");
        ensure!(self.pending_pet_stash().is_some(), "no active pet stash");
        let mut next = self.clone();
        let report = next.advance_stash(turns)?;
        *self = next;
        Ok(report)
    }

    fn advance_stash(&mut self, mut turns: u32) -> Result<PetStashReport> {
        let source = self.native_stash.clone().context("no original pet stash")?;
        let mut cursor = self
            .pet_stash_activity
            .as_mut()
            .and_then(|r| r.pending.take())
            .context("no active pet stash")?;
        let start = self.elapsed_moves;
        let mut report = PetStashReport::default();
        self.reset_aim();
        self.clear_action_feedback();
        // BN asks whether to stop a disturbed activity, so the queue stays.
        let asks = self.in_wave(gates::WORK_SPOTS);
        while turns > 0 && !report.interrupted && cursor.next < source.items.len() {
            if source.partner(self).is_none() || !source.items[cursor.next].available(self) {
                report.cancelled = true;
                break;
            }
            turns -= 1;
            if cursor.credit <= 0 {
                let near = |w: &Self| source.partner(w).is_some();
                let calm = if asks {
                    self.pay_moved(MOVES_PER_TURN, near)
                } else {
                    self.advance_guided_activity(MOVES_PER_TURN, near)?
                };
                report.interrupted = !calm && asks && near(self);
                if !calm && !report.interrupted {
                    report.cancelled = true;
                    break;
                }
                let speed = self.speed();
                cursor.credit += i32::try_from(speed)?;
                cursor.granted += u64::from(speed);
                if cursor.credit <= 0 {
                    continue;
                }
            }
            let index = source.partner(self).context("missing stash partner")?;
            let mut bag = self
                .bag_info(&self.zombies[index])
                .context("unavailable stash bag")?;
            cursor.wait = cursor.wait.max(self.elapsed_moves) + 2 * SECOND;
            // Trailing free entries are detached even if a paid entry
            // just took the avatar's move balance to zero or below.
            while let Some(entry) = source.items.get(cursor.next) {
                if cursor.credit <= 0 && entry.moves != 0 {
                    break;
                }
                if !entry.available(self) {
                    report.cancelled = true;
                    break;
                }
                let id = self.stash_selected_item(
                    index,
                    PetStashChoice {
                        id: entry.id,
                        count: entry.quantity,
                    },
                )?;
                if id != entry.id {
                    cursor.split_ids.push(id);
                }
                let (weight, volume) = self.cargo_dimensions(id).context("missing stash cargo")?;
                if volume > bag.capacity_ml.saturating_sub(bag.volume_ml)
                    || weight > bag.capacity_mg.saturating_sub(bag.weight_mg)
                {
                    let change = &mut self.zombies[index].timers.bag;
                    let delta = change.as_mut().expect("stored item");
                    ensure!(delta.stored.pop() == Some(id), "changed stash slot");
                    if delta == &BagChange::default() {
                        *change = None
                    }
                    let zone = self.active_zone().to_owned();
                    self.drop_stored_items(&zone, source.at, std::iter::once(id));
                    report.dropped += 1;
                } else {
                    bag.weight_mg += weight;
                    bag.volume_ml += volume;
                    report.stored += 1;
                }
                cursor.next += 1;
                cursor.credit -= entry.moves as i32;
                report.moves += entry.moves;
            }
            if cursor.next == source.items.len() {
                cursor.wait = 0;
                report.finished = true;
            }
            let pet = &mut self.zombies[index];
            pet.timers.stash_wait = (cursor.wait != pet.original_wait()
                || pet.timers.pet_play.is_some())
            .then_some(cursor.wait);
            if report.cancelled {
                break;
            }
        }
        report.interrupted &= !report.finished && !report.cancelled;
        report.credit = cursor.credit;
        report.elapsed_moves = u32::try_from(self.elapsed_moves - start)?;
        if !report.finished && !report.cancelled {
            report.remaining_moves = source.items[cursor.next..].iter().map(|i| i.moves).sum();
            self.pet_stash_activity.as_mut().expect("enabled").pending = Some(cursor);
        }
        Ok(report)
    }
}
