//! Hand armor shares the numbered item list with weapons. The armor summary
//! names the actual worn copies so a spare shield never borrows their side.

use crt_core::{ArmorStats, Item, Side};
use unicode_width::UnicodeWidthStr;

use super::{fit_name, seconds, View, AMBER, MINT, WATER};
use crate::mission::Mission;

pub(super) fn hand_armor(game: &Mission, item: Item) -> Option<ArmorStats> {
    game.world
        .armor_stats(item)
        .filter(|armor| armor.is_shield() || armor.is_gloves())
}

pub(super) fn has_hand_gear(game: &Mission) -> bool {
    game.has_armor_kit()
        || game.world.gloves_instance().is_some()
        || game.world.shield_instance().is_some()
        || game
            .extra_item()
            .and_then(|item| hand_armor(game, item))
            .is_some()
}

impl View {
    /// The bracket keys act inside the carried list. Include the worn id
    /// in the map hint so it can be typed directly from the map or inventory.
    pub(super) fn hand_keys(&self, game: &Mission, room: usize) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let equip = tr("  ; 번호 E 장착·해제", "  ; ID E equip / stow");
        let hint = if let Some(id) = game.world.shield_instance() {
            let side = format!(
                "   ;{id}[ {}  ;{id}] {}",
                tr("왼쪽", "left"),
                tr("오른쪽", "right")
            );
            if equip.width() + side.width() <= room {
                format!("{equip}{side}")
            } else {
                side
            }
        } else {
            equip.to_owned()
        };
        self.paint(AMBER, fit_name(&hint, room))
    }

    /// An unworn shield can go on either arm, but never covers both at once.
    fn hand_parts(&self, armor: ArmorStats, side: Option<Side>) -> &'static str {
        let tr = |ko, en| self.language.text(ko, en);
        if armor.is_shield() {
            let hand = armor.covers_hand(side.unwrap_or(Side::Left), side);
            return match (side, hand) {
                (Some(Side::Left), true) => tr("왼팔·왼손", "L arm/hand"),
                (Some(Side::Right), true) => tr("오른팔·오른손", "R arm/hand"),
                (None, true) => tr("한쪽 팔·손", "One arm/hand"),
                (Some(Side::Left), false) => tr("왼팔", "L arm"),
                (Some(Side::Right), false) => tr("오른팔", "R arm"),
                (None, false) => tr("한쪽 팔", "One arm"),
            };
        }
        match (
            armor.covers_hand(Side::Left, None),
            armor.covers_hand(Side::Right, None),
        ) {
            (true, true) => tr("양손", "Both hands"),
            (true, false) => tr("왼손", "L hand"),
            (false, true) => tr("오른손", "R hand"),
            (false, false) => "—",
        }
    }

    /// One coverage and encumbrance for each group of parts. Drop the
    /// heading and then the words for size and fit before any group is cut.
    pub(super) fn split_status(
        &self,
        id: u64,
        armor: ArmorStats,
        size: &str,
        fitted: &str,
        cols: usize,
    ) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let groups = armor
            .portion_groups()
            .into_iter()
            .map(|(parts, coverage, encumbrance)| {
                format!("{} {coverage}%/{encumbrance}", self.portion_parts(&parts))
            })
            .collect::<Vec<_>>()
            .join("  ");
        let heading = tr("피복률/부담", "Cover/Enc");
        let full = format!("  #{id}  {heading}  {size}{fitted}{groups}");
        if full.width() <= cols {
            return full;
        }
        let short = if fitted == tr("맞춤·보강 ", "Fit + reinforced ") {
            tr("맞춤+ ", "Fit+ ")
        } else {
            fitted
        };
        let short = format!("  #{id}  {size}{short}{groups}");
        if short.width() <= cols {
            return short;
        }
        format!("  #{id}  {groups}")
    }

    pub(super) fn armor_status(&self, game: &Mission, id: u64, cols: u16) -> Option<String> {
        let world = &game.world;
        let it = world.instance(id)?;
        let armor = world.armor_instance_stats(id)?;
        let side = if it.equipped {
            world.shield_side()
        } else {
            None
        };
        let tr = |ko, en| self.language.text(ko, en);
        let status = if world.combat_enabled() {
            let parts = if armor.is_shield() || armor.is_gloves() {
                self.hand_parts(armor, side).to_owned()
            } else {
                self.covered_parts(armor)
            };
            let fitted =
                world
                    .garment_adjustments(id)
                    .map_or("", |a| match (a.fitted, a.reinforced) {
                        (true, true) => tr("맞춤·보강 ", "Fit + reinforced "),
                        (true, false) => tr("맞춤 ", "Fitted "),
                        (false, true) => tr("보강 ", "Reinforced "),
                        _ => "",
                    });
            let size = match world.garment_size_multiplier(id) {
                Some(2) => tr("너무 큼 ", "Too big "),
                Some(3) => tr("너무 작음 ", "Too small "),
                _ => "",
            };
            if armor.is_split() {
                self.split_status(id, armor, size, fitted, usize::from(cols))
            } else {
                format!(
                    "  #{id}  {size}{fitted}{} {}%  {} {}  {parts}",
                    tr("피복률", "Cover"),
                    armor.coverage,
                    tr("부담", "Enc"),
                    armor.encumbrance,
                )
            }
        } else {
            hand_armor(game, it.kind)?;
            format!(
                "  #{id}  {}  {} {}%  {} {}  {} {}",
                self.hand_parts(armor, side),
                tr("피복률", "Cover"),
                armor.coverage,
                tr("방어", "Armor"),
                armor.protection,
                tr("부담", "Enc"),
                armor.encumbrance,
            )
        };
        Some(self.paint(
            if it.equipped { MINT } else { WATER },
            fit_name(&status, usize::from(cols)),
        ))
    }

    /// Handling a wielded item can take time even when dropping it is free.
    pub(super) fn hand_summary(&self, game: &Mission, id: Option<u64>, cols: u16) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &game.world;
        let mut line = format!(
            "  {} {}  {} {}",
            tr("손 부담  왼쪽", "Hand enc  L"),
            world.hand_encumbrance(Side::Left),
            tr("오른쪽", "R"),
            world.hand_encumbrance(Side::Right),
        );
        if let Some((id, cost)) = id.and_then(|id| world.handling_cost(id).map(|cost| (id, cost))) {
            let time = seconds(u64::from(world.elapsed_cost(cost)));
            let mode = if world.is_two_handed(id) {
                tr("양손 취급", "2H handling")
            } else {
                tr("한손 취급", "1H handling")
            };
            line.push_str(&format!("   #{id} {mode} {time}s"));
        }
        self.paint(WATER, fit_name(&line, usize::from(cols)))
    }

    /// A single requested type keeps its count. The kit has independent
    /// glove and shield slots, including when both are worn with a jacket.
    pub(super) fn hand_slots(&self, game: &Mission, width: usize) -> String {
        let world = &game.world;
        let tr = |ko, en| self.language.text(ko, en);
        let gloves = world.gloves_instance();
        let shield = world.shield_instance();
        let label = if let Some((item, armor)) = game
            .extra_item()
            .and_then(|kind| hand_armor(game, kind).map(|armor| (kind, armor)))
        {
            let id = if armor.is_shield() { shield } else { gloves };
            let name = self.name_of(game, id, item);
            let prefix = id.map_or_else(
                || tr("미착용  ", "Not worn  ").to_string(),
                |id| format!("#{id}  "),
            );
            let suffix = format!(
                " × {}   {} {}%",
                world.count(item),
                self.hand_parts(armor, world.shield_side()),
                armor.coverage
            );
            let name = name.fit(width.saturating_sub(prefix.width() + suffix.width()));
            format!("{prefix}{name}{suffix}")
        } else {
            let slot = |id: Option<u64>, name| {
                let Some(id) = id else {
                    return format!("{name} —");
                };
                let item = world.instance(id).expect("worn item");
                let armor = world.armor_stats(item.kind).expect("hand armor");
                let parts = self.hand_parts(armor, world.shield_side());
                format!("{name} #{id} {parts} {}%", armor.coverage)
            };
            format!(
                "{}  {}",
                slot(gloves, tr("장갑", "Gloves")),
                slot(shield, tr("방패", "Shield"))
            )
        };
        self.paint(MINT, format!("  {}", fit_name(&label, width)))
    }
}
