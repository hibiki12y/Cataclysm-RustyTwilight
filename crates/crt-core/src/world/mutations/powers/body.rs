//! Hibernation, grazing, nectar, the antennae sense, the flying wings and the
//! chimera shell (BN `mutation.cpp`, `character.cpp`, `iexamine.cpp`,
//! `avatar_action.cpp`, `trapfunc.cpp`).
//!
//! These powers have no upkeep, so the only saved state is which of them are
//! switched on and whether the armor has changed its form.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use super::super::super::{consumption::Serving, gates, Dose, World};
use super::super::Mutations;
use crate::{random::Random, Catalog, Cell, Item, NeedsRates, Point, MOVES_PER_TURN};

const SUBDERMAL: &str = "SUBDERMALARMOR";
const CHIMERA: &str = "CHIMERAARMOR";
/// BN `transform.moves` of both armor forms.
const MORPH_MOVES: u32 = 100;
/// BN `you.moves -= 400` of a mouthful of grass or brush.
const GRAZE_MOVES: u32 = 400;
/// BN `to_moves<int>( 30_seconds )`.
const NECTAR_MOVES: u32 = 30 * MOVES_PER_TURN;
const POPPY_FATIGUE: i32 = 20;
/// BN `add_effect( effect_pkill2, 7_minutes )`.
const POPPY_RELIEF_SECONDS: u32 = 7 * 60;
const POPPY_ADDICTION_ODDS: u64 = 20;
/// BN `fall_asleep( 7_days )` and then `fall_asleep( 10_hours )`, which adds
/// to the running sleep.
const HIBERNATION: u32 = (7 * 24 + 10) * 3600 * MOVES_PER_TURN;
/// BN `fall_asleep( 10_hours )` when the body is not full.
const PLAIN_SLEEP: u32 = 10 * 3600 * MOVES_PER_TURN;
/// Distance of the `GROUNDED_SONAR` vision of the antennae.
const SONAR_RANGE: u16 = 5;
/// BN `falling_damage_multiplier` of every pair of wings.
const WING_FALL: f64 = 0.75;
const WINGS: [&str; 4] = ["WINGS_INSECT", "WINGS_BIRD", "WINGS_BAT", "WINGS_BUTTERFLY"];

/// A power that is switched on and off, or a shell that changes its form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BodyPower {
    Hibernate,
    Ruminant,
    Grazer,
    Proboscis,
    BeakHum,
    WingsBird,
    WingsBat,
    WingsButterfly,
}

impl BodyPower {
    pub const ALL: [Self; 8] = [
        Self::Hibernate,
        Self::Ruminant,
        Self::Grazer,
        Self::Proboscis,
        Self::BeakHum,
        Self::WingsBird,
        Self::WingsBat,
        Self::WingsButterfly,
    ];

    /// The BN id of the trait.
    pub fn id(self) -> &'static str {
        match self {
            Self::Hibernate => "HIBERNATE",
            Self::Ruminant => "RUMINANT",
            Self::Grazer => "GRAZER",
            Self::Proboscis => "PROBOSCIS",
            Self::BeakHum => "BEAK_HUM",
            Self::WingsBird => "WINGS_BIRD",
            Self::WingsBat => "WINGS_BAT",
            Self::WingsButterfly => "WINGS_BUTTERFLY",
        }
    }

    /// Stamina that switching on and each flight costs.
    pub fn stamina(self) -> u32 {
        match self {
            Self::WingsBird => 100,
            Self::WingsBat => 150,
            Self::WingsButterfly => 125,
            _ => 0,
        }
    }
}

/// The two forms of the armor that changes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShellForm {
    Subdermal,
    Chimera,
}

/// What grazing found under the survivor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Meal {
    Underbrush,
    Grass,
}

impl Meal {
    fn item(self) -> &'static str {
        match self {
            Self::Underbrush => "underbrush",
            Self::Grass => "grass",
        }
    }
}

/// What a drink of nectar did.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NectarReport {
    pub poppy: bool,
    /// The one in twenty draw of a painkiller addiction came up. BN adds one
    /// level of `PKILLER`; CRT has no addictions yet.
    pub addicted: bool,
    /// The body did not take the nectar, as with a proboscis: it is not a
    /// drink. The time passed all the same.
    pub refused: bool,
}

/// The saved part. Both sets stay empty for a game without these powers.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct BodyState {
    /// Powers that are switched on, by trait id.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    on: BTreeSet<String>,
    /// The form of the armor that the history holds, if it shows the other.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    morphed: BTreeSet<String>,
    /// When the armor changed its form, in order. A replayed dose history
    /// needs the form of each dose.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    changes: Vec<u64>,
    /// The draws of these powers. The mutation stream belongs to the doses,
    /// and a replayed history must end on its saved state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rolls: Option<Random>,
}

fn partner(id: &str) -> Option<&'static str> {
    match id {
        SUBDERMAL => Some(CHIMERA),
        CHIMERA => Some(SUBDERMAL),
        _ => None,
    }
}

impl BodyState {
    pub(in crate::world) fn is_empty(&self) -> bool {
        self.on.is_empty()
            && self.morphed.is_empty()
            && self.changes.is_empty()
            && self.rolls.is_none()
    }

    /// A power that a BN save left switched on.
    pub(in crate::world) fn resume(&mut self, id: &str) {
        if BodyPower::ALL.iter().any(|p| p.id() == id) {
            self.on.insert(id.into());
        }
    }

    pub(in crate::world) fn changes(&self) -> &[u64] {
        &self.changes
    }

    pub(in crate::world) fn same_shell(&self, other: &Self) -> bool {
        self.morphed == other.morphed && self.changes == other.changes
    }

    /// While the gained mutations are replayed, stand for an armor that has
    /// changed with the form that forbids less. Otherwise a mutation that the
    /// survivor gained in that form would be refused.
    pub(in crate::world) fn replaying(&self, active: &mut BTreeSet<String>) {
        if !self.changes.is_empty() && (active.remove(SUBDERMAL) || active.contains(CHIMERA)) {
            active.insert(CHIMERA.into());
        }
    }

    /// Show the present form and drop what the survivor no longer has.
    pub(in crate::world) fn settle(
        &mut self,
        active: &mut BTreeSet<String>,
        held: impl Fn(&str) -> bool,
    ) {
        self.morphed.retain(|id| partner(id).is_some() && held(id));
        if let Some(shell) = [SUBDERMAL, CHIMERA].into_iter().find(|id| held(id)) {
            let forms = [active.remove(SUBDERMAL), active.remove(CHIMERA)];
            if forms.contains(&true) {
                let other = partner(shell).filter(|_| self.morphed.contains(shell));
                active.insert(other.unwrap_or(shell).into());
            }
        }
        self.on.retain(|id| active.contains(id));
    }

    pub(in crate::world) fn check(&self, elapsed: u64) -> Result<()> {
        ensure!(
            self.morphed.len() <= 1
                && (self.morphed.is_empty() || !self.changes.is_empty())
                && self.changes.windows(2).all(|w| w[0] < w[1])
                && self.changes.last().map_or(true, |&at| at < elapsed)
                && self
                    .on
                    .iter()
                    .all(|id| BodyPower::ALL.iter().any(|p| p.id() == id)),
            "invalid body powers"
        );
        Ok(())
    }
}

impl Mutations {
    /// Change the armor at the time `at`, in play or in a replayed history.
    pub(in crate::world) fn change_shell(&mut self, data: &Catalog, at: u64) -> Result<()> {
        let shown = [SUBDERMAL, CHIMERA]
            .into_iter()
            .find(|&id| self.active.contains(id))
            .context("no changing armor")?;
        let held = partner(shown).expect("a form");
        if !self.body_powers.morphed.remove(held) {
            self.body_powers.morphed.insert(shown.into());
        }
        self.body_powers.changes.push(at);
        self.update(data);
        Ok(())
    }

    fn body_draw(&mut self, sides: u64) -> u64 {
        let seed = Random(self.rolls.0 ^ 0x626f_6479);
        self.body_powers.rolls.get_or_insert(seed).below(sides)
    }
}

impl<'a> World<'a> {
    /// Whether this game has the body powers.
    pub fn body_powers_enabled(&self) -> bool {
        self.in_wave(gates::SM_MUTATION_BODY_POWERS) && self.mutations_enabled()
    }

    fn has_body_trait(&self, id: &str) -> bool {
        self.body_powers_enabled() && self.has_mutation(id)
    }

    /// The switchable powers that the survivor has.
    pub fn body_powers(&self) -> impl Iterator<Item = BodyPower> + '_ {
        BodyPower::ALL
            .into_iter()
            .filter(|p| self.has_body_trait(p.id()))
    }

    pub fn body_power_on(&self, power: BodyPower) -> bool {
        self.has_body_trait(power.id())
            && self
                .mutations
                .as_ref()
                .is_some_and(|s| s.body_powers.on.contains(power.id()))
    }

    fn stamina_allows(&self, power: BodyPower) -> bool {
        power.stamina() == 0
            || self
                .survivor
                .is_some_and(|s| s.stamina > 1000 && s.stamina >= power.stamina())
    }

    /// Switch a power on or off. BN takes no time for it.
    pub fn toggle_body_power(&mut self, power: BodyPower) -> Result<()> {
        ensure!(
            self.hp > 0 && self.has_body_trait(power.id()),
            "no such power"
        );
        let on = self.body_power_on(power);
        ensure!(on || self.stamina_allows(power), "too exhausted");
        self.clear_action_feedback();
        if !on {
            self.spend_stamina(power.stamina());
        }
        let state = &mut self.mutations.as_mut().expect("enabled").body_powers;
        if on {
            state.on.remove(power.id());
        } else {
            state.on.insert(power.id().into());
        }
        Ok(())
    }

    pub(in crate::world) fn spend_stamina(&mut self, cost: u32) {
        if let Some(survivor) = self.survivor.as_mut().filter(|_| cost > 0) {
            survivor.stamina = survivor.stamina.saturating_sub(cost);
        }
    }

    /// The form of the changing armor, if the survivor has one.
    pub fn shell_form(&self) -> Option<ShellForm> {
        if self.has_body_trait(SUBDERMAL) {
            Some(ShellForm::Subdermal)
        } else if self.has_body_trait(CHIMERA) {
            Some(ShellForm::Chimera)
        } else {
            None
        }
    }

    /// BN `transform`: change one armor for the other. It costs 100 moves.
    pub fn morph_shell(&mut self) -> Result<()> {
        ensure!(self.hp > 0, "nobody is left to change");
        self.shell_form().context("no changing armor")?;
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        let data = next.map.catalog();
        let moves = next.elapsed_cost(MORPH_MOVES);
        let at = next.elapsed_moves;
        let state = next.mutations.as_mut().context("mutations disabled")?;
        state.change_shell(data, at)?;
        next.resize_mutation_health();
        next.displace_mutation_gear();
        next.invalidate_visibility();
        next.advance_time(moves)?;
        next.observe();
        *self = next;
        Ok(())
    }

    fn grazes(&self) -> (bool, bool) {
        (
            self.body_power_on(BodyPower::Ruminant),
            self.body_power_on(BodyPower::Grazer),
        )
    }

    /// What grazing here would eat, or why it cannot, in BN's order.
    pub fn graze_preview(&self) -> Result<Meal> {
        let (ruminant, grazer) = self.grazes();
        ensure!(
            self.hp > 0 && self.needs().is_some() && (ruminant || grazer),
            "grazing is not switched on"
        );
        // Only a settlement keeps changed ground in a save.
        ensure!(self.settlement_enabled(), "the ground here cannot change");
        let ground = self.map.at(self.player).context("outside the map")?.terrain;
        let meal = match ground.id.as_str() {
            "t_underbrush" | "t_shrub" => Meal::Underbrush,
            "t_grass" | "t_grass_long" | "t_grass_tall" if grazer => Meal::Grass,
            "t_grass_golf" if grazer => anyhow::bail!("This grass is too short to graze."),
            "t_grass_dead" if grazer => {
                anyhow::bail!("This grass is dead and too mangled for you to graze.")
            }
            "t_grass_white" if grazer => {
                anyhow::bail!("This grass is tainted with paint and thus inedible.")
            }
            _ => anyhow::bail!("there is nothing to graze here"),
        };
        let kind = self
            .map
            .catalog()
            .item_kind(meal.item())
            .context("no such food")?;
        let kcal = self.serving_stats(kind, true).context("no such food")?;
        let needs = self.needs().expect("checked");
        ensure!(
            needs.stored_kcal <= needs.healthy_kcal - kcal.effective_kcal(),
            "You're too full to graze."
        );
        Ok(meal)
    }

    /// BN `avatar_action::eat_here`.
    pub fn graze(&mut self) -> Result<Meal> {
        let meal = self.graze_preview()?;
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        let data = next.map.catalog();
        let mut cell: Cell<'a> = next.map.at(next.player).context("outside the map")?;
        let after = match cell.terrain.id.as_str() {
            "t_grass_tall" => "t_grass_long",
            "t_grass_long" => "t_grass",
            "t_grass" => "t_dirt",
            _ => "t_grass",
        };
        cell.terrain = data.terrain(after).context("missing terrain")?;
        let at = next.player;
        next.edit_site(at, cell);
        let kind = data.item_kind(meal.item()).context("no such food")?;
        let (meal_moves, _) = next.eat_from_plant(kind)?;
        let moves = next.elapsed_cost(GRAZE_MOVES + meal_moves);
        next.advance_time(moves)?;
        next.observe();
        *self = next;
        Ok(meal)
    }

    /// BN `Character::eat` of what a plant gives: the moves of the meal and
    /// whether the body took it. A refused meal costs no time of its own.
    fn eat_from_plant(&mut self, kind: Item) -> Result<(u32, bool)> {
        let stats = self.serving_stats(kind, true).context("no such food")?;
        if self.refusal(&Serving::fresh(kind, stats, 0)).is_some() {
            return Ok((0, false));
        }
        let moves = self.consume_moves(kind);
        self.ingest_serving(kind, stats, 0);
        Ok((moves, true))
    }

    /// Whether the body would not take what grazing here eats.
    pub fn graze_refused(&self) -> bool {
        self.graze_preview().is_ok_and(|meal| {
            let kind = self.map.catalog().item_kind(meal.item());
            kind.and_then(|kind| Some((kind, self.serving_stats(kind, true)?)))
                .is_some_and(|(kind, stats)| {
                    self.refusal(&Serving::fresh(kind, stats, 0)).is_some()
                })
        })
    }

    /// The season, spring being 0.
    fn flower_season(&self) -> usize {
        let calendar = self
            .settlement
            .as_ref()
            .map(|s| s.calendar)
            .or_else(|| self.environment.as_ref().map(|e| e.calendar));
        calendar.map_or(0, |c| c.at(self.elapsed_moves).season as usize)
    }

    /// Whether the plant on this square has nectar now. True for a poppy.
    fn nectar_plant(&self, at: Point) -> Option<bool> {
        let cell = self.map.at(at)?;
        let (action, site) = match cell.furniture.filter(|f| f.site.examine.is_some()) {
            Some(f) => (f.site.examine.as_deref(), &f.site),
            None => (cell.terrain.site.examine.as_deref(), &cell.terrain.site),
        };
        let season = self.flower_season();
        let alive = season != 3;
        match action? {
            "flower_poppy" if alive => Some(true),
            "flower_dahlia" if alive => Some(false),
            "harvest_furn_nectar" | "harvest_ter_nectar" => {
                (site.nectar & (1 << season) != 0).then_some(false)
            }
            _ => None,
        }
    }

    /// BN `can_drink_nectar` and the flower at `at`, which must be in reach.
    /// While it holds, BN drinks from a dahlia or a flower of nectar instead
    /// of picking it.
    pub fn nectar_ready(&self, at: Point) -> bool {
        self.nectar_refusal(at).is_ok()
    }

    pub fn nectar_refusal(&self, at: Point) -> Result<()> {
        ensure!(
            self.hp > 0
                && (self.body_power_on(BodyPower::Proboscis)
                    || self.body_power_on(BodyPower::BeakHum)),
            "no beak or proboscis is switched on"
        );
        ensure!(
            self.player.x.abs_diff(at.x) <= 1 && self.player.y.abs_diff(at.y) <= 1,
            "that is out of reach"
        );
        self.nectar_plant(at)
            .context("there is no nectar to drink there")?;
        let data = self.map.catalog();
        let kind = data.item_kind("nectar").context("no nectar")?;
        let kcal = self.serving_stats(kind, true).context("no nectar")?;
        let needs = self.needs().context("no needs")?;
        ensure!(
            needs.healthy_kcal - needs.stored_kcal > kcal.effective_kcal(),
            "you are too full to drink"
        );
        let masked = self.worn_armor_ids().any(|id| {
            self.instance(id).is_some_and(|i| {
                self.respirator(i.kind).is_some()
                    || self.armor_stats(i.kind).is_some_and(|a| a.covers_mouth())
            })
        });
        ensure!(!masked, "something covers your mouth");
        Ok(())
    }

    /// BN `drink_nectar` and the drink of `flower_poppy`. The flower stays.
    pub fn drink_nectar(&mut self, at: Point) -> Result<NectarReport> {
        self.nectar_refusal(at)?;
        let mut report = NectarReport {
            poppy: self.nectar_plant(at) == Some(true),
            addicted: false,
            refused: false,
        };
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        let data = next.map.catalog();
        let kind = data.item_kind("nectar").context("no nectar")?;
        let (meal_moves, taken) = next.eat_from_plant(kind)?;
        report.refused = !taken;
        if report.poppy {
            let needs = next.needs.as_mut().context("no needs")?;
            needs.fatigue = needs.fatigue.saturating_add(POPPY_FATIGUE);
            if next.ailments_enabled() {
                next.take_dose(Dose {
                    id: "pkill2",
                    seconds: POPPY_RELIEF_SECONDS,
                    ..Dose::default()
                })?;
            }
            let state = next.mutations.as_mut().context("mutations disabled")?;
            report.addicted = state.body_draw(POPPY_ADDICTION_ODDS) == 0;
        }
        let moves = next.elapsed_cost(NECTAR_MOVES + meal_moves);
        next.advance_time(moves)?;
        next.observe();
        *self = next;
        Ok(report)
    }

    /// Whether BN would enter a hibernation of seven days now.
    pub fn hibernation_ready(&self) -> bool {
        self.body_power_on(BodyPower::Hibernate)
            && self
                .needs()
                .is_some_and(|n| n.stored_kcal * 10 > n.healthy_kcal * 9 && n.thirst < 120)
    }

    /// Lie down to hibernate. A body that is not full sleeps ten hours, as in
    /// BN. Returns whether the long sleep began.
    pub fn hibernate(&mut self) -> Result<bool> {
        ensure!(
            self.body_power_on(BodyPower::Hibernate),
            "hibernation is not switched on"
        );
        let long = self.hibernation_ready();
        let moves = if long { HIBERNATION } else { PLAIN_SLEEP };
        if self.sleep_rules() {
            // BN calls fall_asleep directly, without the 25-hour prompt cap
            // or the half-hour falling-asleep rolls.
            self.sleep_for(moves / MOVES_PER_TURN)?;
        } else {
            self.sleep(moves)?;
        }
        Ok(long)
    }

    /// BN `is_hibernating`.
    pub fn is_hibernating(&self) -> bool {
        self.needs()
            .is_some_and(|n| n.sleeping && n.stored_kcal * 2 > n.healthy_kcal && n.thirst <= 240)
            && self.body_power_on(BodyPower::Hibernate)
    }

    /// Hunger and thirst advance much more slowly in hibernation.
    pub(in crate::world) fn hibernation_rates(&self, rates: &mut NeedsRates) {
        if self.is_hibernating() {
            rates.hunger /= 2.;
            rates.thirst /= 14.;
        }
    }

    /// Whether the antennae feel a creature on a square that is out of sight.
    pub fn antennae_sense(&self, at: Point) -> bool {
        self.has_body_trait("ANTENNAE")
            && self.player.x.abs_diff(at.x) <= SONAR_RANGE
            && self.player.y.abs_diff(at.y) <= SONAR_RANGE
            && !self.can_see(at)
            && (self
                .monsters()
                .iter()
                .any(|m| m.position == at && !m.has_monster_flag("FLIES"))
                || self.npc_at(at).is_some_and(|n| n.alive()))
    }

    /// Wings that are switched on and can carry the survivor over open air.
    pub fn flying(&self) -> Option<BodyPower> {
        [
            BodyPower::WingsBird,
            BodyPower::WingsBat,
            BodyPower::WingsButterfly,
        ]
        .into_iter()
        .find(|&p| self.body_power_on(p) && self.survivor.is_some_and(|s| s.stamina > 1000))
    }

    /// What wings make of the damage of a fall.
    pub(in crate::world) fn wing_fall_factor(&self) -> f64 {
        if WINGS.iter().any(|id| self.has_body_trait(id)) {
            WING_FALL
        } else {
            1.
        }
    }

    /// BN `can_fly` and the wings of `trapfunc::ledge`: whether the fall ends
    /// without any harm. Flying costs the stamina of the wings once more.
    pub(in crate::world) fn wings_break_fall(&mut self) -> bool {
        if let Some(power) = self.flying() {
            self.spend_stamina(power.stamina());
            return true;
        }
        if self.has_body_trait("WINGS_BIRD") {
            return true;
        }
        self.has_body_trait("WINGS_BUTTERFLY")
            && self.mutations.as_mut().is_some_and(|s| s.body_draw(2) == 0)
    }
}

#[cfg(test)]
mod tests;
