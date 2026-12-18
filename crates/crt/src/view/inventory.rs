//! The inventory is a paused view of the current mission, including supplies still needed.

use crt_core::{Item, MOVES_PER_TURN, PLAYER_MAX_HP};
use unicode_width::UnicodeWidthStr;

use super::{seconds, View, AMBER, DIM, MINT, PALE, RUST, WATER};
use crate::mission::{Mission, Phase};

impl View {
    pub(super) fn inventory(&self, game: &Mission, cols: u16) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let width = usize::from(cols.min(72).saturating_sub(4));
        // Pad before adding ANSI colors. Korean labels and the × symbol have different widths.
        let row = |left: &str, right: &str| {
            if right.is_empty() {
                return format!("  {left}");
            }
            let pad = width.saturating_sub(left.width() + right.width());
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
        let mut lines = vec![
            self.paint(
                RUST,
                row(tr("소지품", "INVENTORY"), tr("일시 정지", "PAUSED")),
            ),
            rule.clone(),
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
            String::new(),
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
            String::new(),
        ];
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
            let hint = if game.phase.finished() {
                tr("     임무 종료", "     Mission ended")
            } else if count == 0 {
                tr(
                    "     ! 칸으로 이동하면 자동으로 줍습니다.",
                    "     Step onto ! to pick up bandages.",
                )
            } else if gain == 0 {
                tr("     체력이 가득 찼습니다.", "     Already at full health.")
            } else {
                tr(
                    "     치료 중에도 좀비가 움직입니다.",
                    "     Zombies can attack while you heal.",
                )
            };
            lines.push(hint.into());
            if !game.phase.finished() {
                let action = tr("  F  붕대 사용", "  F  Apply a bandage");
                lines.push(if count > 0 && gain > 0 {
                    self.paint(PALE, format!("{action}   +{gain} HP"))
                } else {
                    self.paint(DIM, action)
                });
            }
        }
        if game.survival {
            lines.push(String::new());
            let gear = [
                (
                    Item::Bat,
                    tr("/  야구 방망이", "/  Baseball bat"),
                    world
                        .bat_damage()
                        .map(|v| format!("{} +{v}", tr("공격", "ATK"))),
                    world.bat_equipped(),
                    tr("E  들기", "E  Wield"),
                    tr("E  넣기", "E  Stow"),
                ),
                (
                    Item::Jacket,
                    tr("[  가죽 재킷", "[  Leather jacket"),
                    world
                        .jacket_protection()
                        .map(|v| format!("{} +{v}", tr("방어", "Armor"))),
                    world.jacket_equipped(),
                    tr("V  입기", "V  Wear"),
                    tr("V  벗기", "V  Take off"),
                ),
            ];
            for (item, name, bonus, equipped, put_on, take_off) in gear {
                let Some(bonus) = bonus else { continue };
                let count = world.count(item);
                let status = if equipped && count > 1 {
                    tr("1개 장착 중", "1 equipped")
                } else if equipped {
                    tr("장착 중", "Equipped")
                } else if count > 0 {
                    tr("가방 안", "In bag")
                } else {
                    tr("미보유", "Not carried")
                };
                let action = if game.phase.finished() {
                    String::new()
                } else if count == 0 {
                    format!("   {put_on}")
                } else {
                    let key = if equipped { take_off } else { put_on };
                    format!("   {key}  /  {} s", seconds(u64::from(MOVES_PER_TURN)))
                };
                lines.push(self.paint(WATER, row(&format!("{name} × {count}"), &bonus)));
                lines.push(self.paint(if count == 0 { DIM } else { PALE }, row(&action, status)));
            }
        } else {
            lines.push(String::new());
        }
        lines.extend([
            rule,
            tr(
                "  I / Esc 닫기    P 저장    R 재시작    Q 종료",
                "  I / Esc back    P save    R restart    Q quit",
            )
            .into(),
        ]);
        lines
    }
}
