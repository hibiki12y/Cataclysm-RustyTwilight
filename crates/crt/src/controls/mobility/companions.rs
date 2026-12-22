//! Replays record the shortest cursor path. Checkpoints retain the
//! physical vessel or battery, including an uncommitted selection.
#[cfg(test)]
mod sample;

use super::{
    actions::{pets, robots, AnimalAction},
    direction_for_key, step_key, MobilityMenu, Phase, Session,
};
use crate::controls::Notice;
use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    AnimalProduct, Direction, Livestock, MechAction, MechStatus, MilkUse, Point, World,
};
use serde::{Deserialize, Serialize};

/// Every action of the list of animals and robots, in the order of BN's
/// menus. A new action is its own file, such as `companions/harness.rs`, its
/// `mod` line above and one entry here. See `actions.rs`.
pub(super) const ACTIONS: &[&AnimalAction] = &[
    &robots::CARD,
    &robots::PAY,
    &pets::PUSH,
    &pets::LEAD,
    &pets::RENAME,
    &pets::BAG,
    &pets::ARMOR,
    &pets::PLAY,
    &pets::TRAIN,
    &pets::TIE,
    &pets::LEASH,
    &pets::MILK,
    &pets::SHEAR,
    &pets::SADDLE,
    &pets::MOUNT,
    &robots::BATTERY,
    &robots::RELOAD,
    &robots::UNLOAD,
    &pets::ORDERS,
    &robots::DEACTIVATE,
    #[cfg(test)]
    &sample::GREET,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CompanionChoice {
    Milk {
        vessel: Option<u64>,
    },
    PourMilk {
        /// Return to the same highlighted bottle on Escape.
        vessel: Option<u64>,
        direction: Option<Direction>,
        charges: u16,
    },
    Shear,
    Battery {
        action: Option<MechAction>,
    },
    /// Swipe the security card an idle robot requires.
    Card,
    /// Buy grocery bot friendship. None keeps BN's prefilled maximum.
    Pay {
        minutes: Option<u64>,
    },
    /// Turn a friendly robot back into its item.
    Deactivate,
    /// Load a robot's gun: the slot and the carried ammo, as indexes into
    /// `RobotReload::slots` and that slot's `carried`. None is BN's entry
    /// when nothing can be loaded.
    Reload {
        pick: Option<(u8, u8)>,
    },
    /// Unload a robot's gun: the slot and the index of a loaded variant.
    Unload {
        pick: (u8, u8),
    },
}

impl CompanionChoice {
    pub(super) fn pending(world: &World) -> Option<Self> {
        let job = world.animal_work()?;
        Some(match job.product {
            AnimalProduct::Milk => Self::Milk {
                vessel: job
                    .vessel
                    .or_else(|| world.animal_work_vessels().first().map(|v| v.id)),
            },
            AnimalProduct::Wool => Self::Shear,
        })
    }

    fn key(self) -> char {
        match self {
            Self::Milk { .. } | Self::PourMilk { .. } => ',',
            Self::Shear => 'x',
            Self::Battery { .. }
            | Self::Card
            | Self::Pay { .. }
            | Self::Deactivate
            | Self::Reload { .. }
            | Self::Unload { .. } => '-',
        }
    }
}

impl MobilityMenu {
    pub(crate) fn selected_mech(&self, world: &World) -> Option<MechStatus> {
        let m = world.animal_at(world.player().neighbor(self.direction?)?)?;
        world.mech_status(m)
    }

    fn companion_rows(&self, world: &World, key: char) -> Vec<CompanionChoice> {
        use CompanionChoice::*;
        if let Some(job) = world.animal_work() {
            match job.product {
                AnimalProduct::Wool => return vec![Shear],
                AnimalProduct::Milk => {
                    if let Some(id) = job.vessel {
                        return vec![Milk { vessel: Some(id) }];
                    }
                    let vessels = world.animal_work_vessels();
                    if vessels.is_empty() {
                        return vec![Milk { vessel: None }];
                    }
                    return vessels
                        .iter()
                        .map(|v| Milk { vessel: Some(v.id) })
                        .collect();
                }
            }
        }
        let Some(dir) = self.direction else {
            return vec![];
        };
        // game::examine tries the card before the pet menu of a mech.
        if key == '-' && world.robot_card(dir).is_some() {
            return vec![Card];
        }
        // The grocery bots match neither the card nor the battery rows.
        if key == '-' && world.bot_payment(dir).is_some() {
            return vec![Pay { minutes: None }];
        }
        if key == '-' {
            // A pet mech lists its battery first, then deactivation.
            let mut rows = Vec::new();
            if self.selected_mech(world).is_some() {
                let actions = world.mech_actions(dir);
                if actions.is_empty() {
                    rows.push(Battery { action: None });
                }
                rows.extend(actions.into_iter().map(|a| Battery { action: Some(a) }));
            }
            if world.robot_shutdown(dir).is_some() {
                rows.push(Deactivate);
            }
            // BN lists reload, then unload, before deactivation. CRT adds
            // them after it, so earlier replays keep their rows.
            if let Some(reload) = world.robot_reload(dir) {
                let pick = |(slot, ammo): (usize, usize)| {
                    Some((u8::try_from(slot).ok()?, u8::try_from(ammo).ok()?))
                };
                let loads: Vec<_> = reload.reload_options().filter_map(pick).collect();
                if loads.is_empty() {
                    rows.push(Reload { pick: None });
                }
                rows.extend(loads.into_iter().map(|p| Reload { pick: Some(p) }));
                rows.extend(
                    reload
                        .unload_options()
                        .filter_map(pick)
                        .map(|pick| Unload { pick }),
                );
            }
            if !rows.is_empty() {
                return rows;
            }
        }
        let Some(stock) = world.livestock(dir) else {
            return vec![];
        };
        match key {
            'x' if stock.shearable => vec![Shear],
            ',' if stock.milk.is_some() && stock.vessels.is_empty() => vec![Milk { vessel: None }],
            ',' if stock.milk.is_some() => stock
                .vessels
                .iter()
                .map(|v| Milk { vessel: Some(v.id) })
                .collect(),
            _ => vec![],
        }
    }

    /// A vessel committed before work started keeps priority after a reload.
    pub(crate) fn milk_options(&self, world: &World) -> Option<Livestock> {
        if !world.native_companion_actions_enabled()
            || !matches!(
                self.companion,
                Some(CompanionChoice::Milk { .. } | CompanionChoice::PourMilk { .. })
            )
        {
            return None;
        }
        let dir = match world.animal_work() {
            Some(job) if job.product == AnimalProduct::Milk && job.vessel.is_none() => {
                Direction::ALL
                    .into_iter()
                    .find(|&d| world.player().neighbor(d) == Some(job.at))?
            }
            Some(_) => return None,
            None => self.direction?,
        };
        world.livestock(dir).filter(|s| s.charges > 0)
    }

    pub(crate) fn pour_square(world: &World, dir: Option<Direction>) -> Option<Point> {
        let at = match dir {
            Some(dir) => world.player().neighbor(dir)?,
            None => world.player(),
        };
        world.can_drop_at(at).then_some(at)
    }

    pub(crate) fn companion_cursor(&self, world: &World) -> Option<(usize, usize)> {
        let row = self.companion?;
        if let CompanionChoice::PourMilk {
            vessel,
            direction,
            charges,
        } = row
        {
            if !self
                .companion_rows(world, ',')
                .contains(&CompanionChoice::Milk { vessel })
            {
                return None;
            }
            let count = self.milk_options(world)?.charges;
            Self::pour_square(world, direction)?;
            return (1..=count)
                .contains(&charges)
                .then(|| (usize::from(charges % count), usize::from(count)));
        }
        if let CompanionChoice::Pay { minutes } = row {
            let pay = world.bot_payment(self.direction?)?;
            return (self.companion_rows(world, '-') == [CompanionChoice::Pay { minutes: None }]
                && minutes.map_or(true, |m| m <= pay.max_minutes))
            .then_some((0, 1));
        }
        let choices = self.companion_rows(world, row.key());
        Some((choices.iter().position(|r| *r == row)?, choices.len()))
    }

    pub(super) fn open_companion(&mut self, world: &World, key: char) -> Result<()> {
        let choice = self
            .companion_rows(world, key)
            .first()
            .copied()
            .context("choose a suitable animal, mech or robot first")?;
        self.rope = None;
        self.companion = Some(choice);
        Ok(())
    }

    /// Navigation never commits work or changes the replay. In particular,
    /// opening a pour does not reserve the highlighted bottle.
    fn edit_companion(
        &mut self,
        world: &World,
        key: char,
        item: CompanionChoice,
        (index, len): (usize, usize),
    ) -> Result<bool> {
        use CompanionChoice::{Milk, Pay, PourMilk};
        if matches!(key, '[' | ']') {
            let next = (index + if key == ']' { 1 } else { len - 1 }) % len;
            self.companion = Some(match item {
                PourMilk {
                    vessel, direction, ..
                } => PourMilk {
                    vessel,
                    direction,
                    charges: if next == 0 { len } else { next } as u16,
                },
                Pay { .. } => item,
                _ => self.companion_rows(world, item.key())[next],
            });
            return Ok(true);
        }
        let choice = match (item, key) {
            // A typed digit replaces the prefilled maximum. Clamping each
            // digit gives the same result as BN's clamp after Enter.
            (Pay { minutes }, '0'..='9' | '\u{8}') => {
                let max = self
                    .direction
                    .and_then(|dir| world.bot_payment(dir))
                    .context("no robot to pay")?
                    .max_minutes;
                let typed = match key.to_digit(10) {
                    Some(digit) => minutes
                        .unwrap_or(0)
                        .saturating_mul(10)
                        .saturating_add(u64::from(digit)),
                    None => minutes.unwrap_or(max) / 10,
                };
                Pay {
                    minutes: Some(typed.min(max)),
                }
            }
            (PourMilk { vessel, .. }, '_' | '\u{1b}') => Milk { vessel },
            (
                PourMilk {
                    vessel, charges, ..
                },
                '1'..='9',
            ) => {
                let direction = direction_for_key(key);
                Self::pour_square(world, direction).context("cannot pour milk here")?;
                PourMilk {
                    vessel,
                    direction,
                    charges,
                }
            }
            (Milk { vessel }, 'g') => {
                let stock = self.milk_options(world).context("no milk to pour")?;
                let direction = std::iter::once(None)
                    .chain(Direction::ALL.into_iter().map(Some))
                    .find(|&d| Self::pour_square(world, d).is_some())
                    .context("nowhere to pour milk")?;
                PourMilk {
                    vessel,
                    direction,
                    charges: stock.charges,
                }
            }
            _ => return Ok(false),
        };
        self.companion = Some(choice);
        Ok(true)
    }

    /// Backspace edits the friendship amount in both clients.
    pub(crate) fn typing_minutes(&self) -> bool {
        matches!(self.companion, Some(CompanionChoice::Pay { .. }))
    }

    pub(super) fn valid_companion(&self, world: &World) -> bool {
        if self.companion.is_none() {
            return world.animal_work().is_none();
        }
        world.native_companions_enabled()
            && self.direction.is_none() == world.animal_work().is_some()
            && self.companion_cursor(world).is_some()
            && *self
                == Self {
                    direction: self.direction,
                    companion: self.companion,
                    ..Self::default()
                }
    }
}

impl Session<'_> {
    pub(super) fn companion_key(&mut self, key: char) -> Result<()> {
        let item = self
            .mobility
            .companion
            .context("missing companion selection")?;
        let world = &self.mission.world;
        let pending = world.animal_work().is_some();
        let (index, len) = self
            .mobility
            .companion_cursor(world)
            .context("invalid companion selection")?;
        if self
            .mobility
            .edit_companion(world, key, item, (index, len))?
        {
            return Ok(());
        }
        if matches!(key, '_' | '\u{1b}') || key == 'n' && !pending {
            if pending {
                self.cancel();
            } else {
                self.mobility.companion = None;
            }
            return Ok(());
        }
        if item == CompanionChoice::Card {
            return self.swipe_card(key);
        }
        if let CompanionChoice::Pay { minutes } = item {
            return self.pay_bot(key, minutes);
        }
        if matches!(
            item,
            CompanionChoice::Reload { .. } | CompanionChoice::Unload { .. }
        ) {
            return self.robot_ammo_key(key, item, (index, len));
        }
        let mut action = String::from("_");
        let mut next = world.clone();
        let notice = if key == 'n' && pending {
            next.cancel_animal_work()?;
            action.push('n');
            Notice::AnimalWorkCancelled
        } else {
            if let Some(dir) = self.mobility.direction {
                action.extend([step_key(dir), item.key()]);
            }
            let destination = match item {
                CompanionChoice::PourMilk {
                    direction, charges, ..
                } => {
                    ensure!(matches!(key, '.' | 'y'), "confirm the pour with .");
                    action.push('g');
                    if let Some(dir) = direction {
                        action.push(step_key(dir));
                    }
                    MobilityMenu::record_choice(&mut action, index, len);
                    action.push('.');
                    let at = MobilityMenu::pour_square(world, direction)
                        .context("invalid pour square")?;
                    Some(MilkUse::Ground { at, charges })
                }
                CompanionChoice::Milk { .. } if key == 'e' => {
                    ensure!(
                        self.mobility
                            .milk_options(world)
                            .is_some_and(|s| s.can_drink),
                        "cannot drink this liquid"
                    );
                    action.push('e');
                    Some(MilkUse::Drink)
                }
                _ => None,
            };
            if let Some(dest) = destination {
                if let Some(dir) = self.mobility.direction {
                    next.start_animal_work(dir, AnimalProduct::Milk, None)?;
                }
                Notice::AnimalWork(next.finish_milking(dest)?)
            } else {
                ensure!(
                    matches!(key, '.' | 'y' | 'x'),
                    "continue or cancel the selected action"
                );
                MobilityMenu::record_choice(&mut action, index, len);
                action.push(if key == 'x' { 'x' } else { '.' });
                match item {
                    CompanionChoice::Battery {
                        action: Some(change),
                    } => {
                        ensure!(key != 'x', "confirm the battery with .");
                        next.change_mech_battery(
                            self.mobility.direction.context("no selected mech")?,
                            change,
                        )?;
                        Notice::MechBattery(change)
                    }
                    CompanionChoice::Battery { action: None } => bail!("no compatible battery"),
                    CompanionChoice::Deactivate => {
                        ensure!(key != 'x', "deactivate the robot with .");
                        let report = next.deactivate_robot(
                            self.mobility.direction.context("no selected robot")?,
                        )?;
                        Notice::RobotShutdown {
                            item: next
                                .map()
                                .catalog()
                                .item_kind(&report.item)
                                .context("unknown robot item")?,
                        }
                    }
                    CompanionChoice::Card
                    | CompanionChoice::Pay { .. }
                    | CompanionChoice::Reload { .. }
                    | CompanionChoice::Unload { .. } => unreachable!(),
                    CompanionChoice::Milk { vessel: None }
                        if !world.native_companion_actions_enabled() =>
                    {
                        bail!("a milk container is required")
                    }
                    CompanionChoice::PourMilk { .. } => unreachable!(),
                    _ => {
                        let (product, vessel) = match item {
                            CompanionChoice::Milk { vessel } => (AnimalProduct::Milk, vessel),
                            _ => (AnimalProduct::Wool, None),
                        };
                        if let Some(dir) = self.mobility.direction {
                            next.start_animal_work(dir, product, vessel)?;
                        } else if let Some(id) = vessel {
                            next.select_milk_vessel(id)?;
                        } else if product == AnimalProduct::Milk {
                            ensure!(
                                world
                                    .animal_work()
                                    .is_some_and(|job| job.remaining_moves > 0),
                                "choose a milk destination"
                            );
                        }
                        Notice::AnimalWork(next.continue_animal_work(if key == 'x' {
                            10
                        } else {
                            u32::MAX
                        })?)
                    }
                }
            }
        };
        if next.hp() == 0 {
            self.mission.phase = Phase::Dead;
        }
        self.mission.world = next;
        self.mission.clear_work_reports();
        self.mission.last = None;
        self.cancel();
        self.notice = Some(notice);
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.push_str(&action);
        self.commit_commands();
        Ok(())
    }
}

impl Session<'_> {
    /// Committing the row is BN's yes answer. Without the card, BN names
    /// it and nothing else happens, so the replay records nothing.
    fn swipe_card(&mut self, key: char) -> Result<()> {
        ensure!(matches!(key, '.' | 'y'), "swipe the card with .");
        let dir = self.mobility.direction.context("no selected robot")?;
        let card = self
            .mission
            .world
            .robot_card(dir)
            .context("no robot to activate")?;
        if card.item.is_none() {
            self.cancel();
            self.notice = Some(Notice::RobotCard(card));
            return Ok(());
        }
        let mut next = self.mission.world.clone();
        let card = next.swipe_robot_card(dir)?;
        if next.hp() == 0 {
            self.mission.phase = Phase::Dead;
        }
        self.mission.world = next;
        self.mission.clear_work_reports();
        self.mission.last = None;
        self.cancel();
        self.notice = Some(Notice::RobotCard(card));
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.extend(['_', step_key(dir), '-', '.']);
        self.commit_commands();
        Ok(())
    }
}

impl Session<'_> {
    /// BN takes no time for a payment. Without cash it only says so, and
    /// an amount of zero cancels silently, so the replay records nothing.
    /// A payment records its amount in digits, never the prefill.
    fn pay_bot(&mut self, key: char, minutes: Option<u64>) -> Result<()> {
        ensure!(matches!(key, '.' | 'y'), "pay with .");
        let dir = self.mobility.direction.context("no selected robot")?;
        let offer = self
            .mission
            .world
            .bot_payment(dir)
            .context("no robot to pay")?;
        let minutes = minutes.unwrap_or(offer.max_minutes).min(offer.max_minutes);
        if offer.cents == 0 || minutes == 0 {
            self.cancel();
            self.notice = (offer.cents == 0).then_some(Notice::BotPayment(offer));
            return Ok(());
        }
        let mut next = self.mission.world.clone();
        let report = next.pay_robot(dir, minutes)?;
        self.mission.world = next;
        self.mission.clear_work_reports();
        self.mission.last = None;
        self.cancel();
        self.notice = Some(Notice::BotPayment(report));
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.extend(['_', step_key(dir), '-']);
        self.commands.push_str(&minutes.to_string());
        self.commands.push('.');
        self.commit_commands();
        Ok(())
    }
}

impl Session<'_> {
    /// BN reloads and unloads for 100 moves. With nothing to load, BN only
    /// says why, so the replay records nothing. A commit records the row
    /// as `_`, the direction, `-`, the cursor steps and `.`.
    fn robot_ammo_key(
        &mut self,
        key: char,
        item: CompanionChoice,
        (index, len): (usize, usize),
    ) -> Result<()> {
        ensure!(matches!(key, '.' | 'y'), "confirm the robot ammo with .");
        let dir = self.mobility.direction.context("no selected robot")?;
        let preview = self
            .mission
            .world
            .robot_reload(dir)
            .context("no robot to reload")?;
        let slot = |s: u8| {
            preview
                .slots
                .get(usize::from(s))
                .context("unknown ammo slot")
        };
        let mut next = self.mission.world.clone();
        let change = match item {
            CompanionChoice::Reload { pick: None } => {
                self.cancel();
                self.notice = Some(Notice::RobotAmmoRefused {
                    full: preview.full(),
                });
                return Ok(());
            }
            CompanionChoice::Reload { pick: Some((s, a)) } => {
                let slot = slot(s)?;
                let ammo = slot.carried.get(usize::from(a)).context("unknown ammo")?;
                next.reload_robot(dir, &slot.slot, &ammo.id)?
            }
            CompanionChoice::Unload { pick: (s, a) } => {
                let slot = slot(s)?;
                let ammo = slot.ammo.get(usize::from(a)).context("unknown ammo")?;
                next.unload_robot(dir, &slot.slot, &ammo.id)?
            }
            _ => bail!("not a robot ammo row"),
        };
        let ammo = next
            .map()
            .catalog()
            .item_kind(&change.id)
            .context("unknown robot ammo")?;
        if next.hp() == 0 {
            self.mission.phase = Phase::Dead;
        }
        self.mission.world = next;
        self.mission.clear_work_reports();
        self.mission.last = None;
        self.cancel();
        self.notice = Some(Notice::RobotAmmo {
            item: ammo,
            count: change.count,
            unloaded: change.unloaded,
        });
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        let mut action = String::from("_");
        action.extend([step_key(dir), '-']);
        MobilityMenu::record_choice(&mut action, index, len);
        action.push('.');
        self.commands.push_str(&action);
        self.commit_commands();
        Ok(())
    }
}
