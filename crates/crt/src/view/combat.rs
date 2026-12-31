//! Review the rolls that have already been resolved. Rendering this panel must
//! not roll another attack, even when the target or weapon has disappeared.

use crt_core::{
    ArmorLayer, AttackReport, AttackSource, Combatant, DamageType, HitResult, Item, Outcome, World,
    ZombieKind,
};
use std::borrow::Cow;
use unicode_width::UnicodeWidthStr;

use super::{fit_name, seconds, Language, View, AMBER, DANGER, DIM, MINT, PALE, RUST, WATER};
use crate::controls::{CombatPage, Session};
use crate::mission::Mission;

impl Language {
    pub(super) fn armor_layer(self, layer: ArmorLayer) -> &'static str {
        use ArmorLayer::*;
        match layer {
            Personal => self.text("피부", "Personal"),
            Underwear => self.text("속옷", "Underwear"),
            Regular => self.text("일반", "Regular"),
            Waist => self.text("허리", "Waist"),
            Outer => self.text("겉옷", "Outer"),
            Belted => self.text("외부 장착", "Belted"),
            Aura => self.text("오라", "Aura"),
        }
    }

    pub(super) fn damage_type(self, kind: DamageType) -> &'static str {
        use DamageType::*;
        match kind {
            Bash => self.text("타격", "Bash"),
            Cut => self.text("절단", "Cut"),
            Stab => self.text("관통", "Stab"),
            Bullet => self.text("탄환", "Bullet"),
            Acid => self.text("강산", "Acid"),
            Heat => self.text("열", "Heat"),
            Cold => self.text("냉기", "Cold"),
            Electric => self.text("전기", "Electric"),
            Biological => self.text("생물학", "Biological"),
            Dark => self.text("암흑", "Dark"),
            Light => self.text("빛", "Light"),
            Psi => self.text("정신", "Psi"),
            True => self.text("고정", "True"),
        }
    }

    fn hit_result(self, result: &HitResult) -> &'static str {
        match result {
            HitResult::Miss => self.text("빗나감", "Miss"),
            HitResult::Dodge => self.text("회피", "Dodge"),
            HitResult::Hit => self.text("명중", "Hit"),
            HitResult::Critical => self.text("치명타", "Critical"),
        }
    }
}

/// Pad uncolored text by terminal cells so short Korean labels line up with
/// the same numeric columns as the English headings.
fn damage_row(kind: &str, raw: &str, blocked: &str, dealt: &str) -> String {
    let mut line = format!("    {kind}");
    for (cell, end) in [(raw, 27_usize), (blocked, 39), (dealt, 51)] {
        line.push_str(&" ".repeat(end.saturating_sub(line.width() + cell.width())));
        line.push_str(cell);
    }
    line
}

/// The blows of a resident or on a vehicle, and in older campaigns those at a
/// resident, follow simple rules without an accuracy roll. A resident who can
/// dodge is struck on a part, so a real roll of 0 against 0 shows its numbers.
fn unrolled(attack: &AttackReport) -> bool {
    let resident = |who| matches!(who, &Combatant::Resident(_));
    let vehicle = |who| matches!(who, &Combatant::Vehicle(_));
    (attack.source == AttackSource::Melee
        && (resident(&attack.attacker) || resident(&attack.defender) && attack.part.is_none())
        || vehicle(&attack.attacker)
        || vehicle(&attack.defender))
        && (attack.attack_roll, attack.dodge_roll) == (0, 0)
}

/// A blow that a throw of the survivor dealt: it follows the path of a body.
fn thrown(attack: &AttackReport) -> bool {
    attack.attacker == Combatant::Player
        && attack.source == AttackSource::Melee
        && attack.technique.is_none()
        && attack.weapon_attack.is_none()
        && attack
            .trajectory
            .as_ref()
            .is_some_and(|trail| trail.gun.is_none())
}

impl View {
    pub(super) fn strike_message(&self, game: &Mission, outcome: Outcome) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let report = game.world.combat_report();
        // Natural attacks come before the blow in the log, so skip them.
        let attack = report.and_then(|log| {
            log.attacks.iter().find(|attack| {
                matches!(attack.attacker, Combatant::Player) && attack.mutation.is_none()
            })
        });
        let Some(attack) = attack else {
            return match outcome {
                Outcome::Killed => tr("처치!", "Killed!"),
                Outcome::Missed => tr("빗나감", "Miss"),
                _ => tr("명중", "Hit"),
            }
            .into();
        };
        let label = match (&attack.result, outcome) {
            (HitResult::Critical, Outcome::Killed) => tr("치명타 처치!", "Critical kill!"),
            (_, Outcome::Killed) => tr("처치!", "Killed!"),
            (HitResult::Dodge, _) => tr("적 회피", "Enemy dodged"),
            _ => self.language.hit_result(&attack.result),
        };
        let mut message = format!("{label}  {}", self.actor(game, &attack.defender));
        let natural: u32 = report
            .into_iter()
            .flat_map(|log| &log.attacks)
            .filter(|a| a.mutation.is_some())
            .flat_map(|a| &a.damage)
            .map(|row| u32::from(row.dealt))
            .sum();
        if natural > 0 {
            message.push_str(&format!("   {} +{natural}", tr("변이", "Natural")));
        }
        message
    }

    /// Keep the warning on screen across a wait or reload, while the
    /// source remains visible and has a clear shot.
    pub(super) fn gun_warning(&self, game: &Mission, cols: u16) -> Option<String> {
        if game.phase.finished() {
            return None;
        }
        let warning = self
            .language
            .text("적이 조준 중! 엄폐하세요", "Enemy aiming! Take cover");
        if let Some(gunner) = game.world.gun_aiming_at_survivor() {
            let pos = gunner.position;
            let who = self.enemy(game, gunner.kind).2;
            let text = format!("  {warning}  ({},{}) {who}", pos.x, pos.y);
            return Some(self.paint(DANGER, fit_name(&text, usize::from(cols))));
        }
        let gunner = game.world.resident_aiming_at_survivor()?;
        let pos = gunner.position;
        let text = format!("  {warning}  ({},{}) {}", pos.x, pos.y, gunner.name);
        Some(self.paint(DANGER, fit_name(&text, usize::from(cols))))
    }

    /// Of the allies the survivor can see, show the one whose protection
    /// will end first. A live targeting warning takes priority.
    pub(super) fn temporary_ally(&self, game: &Mission, cols: u16) -> Option<String> {
        let w = &game.world;
        if game.phase.finished() || !w.robot_pulses_enabled() {
            return None;
        }
        let (left, m) = w
            .monsters()
            .iter()
            .filter_map(|m| {
                let moves = w.temporary_friendship_moves(m)?;
                w.can_see_monster(m).then_some((moves, m))
            })
            .min_by_key(|(left, _)| *left)?;
        let label = self.language.text("임시 우호", "Temporary ally");
        let p = m.position;
        let name = self.enemy(game, m.kind).2;
        let text = format!("  {label}  {}s  ({},{}) {name}", seconds(left), p.x, p.y);
        Some(self.paint(AMBER, fit_name(&text, usize::from(cols))))
    }

    /// A single action can draw multiple counterattacks. Keep the latest
    /// result on the map and leave every strike accessible in the full log.
    pub(super) fn combat_summary(&self, game: &Mission, cols: u16) -> Option<String> {
        let log = game.world.combat_report()?;
        let tr = |ko, en| self.language.text(ko, en);
        // A fight between monsters or involving only residents does not stand
        // in for the survivor's own.
        let fights = game.world.faction_fights();
        let residents = game.world.residents_hunted();
        let own = || {
            log.attacks.iter().filter(move |a| {
                !(fights && World::between_monsters(a)) && !(residents && World::resident_only(a))
            })
        };
        let (mut attack, count, head) = match own().next_back() {
            Some(attack) => (attack, own().count(), tr("공격 횟수", "Attacks")),
            None => {
                let last = log.attacks.last()?;
                if residents && World::resident_only(last) {
                    let count = log
                        .attacks
                        .iter()
                        .filter(|a| World::resident_only(a))
                        .count();
                    (last, count, tr("주민 싸움", "Resident fight"))
                } else {
                    (
                        last,
                        log.attacks.len(),
                        tr("몬스터끼리 싸움", "Monsters fighting"),
                    )
                }
            }
        };
        // The blow that caused a throw says more than the last body it hit.
        let alone = own().all(|a| a.attacker == Combatant::Player);
        if let Some(first) = own().position(thrown).filter(|_| alone) {
            let blow = first.checked_sub(1).and_then(|i| own().nth(i));
            attack = blow.filter(|a| !a.damage.is_empty()).unwrap_or(attack);
        }
        let mut text = format!("  {head} {count}");
        let mut impact = String::new();
        if matches!(attack.defender, Combatant::Player) {
            let result = match attack.result {
                HitResult::Dodge => tr("내 회피", "You dodged"),
                HitResult::Miss => tr("적 빗나감", "Enemy missed"),
                HitResult::Hit => tr("피격", "Hit taken"),
                HitResult::Critical => tr("치명타 피격", "Critical taken"),
            };
            text.push_str(&format!("   {result}"));
            if let Some(block) = &attack.block {
                impact = format!(
                    "   #{} {} {}",
                    block.id,
                    tr("막기", "blocked"),
                    block.prevented
                );
            }
            if let Some(part) = attack.part {
                impact.push_str(&format!(" {}", self.language.body_part(part)));
            }
        } else {
            let mut dealt = String::new();
            let resident = matches!(attack.defender, Combatant::Resident(_));
            if let Some(part) = attack.part.filter(|_| resident) {
                dealt.push_str(&format!("   {}", self.language.body_part(part)));
            }
            for row in &attack.damage {
                dealt.push_str(&format!(
                    "   {} {}",
                    self.language.damage_type(row.kind),
                    row.dealt
                ));
            }
            // Name both sides of a fight that the survivor takes no part in,
            // or it reads like an attack of their own.
            if attack.attacker != Combatant::Player {
                if dealt.is_empty() {
                    dealt = format!("   {}", self.language.hit_result(&attack.result));
                }
                let left = self.attacker(game, attack);
                let right = self.actor(game, &attack.defender);
                let taken = text.width() + dealt.width() + "    → ".width();
                let room = usize::from(cols).saturating_sub(taken);
                let left = fit_name(&left, room - right.width().min(room / 2));
                let right = fit_name(&right, room.saturating_sub(left.width()));
                text.push_str(&format!("   {left} → {right}"));
            }
            // A resident can dodge the survivor.
            if resident && dealt.is_empty() {
                dealt = format!("   {}", self.language.hit_result(&attack.result));
            }
            text.push_str(&dealt);
        }
        let warning = log.armor_damage.iter().any(|event| event.destroyed);
        let suffix = if warning {
            tr("   방어구 파괴", "   Armor destroyed").to_owned()
        } else if !log.armor_damage.is_empty() {
            format!(
                "   {} {}",
                tr("방어구 손상", "Armor wear"),
                log.armor_damage.len()
            )
        } else {
            String::new()
        };
        // Reserve both the physical block and the wear warning. At 56 columns
        // the full hit label can hide how much the shield stopped as it broke.
        let room = usize::from(cols).saturating_sub(suffix.width());
        if attack.block.is_some() && text.width() + impact.width() > room {
            text = format!(
                "  {} {} {}",
                tr("공격", "Attacks"),
                log.attacks.len(),
                self.language.hit_result(&attack.result)
            );
        }
        let header = fit_name(&text, room.saturating_sub(impact.width()));
        Some(self.paint(
            if warning { DANGER } else { WATER },
            format!("{header}{}{suffix}", fit_name(&impact, room)),
        ))
    }

    /// The condition belongs to this copy, including when a pristine spare
    /// of the same type is still on the ground.
    pub(super) fn layer_status(&self, game: &Mission, id: u64, cols: u16) -> Option<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &game.world;
        let it = world.instance(id)?;
        let profile = world.armor_profile(it.kind)?;
        let wear = world.armor_damage(id)?;
        let status = format!(
            "  #{id}  {}  {} {wear}/{}  {} {}  {} {}  {} {}",
            self.language.armor_layer(profile.layer),
            tr("손상", "Wear"),
            profile.max_damage,
            tr("타격", "Bash"),
            profile.resistance(DamageType::Bash, wear),
            tr("절단", "Cut"),
            profile.resistance(DamageType::Cut, wear),
            tr("관통", "Stab"),
            profile.resistance(DamageType::Stab, wear),
        );
        Some(self.paint(
            if it.equipped { MINT } else { WATER },
            fit_name(&status, usize::from(cols)),
        ))
    }

    pub(super) fn to_hit(&self, game: &Mission, weapon: Option<Item>) -> String {
        let bonus = weapon.map_or(0, |kind| {
            game.world.preview_weapon_attack(kind).map_or_else(
                || {
                    game.world
                        .item_definition(kind)
                        .map_or(0, |item| item.to_hit)
                },
                |a| a.to_hit,
            )
        });
        format!("{}{bonus:+}", self.language.text("명중", "Hit"))
    }

    /// Who dealt a blow, as far as the survivor knows, or the blast or trap.
    pub(super) fn attacker<'a>(&self, game: &'a Mission, attack: &'a AttackReport) -> Cow<'a, str> {
        let tr = |ko, en| self.language.text(ko, en);
        match attack.source {
            AttackSource::Blast if attack.attacker == Combatant::Player => {
                tr("폭발", "Blast").into()
            }
            AttackSource::Trap => tr("함정", "Trap").into(),
            _ if attack.unseen_attacker => tr("보이지 않는 공격자", "Unseen attacker").into(),
            _ => self.actor(game, &attack.attacker),
        }
    }

    pub(super) fn actor<'a>(&self, game: &'a Mission, who: &'a Combatant) -> Cow<'a, str> {
        let tr = |ko, en| self.language.text(ko, en);
        let id = match who {
            Combatant::Player => return tr("생존자", "You").into(),
            Combatant::Resident(id) => {
                let npc = game.world.npc(*id);
                let name = npc.map(|npc| self.language.resident_name(&game.world, &npc.name));
                return name.unwrap_or(tr("주민", "Resident")).into();
            }
            Combatant::Vehicle(id) => {
                let vehicle = game.world.vehicle(*id);
                return vehicle.map_or(tr("조립 차량", "Custom vehicle").into(), |v| {
                    self.language.vehicle_name(&game.world, v)
                });
            }
            Combatant::Monster(id) => id,
        };
        if let Some(kind) = ZombieKind::ALL.into_iter().find(|kind| kind.id() == id) {
            return self.enemy(game, kind).2.into();
        }
        let kind = ZombieKind::Dynamic(id);
        if game.world.monster_definition(kind).is_some() {
            return self.enemy(game, kind).2.into();
        }
        id.into()
    }

    pub(super) fn combat_totals(&self, game: &Mission, cols: u16) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &game.world;
        let Some((_, elapsed)) = game.last else {
            // Starting wounds have no associated combat action.
            return self.paused_clock(game);
        };
        let totals = format!(
            "  {} {}   {} {}   {} {}   {}s",
            tr("가한 피해", "Dealt"),
            world.damage_dealt(),
            tr("받은 피해", "Taken"),
            world.damage_taken(),
            tr("막기", "Blocked"),
            world.blocked_damage(),
            seconds(elapsed),
        );
        self.paint(PALE, fit_name(&totals, usize::from(cols)))
    }

    pub(super) fn combat_panel(&self, session: &Session, cols: u16) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let game = &session.mission;
        let world = &game.world;
        let width = usize::from(cols.saturating_sub(4));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let pages = session.combat_pages();
        let mut lines = vec![self.paint(
            RUST,
            line(&format!(
                "{}   {}/{}   {}",
                tr("직전 행동 전투 기록", "COMBAT · LAST ACTION"),
                session.combat_page + 1,
                pages,
                tr("일시 정지", "PAUSED")
            )),
        )];
        match session.combat_entry() {
            Some(CombatPage::Attack(attack, damage)) => {
                let result = self.language.hit_result(&attack.result);
                let target = attack.part.map_or("", |part| self.language.body_part(part));
                let suffix = format!("   {result}  {target}");
                let attacker = self.attacker(game, attack);
                let defender = self.actor(game, &attack.defender);
                // Keep the arrow and both roles even when the attacker has
                // a long translated name and the result includes a body part.
                let room = width.saturating_sub(suffix.width() + " → ".width());
                let left = fit_name(&attacker, room - defender.width().min(room / 2));
                let right = fit_name(&defender, room.saturating_sub(left.width()));
                let tint = match attack.result {
                    HitResult::Critical => AMBER,
                    HitResult::Miss | HitResult::Dodge => WATER,
                    HitResult::Hit => PALE,
                };
                lines.push(self.paint(tint, format!("  {left} → {right}{}", suffix.trim_end())));
                if let Some(id) = &attack.aimed_mount {
                    let aimed = Combatant::Monster(id.clone());
                    lines.push(line(&format!(
                        "{}  {}",
                        tr("조준 대상", "Aimed at"),
                        self.actor(game, &aimed)
                    )));
                }
                // The gun and the start of the path would give the shooter away.
                let trail = attack.trajectory.as_ref();
                if let Some(trail) = trail.filter(|_| !attack.unseen_attacker) {
                    if let Some(gun) = &trail.gun {
                        lines.push(line(&format!(
                            "{}  {}  ·  {}",
                            tr("총기", "Gun"),
                            gun.weapon,
                            gun.ammo
                        )));
                    }
                    let from = trail.origin;
                    let end = trail.landing;
                    let label = if trail.aim.is_some() {
                        tr("투사체 경로", "Shot path")
                    } else {
                        tr("밀려난 위치", "Fling landing")
                    };
                    lines.push(line(&format!(
                        "{label}  ({},{}) → ({},{})",
                        from.x, from.y, end.x, end.y
                    )));
                }
                let rolls = match (attack.source, attack.spell.as_deref()) {
                    (_, Some(id)) => format!("{} {id}", tr("주문", "Spell")),
                    (AttackSource::Projectile, None)
                        if attack.trajectory.is_none()
                            && matches!(attack.attacker, Combatant::Monster(_)) =>
                    {
                        format!(
                            "{} {}    {} {}",
                            tr("원거리 명중 판정", "Ranged roll"),
                            attack.attack_roll,
                            tr("회피 판정", "Dodge roll"),
                            attack.dodge_roll,
                        )
                    }
                    // Gun and thrown projectile values are in thousandths of a square.
                    (AttackSource::Projectile, None) => format!(
                        "{} {:.3}    {} {:.3}",
                        tr("표적 크기", "Target size"),
                        f64::from(attack.attack_roll) / 1000.0,
                        tr("탄도 오차", "Shot error"),
                        f64::from(attack.dodge_roll) / 1000.0,
                    ),
                    (AttackSource::Blast, None) => tr("폭발 피해", "Blast damage").into(),
                    (AttackSource::Trap, None) => tr("함정 피해", "Trap damage").into(),
                    (AttackSource::Melee, None) if attack.retaliation => {
                        tr("접촉 반격", "Contact retaliation").into()
                    }
                    (AttackSource::Melee, None) if thrown(attack) => {
                        tr("던져진 피해", "Damage from the throw").into()
                    }
                    (AttackSource::Melee, None)
                        if (unrolled(attack)
                            // A resident who judges rolls, also two zeros.
                            && !(matches!(attack.attacker, Combatant::Resident(_))
                                && world.resident_judges()))
                            || (attack.attacker == Combatant::Player
                                && (attack.attack_roll, attack.dodge_roll) == (0, 0)
                                && world
                                    .combat_report()
                                    .is_some_and(|log| log.attacks.iter().any(thrown))) =>
                    {
                        tr("판정 없이 명중", "Always hits").into()
                    }
                    (AttackSource::Melee, None) => format!(
                        "{} {}    {} {}",
                        tr("명중 판정", "Attack roll"),
                        attack.attack_roll,
                        tr("회피 판정", "Dodge roll"),
                        attack.dodge_roll,
                    ),
                };
                lines.push(line(&rolls));
                let natural = super::natural::label(self.language, world, attack, &defender);
                if let Some(name) = natural {
                    lines.push(line(&format!(
                        "{}  {name}",
                        tr("변이 공격", "Natural attack")
                    )));
                }
                if let Some(block) = &attack.block {
                    let label = if block.intercepted {
                        tr("가로막음", "Intercept")
                    } else {
                        tr("받아내기", "Parry")
                    };
                    lines.push(self.paint(
                        MINT,
                        line(&format!(
                            "{label} {}  #{}  {}",
                            block.prevented, block.id, block.item
                        )),
                    ));
                }
                if let Some(profile) = &attack.weapon_attack {
                    lines.push(line(&format!(
                        "{}  {}  {} {}",
                        profile.weapon,
                        profile.id,
                        tr("거리", "Range"),
                        profile.range
                    )));
                }
                if damage.is_empty() {
                    lines.push(self.paint(DIM, line(tr("피해 없음", "No damage."))));
                } else {
                    lines.push(self.paint(
                        DIM,
                        damage_row(
                            tr("피해 유형", "Damage type"),
                            tr("방어 전", "Raw"),
                            tr("막기", "Blocked"),
                            tr("적용", "Dealt"),
                        ),
                    ));
                    let tint = if matches!(attack.defender, Combatant::Player) {
                        DANGER
                    } else {
                        MINT
                    };
                    for row in damage {
                        lines.push(self.paint(
                            if row.dealt == 0 { DIM } else { tint },
                            damage_row(
                                self.language.damage_type(row.kind),
                                &row.raw.to_string(),
                                &row.blocked.to_string(),
                                &row.dealt.to_string(),
                            ),
                        ));
                    }
                }
                if let Some(log) = world
                    .combat_report()
                    .filter(|log| !log.armor_damage.is_empty())
                {
                    if lines.len() < 16 {
                        lines.push(self.paint(
                            AMBER,
                            line(&format!(
                                "{} {}   {}",
                                tr("방어구 손상", "Armor wear"),
                                log.armor_damage.len(),
                                tr("[ ] 상세 보기", "[ ] for details"),
                            )),
                        ));
                    }
                }
                if world.last_weapon_wear().is_some() && lines.len() < 16 {
                    lines.extend(self.action_line(session, cols));
                }
            }
            Some(CombatPage::Armor(events)) => {
                lines.push(self.paint(AMBER, line(tr("방어구 손상", "ARMOR DAMAGE"))));
                for event in events {
                    let name = self.name_of(game, Some(event.id), event.item);
                    let state = if event.destroyed {
                        tr("파괴", "Destroyed").to_owned()
                    } else {
                        format!("{} {}", tr("손상", "Wear"), event.damage)
                    };
                    lines.push(self.paint(
                        if event.destroyed { DANGER } else { AMBER },
                        line(&format!("#{}   {state}   {name}", event.id)),
                    ));
                }
            }
            None if world.ranged_report().is_some() => {
                lines.push(line(tr("아무도 맞지 않았습니다.", "No one was hit.")));
            }
            None => {
                lines.push(line(tr(
                    "직전 행동에서 주고받은 공격이 없습니다.",
                    "No attacks during the last action.",
                )));
                lines.push(String::new());
                lines.push(line(tr(
                    "적 쪽으로 이동하면 근접 공격합니다.",
                    "Move into an enemy to attack.",
                )));
                lines.push(line(tr(
                    "사거리 무기는 / 다음에 방향을 고르세요.",
                    "For a reach weapon, press / then a direction.",
                )));
                if world.ranged_enabled() {
                    lines.push(line(tr(
                        "* 조준   + 집중   . 발사   ; 물건 선택 후 @ 투척",
                        "* aim   + steady   . fire   ; select, then @ throw",
                    )));
                }
            }
        }
        if let Some(flames) = self.flame_line(game, cols).filter(|_| lines.len() < 16) {
            lines.push(flames);
        }
        if let Some(burn) = self.sunburn_line(game, cols).filter(|_| lines.len() < 16) {
            lines.push(burn);
        }
        if let Some(healing) = self.healing_line(game, cols).filter(|_| lines.len() < 16) {
            lines.push(healing);
        }
        if let Some(toll) = self.toll_line(game, cols).filter(|_| lines.len() < 16) {
            lines.push(toll);
        }
        if let Some(impact) = self.impact_line(game, cols).filter(|_| lines.len() < 16) {
            lines.push(impact);
        }
        lines.push(line(if pages > 1 {
            tr(
                "[ ] 이전·다음   ? / Esc 닫기",
                "[ ] previous / next   ? / Esc back",
            )
        } else {
            tr("? / Esc 닫기", "? / Esc back")
        }));
        lines.push(line(tr(
            "P 저장   R 재시작   Q 종료",
            "P save   R restart   Q quit",
        )));
        lines
    }
}

impl View {
    /// BN tells why a monster in view loses health in the sun. The others
    /// that burned are counted.
    pub(super) fn sunburn_line(&self, game: &Mission, cols: u16) -> Option<String> {
        let mut burnt = game.world.sunburnt_monsters();
        let who = Combatant::Monster(burnt.next()?.to_owned());
        let mut tail = self
            .language
            .text(
                ": 햇빛에 끔찍하게 타들어 갑니다!",
                ": burns horribly in the sunlight!",
            )
            .to_owned();
        if burnt.len() > 0 {
            tail.push_str(&format!("  +{}", burnt.len()));
        }
        let room = usize::from(cols).saturating_sub(2 + tail.width());
        let name = fit_name(&self.actor(game, &who), room);
        Some(self.paint(MINT, format!("  {name}{tail}")))
    }

    /// BN tells of the healing that the survivor saw. The largest amount of
    /// the last action leads and the others are counted.
    pub(super) fn healing_line(&self, game: &Mission, cols: u16) -> Option<String> {
        let healed = game.world.healed_monsters();
        let most = healed.iter().max_by_key(|healed| healed.amount)?;
        let amount = most.amount;
        let mut tail = match (self.language.korean(), most.dark) {
            (true, false) => format!(": 체력을 {amount} 회복했습니다."),
            (true, true) => format!(": 어둠 속에서 체력을 {amount} 회복했습니다."),
            (false, false) => format!(": regenerates {amount} damage."),
            (false, true) => format!(": uses the darkness to regenerate {amount} damage."),
        };
        if healed.len() > 1 {
            tail.push_str(&format!("  +{}", healed.len() - 1));
        }
        let who = Combatant::Monster(most.monster.clone());
        let room = usize::from(cols).saturating_sub(2 + tail.width());
        let name = fit_name(&self.actor(game, &who), room);
        Some(self.paint(MINT, format!("  {name}{tail}")))
    }
}
