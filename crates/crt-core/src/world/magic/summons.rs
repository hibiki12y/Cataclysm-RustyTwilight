//! Short-lived actors participate in normal movement, combat and occupancy.
//! They are outside the persistent population and produce no corpses or loot.
use super::{Point, Spell, SpellEffect, SpellPreview, World};
use crate::{gates, Direction, Monster, MonsterAttitude, SpawnKind};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

const FIRST: usize = crate::world::lifecycle::SlotRange::Summons.start();
const MAX: usize = 128;
/// BN `iuse::directional_hologram`: an image for one minute that walks as far
/// as four submaps.
const HOLOGRAM: &str = "mon_hologram";
const HOLOGRAM_MOVES: u64 = 60 * 100;
const HOLOGRAM_WAY: u64 = 48;
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Summon {
    pub(in crate::world) friendly: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) fungus: Option<crate::world::lifecycle::Conversion>,
    spell: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hatch: Option<Point>,
    /// The way that the hologram of a cloak walks.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    decoy: Option<Direction>,
    /// The species of the monster whose spell called this one for a while.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    caller: Option<String>,
    level: u8,
    cast_at: u64,
    until: u64,
}
impl Summon {
    pub(in crate::world) fn friendly(&self) -> bool {
        self.friendly && self.fungus.map_or(true, |f| f.loyal)
    }
}

/// The species that a monster's spell calls for a while.
pub(in crate::world) fn phantom(spell: &Spell) -> Option<&str> {
    let row = spell.row();
    let brief = row["effect"] == "summon" && !spell.flags.contains("PERMANENT");
    brief.then(|| row["effect_str"].as_str())?
}

impl Monster<'_> {
    pub fn summon_until(&self) -> Option<u64> {
        self.summon
            .as_ref()
            .filter(|s| s.hatch.is_none())
            .map(|s| s.until)
    }
}

impl<'a> World<'a> {
    pub(super) fn summon_sites(&self, spell: &Spell, level: u8, p: Point) -> Vec<Point> {
        let Some(def) = spell
            .rules
            .as_ref()
            .and_then(|r| r.product.as_deref())
            .and_then(|id| self.map.catalog().monster_definition(id))
        else {
            return vec![];
        };
        if !self
            .map
            .catalog()
            .spawn_enabled(SpawnKind::Monster, &def.id)
            || self.zombies.iter().filter(|m| m.summon.is_some()).count() >= MAX
        {
            return vec![];
        }
        let radius = spell.radius(level);
        self.nearby_squares(p, radius)
            .filter(|&q| {
                self.distance_to(p, q) <= radius
                    && self.free_square(q)
                    && (spell.flags.contains("IGNORE_WALLS") || self.sees(p, q))
                    && self.map.at(q).is_some_and(|c| def.allows_water_depth(c))
            })
            .collect()
    }

    pub(in crate::world) fn restore_summon(
        &self,
        s: &Summon,
        p: Point,
        slot: usize,
        zone_clock: u64,
    ) -> Result<Monster<'a>> {
        if s.hatch.is_some() {
            let id = "mon_manhack";
            let def = self
                .map
                .catalog()
                .monster_definition(id)
                .context("missing hatch defender")?;
            ensure!(
                self.trap_scripts_enabled()
                    && self.map.catalog().spawn_enabled(SpawnKind::Monster, id)
                    && s.spell.is_empty()
                    && s.friendly
                    && s.fungus.is_none()
                    && s.level == 0
                    && s.until == u64::MAX
                    && s.cast_at <= zone_clock
                    && (FIRST..FIRST + MAX).contains(&slot),
                "invalid hatch defender"
            );
            let mut actor = Monster::from_definition(slot, p, def);
            actor.summon = Some(s.clone());
            return Ok(actor);
        }
        if s.decoy.is_some() {
            return self.restore_hologram(s, p, slot, zone_clock);
        }
        if s.caller.is_some() {
            return self.restore_phantom(s, p, slot, zone_clock);
        }
        let spell = self.spell(&s.spell).context("unknown summoning spell")?;
        let rules = spell.rules.as_ref().context("no summoning rules")?;
        let id = rules.product.as_deref().context("no summon id")?;
        let def = self
            .map
            .catalog()
            .monster_definition(id)
            .context("unknown summon")?;
        ensure!(
            self.arcana_enabled()
                && spell.effect == Some(SpellEffect::Summon)
                && self.map.catalog().spawn_enabled(SpawnKind::Monster, id)
                && self.knows_effect_source(&s.spell, s.level)
                && (FIRST..FIRST + MAX).contains(&slot)
                && s.cast_at <= zone_clock
                && s.until > self.elapsed_moves
                && if spell.flags.contains("PERMANENT") {
                    (self.map.catalog().extended_spells() || self.standalone_item_spells())
                        && s.until == u64::MAX
                } else {
                    s.cast_at
                        .checked_add(u64::from(rules.duration(s.level)) * 100)
                        == Some(s.until)
                }
                && (spell.flags.contains("HOSTILE_50")
                    || s.friendly != spell.flags.contains("HOSTILE_SUMMON")),
            "invalid summon"
        );
        let mut actor = Monster::from_definition(slot, p, def);
        actor.summon = Some(s.clone());
        if let Some(turn) = s.fungus {
            ensure!(
                self.fungal_monsters_enabled()
                    && turn.stage == 0
                    && (s.cast_at..=zone_clock).contains(&turn.at),
                "invalid summoned fungus"
            );
            actor.restore_fungus(self.map.catalog(), turn)?;
        }
        Ok(actor)
    }

    #[cfg(feature = "lua")]
    pub(in crate::world) fn hatch_defender(&self, hatch: Point, p: Point) -> Option<Monster<'a>> {
        let slot =
            (FIRST..FIRST + MAX).find(|&i| !self.zombies.iter().any(|m| m.spawn_index == i))?;
        self.restore_summon(
            &Summon {
                friendly: true,
                fungus: None,
                spell: String::new(),
                hatch: Some(hatch),
                decoy: None,
                caller: None,
                level: 0,
                cast_at: self.elapsed_moves,
                until: u64::MAX,
            },
            p,
            slot,
            self.elapsed_moves,
        )
        .ok()
    }

    /// Whether the clocks of summoned creatures must run without magic.
    pub(in crate::world) fn has_brief_actors(&self) -> bool {
        let brief = |m: &Monster| {
            m.summon
                .as_ref()
                .is_some_and(|s| s.decoy.is_some() || s.caller.is_some())
        };
        self.zombies.iter().any(brief)
            || self
                .zones
                .parked
                .values()
                .any(|z| z.monsters.iter().any(brief))
    }

    /// BN `set_summon_time`: a creature that the spell of a monster called.
    fn restore_phantom(
        &self,
        s: &Summon,
        p: Point,
        slot: usize,
        zone_clock: u64,
    ) -> Result<Monster<'a>> {
        let data = self.map.catalog();
        let caller = s.caller.as_deref().context("no caller of a creature")?;
        let spell = data.spell(&s.spell).context("unknown spell of a monster")?;
        let kind = phantom(spell).context("the spell calls nobody for a while")?;
        let def = data.monster_definition(kind).context("unknown phantom")?;
        let casts = data.monster_definition(caller).is_some_and(|d| {
            d.tactics.declared.values().any(|attack| {
                attack.actor.as_deref() == Some("spell")
                    && crate::catalog::MonsterSpell::read(attack).is_ok_and(|cast| {
                        let main = data.spell(&cast.spell_id);
                        let mut extras = main.into_iter().flat_map(|s| data.spell_extras(s));
                        cast.level == s.level
                            && (cast.spell_id == s.spell || extras.any(|e| e.id == s.spell))
                    })
            })
        });
        let (shortest, longest) = spell.duration_span(s.level);
        ensure!(
            self.in_wave(gates::COMBAT_TIMED_SUMMONS)
                && casts
                && data.spawn_enabled(SpawnKind::Monster, kind)
                && s.friendly != spell.flags.contains("HOSTILE_SUMMON")
                && s.fungus.is_none()
                && (FIRST..FIRST + MAX).contains(&slot)
                && s.cast_at <= zone_clock
                && s.until.checked_sub(s.cast_at).is_some_and(|moves| {
                    moves % 100 == 0 && (shortest / 100..=longest / 100).contains(&(moves / 100))
                }),
            "invalid creature of a monster spell"
        );
        let mut actor = Monster::from_definition(slot, p, def);
        actor.summon = Some(s.clone());
        Ok(actor)
    }

    /// Put a creature that `caller` called on a free square. BN makes it a
    /// friend of the survivor unless the spell says otherwise.
    pub(in crate::world) fn call_phantom(
        &mut self,
        p: Point,
        caller: &str,
        spell: &Spell,
        level: u8,
        seconds: u64,
    ) -> bool {
        let Some(slot) =
            (FIRST..FIRST + MAX).find(|&i| !self.zombies.iter().any(|m| m.spawn_index == i))
        else {
            return false;
        };
        let summon = Summon {
            friendly: !spell.flags.contains("HOSTILE_SUMMON"),
            fungus: None,
            spell: spell.id.clone(),
            hatch: None,
            decoy: None,
            caller: Some(caller.to_owned()),
            level,
            cast_at: self.elapsed_moves,
            until: self.elapsed_moves + seconds * 100,
        };
        let Ok(actor) = self.restore_phantom(&summon, p, slot, self.elapsed_moves) else {
            return false;
        };
        let at = self.zombies.partition_point(|z| z.spawn_index < slot);
        self.zombies.insert(at, actor);
        true
    }

    fn restore_hologram(
        &self,
        s: &Summon,
        p: Point,
        slot: usize,
        zone_clock: u64,
    ) -> Result<Monster<'a>> {
        let def = self
            .map
            .catalog()
            .monster_definition(HOLOGRAM)
            .context("no hologram definition")?;
        ensure!(
            self.in_wave(gates::MISC_SURFACE_TOOLS)
                && s.friendly
                && s.fungus.is_none()
                && s.spell.is_empty()
                && s.level == 0
                && (FIRST..FIRST + MAX).contains(&slot)
                && s.cast_at <= zone_clock
                && s.cast_at.checked_add(HOLOGRAM_MOVES) == Some(s.until),
            "invalid hologram"
        );
        let mut actor = Monster::from_definition(slot, p, def);
        actor.summon = Some(s.clone());
        Ok(actor)
    }

    /// Put the image of a hologram cloak on a free square.
    pub(in crate::world) fn summon_hologram(&mut self, p: Point, toward: Direction) -> bool {
        if !self.free_square(p) {
            return false;
        }
        let Some(slot) =
            (FIRST..FIRST + MAX).find(|&i| !self.zombies.iter().any(|m| m.spawn_index == i))
        else {
            return false;
        };
        let summon = Summon {
            friendly: true,
            fungus: None,
            spell: String::new(),
            hatch: None,
            decoy: Some(toward),
            caller: None,
            level: 0,
            cast_at: self.elapsed_moves,
            until: self.elapsed_moves + HOLOGRAM_MOVES,
        };
        let Ok(actor) = self.restore_hologram(&summon, p, slot, self.elapsed_moves) else {
            return false;
        };
        let at = self.zombies.partition_point(|z| z.spawn_index < slot);
        self.zombies.insert(at, actor);
        true
    }

    /// The image walks its way for 48 squares, around what is in it, at the
    /// speed of its kind.
    fn walk_hologram(&mut self, index: usize, now: u64) {
        let m = &self.zombies[index];
        let Some((toward, cast_at)) = m.summon.as_ref().and_then(|s| Some((s.decoy?, s.cast_at)))
        else {
            return;
        };
        let speed = m.definition.map_or(100, |d| u64::from(d.speed));
        let walked = |at: u64| (at.saturating_sub(cast_at) * speed / 10_000).min(HOLOGRAM_WAY);
        let steps = walked(now) - walked(now.saturating_sub(100));
        let turn = Direction::ALL
            .iter()
            .position(|&d| d == toward)
            .unwrap_or(0);
        for _ in 0..steps {
            let at = self.zombies[index].position;
            let next = [0, 1, 7]
                .into_iter()
                .filter_map(|off| at.neighbor(Direction::ALL[(turn + off) % 8]))
                .find(|&p| self.free_square(p));
            let Some(p) = next else { return };
            self.zombies[index].position = p;
            self.enter_monster_web(index);
        }
    }

    pub(in crate::world) fn hatch_origin(actor: &Monster) -> Option<(Point, u64)> {
        let s = actor.summon.as_ref()?;
        Some((s.hatch?, s.cast_at))
    }

    pub(super) fn call_creatures(
        &mut self,
        spell: &Spell,
        cast: SpellPreview,
        power: i32,
    ) -> Result<()> {
        let mut sites = self.summon_sites(spell, cast.level, cast.target);
        let duration = u64::from(spell.rules.as_ref().expect("summon").duration(cast.level)) * 100;
        for _ in 0..power.unsigned_abs().min(MAX as u32) {
            if sites.is_empty() {
                break;
            }
            let Some(slot) =
                (FIRST..FIRST + MAX).find(|&i| !self.zombies.iter().any(|m| m.spawn_index == i))
            else {
                break;
            };
            let rolls = &mut self.magic.as_mut().expect("magic").rolls;
            let p = sites.swap_remove(rolls.below(sites.len() as u64) as usize);
            let friendly = !spell.flags.contains("HOSTILE_SUMMON")
                && (!spell.flags.contains("HOSTILE_50") || rolls.below(1001) < 500);
            let summon = Summon {
                friendly,
                fungus: None,
                spell: spell.id.clone(),
                hatch: None,
                decoy: None,
                caller: None,
                level: cast.level,
                cast_at: self.elapsed_moves,
                until: if spell.flags.contains("PERMANENT") {
                    u64::MAX
                } else {
                    self.elapsed_moves
                        .checked_add(duration)
                        .context("summon clock overflow")?
                },
            };
            let m = self.restore_summon(&summon, p, slot, self.elapsed_moves)?;
            self.zombies
                .insert(self.zombies.partition_point(|z| z.spawn_index < slot), m);
        }
        Ok(())
    }

    pub(in crate::world) fn expire_summons(&mut self) {
        let now = self.elapsed_moves;
        let expired = |m: &Monster| m.summon_until().is_some_and(|until| until <= now);
        self.zombies.retain(|m| !expired(m));
        for zone in self.zones.parked.values_mut() {
            if zone.monsters.iter().any(expired) {
                std::sync::Arc::make_mut(zone)
                    .monsters
                    .retain(|m| !expired(m));
            }
        }
    }

    /// A friendly summon defends against a nearby threat, returning to the
    /// caster when there is none. Its damage comes from the BN melee dice.
    pub(in crate::world) fn advance_summons(&mut self, now: u64) {
        self.zombies
            .retain(|m| m.summon_until().map_or(true, |end| end > now));
        let friends: Vec<_> = self
            .zombies
            .iter()
            .filter(|m| m.summon.as_ref().is_some_and(Summon::friendly))
            .map(|m| m.spawn_index)
            .collect();
        for slot in friends {
            let Some(i) = self.zombies.iter().position(|m| m.spawn_index == slot) else {
                continue;
            };
            let m = &self.zombies[i];
            if m.webbed() > 0 {
                continue;
            }
            if m.summon.as_ref().is_some_and(|s| s.decoy.is_some()) {
                self.walk_hologram(i, now);
                continue;
            }
            let at = m.position;
            let attacker = crate::Combatant::Monster(m.kind.id().to_owned());
            let distance = |p: Point| at.x.abs_diff(p.x).max(at.y.abs_diff(p.y));
            let threat = self
                .zombies
                .iter()
                .enumerate()
                .filter(|(_, z)| {
                    !m.is_docile()
                        && z.attitude(self.player) == MonsterAttitude::Attack
                        && distance(z.position) <= 8
                        && self.sees(at, z.position)
                })
                .min_by_key(|(_, z)| distance(z.position));
            let goal = threat.map_or(self.player, |(_, z)| z.position);
            if distance(goal) <= 1 {
                if let Some((enemy, _)) = threat {
                    let stats = m.stats;
                    if stats.melee_dice > 0 && stats.melee_dice_sides > 0 {
                        let damage = self.roll_melee_dice(stats);
                        let by = self.culprit(&attacker);
                        let credit = crate::world::death::KillCredit::Shared;
                        self.land_blow(enemy, by, |world| {
                            world.apply_monster_hit(enemy, u32::from(damage), credit)
                        });
                    }
                }
                continue;
            }
            let gap = |p: Point| p.x.abs_diff(goal.x).max(p.y.abs_diff(goal.y));
            let next = Direction::ALL
                .into_iter()
                .filter_map(|d| at.neighbor(d))
                .filter(|&p| {
                    self.free_square(p)
                        && gap(p) < gap(at)
                        && self
                            .map
                            .at(p)
                            .is_some_and(|c| m.definition.is_some_and(|d| d.allows_water_depth(c)))
                })
                .min_by_key(|&p| gap(p));
            if let Some(p) = next {
                self.zombies[i].position = p;
                self.enter_monster_web(i);
            }
        }
    }
}

#[cfg(test)]
impl Summon {
    /// A friendly creature that stays, for tests outside of the spells.
    pub(in crate::world) fn ally_for_test() -> Self {
        Self {
            friendly: true,
            fungus: None,
            spell: String::new(),
            hatch: None,
            decoy: None,
            caller: None,
            level: 0,
            cast_at: 0,
            until: u64::MAX,
        }
    }
}
