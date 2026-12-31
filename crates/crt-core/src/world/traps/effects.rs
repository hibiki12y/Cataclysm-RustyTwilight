//! Single-square trap actions from trapfunc.cpp. Traps use the same armor,
//! wound pools, monster deaths, inventory and blast propagation as combat.
use super::{anomalies, index, Point, Trap, TrapOutcome, World};
use crate::{
    AttackReport, AttackSource, BodyPart, Combatant, DamageReport, DamageType, DamageUnit,
    FieldKind, HitResult, Outcome, SpellEffect, TrapDrop,
};
use anyhow::{Context, Result};

fn spell_id(t: &Trap) -> Option<&str> {
    t.spell_data.as_ref()?.get("id")?.as_str()
}

fn spell_effect(id: &str) -> &str {
    if id == "spell_trap_can_alarm_trigger" {
        "spell_trap_can_alarm_effect"
    } else {
        id
    }
}

pub(super) fn single_square_spell(world: &World, trap: &Trap) -> bool {
    spell_id(trap)
        .and_then(|id| world.map.catalog().spell(spell_effect(id)))
        .is_some_and(|spell| {
            spell.radius(0) == 0
                && spell.trap_fire().is_none()
                && (matches!(spell.effect, Some(SpellEffect::Noise))
                    || spell.trap_damage().is_some())
        })
}

pub(super) fn active(t: &Trap) -> bool {
    matches!(
        t.action.as_str(),
        "bubble"
            | "glass"
            | "cot"
            | "beartrap"
            | "board"
            | "caltrops"
            | "caltrops_glass"
            | "tripwire"
            | "crossbow"
            | "shotgun"
            | "blade"
            | "boobytrap"
            | "landmine"
            | "pit"
            | "pit_spikes"
            | "pit_glass"
            | "lava"
            | "dissector"
            | "sinkhole"
    ) || t.action == "spell" && spell_id(t).is_some_and(|id| id.starts_with("spell_trap_"))
}

fn report(defender: Combatant) -> AttackReport {
    AttackReport {
        effects: Vec::new(),
        source: AttackSource::Trap,
        technique: None,
        trajectory: None,
        aimed_mount: None,
        weapon_attack: None,
        spell: None,
        block: None,
        attacker: Combatant::Player,
        unseen_attacker: false,
        defender,
        result: HitResult::Hit,
        part: None,
        attack_roll: 0,
        dodge_roll: 0,
        retaliation: false,
        mutation: None,
        damage: Vec::new(),
    }
}

type Hit = (BodyPart, DamageType, u16);

impl World<'_> {
    pub(super) fn trap_drops(&mut self, p: Point, drops: &[TrapDrop]) -> Result<u16> {
        if drops.is_empty() {
            return Ok(0);
        }
        let prior = self.items.clone();
        let data = self.map.catalog();
        let mut total = 0;
        for drop in drops {
            let add = || -> Result<_> {
                let def = data
                    .item_definition(&drop.item)
                    .context("missing trap component")?;
                let item = data
                    .item_kind(&drop.item)
                    .context("unavailable trap component")?;
                let units = if def.count_by_charges {
                    drop.quantity
                        .checked_mul(drop.charges)
                        .context("too many trap charges")?
                } else {
                    drop.quantity
                };
                Ok((item, units))
            };
            if let Err(err) =
                add().and_then(|(item, count)| self.insert_items(item, count, Some(p)))
            {
                self.items = prior;
                return Err(err);
            }
            total += drop.quantity;
        }
        Ok(total)
    }

    /// The CRT health model assigns foot wounds to the corresponding leg.
    fn trap_hits(&mut self, actor: Option<usize>, hits: Vec<Hit>, armor: u16, seen: bool) {
        if hits.is_empty() {
            return;
        }
        if let Some(i) = actor {
            let kind = self.zombies[i].kind;
            let defenses = self.monster_defenses(&self.zombies[i]);
            let profile = defenses.as_deref();
            let mut log = report(Combatant::Monster(kind.id().to_owned()));
            for (_, ty, raw) in hits {
                let mut unit = DamageUnit {
                    kind: ty,
                    amount: raw,
                    penetration: 0,
                };
                if let Some(m) = profile {
                    m.mitigate(&mut unit);
                }
                log.damage.push(DamageReport {
                    kind: ty,
                    raw,
                    blocked: raw - unit.amount,
                    dealt: unit.amount,
                    flared: crate::world::Flared::None,
                });
            }
            let feedback = (self.last_target, self.damage_dealt);
            let mut blasts = Default::default();
            // BN's traps have no attacker, so the death is nobody's deed.
            let credit = crate::world::death::KillCredit::Shared;
            let outcome = self.damage_monster_as(i, &mut log, credit, &mut blasts);
            if seen && outcome != Outcome::Blocked {
                self.combat_state().record(log);
            } else {
                (self.last_target, self.damage_dealt) = feedback;
            }
            blasts.resolve(self);
        } else {
            for (part, kind, amount) in hits {
                if self.hp == 0 {
                    break;
                }
                if amount != 0 {
                    self.resolve_incoming(
                        report(Combatant::Player),
                        part,
                        vec![DamageUnit {
                            kind,
                            amount,
                            penetration: 0,
                        }],
                        false,
                        Some(armor),
                        Default::default(),
                    );
                }
            }
        }
    }

    fn projectile_square(&mut self) -> BodyPart {
        match self.roll_trap(1, 10) {
            1..=4 => {
                if self.roll_trap(0, 1) == 0 {
                    BodyPart::LegL
                } else {
                    BodyPart::LegR
                }
            }
            10 => BodyPart::Head,
            _ => BodyPart::Torso,
        }
    }

    fn pit_hits(&mut self, action: &str, monster: bool, dodge: u32, hits: &mut Vec<Hit>) {
        use BodyPart::*;
        use DamageType::*;
        if !monster
            && (self.has_mutation("WINGS_BIRD")
                || self.has_mutation("WEB_RAPPEL")
                || self.bionic_active("bio_shock_absorber")
                || self.has_mutation("WINGS_BUTTERFLY") && self.roll_trap(0, 1) == 0)
        {
            return;
        }
        if matches!(action, "pit" | "sinkhole") {
            if monster {
                for part in [LegL, LegR] {
                    hits.push((part, Bash, self.roll_trap(10, 20) as u16));
                }
            } else {
                let damage = self
                    .roll_trap(10, 20)
                    .saturating_sub(self.roll_trap(dodge, dodge * 5));
                if damage > 0 {
                    let blunt = self.roll_trap(damage / 2, damage) as u16;
                    for part in BodyPart::MAIN {
                        hits.push((part, True, blunt));
                    }
                    for part in [LegL, LegR] {
                        hits.push((part, Bash, damage as u16));
                    }
                }
            }
        } else if monster {
            hits.push((Torso, Cut, self.roll_trap(20, 50) as u16));
        } else if self.roll_trap(5, 30) >= dodge {
            let glass = action == "pit_glass";
            let part = match self.roll_trap(1, 10) {
                1 => LegL,
                2 => LegR,
                3 => ArmL,
                4 => ArmR,
                5 if glass => LegL,
                6 if glass => LegR,
                _ => Torso,
            };
            let damage = if glass {
                self.roll_trap(15, 35)
            } else {
                self.roll_trap(20, 50)
            };
            hits.push((part, Cut, damage as u16));
        }
    }

    /// Charge escape time once, as part of the movement that triggered the
    /// trap. This avoids a second move, pickup or stamina recovery.
    pub(in crate::world) fn trap_delay(&self) -> u32 {
        let Some(e) = self
            .trap_event()
            .filter(|e| e.monster.is_none() && e.outcome == TrapOutcome::Triggered)
        else {
            return 0;
        };
        match self.map.catalog().trap(&e.id).map(|t| t.action.as_str()) {
            Some("tripwire") => 150,
            Some("beartrap") => 300,
            Some("pit" | "pit_spikes" | "pit_glass" | "sinkhole") => 100,
            _ => 0,
        }
    }

    pub(super) fn trigger_trap(
        &mut self,
        p: Point,
        t: &Trap,
        actor: Option<usize>,
        misfire: bool,
        now: u64,
    ) {
        use BodyPart::*;
        use DamageType::*;
        if super::temple::from_temple(t) {
            return self.spring_temple_trap(p, t, actor);
        }
        // BN's shadow ignores everyone but the survivor.
        if t.action == "shadow" && actor.is_some() {
            return;
        }
        // A new creature shifts the list, so find this one again by its number.
        let slot = actor.map(|i| self.zombies[i].spawn_index);
        let seen = actor.is_none() || self.can_see(p);
        let monster = actor.map(|i| self.zombies[i].kind.id().to_owned());
        let key = index(&self.map, p);
        let mut hits = Vec::new();
        let mut effect = None;
        #[cfg(feature = "lua")]
        if t.action == "lua" {
            effect = self.apply_trap_script(p, t, monster.as_deref());
            match effect {
                Some(super::TrapEffect::Shock) => hits.push((Torso, Electric, 30)),
                Some(_) => {}
                None => {
                    if misfire {
                        self.trap_note(p, t, TrapOutcome::Misfire, None, 0, None);
                    }
                    return;
                }
            }
        }
        if seen {
            self.trap_area_mut().remember(key, t);
        }
        let mut noise = 0;
        let mut delay = 0;
        let mut armor = 100;
        let dodge = actor
            .and_then(|i| self.monster_definition(self.zombies[i].kind))
            .map_or_else(
                || u32::from(self.skill("dodge")),
                |d| u32::from(d.combat.dodge),
            );
        let action = t.action.as_str();
        match action {
            "map_regen" => {
                if let Some(shift) = self
                    .map
                    .shift
                    .clone()
                    .filter(|s| s.trap == t.id && self.settlement_enabled())
                {
                    for &(at, cell) in &shift.changes {
                        self.edit_site(at, cell);
                    }
                    let pads = self
                        .map
                        .initial_traps()
                        .iter()
                        .filter(|pad| pad.id == t.id)
                        .map(|pad| index(&self.map, pad.position))
                        .collect::<Vec<_>>();
                    for pad in pads {
                        self.trap_area_mut().remove(pad);
                    }
                }
            }
            "telepad" | "portal" => {
                noise = 70;
                effect = Some(self.telepad(actor));
            }
            "goo" | "glow" | "hum" | "shadow" | "drain" | "snake" => {
                let strange = self.strange_trap(p, t, actor, now);
                noise = strange.noise;
                hits.extend(strange.hits);
            }
            "bubble" => noise = 65,
            "cot" => delay = 100,
            "glass" => {
                let damage = self.roll_trap(0, 20).saturating_sub(10) as u16;
                noise = 60;
                if damage != 0 {
                    delay = 80;
                    hits.extend([(LegL, Cut, damage), (LegR, Cut, damage)]);
                }
            }
            "beartrap" => {
                let leg = if self.roll_trap(0, 1) == 0 {
                    LegL
                } else {
                    LegR
                };
                noise = 80;
                delay = 300;
                hits.extend([(leg, Bash, 12), (leg, Cut, 18)]);
            }
            "board" | "caltrops" | "caltrops_glass" => {
                delay = 80;
                if action == "caltrops_glass" {
                    noise = 60;
                }
                let range = match (action == "board", actor.is_some()) {
                    (true, true) => (3, 5),
                    (true, false) => (6, 10),
                    (false, true) => (9, 15),
                    (false, false) => (9, 30),
                };
                for part in [LegL, LegR] {
                    hits.push((part, Cut, self.roll_trap(range.0, range.1) as u16));
                }
            }
            "tripwire" => {
                delay = 150;
                if actor.is_some() {
                    if self.roll_trap(0, 10) > dodge {
                        hits.push((Torso, True, self.roll_trap(1, 4) as u16));
                    }
                } else if self.roll_trap(5, 20)
                    > u32::from(self.survivor.map_or(8, |s| s.dexterity))
                {
                    let hit = self.roll_trap(1, 4) as u16;
                    for part in BodyPart::MAIN {
                        hits.push((part, True, hit));
                    }
                }
            }
            "crossbow" => {
                let hit = if let Some(i) = actor {
                    let chance = match self
                        .monster_definition(self.zombies[i].kind)
                        .map(|d| d.combat.size_penalty)
                    {
                        Some(30) => 50,
                        Some(15) => 8,
                        Some(-10) => 4,
                        Some(-20) => 1,
                        _ => 6,
                    };
                    self.roll_trap(1, chance) == 1
                } else {
                    self.roll_trap(1, 4) != 1 && self.roll_trap(8, 20) > dodge
                };
                if hit {
                    hits.push((
                        self.projectile_square(),
                        Stab,
                        self.roll_trap(30, 45) as u16,
                    ));
                }
                if !hit || self.roll_trap(1, 10) != 1 {
                    if let Some(item) = self.map.catalog().item_kind("bolt_steel") {
                        let _ = self.insert_items(item, 1, Some(p));
                    }
                }
            }
            "shotgun" => {
                noise = 160;
                armor = 150;
                if actor.is_some() || self.roll_trap(5, 50) > dodge {
                    let part = self.projectile_square();
                    for _ in 0..=u8::from(t.id == "tr_shotgun_2") {
                        hits.push((part, Bullet, self.roll_trap(60, 80) as u16));
                    }
                }
            }
            "blade" => hits.extend([(Torso, Bash, 12), (Torso, Cut, 30)]),
            "pit" | "pit_spikes" | "pit_glass" | "sinkhole" => {
                delay = 100;
                self.pit_hits(action, actor.is_some(), dodge, &mut hits);
            }
            "lava" => hits.extend([
                (LegL, Heat, 20),
                (LegR, Heat, 20),
                (LegL, Heat, 20),
                (LegR, Heat, 20),
            ]),
            "dissector" => {
                noise = 70;
                for part in BodyPart::MAIN {
                    let amount = match part {
                        Head => 15,
                        Torso => 20,
                        _ => 12,
                    };
                    hits.push((part, Cut, amount));
                }
            }
            "spell" => {
                if let Some(id) = spell_id(t) {
                    if let Some(spell) = self.map.catalog().spell(spell_effect(id)) {
                        let (min, max) = spell.power(0);
                        let power = self
                            .roll_trap(min.max(0) as u32, max.max(0) as u32)
                            .min(u32::from(u16::MAX)) as u16;
                        if let Some((intensity, radius)) = spell.trap_fire() {
                            let cells = crate::world::senses::square(&self.map, p, radius)
                                .filter(|&at| {
                                    self.map.standing_cost(at).is_some() && self.map.sees(p, at)
                                })
                                .map(|at| (at, intensity))
                                .collect();
                            let _ = self.add_field_area(FieldKind::Fire, cells);
                        }
                        if matches!(spell.effect, Some(SpellEffect::Noise)) {
                            noise = power.min(255) as u8;
                        } else if let Some(kind) = spell.trap_damage().filter(|_| power > 0) {
                            if actor.is_none() && self.equipment_blocks_enabled() {
                                self.with_survivor_area(|world| {
                                    world.spell_hit_player(
                                        spell,
                                        AttackSource::Trap,
                                        DamageUnit {
                                            kind,
                                            amount: power,
                                            penetration: spell.penetration(0),
                                        },
                                    )
                                });
                            } else {
                                hits.push((Torso, kind, power));
                            }
                        }
                    }
                }
            }
            "boobytrap" | "landmine" => {
                if self.in_wave(crate::world::gates::COMBAT_STRANGE_TRAPS) && t.remove_on_trigger {
                    // The mine is spent before its own blast reaches its square.
                    self.trap_area_mut().remove(key);
                }
                self.trap_blast(p, anomalies::mine_blast(), now, Some(self.player));
            }
            _ => {}
        }
        if noise > 0 {
            self.noise(p, noise, now);
        }
        let found = slot.and_then(|slot| {
            self.zombies
                .binary_search_by_key(&slot, |m| m.spawn_index)
                .ok()
        });
        if slot.is_some() && found.is_none() {
            // Nothing is left to hurt or to delay.
            hits.clear();
            delay = 0;
        }
        let actor = found;
        if delay > 0 {
            if let Some(i) = actor {
                let advanced = self.advanced_tactics_enabled();
                let victim = &mut self.zombies[i];
                victim.credit = 0;
                if advanced {
                    victim.timers.down_until = now.saturating_add(delay);
                }
            }
        }
        if misfire && actor.is_none() && self.zones.edge.is_some() && !hits.is_empty() {
            self.with_survivor_area(|world| world.trap_hits(None, hits, armor, seen));
        } else {
            self.trap_hits(actor, hits, armor, seen);
        }
        if t.remove_on_trigger {
            self.trap_area_mut().remove(key);
        }
        // Spent components differ from a successful disarm. Keep the hazard
        // spent even when a full ground stack cannot accept its remains.
        let _ = self.trap_drops(p, &t.trigger_items);
        if seen && !t.always_invisible {
            let outcome = if misfire {
                TrapOutcome::Misfire
            } else {
                TrapOutcome::Triggered
            };
            self.trap_note(p, t, outcome, monster, 0, effect);
        }
    }
}
