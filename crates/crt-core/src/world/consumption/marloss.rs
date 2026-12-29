//! What marloss food, mycus fruit, datura seeds and honeycomb do when eaten
//! (BN `iuse::marloss`, `marloss_seed`, `marloss_gel`, `mycus`, `datura`,
//! `honeycomb`), and the hours under datura. The mutations that marloss gives
//! and takes are steps of [`crate::world::mutations`]; this file decides them.

mod evangelist;

use serde::Serialize;

use super::{drugs::DoseNote, MealRefusal, Serving};
use crate::{
    character::{MoraleGain, MoraleSubject},
    fingerprint::Fingerprint,
    random::Random,
    world::{
        ailments::Dose,
        gates,
        lifecycle::{BirthCause, Newborn, Side},
        mutations::MarlossOp,
        Happening, Outcome, World,
    },
    Item, Point, MOVES_PER_TURN,
};

const SECOND: u64 = MOVES_PER_TURN as u64;
/// BN `islot_comestible::kcal_per_nutr`, 2500 / 288, times ten.
const TEN_NUTR_KCAL: i32 = 86;
const SPORE: &str = "mon_spore";
const TAG: u64 = 0x6d61_726c_6f73_7321;

/// The colors with their addictions, in the order of BN's map.
const COLORS: [(&str, &str); 3] = [
    ("MARLOSS", "marloss_r"),
    ("MARLOSS_BLUE", "marloss_b"),
    ("MARLOSS_YELLOW", "marloss_y"),
];

/// The spores that a mouthful of marloss releases.
pub(in crate::world) static MARLOSS_SPORE: BirthCause = BirthCause {
    name: "marloss",
    wave: gates::SM_MARLOSS,
    body_only: false,
    allows: |_, birth| birth.kind == SPORE && birth.maker.is_none() && birth.side == Side::Friendly,
    shape: |_, _| {},
};

/// What the survivor is told.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum MarlossNote {
    Communion,
    Strange,
    Better,
    Filling,
    Vomit,
    Rejected,
    Threshold,
    Warmth,
    Mycus,
    WeirdTaste,
    Datura,
}

impl MarlossNote {
    /// Korean and English.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Communion => (
                "주변과 하나가 되는 종교적인 체험을 합니다…",
                "You have a near-religious experience…",
            ),
            Self::Strange => ("정말 기묘한 맛이 납니다!", "It tastes extremely strange!"),
            Self::Better => ("기분이 무척 좋아졌습니다.", "You feel better all over."),
            Self::Filling => (
                "맛있는데다 속도 든든해집니다!",
                "It is delicious, and very filling!",
            ),
            Self::Vomit => (
                "한 입 베어문 직후 곧장 구토합니다!",
                "You take one bite, and immediately vomit!",
            ),
            Self::Rejected => (
                "타는 듯한 고통에 경련하고 토하며 정신을 잃습니다…",
                "An excruciating burn: you convulse, vomit, and black out…",
            ),
            Self::Threshold => (
                "마를로스 덤불에 안긴 채 깨어납니다. 우리는 함께 문에 닿았다.",
                "You wake in a marloss bush. together we have reached the door.",
            ),
            Self::Warmth => (
                "이상한 온기가 온몸에 퍼집니다…",
                "A strange warmth spreads throughout your body…",
            ),
            Self::Mycus => ("우리는 마이커스입니다.", "We are the Mycus."),
            Self::WeirdTaste => (
                "맛이 정말 이상합니다! 몸에 좋을 것 같지 않습니다…",
                "This tastes really weird! It may not be good for you…",
            ),
            Self::Datura => ("흰독말풀 씨앗을 먹습니다.", "You eat the datura seed."),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Food {
    /// The color of the fruit.
    Marloss(&'static str),
    Mycus,
    Datura,
    Honeycomb,
}

/// BN `one_in`: certain below two.
fn one_in(rolls: &mut Random, n: u64) -> bool {
    n <= 1 || rolls.below(n) == 0
}

/// BN `rng`, both ends included.
fn between(rolls: &mut Random, low: u32, high: u32) -> u32 {
    low + rolls.below(u64::from(high - low) + 1) as u32
}

impl World<'_> {
    fn marloss_food(&self, kind: Item) -> Option<Food> {
        let actions = &self.item_definition(kind)?.use_actions;
        [
            ("MARLOSS", Food::Marloss("MARLOSS")),
            ("MARLOSS_SEED", Food::Marloss("MARLOSS_BLUE")),
            ("MARLOSS_GEL", Food::Marloss("MARLOSS_YELLOW")),
            ("MYCUS", Food::Mycus),
            ("DATURA", Food::Datura),
            ("HONEYCOMB", Food::Honeycomb),
        ]
        .into_iter()
        .find_map(|(action, food)| actions.contains(action).then_some(food))
    }

    /// BN `marloss_prevented`: nothing is eaten.
    /// BN eats every `MED` comestible. Datura seeds have no drug data, so no
    /// other source serves them.
    pub(super) fn datura_source_stats(&self, kind: Item) -> Option<crate::FoodStats> {
        if !matches!(self.marloss_food(kind), Some(Food::Datura)) {
            return None;
        }
        Some(self.map.catalog().food_details(kind)?.serving)
    }

    pub(super) fn marloss_refusal(&self, serving: &Serving) -> Result<(), Outcome> {
        if !matches!(self.marloss_food(serving.kind), Some(Food::Marloss(_))) {
            return Ok(());
        }
        let refusal = if self.has_mutation("MARLOSS_AVOID") {
            MealRefusal::MarlossAvoided
        } else if self.has_mutation("THRESH_MYCUS") {
            MealRefusal::MarlossUnneeded
        } else {
            return Ok(());
        };
        Err(Outcome::MealRefused(refusal))
    }

    /// The use action of one serving, before its nutrition.
    pub(super) fn eat_marloss(&mut self, serving: &Serving) {
        let Some(food) = self.marloss_food(serving.kind) else {
            return;
        };
        let mut rolls = self.marloss_rolls(serving);
        match food {
            Food::Marloss(color) => {
                let item = self.item_id(serving.kind).to_owned();
                self.happened(Happening::MarlossItem { item });
                self.marloss_common(color, &mut rolls);
            }
            Food::Mycus => self.eat_mycus(&mut rolls),
            Food::Datura => self.eat_datura(&mut rolls),
            Food::Honeycomb => self.leave_wax(),
        }
    }

    fn marloss_rolls(&self, serving: &Serving) -> Random {
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let mut hash = Fingerprint::new();
        hash.record(&(seed, self.elapsed_moves, serving.item, TAG))
            .expect("plain numbers");
        Random(hash.finish())
    }

    fn marloss_note(&mut self, note: MarlossNote) {
        self.push_dose_note(DoseNote::Marloss(note));
    }

    fn marloss_morale(&mut self, kind: &str, bonus: i32, max: i32, hours: i32) {
        let gain = MoraleGain {
            kind,
            subject: MoraleSubject::None,
            bonus,
            max,
            lasts: 3600 * hours,
            fades: 1800 * hours,
            capped: false,
        };
        // A catalog without the BN morale type gives no mood.
        if gain.check(self.map.catalog()).is_ok() {
            if let Some(training) = &mut self.training {
                training.add_morale(&gain);
            }
        }
    }

    fn marloss_addiction(&mut self, keep: &str, strength: i32) {
        for (color, addiction) in COLORS {
            if color != keep {
                self.add_addiction(addiction, strength);
            }
        }
    }

    /// Drop the three colors and their cravings.
    fn end_marloss_colors(&mut self) {
        for (color, addiction) in COLORS {
            if self.has_mutation(color) {
                self.marloss_mutation(MarlossOp::Revoke(color.into()));
            }
            self.rem_addiction(addiction);
        }
    }

    fn set_full_reserve(&mut self) {
        if let Some(needs) = &mut self.needs {
            needs.stored_kcal = needs.healthy_kcal;
            needs.hunger = needs.deficit();
        }
    }

    /// `hunger`, `thirst` and `fatigue` of the strange tastes.
    fn marloss_drain(&mut self) {
        if let Some(needs) = &mut self.needs {
            needs.charge_needs(TEN_NUTR_KCAL, 10, 5);
        }
    }

    fn marloss_pain(&mut self, amount: u32) {
        if !self.has_mutation("NOPAIN") {
            self.add_pain(amount as u16);
        }
    }

    fn marloss_painkiller(&mut self, amount: u16) {
        if let Some(state) = self.needs.as_mut().and_then(|n| n.effect_symptoms.as_mut()) {
            state.painkiller = state.painkiller.saturating_add(amount);
        }
    }

    pub(in crate::world) fn marloss_vomit(&mut self) {
        if let Some(needs) = &mut self.needs {
            needs.vomit();
        }
        self.vomit_drugs();
    }

    /// BN `fall_asleep`: the sleep begins when this action is over.
    fn marloss_sleep(&mut self, seconds: u32) {
        if self.effect_refuses("sleep") {
            return;
        }
        let second = self.elapsed_moves / SECOND;
        if let Some(needs) = &mut self.needs {
            if let Some(state) = &mut needs.effect_symptoms {
                state.add_forced_sleep(seconds, second);
                needs.sleep.force(crate::world::sleep::Drowse::Collapse);
            }
        }
    }

    fn intelligence(&self) -> u32 {
        let base = self.training().map_or(8, |t| t.stats.intelligence);
        u32::from(self.effective_intelligence(base))
    }

    fn marloss_common(&mut self, color: &'static str, rolls: &mut Random) {
        if self.has_mutation(color) || self.has_mutation("THRESH_MARLOSS") {
            self.marloss_note(MarlossNote::Communion);
            self.marloss_morale("morale_marloss", 100, 1000, 1);
            self.marloss_addiction(color, 50);
            self.set_full_reserve();
            self.spawn_marloss_spores(rolls);
            return;
        }
        let held = COLORS
            .iter()
            .filter(|(id, _)| self.has_mutation(id))
            .count();
        // 1-3 mutate, 4-5 purify, 6 purify and no radiation, 7 full, 8 vomit,
        // 9-12 the fungus takes hold.
        match between(rolls, 1, 12) {
            1..=3 => {
                self.marloss_note(MarlossNote::Strange);
                self.marloss_mutation(MarlossOp::Mutate("ANY".into()));
                let pain = 2 * between(rolls, 1, 5);
                self.marloss_pain(pain);
                self.marloss_drain();
            }
            effect @ 4..=6 => {
                self.marloss_note(MarlossNote::Better);
                self.marloss_painkiller(30);
                self.marloss_mutation(MarlossOp::Purify);
                if effect == 6 {
                    self.reduce_radiation(u16::MAX);
                }
            }
            7 => {
                self.marloss_note(MarlossNote::Filling);
                self.set_full_reserve();
            }
            8 => {
                self.marloss_note(MarlossNote::Vomit);
                self.marloss_vomit();
            }
            _ if self.mutations().any(|m| m.threshold) || self.has_mutation("PROF_FERAL") => {
                self.marloss_rejection(rolls)
            }
            _ if held >= 2 => self.cross_marloss(),
            _ => {
                self.marloss_note(MarlossNote::Warmth);
                self.marloss_mutation(MarlossOp::Grant(color.into()));
                if let Some((_, own)) = COLORS.iter().find(|(id, _)| *id == color) {
                    self.rem_addiction(own);
                }
                self.marloss_addiction(color, 60);
            }
        }
    }

    fn marloss_rejection(&mut self, rolls: &mut Random) {
        self.marloss_note(MarlossNote::Rejected);
        self.marloss_vomit();
        self.marloss_pain(90);
        let damage = between(rolls, 40, 65) as i32;
        if self.injuries.is_some() {
            self.hurt_all(damage);
        }
        let sleep = (10 * 3600u32).saturating_sub(self.intelligence() * 60);
        self.marloss_sleep(sleep);
        self.end_marloss_colors();
        self.marloss_mutation(MarlossOp::Grant("MARLOSS_AVOID".into()));
    }

    fn cross_marloss(&mut self) {
        let sleep = (40 * 60u32).saturating_sub(self.intelligence() * 30);
        self.marloss_sleep(sleep);
        self.end_marloss_colors();
        self.marloss_mutation(MarlossOp::Grant("THRESH_MARLOSS".into()));
        self.happened(Happening::MarlossThreshold);
        self.set_marloss_terrain(self.player);
        self.marloss_note(MarlossNote::Threshold);
    }

    fn set_marloss_terrain(&mut self, at: Point) {
        if !self.settlement_enabled() {
            return;
        }
        let data = self.map.catalog();
        if let Some((mut cell, bush)) = self.map.at(at).zip(data.terrain("t_marloss")) {
            cell.terrain = bush;
            self.edit_site(at, cell);
        }
    }

    /// BN `fungal_effects::marlossify`.
    fn marlossify(&mut self, at: Point, rolls: &mut Random) {
        let Some(cell) = self.map.at(at) else {
            return;
        };
        if one_in(rolls, 25)
            && cell.terrain.cost > 0
            && cell.furniture.is_none()
            && !cell.terrain.flags.contains("DEEP_WATER")
        {
            self.set_marloss_terrain(at);
            return;
        }
        for _ in 0..25 {
            let fungal = self
                .map
                .at(at)
                .is_some_and(|c| c.terrain.flags.contains("FUNGUS"));
            self.spread_fungus(at, rolls);
            if fungal {
                return;
            }
        }
    }

    /// The squares within `radius`, the nearest ring first.
    fn marloss_rings(&self, radius: u16) -> Vec<(u16, Point)> {
        let center = self.player;
        let mut squares = Vec::new();
        for ring in 0..=radius {
            let r = i32::from(ring);
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs().max(dy.abs()) != r {
                        continue;
                    }
                    let x = u16::try_from(i32::from(center.x) + dx);
                    let y = u16::try_from(i32::from(center.y) + dy);
                    if let (Ok(x), Ok(y)) = (x, y) {
                        let at = Point { x, y };
                        if self.map.at(at).is_some() {
                            squares.push((ring, at));
                        }
                    }
                }
            }
        }
        squares
    }

    fn spawn_marloss_spores(&mut self, rolls: &mut Random) {
        let mut spores = 0u64;
        for (distance, at) in self.marloss_rings(4) {
            if !self.map.at(at).is_some_and(|c| c.terrain.cost > 0) {
                continue;
            }
            if distance == 0 || one_in(rolls, u64::from(distance)) {
                self.marlossify(at, rolls);
            }
            if at == self.player
                || self.npc_at(at).is_some()
                || self.zombies.iter().any(|m| m.hp > 0 && m.position == at)
            {
                continue;
            }
            if one_in(rolls, 10 + 5 * u64::from(distance)) && one_in(rolls, spores * 2) {
                let spore = Newborn {
                    kind: SPORE,
                    maker: None,
                    side: Side::Friendly,
                    position: at,
                };
                // A campaign without a population record gets no spores.
                if self.give_birth(&MARLOSS_SPORE, spore).is_ok() {
                    spores += 1;
                }
            }
        }
    }

    fn eat_mycus(&mut self, rolls: &mut Random) {
        if self.has_mutation("THRESH_MARLOSS") {
            self.cross_mycus(rolls);
        } else if self.has_mutation("THRESH_MYCUS") {
            if self.has_mutation("M_DEPENDENT") {
                self.marloss_painkiller(5);
                if let Some(needs) = &mut self.needs {
                    needs.stimulant = needs.stimulant.saturating_add(5);
                }
            } else if !one_in(rolls, 3) {
                self.marloss_mutation(MarlossOp::Mutate("MYCUS".into()));
                self.marloss_drain();
                self.marloss_morale("morale_marloss", 25, 200, 1);
            }
        } else {
            self.marloss_note(MarlossNote::WeirdTaste);
            self.marloss_mutation(MarlossOp::Mutate("ANY".into()));
            let pain = 2 * between(rolls, 1, 5);
            self.marloss_pain(pain);
            self.marloss_drain();
            self.marloss_vomit();
            if let Some(needs) = &mut self.needs {
                match &mut needs.effect_symptoms {
                    Some(state) => state.lower_health_target(8, -50),
                    None => needs.medication(-8, 0),
                }
            }
        }
    }

    fn cross_mycus(&mut self, rolls: &mut Random) {
        self.happened(Happening::MycusThreshold);
        self.marloss_note(MarlossNote::Better);
        self.marloss_painkiller(30);
        self.marloss_mutation(MarlossOp::Purify);
        self.reduce_radiation(u16::MAX);
        if self.injuries.is_some() {
            self.heal_parts(4, false);
        }
        self.marloss_morale("morale_marloss", 1000, 1000, 1);
        let sleep = (5 * 3600u32).saturating_sub(self.intelligence() * 60);
        self.marloss_sleep(sleep);
        self.marloss_mutation(MarlossOp::Revoke("THRESH_MARLOSS".into()));
        self.marloss_mutation(MarlossOp::Grant("THRESH_MYCUS".into()));
        if self.environment.is_some() {
            self.cure_fungus();
        }
        if self.ailments_enabled() {
            let _ = self.end_effect("fungus", None);
            let _ = self.end_effect("spores", None);
        }
        for (_, at) in self.marloss_rings(3) {
            self.marlossify(at, rolls);
        }
        for (_, addiction) in COLORS {
            self.rem_addiction(addiction);
        }
        self.marloss_note(MarlossNote::Mycus);
    }

    fn eat_datura(&mut self, rolls: &mut Random) {
        let seconds = between(rolls, 3 * 3600, 13 * 3600);
        self.marloss_timed("datura", seconds);
        self.marloss_note(MarlossNote::Datura);
        if self.has_mutation("SPIRITUAL")
            || self.training().is_some_and(|t| t.has_trait("SPIRITUAL"))
        {
            self.marloss_morale("morale_food_good", 36, 72, 2);
        }
    }

    fn marloss_timed(&mut self, id: &str, seconds: u32) {
        if self.ailments_enabled() && self.hp > 0 {
            // A catalog without the effect or a survivor who resists it.
            let _ = self.take_dose(Dose {
                id,
                part: None,
                seconds,
                intensity: 0,
            });
        }
    }

    /// BN `inventory::spawn_item( pos, wax, 2 )`.
    fn leave_wax(&mut self) {
        let data = self.map.catalog();
        if data.item_definition("wax").is_some() {
            let mut made = Vec::new();
            // Two units, or the square cannot hold them.
            let _ = self.make_product("wax", 1, self.player, None, &mut made);
            let _ = self.make_product("wax", 1, self.player, None, &mut made);
        }
    }

    /// Whether the datura still acts, and for how many seconds.
    fn datura_left(&self, second: u64) -> Option<u64> {
        self.modifiers_at(second * SECOND)
            .find(|m| m.id == "datura")
            .map(|m| m.remaining_moves / SECOND)
    }

    /// BN `hardcoded_effects` of datura for one second: the longer it still
    /// lasts, the stronger it is. CRT has no focus pool.
    pub(in crate::world) fn datura_second(&mut self, second: u64, mut rolls: Random) {
        let Some(left) = self.datura_left(second) else {
            return;
        };
        let minutes = |m: u64| left > m * 60;
        let stim = self.needs().map_or(0, |n| n.stimulant);
        if minutes(200) && one_in(&mut rolls, 48) && stim < 20 {
            if let Some(needs) = &mut self.needs {
                needs.stimulant += 1;
            }
        }
        if minutes(400) && one_in(&mut rolls, 384) && self.injuries.is_some() {
            let relief = between(&mut rolls, 1, 8);
            self.spell_pain(i64::from(relief));
        }
        if minutes(500)
            && one_in(&mut rolls, 24)
            && !self.native_modifiers().any(|m| m.id == "hallu")
        {
            self.marloss_timed("hallu", 6 * 3600);
        }
        if minutes(600) && one_in(&mut rolls, 768) && self.injuries.is_some() {
            let relief = between(&mut rolls, 3, 24);
            self.spell_pain(i64::from(relief));
            if minutes(800) && one_in(&mut rolls, 16) {
                let turns = between(&mut rolls, 1, 4);
                self.marloss_timed("downed", turns);
                if one_in(&mut rolls, 8) {
                    self.marloss_vomit();
                }
            }
        }
        if minutes(800) && one_in(&mut rolls, 1536) && self.injuries.is_some() {
            let turns = between(&mut rolls, 4 * 60, 20 * 60);
            self.marloss_timed("visuals", turns);
            let relief = between(&mut rolls, 8, 40);
            self.spell_pain(i64::from(relief));
        }
    }
}
