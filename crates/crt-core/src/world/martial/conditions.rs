//! Eligibility uses the held item. The selected style can replace it for
//! the entire swing, while a single technique only replaces its damage.
use super::{ensure, Direction, Item, MartialStyle, Result, World};
use crate::{fingerprint::Fingerprint, BodyPart, Side};

const PERMITS_NATURAL: [&str; 4] = ["ALLOWS_NATURAL_ATTACKS", "SEMITANGIBLE", "PERSONAL", "AURA"];

impl World<'_> {
    /// A BN survivor may already have brass knuckles equipped before
    /// startup initializes techniques and selects the saved style.
    pub fn prepare_fist_weapons(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.arts.is_none(),
            "prepare fist weapons before equipping a new survivor"
        );
        self.fist_gear = true;
        Ok(())
    }

    /// New campaigns know BN's built-in kicking stance without a manual.
    pub fn enable_martial_conditions(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && self.equipment_blocks_enabled()
                && !self.martial_conditions_enabled(),
            "martial conditions require a new campaign with equipment blocks"
        );
        let data = self.map.catalog();
        let mut hash = Fingerprint::new();
        for m in data.mutations().filter(|m| m.natural != Default::default()) {
            hash.record(&(&m.id, m.natural))?;
        }
        for name in data.item_ids() {
            if let Some(def) = data.item_definition(name) {
                let fist = def.flags.contains("UNARMED_WEAPON");
                let natural = PERMITS_NATURAL.iter().any(|f| def.flags.contains(*f));
                if fist || natural {
                    hash.record(&(name, fist, natural, def.fist_weapon))?;
                }
            }
        }
        self.fist_gear = true;
        let arts = self.arts.as_mut().expect("martial arts");
        if data.martial_style("style_kicks").is_some() {
            arts.known.insert("style_kicks".to_owned());
        }
        arts.conditions = Some(hash.finish());
        Ok(())
    }

    pub fn martial_conditions_enabled(&self) -> bool {
        self.arts.as_ref().is_some_and(|a| a.conditions.is_some())
    }

    /// Keep legacy action lists stable for campaigns created before separate
    /// character and attack checks. Unknown requirements remain unavailable.
    pub fn enable_technique_checks(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && self.martial_conditions_enabled()
                && !self.technique_checks_enabled(),
            "technique checks require new martial conditions"
        );
        let mut hash = Fingerprint::new();
        for t in self.map.catalog().techniques() {
            hash.record(&(&t.id, t.known_requirements))?;
        }
        self.arts.as_mut().expect("martial arts").technique_checks = Some(hash.finish());
        Ok(())
    }

    pub fn technique_checks_enabled(&self) -> bool {
        self.arts
            .as_ref()
            .is_some_and(|a| a.technique_checks.is_some())
    }

    /// BN's has_weapon() checks the weapon actually used to attack.
    /// A forced unarmed stance and fist weapons both count as unarmed.
    pub(super) fn unarmed_strike(&self, held: Option<Item>) -> bool {
        self.martial_weapon(held).map_or(true, |w| {
            self.item_definition(w)
                .is_some_and(|d| d.flags.contains("UNARMED_WEAPON"))
        })
    }

    /// The weapon stays equipped for ranged actions and explicit reach attacks.
    pub fn force_unarmed(&self) -> bool {
        self.martial_conditions_enabled() && self.martial_style().is_some_and(|s| s.force_unarmed)
    }

    pub(in crate::world) fn martial_weapon(&self, held: Option<Item>) -> Option<Item> {
        held.filter(|_| !self.force_unarmed())
    }

    pub(super) fn martial_weapon_allowed(
        &self,
        style: &MartialStyle,
        held: Option<Item>,
        unarmed: bool,
        fist_allowed: bool,
        melee: bool,
    ) -> bool {
        let hands = held.map_or(true, |w| {
            fist_allowed
                && self
                    .item_definition(w)
                    .is_some_and(|d| d.flags.contains("UNARMED_WEAPON"))
        });
        style.force_unarmed
            || (!style.strictly_melee && unarmed && hands)
            || (melee && held.map_or(style.allow_melee, |w| self.style_weapon(style, w)))
    }

    pub(super) fn martial_wall_adjacent(&self) -> bool {
        Direction::ALL
            .into_iter()
            .filter_map(|d| self.player.neighbor(d))
            .any(|p| {
                self.map.at(p).is_some_and(|cell| {
                    if self.martial_conditions_enabled() {
                        cell.move_cost().is_none() || self.vehicle_obstacle(p)
                    } else {
                        cell.terrain.flags.contains("WALL")
                    }
                })
            })
    }

    pub fn working_arms(&self) -> u8 {
        if self.mutation_powered("SHELL2") {
            return 0;
        }
        [BodyPart::ArmL, BodyPart::ArmR]
            .into_iter()
            .filter(|&part| {
                self.injuries().map_or(true, |w| {
                    let arm = w.part(part);
                    !arm.fractured && arm.hp > arm.max_hp / 8
                })
            })
            .count() as u8
    }

    pub(in crate::world) fn unarmed_level(&self) -> u8 {
        self.arts
            .as_ref()
            .map_or(0, |a| self.technique_skill(a.unarmed))
    }

    /// Number of hands that contribute natural damage to an ordinary strike.
    pub fn melee_natural_hands(&self) -> u8 {
        match self.martial_weapon(self.weapon()) {
            None => self.natural_attack_hands(false),
            Some(weapon)
                if self
                    .item_definition(weapon)
                    .is_some_and(|d| d.flags.contains("UNARMED_WEAPON")) =>
            {
                self.natural_attack_hands(true)
            }
            _ => 0,
        }
    }

    /// An unarmed weapon occupies the right hand. A strapped shield only
    /// limits attacks on the covered side, and fingerless gloves can allow both.
    pub(in crate::world) fn natural_attack_hands(&self, fist_weapon: bool) -> u8 {
        [Side::Left, Side::Right]
            .into_iter()
            .filter(|&side| {
                if fist_weapon && side == Side::Right {
                    return false;
                }
                !self.worn_armor_ids().any(|id| {
                    let item = self.instance(id).expect("worn item").kind;
                    self.armor_stats(item)
                        .is_some_and(|d| d.covers_hand(side, self.shield_side()))
                        && !self
                            .item_definition(item)
                            .is_some_and(|d| PERMITS_NATURAL.iter().any(|f| d.flags.contains(*f)))
                })
            })
            .count() as u8
    }
}
