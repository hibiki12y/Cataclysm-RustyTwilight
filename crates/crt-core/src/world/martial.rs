//! Known styles, the selected attack, per-turn guards and one counter per turn.
//! Counterattacks share ordinary melee, buff triggers and death handling.

mod blocking;
mod buffs;
mod conditions;
pub(super) use blocking::Guard;
mod effects;
mod requirements;
mod selection;
pub use buffs::ActiveBuff;
pub(super) use buffs::Bonuses;
pub(super) use selection::Trigger;
fn no_guards(n: &u16) -> bool {
    *n == 0
}

use super::{
    disturbed::{Disturbed, WorkSpan},
    gates, Item, Outcome, World, MOVES_PER_TURN,
};
use crate::{DamageType, DamageUnit, Direction, MartialStyle, Technique};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Arts {
    rules: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    requirements: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selection: Option<selection::Selection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blocking: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    conditions: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    technique_checks: Option<u64>,
    unarmed: u8,
    known: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    manuals: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    study_moves: std::collections::BTreeMap<String, u32>,
    /// A chapter that something disturbed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unread: Option<Unread>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    keep_hands_free: bool,
    style: Option<String>,
    attack: Option<String>,
    guarded: Option<u64>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    buffs: std::collections::BTreeMap<String, buffs::Stack>,
    #[serde(default, skip_serializing_if = "no_guards")]
    extra_guards: u16,
    countered: Option<u64>,
    pub(super) last_counter: Option<String>,
}

/// BN keeps `ACT_READ` in its backlog and takes it up again when the same
/// book is opened.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Unread {
    book: u64,
    span: WorkSpan,
}

impl Arts {
    /// The record of a body with this unarmed skill and these styles.
    pub(in crate::world) fn unarmed(&self) -> u8 {
        self.unarmed
    }

    pub(in crate::world) fn styles(&self) -> impl Iterator<Item = &String> {
        self.known.iter()
    }

    /// The record of a body with this unarmed skill and these styles.
    pub(in crate::world) fn for_body(&self, unarmed: u8, known: BTreeSet<String>) -> Self {
        let mut next = self.clone();
        next.unarmed = unarmed;
        next.known = known;
        next.manuals.clear();
        next.study_moves.clear();
        next.unread = None;
        next.keep_hands_free = false;
        next.style = None;
        next.attack = None;
        next.guarded = None;
        next.buffs.clear();
        next.extra_guards = 0;
        next.countered = None;
        next.last_counter = None;
        next
    }
}

impl<'a> World<'a> {
    pub fn enable_martial_arts(&mut self, unarmed: u8, styles: &[&str]) -> Result<()> {
        ensure!(
            self.combat_enabled()
                && self.arts.is_none()
                && self.elapsed_moves == 0
                && self.hp > 0
                && unarmed <= 10,
            "expected a new combat survivor"
        );
        let data = self.map.catalog();
        let mut known = BTreeSet::new();
        for &id in styles {
            ensure!(data.martial_style(id).is_some(), "unknown martial art {id}");
            known.insert(id.to_owned());
        }
        let melee = self.survivor.expect("combat").melee;
        known.extend(
            data.martial_styles()
                .filter(|s| s.autolearn_melee.is_some_and(|level| level <= melee))
                .map(|s| s.id.clone()),
        );
        let mut rules = data.art_hash()?;
        if self.in_wave(gates::COMBAT_KNOCKBACK) {
            rules = data.knockback_hash(rules)?;
        }
        self.arts = Some(Arts {
            rules,
            requirements: None,
            selection: None,
            blocking: None,
            conditions: None,
            technique_checks: None,
            known,
            manuals: BTreeSet::new(),
            study_moves: Default::default(),
            unread: None,
            unarmed,
            keep_hands_free: false,
            style: None,
            attack: None,
            guarded: None,
            buffs: Default::default(),
            extra_guards: 0,
            countered: None,
            last_counter: None,
        });
        Ok(())
    }

    pub fn knows_style(&self, id: &str) -> bool {
        self.arts
            .as_ref()
            .is_some_and(|arts| arts.known.contains(id))
    }

    /// ACT_TRAIN adds the style without selecting it, consuming a book
    /// or resetting the current attack and stance.
    pub(super) fn finish_style_lesson(&mut self, id: &str) -> Result<()> {
        ensure!(
            self.map.catalog().martial_style(id).is_some(),
            "unknown martial art"
        );
        let arts = self.arts.as_mut().context("martial arts disabled")?;
        ensure!(arts.known.insert(id.to_owned()), "style already known");
        Ok(())
    }

    /// The style that a carried manual teaches.
    pub fn martial_manual(&self, id: u64) -> Option<&'a MartialStyle> {
        self.arts.as_ref()?;
        let book = self.instance(id).filter(|it| it.position.is_none())?;
        let data = self.map.catalog();
        let style = data.definition_for_item(book.kind)?.martial_art.as_deref();
        data.martial_style(style?)
    }

    /// Read a carried manual for one chapter. An interrupted chapter
    /// advances the clock but never grants the style or consumes the book.
    pub fn study_martial_manual(&mut self, id: u64) -> Result<bool> {
        let book = self
            .instance(id)
            .filter(|it| it.position.is_none())
            .context("carry a martial arts manual")?;
        let def = self
            .map
            .catalog()
            .definition_for_item(book.kind)
            .context("unknown book")?;
        let style = def
            .martial_art
            .as_deref()
            .and_then(|s| self.map.catalog().martial_style(s))
            .context("not a martial arts manual")?;
        self.ensure_focus()?;
        let arts = self.arts.as_ref().context("martial arts disabled")?;
        ensure!(
            self.hp > 0 && !arts.known.contains(&style.id),
            "style already known"
        );
        ensure!(
            !self.studying_style(&style.id),
            "already studying this style with a teacher"
        );
        ensure!(!self.too_dark_to_read(), "too dark to read");
        let moves = u32::from(def.study_minutes.unwrap_or(10))
            .checked_mul(self.lit_reading_minute(0))
            .context("study time overflow")?;
        // At another pace the chapter begins anew.
        let unread = arts.unread;
        let unread = unread.filter(|it| it.book == id && it.span.moves() == moves);
        let span = match unread {
            Some(unread) => unread.span.resumed(self.elapsed_moves),
            None => WorkSpan::new(self.elapsed_moves, moves),
        };
        self.read_manual_chapter(id, span)
    }

    pub(super) fn read_manual_chapter(&mut self, id: u64, mut span: WorkSpan) -> Result<bool> {
        let style = self.martial_manual(id).context("unknown book")?;
        let book = self.instance(id).context("unknown book")?;
        let def = self.map.catalog().definition_for_item(book.kind);
        let def = def.context("unknown book")?;
        // A chapter that began with a memory coprocessor stays short when the
        // implant stops during it.
        let moves = span.moves();
        let plain = u32::from(def.study_minutes.unwrap_or(10)) * 60 * MOVES_PER_TURN;
        let timed =
            self.reads_at_own_pace() || self.memory_coprocessor().is_some() || moves != plain;
        let learned = self.read_chapter(&mut span)?;
        let keeps = self.in_wave(gates::LOST_WORK_ASKS);
        let arts = self.arts.as_mut().expect("enabled");
        if !learned {
            if keeps {
                arts.unread = Some(Unread { book: id, span });
            }
            self.pause_work(Disturbed::Manual { book: id, span });
        } else {
            arts.unread = arts.unread.filter(|it| it.book != id);
            arts.known.insert(style.id.clone());
            arts.manuals.insert(def.id.clone());
            if timed {
                arts.study_moves.insert(def.id.clone(), moves);
            }
        }
        Ok(learned)
    }

    pub fn known_styles(&self) -> impl Iterator<Item = &'a MartialStyle> + '_ {
        let data = self.map.catalog();
        // Keep numbered choices stable when the built-in kicking stance is added.
        let kicks = self.martial_conditions_enabled();
        // BN's picker offers the styles of `bio_cqb` instead while it runs.
        let cqb = self.cqb_styles_open();
        self.arts
            .iter()
            .flat_map(|a| a.known.iter())
            .filter(move |name| !cqb && (!kicks || *name != "style_kicks"))
            .map(String::as_str)
            .chain(CQB_STYLES.into_iter().filter(move |_| cqb))
            .filter_map(|name| data.martial_style(name))
            .chain(kicks.then(|| data.martial_style("style_kicks")).flatten())
    }
    pub fn martial_style(&self) -> Option<&'a MartialStyle> {
        let arts = self.arts.as_ref()?;
        let id = arts.style.as_deref()?;
        // A style of `bio_cqb` goes away with the implant's power.
        if !arts.known.contains(id) && CQB_STYLES.contains(&id) && !self.cqb_styles_open() {
            return None;
        }
        self.map.catalog().martial_style(id)
    }

    fn cqb_styles_open(&self) -> bool {
        self.combat_bionics() && self.bionic_active("bio_cqb")
    }

    /// BN `selected_style_check`: a style that only `bio_cqb` gave is dropped
    /// when the implant is switched off.
    pub(super) fn drop_cqb_style(&mut self) {
        if let Some(arts) = &mut self.arts {
            if arts
                .style
                .as_deref()
                .is_some_and(|s| CQB_STYLES.contains(&s) && !arts.known.contains(s))
            {
                arts.style = None;
                arts.attack = None;
                arts.buffs.clear();
                arts.last_counter = None;
            }
        }
    }

    /// BN leaves a conjured weapon in the pack when this preference is on.
    pub fn keep_hands_free(&self) -> bool {
        self.arts.as_ref().is_some_and(|arts| arts.keep_hands_free)
    }

    /// Changing this preference leaves the current weapon and stance alone.
    pub fn set_keep_hands_free(&mut self, enabled: bool) -> Result<()> {
        ensure!(self.hp > 0, "survivor is dead");
        self.arts
            .as_mut()
            .context("martial arts disabled")?
            .keep_hands_free = enabled;
        Ok(())
    }

    pub fn set_martial_style(&mut self, id: Option<&str>) -> Result<()> {
        let cqb = self.cqb_styles_open();
        let bn_default = self.in_wave(gates::COMBAT_AUTO_TECHNIQUES);
        let arts = self.arts.as_mut().context("martial arts disabled")?;
        ensure!(
            self.hp > 0
                && id.map_or(true, |s| arts.known.contains(s)
                    || cqb && CQB_STYLES.contains(&s)),
            "unlearned style"
        );
        if arts.style.as_deref() != id {
            arts.buffs.clear();
        }
        arts.style = id.map(str::to_owned);
        let fixed = arts.attack.take().is_some();
        if let Some(selection) = &mut arts.selection {
            // A fixed move of the old style ends in the default of BN.
            selection.automatic = bn_default && (selection.automatic || fixed);
        }
        arts.last_counter = None;
        self.reset_aim();
        Ok(())
    }

    fn style_weapon(&self, style: &MartialStyle, w: Item) -> bool {
        style.allow_melee
            || style.weapons.contains(self.item_id(w))
            || self
                .item_definition(w)
                .is_some_and(|i| !style.weapon_category.is_disjoint(&i.weapon_categories))
    }

    fn weapon_cut(&self, weapon: Item) -> u16 {
        let level = self
            .preferred_gear_id(weapon)
            .and_then(|id| self.weapon_condition(id))
            .map_or(0, |c| c.level);
        if let Some(attack) = self.preview_weapon_attack(weapon) {
            return attack.amount(DamageType::Cut, level);
        }
        self.item_definition(weapon)
            .filter(|d| d.edge_type() == DamageType::Cut)
            .map_or(0, |d| d.cutting_at_level(level))
    }

    fn eligible(
        &self,
        style: &MartialStyle,
        t: &Technique,
        weapon: Option<Item>,
        now: u64,
    ) -> bool {
        if !self.technique_supported(t) {
            return false;
        }
        if self.technique_checks_enabled() {
            return self.character_meets_requirements(style, t, weapon, now)
                && (t.selection.miss_recovery || t.grab_break || self.working_arms() > 0)
                && (!t.effects.take_weapon || self.unarmed_strike(weapon));
        }
        self.character_meets_requirements(style, t, weapon, now)
    }

    fn character_meets_requirements(
        &self,
        style: &MartialStyle,
        t: &Technique,
        weapon: Option<Item>,
        now: u64,
    ) -> bool {
        let Some(a) = &self.arts else { return false };
        if self.technique_skill(a.unarmed) < t.unarmed
            || !self.survivor.is_some_and(|s| s.melee >= t.melee)
        {
            return false;
        }
        if self.martial_techniques_enabled() && !self.meets_technique_requirements(t, weapon, now) {
            return false;
        }
        if self.martial_conditions_enabled() {
            let ready = if self.technique_checks_enabled() {
                t.known_requirements
            } else {
                (!t.effects.take_weapon || weapon.is_none())
                    && (t.selection.miss_recovery || t.grab_break || self.working_arms() > 0)
            };
            return ready
                && self.martial_weapon_allowed(
                    style,
                    weapon,
                    t.unarmed_allowed,
                    t.unarmed_weapons_allowed,
                    t.melee_allowed,
                );
        }
        let unarmed = t.unarmed_allowed && !style.strictly_melee;
        let Some(w) = weapon else {
            return unarmed;
        };
        if t.effects.take_weapon
            || (!self.martial_techniques_enabled()
                && t.effects.min_cut > 0
                && self.weapon_cut(w) < t.effects.min_cut)
        {
            return false;
        }
        let fist_weapon = self
            .item_definition(w)
            .is_some_and(|i| i.flags.contains("UNARMED_WEAPON"));
        !t.force_unarmed
            && ((fist_weapon && unarmed && t.unarmed_weapons_allowed)
                || (t.melee_allowed && self.style_weapon(style, w)))
    }

    /// Style moves meeting BN character requirements before resolving the
    /// target, trigger or effects. This query does not authorize execution.
    pub fn character_techniques(&self) -> impl Iterator<Item = &'a Technique> + '_ {
        let data = self.map.catalog();
        self.martial_style()
            .filter(|_| self.technique_checks_enabled())
            .into_iter()
            .flat_map(move |s| {
                s.techniques.iter().filter_map(move |id| {
                    data.technique(id).filter(|t| {
                        self.character_meets_requirements(s, t, self.weapon(), self.elapsed_moves)
                    })
                })
            })
    }

    pub fn available_techniques(&self) -> impl Iterator<Item = &'a Technique> + '_ {
        // Preserve saved row numbers when recovery moves and additional
        // critical-only attacks first become available.
        self.techniques_at(self.elapsed_moves)
            .filter(|t| t.supported_with_requirements())
            .chain(
                self.techniques_at(self.elapsed_moves)
                    .filter(|t| !t.supported_with_requirements()),
            )
    }
    fn techniques_at(&self, now: u64) -> impl Iterator<Item = &'a Technique> + '_ {
        let data = self.map.catalog();
        self.martial_style().into_iter().flat_map(move |s| {
            s.techniques.iter().filter_map(move |id| {
                data.technique(id)
                    .filter(|t| self.eligible(s, t, self.weapon(), now))
            })
        })
    }

    /// Keep the available moves in their original order, then show unmet
    /// conditional techniques so the player can inspect how to unlock them.
    pub fn technique_choices(&self) -> impl Iterator<Item = &'a Technique> + '_ {
        let data = self.map.catalog();
        let locked = self
            .martial_style()
            .filter(|_| self.martial_techniques_enabled())
            .into_iter()
            .flat_map(move |s| {
                s.techniques.iter().filter_map(move |id| {
                    data.technique(id).filter(|t| {
                        t.requirements.conditional()
                            && self.technique_supported(t)
                            && !self.eligible(s, t, self.weapon(), self.elapsed_moves)
                    })
                })
            });
        self.available_techniques()
            .filter(|t| t.supported_with_requirements())
            .chain(locked)
            .chain(
                self.available_techniques()
                    .filter(|t| !t.supported_with_requirements()),
            )
            // A critical-only counter qualifies for inspection but never
            // enters the ordinary block/dodge pool or a manual attack slot.
            .chain(
                self.character_techniques()
                    .filter(|t| !self.technique_supported(t) && t.permits_counter(true)),
            )
    }

    /// Select an ordinary attack. Counters and grip breaks are automatic.
    pub fn set_technique(&mut self, id: Option<&str>) -> Result<()> {
        ensure!(
            self.hp > 0
                && id.map_or(true, |id| self
                    .available_techniques()
                    .any(|t| t.id == id && self.technique_is_attack(t))),
            "unavailable attack"
        );
        let arts = self.arts.as_mut().context("martial arts disabled")?;
        arts.attack = id.map(str::to_owned);
        if let Some(selection) = &mut arts.selection {
            selection.automatic = false;
        }
        Ok(())
    }

    /// A prompted attack overrides automatic or fixed techniques for exactly
    /// one strike. Buffs, counters and weapon wear belong to the real attack.
    pub fn strike_once(&mut self, dir: Direction, id: Option<&str>) -> Result<Outcome> {
        ensure!(
            self.martial_selection_enabled(),
            "technique selection disabled"
        );
        let arts = self.arts.as_ref().context("martial arts disabled")?;
        let saved = (arts.style.clone(), arts.attack.clone(), arts.selection);
        self.set_technique(id)?;
        let outcome = self.apply(crate::Action::Step(dir));
        if let Some(arts) = self.arts.as_mut().filter(|arts| arts.style == saved.0) {
            arts.attack = saved.1;
            arts.selection = saved.2;
        }
        Ok(outcome)
    }

    pub fn active_technique(&self) -> Option<&'a Technique> {
        self.technique_for(self.weapon())
    }
    pub(super) fn technique_for(&self, weapon: Option<Item>) -> Option<&'a Technique> {
        let id = self.arts.as_ref()?.attack.as_deref()?;
        let t = self.map.catalog().technique(id)?;
        self.eligible(self.martial_style()?, t, weapon, self.elapsed_moves)
            .then_some(t)
    }
    pub fn last_counter(&self) -> Option<&'a Technique> {
        self.map
            .catalog()
            .technique(self.arts.as_ref()?.last_counter.as_deref()?)
    }

    pub(super) fn martial_guard(
        &mut self,
        now: u64,
        units: &[DamageUnit],
        bonuses: &Bonuses,
    ) -> u16 {
        let Some(style) = self.martial_style() else {
            return 0;
        };
        let Some(arts) = &self.arts else {
            return 0;
        };
        let turn = now / u64::from(MOVES_PER_TURN);
        if !arts.guard_available(turn, bonuses)
            || !units.iter().any(|u| {
                matches!(
                    u.kind,
                    DamageType::Bash | DamageType::Cut | DamageType::Stab
                ) && u.amount > 0
            })
        {
            return 0;
        }
        if let Some(weapon) = self.weapon() {
            if !self.style_weapon(style, weapon)
                && !self
                    .item_definition(weapon)
                    .is_some_and(|d| d.flags.contains("UNARMED_WEAPON"))
            {
                return 0;
            }
        } else if style.strictly_melee {
            return 0;
        }
        let unarmed = self.technique_skill(arts.unarmed);
        if !self.limb_block_ready(style, unarmed) {
            return 0;
        }
        let power = u16::from(unarmed) + u16::from(self.survivor.expect("combat").strength) / 2;
        let arts = self.arts.as_mut().expect("enabled");
        arts.spend_guard(turn);
        (i32::from(power) + bonuses.block).clamp(1, i32::from(u16::MAX)) as u16
    }

    pub(super) fn counterattack(&mut self, index: usize, now: u64, dodged: bool) {
        let turn = now / u64::from(MOVES_PER_TURN);
        if self.hp == 0
            || self
                .arts
                .as_ref()
                .map_or(true, |a| a.countered == Some(turn))
            || self
                .survivor
                .is_some_and(|s| s.stamina < self.stamina_cost())
        {
            return;
        }
        let mut before = None;
        let selected = if self.martial_selection_enabled() {
            if self
                .survivor
                .is_some_and(|s| s.stamina < self.stamina_max() / 3)
            {
                return;
            }
            let mut rolls = self.combat_state().rolls;
            before = Some(rolls);
            let trigger = if dodged {
                Trigger::Dodge
            } else {
                Trigger::Block
            };
            let t = self.pick_technique(
                trigger,
                index,
                now,
                self.weapon().and_then(|w| self.preview_weapon_attack(w)),
                &mut rolls,
            );
            self.combat_state().rolls = rolls;
            t
        } else {
            self.techniques_at(now).find(|t| {
                if !self.technique_target(t, index, now) {
                    return false;
                }
                if self.advanced_tactics_enabled()
                    && t.effects.disarm
                    && !self.zombies[index].armed()
                {
                    return false;
                }
                if dodged {
                    t.dodge_counter
                } else {
                    t.block_counter
                }
            })
        };
        let Some(t) = selected else {
            return;
        };
        let load = self.load();
        let outcome = self.strike_with_technique(index, Some(t), now, None, false, None);
        if outcome == Outcome::Blocked {
            if let Some(rolls) = before {
                self.combat_state().rolls = rolls;
            }
            return;
        }
        let arts = self.arts.as_mut().expect("enabled");
        arts.countered = Some(turn);
        arts.last_counter = Some(t.id.clone());
        if let Some(combat) = &mut self.combat_rules {
            combat.times.counter = Some(now);
        }
        self.advance_stamina(outcome, 0, 0, load, false);
        if matches!(outcome, Outcome::Killed | Outcome::Hit) {
            self.after_blow(false, !self.force_unarmed(), outcome == Outcome::Hit);
        }
    }

    pub(super) fn martial_knockback(&mut self, index: usize, n: u8) {
        if n == 0 {
            return;
        }
        let from = self.zombies[index].position;
        let (dx, dy) = self.melee_delta(from);
        if dx.abs().max(dy.abs()) != 1 {
            return;
        }
        let Some(dir) = super::survey::offset_bearing(i64::from(dx), i64::from(dy)) else {
            return;
        };
        if self.zombies[index]
            .definition
            .is_some_and(|d| d.flags.contains("IMMOBILE"))
        {
            return;
        }
        for _ in 0..n {
            let Some(next) = self.zombies[index].position.neighbor(dir) else {
                break;
            };
            if !self.shift_opponent(index, next) {
                break;
            }
        }
    }

    pub(super) fn switch_side(&mut self, index: usize) {
        // Switching sides through a border would transfer the actor to
        // another area's roster. Never use the reserved return point.
        if self.zones.edge.is_some() {
            return;
        }
        let actor = &self.zombies[index];
        let opposite = Direction::ALL
            .into_iter()
            .find(|&dir| actor.position.neighbor(dir) == Some(self.player))
            .and_then(|dir| self.player.neighbor(dir));
        if let Some(next) = opposite {
            self.shift_opponent(index, next);
        }
    }

    pub(super) fn shift_opponent(&mut self, index: usize, next: crate::Point) -> bool {
        let Some(tile) = self.map.at(next) else {
            return false;
        };
        if tile.move_cost().is_none()
            || self.zones.edge.is_some() && self.player == next
            || self.npc_at(next).is_some()
            || self.vehicle_at(next).is_some()
            || self.zombies.iter().any(|z| z.position == next)
            || self.zombies[index]
                .definition
                .is_some_and(|d| d.flags.contains("IMMOBILE") || !d.allows_water_depth(tile))
        {
            return false;
        }
        self.zombies[index].position = next;
        self.enter_monster_web(index);
        self.zombies[index].timers.release_grip();
        true
    }

    pub(super) fn restore_arts(
        &mut self,
        saved: Option<&Arts>,
        community: Option<&super::community::State>,
    ) -> Result<()> {
        let Some(saved) = saved else {
            ensure!(self.arts.is_none(), "missing martial art state");
            return Ok(());
        };
        let initial = self.arts.as_ref().context("martial arts disabled")?;
        let data = self.map.catalog();
        let mut known = initial.known.clone();
        let mut spent = 0_u64;
        let timed = self.reads_at_own_pace();
        ensure!(
            if timed {
                saved.study_moves.keys().eq(saved.manuals.iter())
            } else {
                saved
                    .study_moves
                    .keys()
                    .all(|id| saved.manuals.contains(id))
            },
            "changed manual reading rules"
        );
        for book in &saved.manuals {
            let def = data.item_definition(book).context("unknown manual")?;
            let style = def
                .martial_art
                .as_deref()
                .and_then(|s| data.martial_style(s))
                .context("invalid manual")?;
            ensure!(known.insert(style.id.clone()), "duplicate martial style");
            let minutes = u64::from(def.study_minutes.unwrap_or(10));
            let cost = if let Some(&elapsed) = saved.study_moves.get(book) {
                let n = u64::from(elapsed);
                ensure!(
                    minutes > 0
                        && n % minutes == 0
                        && n / minutes >= u64::from(MOVES_PER_TURN)
                        && (timed
                            || self.memory_reading_minute().map(u64::from) == Some(n / minutes)),
                    "invalid manual reading time"
                );
                n
            } else {
                minutes * 60 * u64::from(MOVES_PER_TURN)
            };
            spent = spent.checked_add(cost).context("study time overflow")?;
        }
        if let Some(c) = community {
            let study = c.restore_taught_styles(&mut known, data)?;
            spent = spent.checked_add(study).context("study time overflow")?;
        }
        ensure!(
            spent <= self.elapsed_moves,
            "insufficient martial study time"
        );
        ensure!(
            saved.known == known
                && saved.unarmed == initial.unarmed
                && saved.rules == initial.rules
                && saved.requirements == initial.requirements
                && saved.blocking == initial.blocking
                && saved.conditions == initial.conditions
                && saved.technique_checks == initial.technique_checks
                && saved.selection.map(|s| s.rules) == initial.selection.map(|s| s.rules)
                && !(saved.attack.is_some() && saved.selection.is_some_and(|s| s.automatic)),
            "changed martial arts"
        );
        let turn = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        ensure!(
            saved
                .guarded
                .into_iter()
                .chain(saved.countered)
                .all(|t| t <= turn),
            "future martial art turn"
        );
        let style = saved.style.as_deref().and_then(|s| data.martial_style(s));
        ensure!(
            saved
                .style
                .as_ref()
                .map_or(true, |s| saved.known.contains(s)
                    || self.cqb_styles_open() && CQB_STYLES.contains(&s.as_str())),
            "unknown style"
        );
        for (id, counter) in [(&saved.attack, false), (&saved.last_counter, true)] {
            let Some(id) = id else { continue };
            let t = data.technique(id).context("unknown technique")?;
            ensure!(
                (style.is_some_and(|s| s.techniques.contains(id))
                    || counter
                        && self.martial_selection_enabled()
                        && data.has_weapon_technique(id, None))
                    && self.technique_supported(t)
                    && t.unarmed <= self.technique_skill(saved.unarmed)
                    && self.survivor.is_some_and(|s| s.melee >= t.melee)
                    && if counter {
                        (t.dodge_counter || t.block_counter)
                            && saved.countered.is_some()
                            && (!self.technique_checks_enabled() || t.permits_counter(false))
                    } else {
                        self.technique_is_attack(t)
                    },
                "invalid selected technique"
            );
        }
        ensure!(
            saved.unread.map_or(true, |it| it.span.valid()),
            "invalid unread chapter"
        );
        saved.validate_buffs(self, style)?;
        self.arts = Some(saved.clone());
        Ok(())
    }
}

/// BN `bio_cqb_styles` (`src/character_martial_arts.cpp`).
const CQB_STYLES: [&str; 19] = [
    "style_aikido",
    "style_biojutsu",
    "style_boxing",
    "style_capoeira",
    "style_crane",
    "style_dragon",
    "style_judo",
    "style_karate",
    "style_krav_maga",
    "style_leopard",
    "style_muay_thai",
    "style_ninjutsu",
    "style_pankration",
    "style_snake",
    "style_taekwondo",
    "style_tai_chi",
    "style_tiger",
    "style_wingchun",
    "style_zui_quan",
];
