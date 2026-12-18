//! The inventory is a paused view of the current mission, including supplies still needed.

use crt_core::{Item, PLAYER_MAX_HP};
use unicode_width::UnicodeWidthStr;

use super::{seconds, View, AMBER, DIM, MINT, PALE, RUST};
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
            format!("  {}", self.health(game)),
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
            lines.extend([hint.into(), String::new()]);
            if !game.phase.finished() {
                let action = tr("  F  붕대 사용", "  F  Apply a bandage");
                lines.push(if count > 0 && gain > 0 {
                    self.paint(PALE, format!("{action}   +{gain} HP"))
                } else {
                    self.paint(DIM, action)
                });
            }
        }
        lines.extend([
            String::new(),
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
