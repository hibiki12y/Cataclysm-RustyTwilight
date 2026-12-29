//! The inventory is a paused view of the current mission, including supplies still needed.

use crt_core::{
    ArmorStats, BodyPart, CoverPart, Item, Outcome, Side, MOVES_PER_TURN, PLAYER_MAX_HP,
};
use unicode_width::UnicodeWidthStr;

use super::{
    battery_level, fit_name, grams, hands, seconds, View, AMBER, DIM, MINT, PALE, RUST, WATER,
};
use crate::controls::gear_key;
use crate::mission::{Mission, Phase};

impl View {
    /// Keep an empty vessel (0 ml) distinct from one left on the ground.
    fn water_supply(&self, game: &Mission, id: &str, width: usize) -> String {
        let world = &game.world;
        let Some(it) = world.instances().find(|it| world.item_id(it.kind) == id) else {
            return String::new();
        };
        let amount = if it.position.is_some() {
            "—".to_owned()
        } else {
            let ml = world.contents(it.id).map_or(0, |stack| {
                world
                    .item_definition(stack.kind)
                    .expect("liquid definition")
                    .volume_for(stack.charges)
            });
            format!("{ml}ml")
        };
        let name = self.instance_name(game, it);
        let name = name.fit(width.saturating_sub(amount.width() + 1));
        format!("{name} {amount}")
    }

    /// Omit dropped cells, but keep empty ones visible as 0/capacity. If
    /// individual levels overflow the summary, point to the paged item list.
    fn battery_levels(&self, game: &Mission, kind: Item, room: usize) -> String {
        let world = &game.world;
        let mut cells = String::new();
        if world.count(kind) == 0
            || world
                .item_definition(kind)
                .and_then(|d| d.battery)
                .is_none()
        {
            return cells;
        }
        for it in world
            .instances()
            .filter(|it| it.kind == kind && it.position.is_none())
        {
            let Some(level) = battery_level(game, it.id) else {
                continue;
            };
            if !cells.is_empty() {
                cells.push_str("  ");
            }
            cells.push_str(&format!("#{} {level}", it.id));
            if cells.width() > room {
                return self.language.text("; 개별 잔량", "; View levels").into();
            }
        }
        cells
    }

    /// Combine matching left/right limbs without hiding asymmetric coverage in custom data.
    pub(super) fn covered_parts(&self, armor: ArmorStats) -> String {
        use BodyPart::*;
        let lang = self.language;
        if armor.is_split() {
            let parts: Vec<_> = armor
                .portion_groups()
                .into_iter()
                .flat_map(|group| group.0)
                .collect();
            return self.portion_parts(&parts);
        }
        match (
            armor.covers_foot(crt_core::Side::Left),
            armor.covers_foot(crt_core::Side::Right),
        ) {
            (true, true) => return lang.text("양발", "Feet").into(),
            (true, false) => return lang.text("왼발", "L foot").into(),
            (false, true) => return lang.text("오른발", "R foot").into(),
            (false, false) => {}
        }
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

    /// Name the parts of one group of a split garment, pairs as one word.
    pub(super) fn portion_parts(&self, parts: &[CoverPart]) -> String {
        use BodyPart::*;
        use CoverPart::{Body, Foot, Hand, Mouth};
        let lang = self.language;
        let name = |part| match part {
            Body(part) => lang.body_part(part),
            Mouth => lang.text("입", "Mouth"),
            Hand(Side::Left) => lang.text("왼손", "L hand"),
            Hand(Side::Right) => lang.text("오른손", "R hand"),
            Foot(Side::Left) => lang.text("왼발", "L foot"),
            Foot(Side::Right) => lang.text("오른발", "R foot"),
        };
        let pairs = [
            (Body(ArmL), Body(ArmR), lang.text("양팔", "Arms")),
            (Body(LegL), Body(LegR), lang.text("양다리", "Legs")),
            (
                Hand(Side::Left),
                Hand(Side::Right),
                lang.text("양손", "Hands"),
            ),
            (
                Foot(Side::Left),
                Foot(Side::Right),
                lang.text("양발", "Feet"),
            ),
        ];
        parts
            .iter()
            .filter_map(
                |&part| match pairs.iter().find(|p| p.0 == part || p.1 == part) {
                    Some(&(left, right, both))
                        if parts.contains(&left) && parts.contains(&right) =>
                    {
                        (part == left).then_some(both)
                    }
                    _ => Some(name(part)),
                },
            )
            .collect::<Vec<_>>()
            .join("·")
    }

    pub(super) fn inventory(&self, game: &Mission, cols: u16, rows: u16) -> Vec<String> {
        if super::mapgen_area(game) {
            return self.encounter_inventory(game, cols, rows);
        }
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
        let load = world.load();
        let action_time = |moves| seconds(u64::from(world.elapsed_cost(moves)));
        let hand_gear = hands::has_hand_gear(game);
        let extra = game
            .extra_item()
            .filter(|&item| hands::hand_armor(game, item).is_none());
        let water_kit = game.has_water_kit();
        let pos = world.player();
        let batteries = world.count(Item::Battery);
        let objective = format!("*  {} × {batteries}", tr("중형 배터리", "Medium battery"));
        let mut capacity = self.battery_levels(
            game,
            Item::Battery,
            width.saturating_sub(objective.width() + 1),
        );
        if capacity.is_empty() {
            if let Some(value) = world.battery_capacity() {
                capacity = format!("{} {value}", tr("용량", "Capacity"));
            }
        }
        let title = tr("소지품", "INVENTORY");
        let paused = tr("일시 정지", "PAUSED");
        let time = seconds(game.remaining());
        let mut lines = Vec::new();
        if let Some(profile) = world.survivor() {
            // Share one line for position and time so all five pieces of gear fit at 21 rows.
            lines.push(self.paint(
                RUST,
                row(
                    &format!("{title}  @ ({},{})", pos.x, pos.y),
                    &format!("{} {time}s  {paused}", tr("남은 시간", "Time left")),
                ),
            ));
            lines.push(format!(
                "  {}   {} {}  {} {}  {} {}",
                self.stamina(game, profile),
                tr("힘", "STR"),
                profile.strength,
                tr("민첩", "DEX"),
                profile.dexterity,
                tr("근접전투", "Melee"),
                profile.melee
            ));
        } else {
            lines.push(self.paint(RUST, row(title, paused)));
            if !game.survival {
                lines.push(rule.clone());
            }
            lines.push(row(
                &format!("@  ({}, {})", pos.x, pos.y),
                &format!("{}  {time} s", tr("남은 시간", "Time left")),
            ));
        }
        lines.extend([
            if game.survival {
                format!("  {}    {}", self.health(game), self.combat_stats(game))
            } else {
                String::new()
            },
            self.paint(AMBER, row(&objective, &capacity)),
        ]);
        // Keep the objective count and capacity. Its explanatory line makes room
        // for extra shelter supplies on a 21-line terminal.
        if (extra.is_none() && !water_kit && !hand_gear)
            || rows > super::MIN_ROWS + u16::from(hand_gear)
        {
            lines.push(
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
                    _ if world.manual_pickup() => tr(
                        "     * 근처에서 , 키로 배터리를 고르세요.",
                        "     Press , near * to pick up the battery.",
                    ),
                    _ => tr(
                        "     * 칸으로 이동하면 자동으로 줍습니다.",
                        "     Step onto * to pick it up.",
                    ),
                }
                .into(),
            );
        }
        if world.injuries().is_some() {
            let count = world.count(Item::Bandage);
            let action = if game.phase.finished() {
                ""
            } else {
                tr("F  부위별 치료", "F  Treat wounds")
            };
            lines.push(self.paint(
                MINT,
                row(&format!("!  {} × {count}", tr("붕대", "Bandages")), action),
            ));
            if !hand_gear || rows > super::MIN_ROWS {
                lines.push(self.injury_summary(game, cols));
            }
        } else if let Some(stats) = world.bandage_stats().filter(|_| game.survival) {
            let count = world.count(Item::Bandage);
            let gain = stats.healing().min(PLAYER_MAX_HP - world.hp());
            let compact = hand_gear && rows == super::MIN_ROWS;
            let label = format!("!  {} × {count}", tr("붕대", "Bandages"));
            let effect = format!(
                "{} {} HP  /  {} s",
                tr("최대", "Up to"),
                stats.healing(),
                action_time(stats.move_cost)
            );
            let label = if compact && !game.phase.finished() {
                format!("F  {label}")
            } else {
                label
            };
            lines.push(self.paint(MINT, row(&label, &effect)));
            let action = tr("F  붕대 사용", "F  Apply a bandage");
            let treatment = if game.phase.finished() {
                row("", tr("임무 종료", "Mission ended"))
            } else if count == 0 && world.manual_pickup() {
                row(
                    action,
                    tr("! 근처에서 , 키로 줍기", "Press , near ! to pick up."),
                )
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
            if !compact {
                lines.push(self.paint(if usable { PALE } else { DIM }, treatment));
            }
        }
        if hand_gear {
            lines.push(self.hand_slots(game, width));
            let focus = world
                .weapon_instance()
                .or_else(|| {
                    world
                        .instances()
                        .find(|it| it.position.is_none() && world.weapon_stats(it.kind).is_some())
                        .map(|it| it.id)
                })
                .or(world.shield_instance())
                .or(world.gloves_instance())
                .or_else(|| {
                    world
                        .instances()
                        .find(|it| it.position.is_none())
                        .map(|it| it.id)
                });
            lines.push(self.hand_summary(game, focus, cols));
        }
        if water_kit {
            let room = width.saturating_sub(1) / 2;
            lines.push(self.paint(
                WATER,
                row(
                    &self.water_supply(game, "bottle_plastic", room),
                    &self.water_supply(game, "bag_iv", room),
                ),
            ));
        }
        let rule_height = if extra.is_some() || hand_gear {
            25
        } else {
            23 + u16::from(water_kit)
        };
        let show_rules = !game.survival || rows >= rule_height;
        if game.survival {
            // At minimum height the item menus provide the full load readout.
            // Use the separator row for totals when the gear list leaves room.
            if world.survivor().is_some() && rows >= rule_height - 1 {
                let totals = format!(
                    "{} {}/{} g   {} {}/{} ml   {} {}",
                    tr("무게", "Weight"),
                    grams(load.weight_mg),
                    load.capacity_mg / 1000,
                    tr("수납", "Pack"),
                    load.volume_ml,
                    load.storage_ml,
                    tr("속도", "Speed"),
                    world.speed()
                );
                if totals.width() <= width {
                    let color = if load.weight_mg > load.capacity_mg {
                        AMBER
                    } else {
                        WATER
                    };
                    lines.push(self.paint(color, row(&totals, "")));
                }
            } else if show_rules {
                lines.push(rule.clone());
            }
            for item in Item::WEAPONS.into_iter().chain(Item::ARMORS).chain(extra) {
                let (symbol, short_name) = self.item(game, item);
                let name = match item {
                    Item::Bat => tr("야구 방망이", "Baseball bat"),
                    Item::Flail => tr("목제 도리깨", "Wooden flail"),
                    Item::Jacket => tr("가죽 재킷", "Leather jacket"),
                    Item::Kevlar => tr("케블라 조끼", "Kevlar vest"),
                    _ => short_name,
                };
                let (slot, stats, compact, detail, put_on, take_off) = if let Some(weapon) =
                    world.weapon_stats(item)
                {
                    let duration = action_time(world.attack_cost_for(Some(item)));
                    let (power, short) = if world.combat_enabled() {
                        let hit = self.to_hit(game, Some(item));
                        let estimate = world.attack_damage_for(Some(item));
                        (format!("{hit}  ≈{estimate}"), format!("{hit} ≈{estimate}"))
                    } else {
                        let damage = world.attack_damage_for(Some(item));
                        (
                            format!("{} {damage}", tr("공격", "ATK")),
                            format!("{}{damage}", tr("공", "AT")),
                        )
                    };
                    let mut stats = format!("{power} / {duration} s");
                    let cost = world.stamina_cost_for(Some(item));
                    if world.survivor().is_some() {
                        stats.push_str(&format!("  {} -{cost}", tr("지구력", "STA")));
                    }
                    (
                        world.weapon(),
                        stats,
                        format!("{short}/{duration}s SP-{cost}"),
                        format!("{} {}", tr("사거리", "Reach"), weapon.reach),
                        tr("들기", "Wield"),
                        tr("넣기", "Stow"),
                    )
                } else if let Some(armor) = world
                    .encumbrance_effects_enabled()
                    .then(|| {
                        world
                            .worn_armor_ids()
                            .find(|&id| world.instance(id).is_some_and(|it| it.kind == item))
                            .and_then(|id| world.armor_instance_stats(id))
                    })
                    .flatten()
                    .or_else(|| world.armor_stats(item))
                {
                    let profile = world
                        .combat_enabled()
                        .then(|| world.armor_profile(item))
                        .flatten();
                    let (protection, abbreviated) = if let Some(profile) = profile {
                        let layer = self.language.armor_layer(profile.layer);
                        (layer.to_owned(), layer.to_owned())
                    } else {
                        (
                            format!("{} {}", tr("방어", "Armor"), armor.protection),
                            format!("{}{}", tr("방", "AR"), armor.protection),
                        )
                    };
                    let cover = if armor.is_split() {
                        tr("평균 피복률", "Avg cover")
                    } else {
                        tr("피복률", "Cover")
                    };
                    let mut stats = format!("{protection}  {cover} {}%", armor.coverage);
                    if world.survivor().is_some() {
                        stats.push_str(&format!("  {} {}", tr("부담", "Enc"), armor.encumbrance));
                    }
                    (
                        if world.combat_enabled() {
                            // Another occupied layer can remain on the same body part.
                            world
                                .worn_armor_ids()
                                .any(|id| world.instance(id).is_some_and(|it| it.kind == item))
                                .then_some(item)
                        } else {
                            world.armor()
                        },
                        stats,
                        format!(
                            "{abbreviated} {}% {}{}",
                            armor.coverage,
                            tr("부담", "Enc"),
                            armor.encumbrance
                        ),
                        self.covered_parts(armor),
                        tr("착용", "Wear"),
                        tr("벗기", "Take off"),
                    )
                } else if Some(item) == extra {
                    let count = world.count(item);
                    let cells = self.battery_levels(game, item, width.saturating_sub(20));
                    let status = if !cells.is_empty() {
                        &cells
                    } else if count > 0 {
                        tr("가방 안", "In bag")
                    } else {
                        tr("미보유", "Not carried")
                    };
                    let name = fit_name(name, width.saturating_sub(status.width() + 13));
                    lines.push(self.paint(
                        if count > 0 { WATER } else { DIM },
                        row(&format!("{symbol}  {name} × {count}"), status),
                    ));
                    continue;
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
                let warning = if game.phase.finished() || count == 0 {
                    None
                } else {
                    match world.gear_shortcut(item) {
                        Outcome::NoStorage => Some(tr("수납 불가", "No room")),
                        Outcome::HandsBusy => Some(tr("양손 필요", "Hands busy")),
                        _ => None,
                    }
                };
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
                    if let Some(warning) = warning {
                        format!("   {key}  {verb}  /  {warning}")
                    } else {
                        format!("   {key}  {verb}  /  {} s", action_time(MOVES_PER_TURN))
                    }
                };
                let color = if equipped {
                    MINT
                } else if count > 0 {
                    WATER
                } else {
                    DIM
                };
                if Some(item) == extra && rows < 23 {
                    let mark = if equipped { "✓" } else { " " };
                    let suffix = if let Some(warning) = warning {
                        format!("  {warning}")
                    } else {
                        String::new()
                    };
                    let name = fit_name(
                        name,
                        width.saturating_sub(compact.width() + suffix.width() + 14),
                    );
                    let label = format!("{mark}{key} {name} × {count}{suffix}");
                    lines.push(self.paint(color, row(&label, &compact)));
                    continue;
                }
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
                let summary =
                    if world.survivor().is_some() && label.width() + stats.width() + 1 > width {
                        compact
                    } else {
                        stats
                    };
                let label = if Some(item) == extra {
                    let name = fit_name(name, width.saturating_sub(summary.width() + 10));
                    format!("{symbol}  {name} × {count}")
                } else {
                    label
                };
                lines.push(self.paint(color, row(&label, &summary)));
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
                "  I / Esc 닫기  , 주변  ; 소지품  P 저장 R 재시작 Q 종료",
                "  I / Esc back  , nearby  ; items  P save R reset Q quit",
            )
            .into(),
        );
        lines
    }
}
