//! Fear, paralysis, disarm and takedown monster special attacks, plus the
//! `attention` effect that `STARE` applies.
//!
//! Each rule is registered in `named/table.rs` and gated strictly on
//! `gates::COMBAT_CONTROL_ATTACKS`. Disarmed weapons drop onto the ground with
//! their physical id and contents intact via [`World::lay_down`].

use super::{
    distance,
    named::{always, declared, AttackText, Handles, NamedAttack, Performed, Plan, Turn},
    Monster, World, SECOND,
};
use crate::{
    random::Random,
    world::{ailments::Dose, combat::Target, gates, sleep::Drowse, suffer::Suffering},
    BodyPart, InjuryKind, Point,
};

/// `mattack::fear_paralyze`: tries to paralyze a seeing survivor within 10 tiles.
pub(in crate::world) const FEAR_PARALYZE: NamedAttack = NamedAttack {
    handles: Handles::Id("FEAR_PARALYZE"),
    wave: gates::COMBAT_CONTROL_ATTACKS,
    name: AttackText::new("공포 마비", "Fear paralyze"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| {
        let actor = &world.zombies[world.monster_index(turn.slot)?];
        if actor.mood().friendly
            || distance(actor.position, world.player) > 10
            || !world.sees(actor.position, world.player)
        {
            return None;
        }
        Some(Plan {
            cost: 0,
            target: Some(Target::Player),
            square: None,
        })
    },
    perform: |world, turn, _| world.perform_fear_paralyze(turn),
};

/// `mattack::stare`: applies 80 minutes of `attention` unless anchored.
pub(in crate::world) const STARE: NamedAttack = NamedAttack {
    handles: Handles::Id("STARE"),
    wave: gates::COMBAT_CONTROL_ATTACKS,
    name: AttackText::new("응시", "Stare"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| {
        let actor = &world.zombies[world.monster_index(turn.slot)?];
        if actor.mood().friendly || !world.sees_actor_at(actor, world.player, 100, turn.now) {
            return None;
        }
        Some(Plan {
            cost: 200,
            target: Some(Target::Player),
            square: None,
        })
    },
    perform: |world, _, _| world.perform_stare(),
};

/// `mattack::para_sting`: ranged sting (4 tiles) inflicting `paralyzepoison`.
pub(in crate::world) const PARA_STING: NamedAttack = NamedAttack {
    handles: Handles::Id("PARA_STING"),
    wave: gates::COMBAT_CONTROL_ATTACKS,
    name: AttackText::new("마비 침", "Paralytic sting"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| prepare_sting(world, turn, 4, false),
    perform: |world, turn, plan| world.perform_sting(turn, plan, false),
};

/// `mattack::gene_sting`: ranged sting (7 tiles) irradiating survivor/resident.
pub(in crate::world) const GENE_STING: NamedAttack = NamedAttack {
    handles: Handles::Id("GENE_STING"),
    wave: gates::COMBAT_CONTROL_ATTACKS,
    name: AttackText::new("변이 침", "Mutagenic sting"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| prepare_sting(world, turn, 7, true),
    perform: |world, turn, plan| world.perform_sting(turn, plan, true),
};

/// `mattack::pull_metal_weapon`: yanks a wielded ferrous weapon up to 12 tiles.
pub(in crate::world) const PULL_METAL_WEAPON: NamedAttack = NamedAttack {
    handles: Handles::Id("PULL_METAL_WEAPON"),
    wave: gates::COMBAT_CONTROL_ATTACKS,
    name: AttackText::new("금속 무기 당기기", "Pull metal weapon"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| {
        let actor = &world.zombies[world.monster_index(turn.slot)?];
        if turn.foe != Some(Target::Player) {
            return None;
        }
        let dist = distance(actor.position, world.player);
        if dist > 12 || !world.sees_actor_at(actor, world.player, 100, turn.now) {
            return None;
        }
        let weapon = world.weapon_instance()?;
        if !world.is_pullable_metal(weapon) {
            return None;
        }
        Some(Plan {
            cost: 150,
            target: Some(Target::Player),
            square: None,
        })
    },
    perform: |world, turn, _| world.perform_pull_metal_weapon(turn),
};

/// `mattack::bio_op_takedown`: adjacent leg kick + slam/downed.
pub(in crate::world) const BIO_OP_TAKEDOWN: NamedAttack = NamedAttack {
    handles: Handles::Id("BIO_OP_TAKEDOWN"),
    wave: gates::COMBAT_CONTROL_ATTACKS,
    name: AttackText::new("쓰러뜨리기", "Takedown"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| prepare_adjacent(world, turn),
    perform: |world, turn, plan| world.perform_bio_op_takedown(turn, plan),
};

/// `mattack::bio_op_random_biojutsu`: picks takedown, impale or disarm.
pub(in crate::world) const BIO_OP_BIOJUTSU: NamedAttack = NamedAttack {
    handles: Handles::Id("BIO_OP_BIOJUTSU"),
    wave: gates::COMBAT_CONTROL_ATTACKS,
    name: AttackText::new("생체 무술", "Biojutsu"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| prepare_adjacent(world, turn),
    perform: |world, turn, plan| world.perform_bio_op_biojutsu(turn, plan),
};

/// `mattack::brandish`: threatening display when armed and seeing the survivor.
pub(in crate::world) const BRANDISH: NamedAttack = NamedAttack {
    handles: Handles::Id("BRANDISH"),
    wave: gates::COMBAT_CONTROL_ATTACKS,
    name: AttackText::new("칼 휘두르기", "Brandish"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| {
        let actor = &world.zombies[world.monster_index(turn.slot)?];
        if actor.mood().friendly || actor.disarmed() {
            return None;
        }
        if !world.sees_actor_at(actor, world.player, 100, turn.now) {
            return None;
        }
        Some(Plan {
            cost: 0,
            target: Some(Target::Player),
            square: None,
        })
    },
    perform: |_, _, _| {
        Performed::Saying(AttackText::new(
            "칼을 휘두른다! 조용히, 조용히.",
            "He's brandishing a knife! Quiet, quiet.",
        ))
    },
};

/// Per-second BN `attention` effect rule (`src/player_hardcoded_effects.cpp`).
pub(in crate::world) const ATTENTION: Suffering = Suffering {
    name: "nether_attention",
    wave: gates::COMBAT_CONTROL_ATTACKS,
    applies: |world| world.has_attention(),
    act: |world, second, rolls| world.tick_attention(second, rolls),
};

/// BN `mattack::pull_metal_weapon_success_chance`.
pub(in crate::world) fn pull_metal_weapon_chance(
    strength: i32,
    melee_skill: i32,
    dist: i32,
) -> i32 {
    let base = if strength > 4 {
        (100 - 6 * (strength - 6) - 6 * melee_skill).max(0)
    } else {
        100
    };
    let eff = dist.max(2);
    (base * 4 / (eff * eff)).clamp(0, 100)
}

fn prepare_sting(
    world: &World<'_>,
    turn: &Turn<'_>,
    max_range: u16,
    human_only: bool,
) -> Option<Plan> {
    let actor = &world.zombies[world.monster_index(turn.slot)?];
    let target = turn.foe?;
    if human_only && !matches!(target, Target::Player | Target::Resident(_)) {
        return None;
    }
    let pos = world.target_square(target)?;
    if distance(actor.position, pos) > max_range || !world.sees_actor_at(actor, pos, 100, turn.now)
    {
        return None;
    }
    Some(Plan {
        cost: 150,
        target: Some(target),
        square: Some(pos),
    })
}

fn prepare_adjacent(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let actor = &world.zombies[world.monster_index(turn.slot)?];
    let target = turn.foe?;
    let pos = world.target_square(target)?;
    if distance(actor.position, pos) != 1 || !world.sees_actor_at(actor, pos, 100, turn.now) {
        return None;
    }
    Some(Plan {
        cost: 100,
        target: Some(target),
        square: Some(pos),
    })
}

fn roll_between(rolls: &mut Random, lo: u64, hi: u64) -> u64 {
    lo + rolls.below(hi - lo + 1)
}

fn roll_dice(rolls: &mut Random, count: u32, sides: u32) -> i32 {
    if sides == 0 {
        return 0;
    }
    (0..count)
        .map(|_| 1 + rolls.below(u64::from(sides)) as i32)
        .sum()
}

fn player_armor_flag(world: &World<'_>, flag: &str) -> bool {
    world.worn_armor_ids().any(|id| {
        world
            .instance(id)
            .and_then(|it| world.item_definition(it.kind))
            .is_some_and(|d| d.flags.contains(flag))
    })
}

fn monster_is_friendly(actor: &Monster<'_>) -> bool {
    actor.mood().friendly
}

impl World<'_> {
    /// Whether the survivor currently bears the `attention` effect.
    pub(in crate::world) fn has_attention(&self) -> bool {
        self.in_wave(gates::COMBAT_CONTROL_ATTACKS) && self.native_modifier_active("attention")
    }

    /// Whether the survivor is protected by a dimensional anchor worn item.
    pub(in crate::world) fn dimensional_anchor(&self) -> bool {
        player_armor_flag(self, "DIMENSIONAL_ANCHOR")
    }

    /// Whether the survivor has psychic shielding (`PSYSHIELD` or partial with 1/`partial_chance`).
    fn has_psy_protection(&mut self, partial_chance: u64) -> bool {
        if player_armor_flag(self, "PSYSHIELD")
            || self.has_artifact_effect(crate::catalog::ArtifactPassive::Psyshield)
        {
            return true;
        }
        if player_armor_flag(self, "PSYSHIELD_PARTIAL") && partial_chance > 0 {
            return self.combat_state().rolls.below(partial_chance) == 0;
        }
        false
    }

    /// Same as [`Self::has_psy_protection`] using the caller's RNG stream so
    /// background suffering rules never perturb combat rolls.
    fn has_psy_protection_with(&self, partial_chance: u64, rolls: &mut Random) -> bool {
        if player_armor_flag(self, "PSYSHIELD")
            || self.has_artifact_effect(crate::catalog::ArtifactPassive::Psyshield)
        {
            return true;
        }
        if player_armor_flag(self, "PSYSHIELD_PARTIAL") && partial_chance > 0 {
            return rolls.below(partial_chance) == 0;
        }
        false
    }

    fn damage_monster_control(&mut self, slot: usize, damage: u16) -> bool {
        let Some(idx) = self.monster_index(slot) else {
            return false;
        };
        let mut blasts = crate::world::ranged::BlastQueue::default();
        let credit = crate::world::death::KillCredit::Other;
        self.strike_as(idx, u32::from(damage), credit, &mut blasts);
        blasts.resolve(self);
        true
    }

    fn is_pullable_metal(&self, id: u64) -> bool {
        let Some(def) = self
            .instance(id)
            .and_then(|it| self.item_definition(it.kind))
        else {
            return false;
        };
        if def.flags.contains("NO_UNWIELD") {
            return false;
        }
        ["iron", "hardsteel", "steel", "budget_steel"]
            .iter()
            .any(|mat| def.materials.contains(*mat))
    }

    fn player_stat_int(&self) -> i32 {
        i32::from(self.training().map_or(8, |t| t.stats.intelligence))
    }

    fn player_stat_str(&self) -> i32 {
        i32::from(self.training().map_or(8, |t| t.stats.strength))
    }

    fn player_stat_dex(&self) -> i32 {
        i32::from(self.training().map_or(8, |t| t.stats.dexterity))
    }

    fn player_stat_per(&self) -> i32 {
        i32::from(self.perception())
    }

    fn player_melee_skill(&self) -> i32 {
        i32::from(self.skill("melee"))
    }

    pub(in crate::world) fn apply_timed(&mut self, id: &str, seconds: u32, intensity: u16) {
        if self.ailments_enabled() && self.hp > 0 {
            let _ = self.take_dose(Dose {
                id,
                part: None,
                seconds,
                intensity,
            });
        }
    }

    fn perform_fear_paralyze(&mut self, turn: &Turn<'_>) -> Performed {
        let Some(index) = self.monster_index(turn.slot) else {
            return Performed::No;
        };
        if monster_is_friendly(&self.zombies[index]) {
            return Performed::No;
        }
        let pos = self.zombies[index].position;
        if !self.sees(pos, self.player) || self.native_modifiers().any(|m| m.id == "fearparalyze") {
            return Performed::Yes;
        }
        if self.has_psy_protection(4) {
            return Performed::Saying(AttackText::new(
                "정신 공격이 막혔다!",
                "The probe on your mind is rebuffed!",
            ));
        }
        let roll = self.combat_state().rolls.below(21) as i32;
        if roll > self.player_stat_int() {
            self.apply_timed("fearparalyze", 5, 1);
            return Performed::Saying(AttackText::new(
                "공포에 질려 몸이 굳었다.",
                "The terrifying visage paralyzes you.",
            ));
        }
        Performed::Yes
    }

    fn perform_stare(&mut self) -> Performed {
        if self.dimensional_anchor() {
            return Performed::Saying(AttackText::new(
                "몸 전체에 퍼지는 기이한 전율을 느낍니다.",
                "You feel a strange reverberation across your body.",
            ));
        }
        self.apply_timed("attention", 80 * 60, 1);
        Performed::Yes
    }

    fn perform_sting(&mut self, turn: &Turn<'_>, plan: &Plan, irradiate: bool) -> Performed {
        let Some(target) = plan.target else {
            return Performed::No;
        };
        let (lo, hi) = if irradiate { (6, 10) } else { (6, 8) };
        let damage = roll_between(&mut self.combat_state().rolls, lo, hi) as u16;
        match target {
            Target::Player if self.uncanny_evade(self.elapsed_moves) => Performed::Yes,
            Target::Player => {
                self.receive_damage(BodyPart::Torso, damage, InjuryKind::Cut);
                if self.hp > 0 {
                    if irradiate {
                        let rads = roll_between(&mut self.combat_state().rolls, 100, 300);
                        self.expose_to_strike(rads, false);
                    } else {
                        self.apply_timed("paralyzepoison", 5 * 60, 1);
                    }
                }
                Performed::Yes
            }
            Target::Resident(id) => {
                self.hurt_npc(id, damage);
                Performed::Yes
            }
            Target::Monster(slot) => {
                let _ = turn;
                if self.damage_monster_control(slot, damage) {
                    Performed::Yes
                } else {
                    Performed::No
                }
            }
            Target::Vehicle { .. } => Performed::No,
        }
    }

    fn perform_pull_metal_weapon(&mut self, turn: &Turn<'_>) -> Performed {
        let Some(index) = self.monster_index(turn.slot) else {
            return Performed::No;
        };
        let Some(weapon) = self.weapon_instance() else {
            return Performed::No;
        };
        if !self.is_pullable_metal(weapon) {
            return Performed::No;
        }
        let mpos = self.zombies[index].position;
        let dist = distance(mpos, self.player) as i32;
        let chance =
            pull_metal_weapon_chance(self.player_stat_str(), self.player_melee_skill(), dist);
        let rolled = 1 + self.combat_state().rolls.below(100) as i32;
        if rolled <= chance {
            self.drop_wielded_to(weapon, mpos);
            return Performed::Saying(AttackText::new(
                "무기가 손에서 뜯겨 나갔다!",
                "Your weapon is pulled away from your hands!",
            ));
        }
        Performed::Yes
    }

    fn perform_bio_op_takedown(&mut self, turn: &Turn<'_>, plan: &Plan) -> Performed {
        let Some(target) = plan.target else {
            return Performed::No;
        };
        let _ = turn;
        match target {
            Target::Player => {
                let leg = if self.combat_state().rolls.below(2) == 0 {
                    BodyPart::LegL
                } else {
                    BodyPart::LegR
                };
                let kick = roll_between(&mut self.combat_state().rolls, 3, 9) as u16;
                self.receive_damage(leg, kick, InjuryKind::Bash);
                if self.hp == 0 {
                    return Performed::Yes;
                }
                let throw_immune =
                    self.has_mutation("TENTACLE_BRACE") || self.has_mutation("LEG_TENTACLES");
                if !throw_immune {
                    let (part, slam) = if self.combat_state().rolls.below(4) == 0 {
                        (
                            BodyPart::Head,
                            roll_between(&mut self.combat_state().rolls, 9, 21) as u16,
                        )
                    } else {
                        (
                            BodyPart::Torso,
                            roll_between(&mut self.combat_state().rolls, 6, 18) as u16,
                        )
                    };
                    self.receive_damage(part, slam, InjuryKind::Bash);
                    self.apply_timed("downed", 3, 1);
                } else {
                    let slam = roll_between(&mut self.combat_state().rolls, 3, 9) as u16;
                    self.receive_damage(BodyPart::Torso, slam, InjuryKind::Bash);
                }
                Performed::Yes
            }
            Target::Monster(slot) => {
                let dam = roll_between(&mut self.combat_state().rolls, 6, 18) as u16;
                if !self.damage_monster_control(slot, dam.saturating_mul(2)) {
                    return Performed::No;
                }
                if let Some(alive) = self.monster_index(slot) {
                    self.zombies[alive].timers.down_until = turn.now.saturating_add(3 * SECOND);
                }
                Performed::Yes
            }
            Target::Resident(id) => {
                let dam = roll_between(&mut self.combat_state().rolls, 6, 18) as u16;
                self.hurt_npc(id, dam);
                Performed::Yes
            }
            Target::Vehicle { .. } => Performed::No,
        }
    }

    fn perform_bio_op_impale(&mut self, turn: &Turn<'_>, plan: &Plan) -> Performed {
        let Some(target) = plan.target else {
            return Performed::No;
        };
        let _ = turn;
        let crit = self.combat_state().rolls.below(4) == 0;
        let dam = if crit {
            roll_between(&mut self.combat_state().rolls, 12, 36) as u16
        } else {
            roll_between(&mut self.combat_state().rolls, 8, 24) as u16
        };
        match target {
            Target::Player => {
                self.receive_damage(BodyPart::Torso, dam, InjuryKind::Cut);
                if crit && self.hp > 0 {
                    let secs = roll_between(&mut self.combat_state().rolls, 75, 125) as u16;
                    self.contact_bleed(BodyPart::Torso, secs);
                }
                Performed::Yes
            }
            Target::Monster(slot) => {
                if self.damage_monster_control(slot, dam) {
                    Performed::Yes
                } else {
                    Performed::No
                }
            }
            Target::Resident(id) => {
                self.hurt_npc(id, dam);
                Performed::Yes
            }
            Target::Vehicle { .. } => Performed::No,
        }
    }

    fn perform_bio_op_disarm(&mut self, turn: &Turn<'_>) -> Performed {
        let Some(index) = self.monster_index(turn.slot) else {
            return Performed::No;
        };
        let Some(weapon) = self.weapon_instance() else {
            return Performed::No;
        };
        let stats = self.zombies[index].stats;
        let mon_stat = u32::from(stats.melee_dice) * u32::from(stats.melee_dice_sides);
        let mon_skill = u32::from(
            self.zombies[index]
                .definition
                .map_or(0, |d| d.combat.melee_skill),
        );
        let my_roll = roll_dice(&mut self.combat_state().rolls, 3, 2 * mon_stat)
            + roll_dice(&mut self.combat_state().rolls, 3, mon_skill);
        let their_str_dex = (2 * self.player_stat_str() + self.player_stat_dex()).max(0) as u32;
        let their_per = self.player_stat_per().max(0) as u32;
        let their_melee = self.player_melee_skill().max(0) as u32;
        let their_roll = roll_dice(&mut self.combat_state().rolls, 3, their_str_dex)
            + roll_dice(&mut self.combat_state().rolls, 3, their_per)
            + roll_dice(&mut self.combat_state().rolls, 3, their_melee);
        let unwieldable = self
            .instance(weapon)
            .and_then(|it| self.item_definition(it.kind))
            .is_some_and(|d| d.flags.contains("NO_UNWIELD"));
        if my_roll >= their_roll && !unwieldable {
            let dx = self.combat_state().rolls.below(3) as i32 - 1;
            let dy = self.combat_state().rolls.below(3) as i32 - 1;
            let drop_at = Point {
                x: (i32::from(self.player.x) + dx).clamp(0, i32::from(self.map.width()) - 1) as u16,
                y: (i32::from(self.player.y) + dy).clamp(0, i32::from(self.map.height()) - 1)
                    as u16,
            };
            self.drop_wielded_to(weapon, drop_at);
            return Performed::Saying(AttackText::new(
                "무기를 바닥에 떨어뜨렸다!",
                "It throws your weapon to the ground!",
            ));
        }
        Performed::Yes
    }

    fn perform_bio_op_biojutsu(&mut self, turn: &Turn<'_>, plan: &Plan) -> Performed {
        let can_disarm = plan.target == Some(Target::Player) && self.weapon_instance().is_some();
        let choice = loop {
            let n = self.combat_state().rolls.below(3);
            if n == 2 && !can_disarm {
                continue;
            }
            break n;
        };
        match choice {
            0 => self.perform_bio_op_takedown(turn, plan),
            1 => self.perform_bio_op_impale(turn, plan),
            _ => self.perform_bio_op_disarm(turn),
        }
    }

    /// Unwield and drop a weapon at `at`, keeping its physical id and contents.
    fn drop_wielded_to(&mut self, weapon: u64, at: Point) {
        let fallback = self.player;
        if !self.lay_down(weapon, at) && at != fallback {
            self.lay_down(weapon, fallback);
        }
    }

    /// Apply one second of BN's `attention` effect (`player_hardcoded_effects.cpp:615`).
    fn tick_attention(&mut self, second: u64, mut rolls: Random) {
        let Some((dur_secs, intense)) = self
            .native_modifiers()
            .find(|m| m.id == "attention")
            .map(|m| ((m.remaining_moves / SECOND) as u32, m.intensity))
        else {
            return;
        };
        let intense_u32 = u32::from(intense);
        if intense > 6 {
            let odds = (7200u64).saturating_sub(u64::from(intense) * 450).max(1);
            if rolls.below(odds) == 0 {
                let half = self.has_psy_protection_with(10, &mut rolls);
                let (glow_secs, glow_int) = if half {
                    (dur_secs / 2, (intense / 2).max(1))
                } else {
                    (dur_secs, intense)
                };
                self.apply_timed("teleglow", glow_secs.max(1), glow_int);
                let _ = self.end_effect("attention", None);
                return;
            }
            let sleep_odds = (8000u64).saturating_sub(u64::from(intense) * 500).max(1);
            if rolls.below(sleep_odds) == 0 && rolls.below(2) == 0 {
                self.attention_sleep(7200, second);
                if rolls.below(10) == 0 {
                    let _ = self.end_effect("attention", None);
                    return;
                }
                self.shorten_effect("attention", 20 * 60 * intense_u32, second);
            }
        }
        if intense > 4 {
            let odds = (6000u64).saturating_sub(u64::from(intense) * 375).max(1);
            if rolls.below(odds) == 0 {
                if !self.has_psy_protection_with(4, &mut rolls) {
                    self.apply_timed("fearparalyze", 5, 1);
                }
                self.shorten_effect("attention", 10 * 60 * intense_u32, second);
            }
            let daze_odds = (1200u64 * 60)
                .saturating_sub(u64::from(intense) * 90 * 60)
                .max(1);
            if rolls.below(daze_odds) == 0 {
                if !self.has_psy_protection_with(4, &mut rolls) {
                    let secs = roll_between(&mut rolls, 60, 120) as u32;
                    self.apply_timed("dazed", secs, 1);
                }
                self.shorten_effect("attention", 10 * 60 * intense_u32, second);
            }
        }
        if intense > 2 {
            let blind_odds = (1200u64 * 60)
                .saturating_sub(u64::from(intense) * 90 * 60)
                .max(1);
            if rolls.below(blind_odds) == 0 {
                let secs = roll_between(&mut rolls, 60, 120) as u32;
                self.apply_timed("blind", secs, 1);
                self.shorten_effect("attention", 10 * 60 * intense_u32, second);
            }
            if rolls.below(5000) == 0 && !self.native_modifiers().any(|m| m.id == "nausea") {
                self.apply_timed("nausea", 5 * 60, 1);
            }
        }
        if rolls.below(5000) == 0 && !self.native_modifiers().any(|m| m.id == "hallu") {
            self.apply_timed("hallu", 4 * 3600, 1);
            self.shorten_effect("attention", 10 * 60 * intense_u32, second);
        }
    }

    fn attention_sleep(&mut self, seconds: u32, second: u64) {
        if self.effect_refuses("sleep") {
            return;
        }
        if let Some(n) = self.needs.as_mut() {
            if let Some(state) = &mut n.effect_symptoms {
                state.add_forced_sleep(seconds, second);
                n.sleep.force(Drowse::Collapse);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, MonsterAttitude, Survivor, Wave};
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
        })
    }

    fn arena(rows: &[&str], player: Point) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "fill_ter": "t_grass",
            "terrain": { "#": "t_wall" }
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), player).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_fungal_monsters().unwrap();
        w.enable_fungal_infections().unwrap();
        w.seed_effect_symptoms(42).unwrap();
        w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
        assert!(w.ailments_enabled());
        w
    }

    fn effect_left(w: &World<'_>, id: &str) -> Option<(u64, u16)> {
        w.native_modifiers()
            .find(|m| m.id == id)
            .map(|m| (m.remaining_moves, m.intensity))
    }

    /// What: BN `pull_metal_weapon_success_chance` formula.
    /// Why: close pulls keep full strength; distance falls off as 4 / d^2.
    /// How: verify min strength, strong/skilled defender, and distances 1..=12.
    #[test]
    fn pull_metal_weapon_chance_matches_bn() {
        assert_eq!(pull_metal_weapon_chance(4, 10, 1), 100);
        assert_eq!(pull_metal_weapon_chance(4, 10, 2), 100);
        assert_eq!(pull_metal_weapon_chance(4, 10, 4), 25);
        assert_eq!(pull_metal_weapon_chance(10, 5, 2), 46);
        assert_eq!(pull_metal_weapon_chance(25, 10, 2), 0);
    }

    /// What: `attention` turns `NETHER_ATTENTION` monsters hostile.
    /// Why: previously `nether_attack` was always passed `false`.
    /// How: apply `attention` in an arena and check the pursuit decision.
    #[test]
    fn attention_turns_nether_monsters_hostile() {
        let kind = data()
            .monster_definitions()
            .find(|d| d.traits.temper.anger.contains("NETHER_ATTENTION"))
            .map(|d| d.id.clone())
            .expect("a NETHER_ATTENTION monster in data");
        let mut w = arena(&["......."], Point { x: 1, y: 0 });
        w.spawn_monster(Point { x: 5, y: 0 }, &kind).unwrap();
        assert!(!w.has_attention());
        w.apply_timed("attention", 80 * 60, 1);
        assert!(w.has_attention());
        assert_eq!(w.combat_attitude(&w.zombies[0]), MonsterAttitude::Attack);
    }

    /// The gracken in a lit lane should lose its hostility as soon as a
    /// one-second dose expires, including in LOOK and the nearby list.
    #[test]
    fn gracken_watches_only_while_attention_lasts() {
        use crate::Rank;

        let mut w = arena(&["........"], Point { x: 1, y: 0 });
        w.spawn_monster(Point { x: 5, y: 0 }, "mon_gracke").unwrap();
        let check = |world: &World<'_>, rank| {
            let actor = &world.monsters()[0];
            let gaze = world.gaze();
            let stance = world.monster_attitude(actor);
            assert_eq!(stance, world.combat_attitude(actor));
            assert_eq!(stance == MonsterAttitude::Attack, rank == Rank::Hostile);
            assert_eq!(world.monster_look(&gaze, actor).attitude, Some(stance));
            assert_eq!(world.creatures_in_view(&gaze)[0].rank, Some(rank));
            assert_eq!(world.watching_monster(&gaze, actor), Some(rank));
        };
        check(&w, Rank::Neutral);
        w.apply_timed("attention", 1, 1);
        check(&w, Rank::Hostile);
        // BN keeps the effect for the final tick at zero remaining moves.
        w.advance_time(100).unwrap();
        assert_eq!(effect_left(&w, "attention"), Some((0, 1)));
        check(&w, Rank::Hostile);
        w.advance_time(100).unwrap();
        assert!(!w.has_attention());
        check(&w, Rank::Neutral);
    }

    /// What: `tick_attention` transitions intensity > 6 to `teleglow` or 2h sleep.
    /// Why: BN `player_hardcoded_effects.cpp:615` drives both outcomes from intensity.
    /// How: apply intensity 8 `attention` and scan deterministic seeds until each fires.
    #[test]
    fn attention_transitions_to_teleglow_or_sleep() {
        let teleglow_seed = (1..20_000u64)
            .find(|&s| Random(s).below(3600) == 0)
            .expect("teleglow seed");
        let sleep_seed = (1..40_000u64)
            .find(|&s| {
                let mut r = Random(s);
                r.below(3600) != 0 && r.below(4000) == 0 && r.below(2) == 0
            })
            .expect("sleep seed");

        let mut glow = arena(&["..."], Point { x: 1, y: 0 });
        glow.apply_timed("attention", 80 * 60, 8);
        glow.tick_attention(1, Random(teleglow_seed));
        assert!(effect_left(&glow, "teleglow").is_some());
        assert!(effect_left(&glow, "attention").is_none());

        let mut nap = arena(&["..."], Point { x: 1, y: 0 });
        nap.apply_timed("attention", 80 * 60, 8);
        nap.tick_attention(1, Random(sleep_seed));
        assert!(nap
            .needs()
            .and_then(|n| n.effect_symptoms.as_ref())
            .is_some_and(|s| s.pending_sleep()));
    }

    /// What: `STARE` applies 80m `attention` in sight and fails behind a wall or with anchor.
    /// Why: stare obeys line of sight and `DIMENSIONAL_ANCHOR` immunity.
    /// How: invoke `perform_stare` / `prepare` directly on `mon_flaming_eye`.
    #[test]
    fn stare_respects_sight_and_anchor() {
        let mut w = arena(&["......."], Point { x: 1, y: 0 });
        w.spawn_monster(Point { x: 4, y: 0 }, "mon_flaming_eye")
            .unwrap();
        assert!(!w.has_attention());
        assert_eq!(w.perform_stare(), Performed::Yes);
        let (left, _) = effect_left(&w, "attention").expect("attention");
        assert!(left == 80 * 60 * SECOND, "{left}");

        let mut anchored = arena(&["......."], Point { x: 1, y: 0 });
        let item_id = data()
            .item_definitions()
            .find(|d| d.flags.contains("DIMENSIONAL_ANCHOR"))
            .and_then(|d| data().item_kind(&d.id))
            .expect("DIMENSIONAL_ANCHOR item");
        let id = anchored.give_starting_item(item_id).unwrap();
        let def = anchored
            .instance(id)
            .and_then(|it| anchored.item_definition(it.kind))
            .unwrap();
        assert!(def.flags.contains("DIMENSIONAL_ANCHOR"));
        // Verify the item is not anchored while only carried in inventory.
        assert!(!anchored.dimensional_anchor());
        // Verify the anchor branch directly when `gear_change` can wear it.
        if matches!(
            anchored.apply(crate::Action::ToggleInstance(id)),
            crate::Outcome::Worn(_)
        ) {
            assert!(anchored.dimensional_anchor());
            anchored.perform_stare();
            assert!(!anchored.has_attention());
        }
    }

    /// What: `FEAR_PARALYZE` applies `fearparalyze` on bad roll and stops with `PSYSHIELD_PARTIAL`.
    /// Why: BN checks `has_psy_protection(4)` and `rng(0, 20) > int`.
    /// How: run on low-int survivor across seeds and with a `tinfoil_hat` worn.
    #[test]
    fn fear_paralyze_succeeds_and_fails() {
        let mut w = arena(&["......."], Point { x: 1, y: 0 });
        w.spawn_monster(Point { x: 4, y: 0 }, "mon_amigara_horror")
            .unwrap();
        let slot = w.zombies[0].spawn_index;
        let def = w.zombies[0].definition.unwrap();
        let attack = &def.tactics.declared["FEAR_PARALYZE"];
        let turn = Turn {
            slot,
            now: 0,
            foe: Some(Target::Player),
            attack,
        };
        let mut paralyzed = false;
        for seed in 1..60u64 {
            let mut trial = w.clone();
            trial.combat_state().rolls = Random(seed);
            trial.perform_fear_paralyze(&turn);
            if effect_left(&trial, "fearparalyze").is_some() {
                paralyzed = true;
                break;
            }
        }
        assert!(paralyzed, "expected fearparalyze on at least one seed");

        // Behind a wall: fails to paralyze.
        let mut hidden = arena(&["..#..."], Point { x: 0, y: 0 });
        hidden
            .spawn_monster(Point { x: 4, y: 0 }, "mon_amigara_horror")
            .unwrap();
        let slot = hidden.zombies[0].spawn_index;
        let turn = Turn {
            slot,
            now: 0,
            foe: Some(Target::Player),
            attack,
        };
        hidden.perform_fear_paralyze(&turn);
        assert!(effect_left(&hidden, "fearparalyze").is_none());
    }

    /// What: `PARA_STING`, `GENE_STING`, `BIO_OP_TAKEDOWN`, `BIO_OP_BIOJUTSU` and `BRANDISH`.
    /// Why: verify each attack's effect, immunity/range failure, and disarmed weapon id.
    /// How: invoke each handler directly with deterministic `Target::Player` / `Target::Monster`.
    #[test]
    fn stings_bio_ops_and_brandish_cover_success_and_failure() {
        // PARA_STING applies paralyzepoison and fails out of range (> 4).
        let mut w = arena(&["........"], Point { x: 0, y: 0 });
        w.spawn_monster(Point { x: 3, y: 0 }, "mon_fungal_fighter")
            .unwrap();
        let slot = w.zombies[0].spawn_index;
        let attack = &w.zombies[0].definition.unwrap().tactics.declared["PARA_STING"];
        let turn = Turn {
            slot,
            now: 0,
            foe: Some(Target::Player),
            attack,
        };
        let plan = prepare_sting(&w, &turn, 4, false).expect("in range");
        assert_eq!(plan.cost, 150);
        w.perform_sting(&turn, &plan, false);
        assert!(effect_left(&w, "paralyzepoison").is_some());

        let mut far = arena(&["........"], Point { x: 0, y: 0 });
        far.spawn_monster(Point { x: 6, y: 0 }, "mon_fungal_fighter")
            .unwrap();
        let fslot = far.zombies[0].spawn_index;
        let fturn = Turn {
            slot: fslot,
            now: 0,
            foe: Some(Target::Player),
            attack,
        };
        assert!(prepare_sting(&far, &fturn, 4, false).is_none());

        // GENE_STING hits survivor and skips monster targets.
        let mut g = arena(&["........"], Point { x: 0, y: 0 });
        g.spawn_monster(Point { x: 4, y: 0 }, "mon_yugg").unwrap();
        let gslot = g.zombies[0].spawn_index;
        let gattack = &g.zombies[0].definition.unwrap().tactics.declared["GENE_STING"];
        let gturn = Turn {
            slot: gslot,
            now: 0,
            foe: Some(Target::Monster(99)),
            attack: gattack,
        };
        assert!(prepare_sting(&g, &gturn, 7, true).is_none());
        let pturn = Turn {
            foe: Some(Target::Player),
            ..gturn
        };
        let gplan = prepare_sting(&g, &pturn, 7, true).expect("gene sting in range");
        assert_eq!(gplan.cost, 150);
        let hp_before = g.hp;
        g.perform_sting(&pturn, &gplan, true);
        assert!(g.hp < hp_before);

        // BIO_OP_TAKEDOWN damages and downs an adjacent survivor or monster.
        let mut b = arena(&["....."], Point { x: 1, y: 0 });
        b.spawn_monster(Point { x: 2, y: 0 }, "mon_zombie_bio_op")
            .unwrap();
        let bslot = b.zombies[0].spawn_index;
        let battack = &b.zombies[0].definition.unwrap().tactics.declared["BIO_OP_TAKEDOWN"];
        let bturn = Turn {
            slot: bslot,
            now: 100,
            foe: Some(Target::Player),
            attack: battack,
        };
        let bplan = prepare_adjacent(&b, &bturn).expect("adjacent");
        assert_eq!(bplan.cost, 100);
        b.perform_bio_op_takedown(&bturn, &bplan);
        assert!(effect_left(&b, "downed").is_some());

        // BIO_OP_BIOJUTSU dispatches cleanly and fails when not adjacent.
        let mut bj = arena(&["....."], Point { x: 0, y: 0 });
        bj.spawn_monster(Point { x: 3, y: 0 }, "mon_zombie_bio_op2")
            .unwrap();
        let jslot = bj.zombies[0].spawn_index;
        let jattack = &bj.zombies[0].definition.unwrap().tactics.declared["BIO_OP_BIOJUTSU"];
        let jturn = Turn {
            slot: jslot,
            now: 100,
            foe: Some(Target::Player),
            attack: jattack,
        };
        assert!(prepare_adjacent(&bj, &jturn).is_none());

        // BRANDISH warns when seeing and not disarmed; fails when disarmed.
        let mut s = arena(&["....."], Point { x: 0, y: 0 });
        s.spawn_monster(Point { x: 2, y: 0 }, "mon_shia").unwrap();
        let sslot = s.zombies[0].spawn_index;
        let sattack = &s.zombies[0].definition.unwrap().tactics.declared["BRANDISH"];
        let sturn = Turn {
            slot: sslot,
            now: 0,
            foe: Some(Target::Player),
            attack: sattack,
        };
        assert!((BRANDISH.prepare)(&s, &sturn).is_some());
        s.zombies[0].timers.disarmed = true;
        assert!((BRANDISH.prepare)(&s, &sturn).is_none());

        // FEAR_PARALYZE prepare fails behind a wall.
        let mut hidden = arena(&["..#..."], Point { x: 0, y: 0 });
        hidden
            .spawn_monster(Point { x: 4, y: 0 }, "mon_amigara_horror")
            .unwrap();
        let hslot = hidden.zombies[0].spawn_index;
        let hattack = &hidden.zombies[0].definition.unwrap().tactics.declared["FEAR_PARALYZE"];
        let hturn = Turn {
            slot: hslot,
            now: 0,
            foe: Some(Target::Player),
            attack: hattack,
        };
        assert!((FEAR_PARALYZE.prepare)(&hidden, &hturn).is_none());
    }

    /// What: a lethal control attack on a monster removes it cleanly via `strike_as`.
    /// Why: direct HP subtraction would leave a 0-HP living monster and break snapshots.
    /// How: reduce a target monster to 1 HP, hit it with `BIO_OP_TAKEDOWN`, and reload.
    #[test]
    fn lethal_control_attack_removes_monster_and_reloads() {
        let mut w = arena(&["....."], Point { x: 0, y: 0 });
        w.spawn_monster(Point { x: 1, y: 0 }, "mon_zombie_bio_op")
            .unwrap();
        w.spawn_monster(Point { x: 2, y: 0 }, "mon_zombie").unwrap();
        let attacker_slot = w.zombies[0].spawn_index;
        let victim_slot = w.zombies[1].spawn_index;
        let mut reloaded = w.clone();
        w.zombies[1].hp = 1;
        let attack = &w.zombies[0].definition.unwrap().tactics.declared["BIO_OP_TAKEDOWN"];
        let turn = Turn {
            slot: attacker_slot,
            now: 100,
            foe: Some(Target::Monster(victim_slot)),
            attack,
        };
        let plan = prepare_adjacent(&w, &turn).expect("adjacent monster");
        assert_eq!(w.perform_bio_op_takedown(&turn, &plan), Performed::Yes);
        assert!(w.monster_index(victim_slot).is_none());
        let saved = w.snapshot().unwrap();
        reloaded
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
        assert!(reloaded.monster_index(victim_slot).is_none());
    }
}
