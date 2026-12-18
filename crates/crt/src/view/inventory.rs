//! The inventory is a paused view of the current mission, including supplies still needed.

use crt_core::{ArmorStats, BodyPart, Item, MOVES_PER_TURN, PLAYER_DAMAGE, PLAYER_MAX_HP};
use unicode_width::UnicodeWidthStr;

use super::{seconds, View, AMBER, DIM, MINT, PALE, RUST, WATER};
use crate::controls::gear_key;
use crate::mission::{Mission, Phase};

impl View {
    /// Combine matching left/right limbs without hiding asymmetric coverage in custom data.
    fn covered_parts(&self, armor: ArmorStats) -> String {
        use BodyPart::*;
        let lang = self.language;
        if BodyPart::ALL.into_iter().all(|part| armor.covers(part)) {
            return lang.text("전신", "All").into();
        }
        let mut labels = Vec::new();
        for part in [Torso, Head, Eyes] {
            if armor.covers(part) {
                labels.push(lang.body_part(part));
            }
        }
        for (left, right, both) in [
            (ArmL, ArmR, lang.text("양팔", "Arms")),
            (LegL, LegR, lang.text("양다리", "Legs")),
        ] {
            match (armor.covers(left), armor.covers(right)) {
                (true, true) => labels.push(both),
                (true, false) => labels.push(lang.body_part(left)),
                (false, true) => labels.push(lang.body_part(right)),
                (false, false) => {}
            }
        }
        labels.join("·")
    }

    pub(super) fn inventory(&self, game: &Mission, cols: u16, rows: u16) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let width = usize::from(cols.min(72).saturating_sub(4));
        // Pad before adding ANSI colors. Korean labels and the × symbol have different widths.
        let row = |left: &str, right: &str| {
            if right.is_empty() {
                return format!("  {left}");
            }
            let pad = width.saturating_sub(left.width() + right.width()).max(1);
            format!("  {left}{}{right}", " ".repeat(pad))
        };
        let rule = self.paint(DIM, format!("  {}", "─".repeat(width)));
        let world = &game.world;
        let pos = world.player();
        let batteries = world.count(Item::Battery);
        let capacity = world
            .battery_capacity()
            .map(|value| format!("{} {value}", tr("용량", "Capacity")))
            .unwrap_or_default();
        let mut lines = vec![self.paint(
            RUST,
            row(tr("소지품", "INVENTORY"), tr("일시 정지", "PAUSED")),
        )];
        if !game.survival {
            lines.push(rule.clone());
        }
        lines.extend([
            row(
                &format!("@  ({}, {})", pos.x, pos.y),
                &format!(
                    "{}  {} s",
                    tr("남은 시간", "Time left"),
                    seconds(game.remaining())
                ),
            ),
            if game.survival {
                format!("  {}    {}", self.health(game), self.combat_stats(game))
            } else {
                String::new()
            },
            self.paint(
                AMBER,
                row(
                    &format!("*  {} × {batteries}", tr("중형 배터리", "Medium battery")),
                    &capacity,
                ),
            ),
            match game.phase {
                Phase::Transmitted => tr(
                    "     중계기에 배터리를 장착했습니다.",
                    "     Battery installed in the relay.",
                ),
                Phase::Dead | Phase::TimedOut => tr(
                    "     배터리를 전달하지 못했습니다.",
                    "     Battery not delivered.",
                ),
                _ if batteries > 0 => tr(
                    "     중계기에 도착하면 자동으로 사용합니다.",
                    "     Used automatically at the relay.",
                ),
                _ => tr(
                    "     * 칸으로 이동하면 자동으로 줍습니다.",
                    "     Step onto * to pick it up.",
                ),
            }
            .into(),
        ]);
        if let Some(stats) = world.bandage_stats().filter(|_| game.survival) {
            let count = world.count(Item::Bandage);
            let gain = stats.healing().min(PLAYER_MAX_HP - world.hp());
            lines.push(self.paint(
                MINT,
                row(
                    &format!("!  {} × {count}", tr("붕대", "Bandages")),
                    &format!(
                        "{} {} HP  /  {} s",
                        tr("최대", "Up to"),
                        stats.healing(),
                        seconds(u64::from(stats.move_cost))
                    ),
                ),
            ));
            let action = tr("F  붕대 사용", "F  Apply a bandage");
            let treatment = if game.phase.finished() {
                row("", tr("임무 종료", "Mission ended"))
            } else if count == 0 {
                row(
                    action,
                    tr("! 칸에서 줍기", "Step onto ! to pick up bandages."),
                )
            } else if gain == 0 {
                row(
                    action,
                    tr("체력이 가득 찼습니다.", "Already at full health."),
                )
            } else {
                row(
                    &format!("{action}   +{gain} HP"),
                    tr("치료 중 피격 가능", "Zombies can attack."),
                )
            };
            let usable = !game.phase.finished() && count > 0 && gain > 0;
            lines.push(self.paint(if usable { PALE } else { DIM }, treatment));
        }
        // A full survival bag takes 21 rows with both optional rules omitted.
        let show_rules = !game.survival || rows >= 23;
        if game.survival {
            if show_rules {
                lines.push(rule.clone());
            }
            for item in Item::WEAPONS.into_iter().chain(Item::ARMORS) {
                let (symbol, short_name) = self.item(item);
                let name = match item {
                    Item::Bat => tr("야구 방망이", "Baseball bat"),
                    Item::Flail => tr("목제 도리깨", "Wooden flail"),
                    Item::Jacket => tr("가죽 재킷", "Leather jacket"),
                    Item::Kevlar => tr("케블라 조끼", "Kevlar vest"),
                    _ => short_name,
                };
                let (slot, stats, detail, put_on, take_off) =
                    if let Some(weapon) = world.weapon_stats(item) {
                        let damage = PLAYER_DAMAGE.saturating_add(weapon.bashing);
                        let duration = seconds(u64::from(weapon.attack_cost));
                        (
                            world.weapon(),
                            format!("{} {damage} / {duration} s", tr("공격", "ATK")),
                            format!("{} {}", tr("사거리", "Reach"), weapon.reach),
                            tr("들기", "Wield"),
                            tr("넣기", "Stow"),
                        )
                    } else if let Some(armor) = world.armor_stats(item) {
                        (
                            world.armor(),
                            format!(
                                "{} {}  {} {}%",
                                tr("방어", "Armor"),
                                armor.protection,
                                tr("피복률", "Cover"),
                                armor.coverage
                            ),
                            self.covered_parts(armor),
                            tr("입기", "Wear"),
                            tr("벗기", "Take off"),
                        )
                    } else {
                        continue;
                    };
                let count = world.count(item);
                let equipped = slot == Some(item);
                let status = if equipped && count > 1 {
                    tr("1개 장착 중", "1 equipped")
                } else if equipped {
                    tr("장착 중", "Equipped")
                } else if count > 0 {
                    tr("가방 안", "In bag")
                } else {
                    tr("미보유", "Not carried")
                };
                let key = gear_key(item).to_ascii_uppercase();
                let action = if game.phase.finished() {
                    String::new()
                } else if count == 0 {
                    format!("   {key}  {put_on}")
                } else {
                    let verb = if equipped {
                        take_off
                    } else if slot.is_some() {
                        tr("교체", "Swap")
                    } else {
                        put_on
                    };
                    format!(
                        "   {key}  {verb}  /  {} s",
                        seconds(u64::from(MOVES_PER_TURN))
                    )
                };
                let color = if equipped {
                    MINT
                } else if count > 0 {
                    WATER
                } else {
                    DIM
                };
                // Long lists of covered parts need the second row to themselves.
                let (label, hint) = if action.width() + detail.width() + status.width() + 4 > width
                {
                    (
                        format!("{symbol}  {short_name} × {count}  {status}"),
                        row(action.trim_start(), &detail),
                    )
                } else {
                    (
                        format!("{symbol}  {name} × {count}"),
                        row(&action, &format!("{detail}   {status}")),
                    )
                };
                lines.push(self.paint(color, row(&label, &stats)));
                lines.push(self.paint(if count == 0 { DIM } else { PALE }, hint));
            }
        } else {
            lines.push(String::new());
        }
        if show_rules {
            lines.push(rule);
        }
        lines.push(
            tr(
                "  I / Esc 닫기    P 저장    R 재시작    Q 종료",
                "  I / Esc back    P save    R restart    Q quit",
            )
            .into(),
        );
        lines
    }
}
