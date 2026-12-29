//! Compile range bands and cartridges once. A firing decision can then
//! borrow immutable ballistics without building a temporary gun or shooter.
use super::GunAttack;
use crate::{fingerprint::Fingerprint, Catalog, DamageType, ShotStats};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug)]
pub(crate) struct MonsterGuns {
    pub(crate) rules: u64,
    weapons: BTreeMap<String, Vec<Firearm>>,
}

impl MonsterGuns {
    pub(crate) fn for_kind(&self, id: &str) -> &[Firearm] {
        self.weapons.get(id).map_or(&[], Vec::as_slice)
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Firearm {
    pub(crate) id: String,
    pub(crate) weapon: String,
    pub(crate) cooldown: u16,
    pub(crate) fire_cost: u16,
    pub(crate) ammo_per_shot: u16,
    pub(crate) aim: Aim,
    pub(crate) no_crits: bool,
    pub(crate) dexterity: u8,
    pub(crate) perception: u8,
    pub(crate) skill: u16,
    #[serde(skip)]
    pub(crate) target_moving_vehicles: bool,
    modes: Vec<Mode>,
    pub(crate) rounds: Vec<Round>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Aim {
    pub(crate) player: bool,
    pub(crate) monster: bool,
    #[serde(skip)]
    pub(crate) npc: bool,
    pub(crate) cost: u16,
    pub(crate) duration: u16,
    pub(crate) extend: i16,
    pub(crate) volume: u8,
}

#[derive(Debug, Serialize)]
struct Mode {
    near: u16,
    far: u16,
    shots: u16,
}

/// How a monster gun cartridge behaves when fired and on landing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) enum GunPayload {
    #[default]
    Bullet,
    Shot {
        pellets: u16,
    },
    Explosive,
    Beam,
    Recoverable,
}

#[derive(Debug, Serialize)]
pub(crate) struct Round {
    pub(crate) id: String,
    pub(crate) volume: u8,
    pub(crate) shot: ShotStats,
    #[serde(skip)]
    pub(crate) payload: GunPayload,
}

impl Firearm {
    /// Range bands include both endpoints. Preserve declaration order on overlaps.
    pub(crate) fn shots_at(&self, distance: u16) -> Option<u16> {
        self.modes
            .iter()
            .find(|mode| (mode.near..=mode.far).contains(&distance))
            .map(|mode| mode.shots)
    }

    /// Do not switch cartridges partway through a burst, even if a second
    /// compatible load would fill the requested number of shots.
    pub(crate) fn loaded(&self, ammo: &BTreeMap<String, u32>) -> Option<(&Round, u32)> {
        if self.ammo_per_shot == 0 {
            return self.rounds.first().map(|round| (round, u32::MAX));
        }
        self.rounds.iter().find_map(|round| {
            let n = ammo.get(&round.id)? / u32::from(self.ammo_per_shot);
            (n != 0).then_some((round, n))
        })
    }
}

/// Keep BN field names and defaults at the input boundary. Other kinds
/// of gun attack (launchers, beams and spells) have separate payloads.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(default)]
pub(super) struct Definition {
    ranges: Vec<(u16, u16, String)>,
    cooldown: u16,
    move_cost: u16,
    targeting_cost: u16,
    targeting_timeout: u16,
    targeting_timeout_extend: i16,
    targeting_volume: Option<String>,
    require_targeting_player: bool,
    require_targeting_monster: bool,
    require_targeting_npc: bool,
    target_moving_vehicles: bool,
    no_crits: bool,
    fake_dex: u8,
    fake_str: u8,
    fake_per: u8,
    fake_skills: Vec<(String, u8)>,
}

impl Default for Definition {
    fn default() -> Self {
        Self {
            ranges: Vec::new(),
            cooldown: 1,
            move_cost: 150,
            targeting_cost: 100,
            targeting_timeout: 8,
            targeting_timeout_extend: 3,
            targeting_volume: None,
            require_targeting_player: true,
            require_targeting_monster: false,
            require_targeting_npc: false,
            target_moving_vehicles: false,
            no_crits: false,
            fake_dex: 8,
            fake_str: 16,
            fake_per: 12,
            fake_skills: Vec::new(),
        }
    }
}

impl GunAttack {
    fn resolve(&self, catalog: &Catalog) -> Result<Option<Firearm>> {
        let Some(gun) = catalog
            .item_kind(&self.gun_type)
            .and_then(|it| catalog.gun_stats(it))
        else {
            return Ok(None);
        };
        if !matches!(
            gun.skill.as_str(),
            "gun" | "pistol" | "smg" | "rifle" | "shotgun"
        ) {
            return Ok(None);
        }
        let spec = self
            .firing
            .as_ref()
            .map_err(|message| anyhow::anyhow!("{message}"))?;
        // A partial catalog may describe only the ammunition slot.
        if spec.ranges.is_empty() {
            return Ok(None);
        }
        ensure!(
            spec.cooldown > 0 && spec.move_cost > 0,
            "invalid monster firing period"
        );
        let mut modes = Vec::new();
        for &(near, far, ref name) in &spec.ranges {
            ensure!(near <= far && far > 0, "invalid gun range");
            // Some feral shooters name a single shot by its label.
            // A missing burst mode cannot be inferred from that label.
            let shots = gun
                .modes
                .get(name)
                .copied()
                .or_else(|| matches!(name.as_str(), "SINGLE" | "semi").then_some(1));
            if let Some(shots) = shots {
                modes.push(Mode { near, far, shots });
            }
        }
        let mut rounds = Vec::new();
        for id in catalog.compatible_ammo(self) {
            let Some(item) = catalog.item_kind(&id) else {
                continue;
            };
            let Some(shot) = catalog.configured_shot(gun, item, spec.fake_str) else {
                continue;
            };
            if shot.explosion.is_some()
                || shot.pellets != 1
                || !shot.damage.iter().any(|d| d.kind == DamageType::Bullet)
            {
                continue;
            }
            let volume = catalog
                .ammo_stats(item)
                .expect("configured cartridge")
                .loudness
                .clamp(0, 255) as u8;
            rounds.push(Round {
                id,
                volume,
                shot,
                payload: GunPayload::Bullet,
            });
        }
        if modes.is_empty() || rounds.is_empty() {
            return Ok(None);
        }
        let volume = match &spec.targeting_volume {
            Some(value) => value
                .trim()
                .strip_suffix("dB")
                .context("expected targeting volume in dB")?
                .trim()
                .parse()?,
            None => 6,
        };
        let skill = |id: &str, default| {
            if spec.fake_skills.is_empty() {
                return default;
            }
            spec.fake_skills
                .iter()
                .find(|(key, _)| key == id)
                .map_or(0, |(_, level)| u16::from(*level))
        };
        let aim = Aim {
            player: spec.require_targeting_player,
            monster: spec.require_targeting_monster,
            npc: spec.require_targeting_npc,
            cost: spec.targeting_cost,
            duration: spec.targeting_timeout,
            extend: spec.targeting_timeout_extend,
            volume,
        };
        ensure!(
            !(aim.player || aim.monster) || aim.duration > 0,
            "invalid targeting duration"
        );
        Ok(Some(Firearm {
            id: self.id.clone(),
            weapon: self.gun_type.clone(),
            cooldown: spec.cooldown,
            fire_cost: spec.move_cost,
            ammo_per_shot: gun.ammo_to_fire,
            aim,
            no_crits: spec.no_crits,
            dexterity: spec.fake_dex,
            perception: spec.fake_per,
            skill: skill("gun", 4) + skill(&gun.skill, 8),
            target_moving_vehicles: spec.target_moving_vehicles,
            modes,
            rounds,
        }))
    }
    pub(super) fn resolve_with_payloads(&self, catalog: &Catalog) -> Result<Option<Firearm>> {
        let Some(gun) = catalog
            .item_kind(&self.gun_type)
            .and_then(|it| catalog.mounted_gun(it).map(|(_, gun)| gun))
        else {
            return Ok(None);
        };
        let spec = self
            .firing
            .as_ref()
            .map_err(|message| anyhow::anyhow!("{message}"))?;
        if spec.ranges.is_empty() {
            return Ok(None);
        }
        ensure!(
            spec.cooldown > 0 && spec.move_cost > 0,
            "invalid monster firing period"
        );
        let mut modes = Vec::new();
        for &(near, far, ref name) in &spec.ranges {
            ensure!(near <= far && far > 0, "invalid gun range");
            let shots =
                gun.modes.get(name).copied().or_else(|| {
                    matches!(name.as_str(), "DEFAULT" | "SINGLE" | "semi").then_some(1)
                });
            if let Some(shots) = shots {
                modes.push(Mode { near, far, shots });
            }
        }
        if modes.is_empty() {
            return Ok(None);
        }
        let classify = |shot: &ShotStats| {
            if shot.explosion.is_some() {
                GunPayload::Explosive
            } else if shot.pellets > 1 {
                GunPayload::Shot {
                    pellets: shot.pellets,
                }
            } else if matches!(gun.skill.as_str(), "archery" | "throw") {
                GunPayload::Recoverable
            } else if shot.damage.iter().any(|d| d.kind == DamageType::Bullet)
                || shot.flight.disabling.tangle
            {
                GunPayload::Bullet
            } else {
                GunPayload::Beam
            }
        };
        let mut rounds = Vec::new();
        let mut ammo_per_shot = gun.ammo_to_fire;
        for id in catalog.compatible_ammo(self) {
            let Some(item) = catalog.item_kind(&id) else {
                continue;
            };
            let Some(shot) = catalog.configured_shot(gun, item, spec.fake_str) else {
                continue;
            };
            let volume = catalog
                .ammo_stats(item)
                .map_or(0, |a| a.loudness.clamp(0, 255) as u8);
            let payload = classify(&shot);
            rounds.push(Round {
                id,
                volume,
                shot,
                payload,
            });
        }
        // Self-powered energy/beam guns (e.g. `mon_laserturret`) supply their
        // own built-in projectile via `powered_shot()` without a physical round.
        // Guard against turning a physical gun with missing ammo into infinite ammo.
        if rounds.is_empty() && (gun.ammo_to_fire == 0 || gun.ammo_types.is_empty()) {
            let shot = gun.powered_shot();
            if !shot.damage.is_empty() {
                ammo_per_shot = 0;
                let payload = classify(&shot);
                let volume = gun.loudness.clamp(0, 255) as u8;
                rounds.push(Round {
                    id: String::new(),
                    volume,
                    shot,
                    payload,
                });
            }
        }
        if rounds.is_empty() {
            return Ok(None);
        }
        let volume = match &spec.targeting_volume {
            Some(value) => value
                .trim()
                .strip_suffix("dB")
                .context("expected targeting volume in dB")?
                .trim()
                .parse()?,
            None => 6,
        };
        let skill = |id: &str, default| {
            if spec.fake_skills.is_empty() {
                return default;
            }
            spec.fake_skills
                .iter()
                .find(|(key, _)| key == id)
                .map_or(0, |(_, level)| u16::from(*level))
        };
        let aim = Aim {
            player: spec.require_targeting_player,
            monster: spec.require_targeting_monster,
            npc: spec.require_targeting_npc,
            cost: spec.targeting_cost,
            duration: spec.targeting_timeout,
            extend: spec.targeting_timeout_extend,
            volume,
        };
        ensure!(
            !(aim.player || aim.monster) || aim.duration > 0,
            "invalid targeting duration"
        );
        Ok(Some(Firearm {
            id: self.id.clone(),
            weapon: self.gun_type.clone(),
            cooldown: spec.cooldown,
            fire_cost: spec.move_cost,
            ammo_per_shot,
            aim,
            no_crits: spec.no_crits,
            dexterity: spec.fake_dex,
            perception: spec.fake_per,
            skill: skill("gun", 4) + skill(&gun.skill, 8),
            target_moving_vehicles: spec.target_moving_vehicles,
            modes,
            rounds,
        }))
    }
}

impl Catalog {
    /// Cache only successful resolutions. Fingerprint stable ids and the
    /// values used at runtime, never the transient item table indexes.
    pub(crate) fn monster_guns(&self) -> Result<&MonsterGuns> {
        if let Some(index) = self.monster_guns.get() {
            return Ok(index);
        }
        let mut hash = Fingerprint::new();
        let mut weapons = BTreeMap::new();
        for def in self.monster_definitions().filter(|d| !d.guns.is_empty()) {
            let mut guns = Vec::new();
            for attack in &def.guns {
                if let Some(gun) = attack
                    .resolve(self)
                    .with_context(|| format!("{}: invalid gun attack {}", def.id, attack.id))?
                {
                    guns.push(gun);
                }
            }
            if !guns.is_empty() {
                hash.record(&(&def.id, &def.starting_ammo, &guns))?;
                weapons.insert(def.id.clone(), guns);
            }
        }
        Ok(self.monster_guns.get_or_init(|| MonsterGuns {
            rules: hash.finish(),
            weapons,
        }))
    }

    /// Extended monster gun catalog for `COMBAT_GUN_PAYLOADS`: includes
    /// multi-pellet shot, explosive shells, beams/energy, and arrows/thrown items.
    pub(crate) fn monster_gun_payloads(&self) -> Result<&MonsterGuns> {
        if let Some(index) = self.monster_gun_payloads.get() {
            return Ok(index);
        }
        let mut hash = Fingerprint::new();
        let mut weapons = BTreeMap::new();
        for def in self.monster_definitions().filter(|d| !d.guns.is_empty()) {
            let mut guns = Vec::new();
            for attack in &def.guns {
                if let Some(gun) = attack
                    .resolve_with_payloads(self)
                    .with_context(|| format!("{}: invalid gun attack {}", def.id, attack.id))?
                {
                    guns.push(gun);
                }
            }
            if !guns.is_empty() {
                hash.record(&(&def.id, &def.starting_ammo, &guns))?;
                weapons.insert(def.id.clone(), guns);
            }
        }
        Ok(self.monster_gun_payloads.get_or_init(|| MonsterGuns {
            rules: hash.finish(),
            weapons,
        }))
    }

    /// Returns `(monster_id, attack_id, gun_type, supported)` in deterministic order
    /// for every declared monster gun attack in the catalog.
    pub fn gun_payload_support_table(&self) -> Vec<(String, String, String, bool)> {
        let resolved = self.monster_gun_payloads().ok();
        let mut rows = Vec::new();
        for def in self.monster_definitions() {
            for attack in &def.guns {
                let supported = resolved
                    .is_some_and(|index| index.for_kind(&def.id).iter().any(|g| g.id == attack.id));
                rows.push((
                    def.id.clone(),
                    attack.id.clone(),
                    attack.gun_type.clone(),
                    supported,
                ));
            }
        }
        rows.sort();
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Resolve the shipped gun, including optional rounds. Its range bands
    /// switch from four shots to one at seventeen squares.
    #[test]
    fn turret_modes_and_mixed_cartridges() {
        let data = crate::catalog::checkout::data();
        let index = data.monster_guns().unwrap();
        assert_eq!(index.for_kind("mon_feral_labsecurity_9mm").len(), 1);
        // Count resolved monster kinds, not the raw attack declarations.
        assert_eq!(index.weapons.len(), 27);
        for (id, guns) in &index.weapons {
            let def = data.monster_definition(id).unwrap();
            assert!(!def.flags.contains("INTERIOR_AMMO"), "{id}");
            assert!(
                guns.iter().all(|g| g.loaded(&def.starting_ammo).is_some()),
                "{id}"
            );
        }
        assert!(index.for_kind("mon_laserturret").is_empty());
        let gun = &index.for_kind("mon_turret_light")[0];
        assert_eq!(gun.weapon, "ksub2000_turret_fake");
        assert_eq!(gun.shots_at(16), Some(4));
        assert_eq!(gun.shots_at(17), Some(1));
        assert_eq!(gun.shots_at(32), Some(1));
        assert_eq!(gun.shots_at(33), None);
        assert!(gun
            .rounds
            .iter()
            .any(|r| r.id == "9mmfmj" && r.shot.range == 32));
        assert_eq!(
            (
                gun.cooldown,
                gun.fire_cost,
                gun.aim.cost,
                gun.aim.duration,
                gun.aim.extend,
                gun.aim.volume
            ),
            (1, 150, 200, 8, -10, 46)
        );
        let mut ammo = BTreeMap::from([("9mmfmj".into(), 2), ("9mm".into(), 8)]);
        let (round, shots) = gun.loaded(&ammo).unwrap();
        assert_eq!((round.id.as_str(), shots), ("9mm", 8));
        ammo.remove("9mm");
        let (round, shots) = gun.loaded(&ammo).unwrap();
        assert_eq!((round.id.as_str(), shots), ("9mmfmj", 2));
        assert_eq!(round.shot.damage_after_armor(DamageType::Bullet, 10), 28);
        ammo.clear();
        assert!(gun.loaded(&ammo).is_none());
    }
}
