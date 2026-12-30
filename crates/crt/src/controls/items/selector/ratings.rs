//! BN `examine_item_menu`: the actions of one item, each with a colour that
//! tells what the action can do now.
use anyhow::Result;
use crt_core::{ItemInstance, Outcome, Side, WieldDenial, World};
use serde::Serialize;

use super::{direct_use, Selector};
use crate::controls::{
    bn::ammo::service,
    items::{asks_before_eating, asks_before_undressing},
    pickup_rules, uses, Mode, Session,
};
use crate::messages::Message;
use crate::translate::Tongue;
use crate::view::{gear::kind_name, marks::Tone, Language, View};

/// BN `hint_rating`: light green, light red and light gray.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Rating {
    Good,
    Iffy,
    Cant,
}

pub(super) fn usable(world: &World, id: u64) -> bool {
    direct_use(world, id)
        || uses::gear_row(world, id).is_some()
        || world.item_uses().iter().any(|entry| entry.item == id)
}

fn worn(world: &World, id: u64) -> bool {
    world.worn_armor_ids().any(|worn| worn == id) || sided(world, id)
}

fn sided(world: &World, id: u64) -> bool {
    world.shield_instance() == Some(id) || world.splints().iter().any(|&(worn, _)| worn == id)
}

/// Armor of any kind. A splint has no armor figures, but it can go on.
fn garment(world: &World, it: ItemInstance) -> bool {
    world.armor_stats(it.kind).is_some()
        || worn(world, it.id)
        || matches!(world.gear_change(it.id), Outcome::Worn(_))
}

/// Every action that this port has, in the order of BN's `add_entry` calls.
/// An action that the item does not allow stays in its place.
pub(super) fn details(world: &World, it: ItemInstance) -> Vec<(char, &'static str, &'static str)> {
    let mut choices = vec![
        ('a', "사용하기", "Activate"),
        ('R', "읽기", "Read"),
        ('E', "섭취하기", "Consume"),
        ('W', "착용", "Wear"),
    ];
    if world.wield_check(it.id).is_some()
        && (world.in_wave(crt_core::gates::ITEMS_WIELD_ANY)
            || !matches!(
                world.gear_change(it.id),
                Outcome::Worn(_) | Outcome::Removed(_)
            ))
    {
        choices.push(if world.weapon_instance() == Some(it.id) {
            ('w', "착용 해제", "Unwield")
        } else {
            ('w', "들기", "Wield")
        });
    }
    if world.ranged_enabled() {
        choices.push(('t', "던지기", "Throw"));
    }
    choices.extend([
        ('c', "착용 위치 변경", "Change side"),
        ('T', "벗기", "Take off"),
        ('d', "버리기", "Drop"),
    ]);
    if world.ranged_enabled() {
        choices.extend([('u', "비우기", "Unload"), ('r', "재장전", "Reload")]);
    }
    choices.push(('D', "분해", "Disassemble"));
    let rules = world.in_wave(crt_core::gates::UI_PICKUP_RULES);
    if rules {
        choices.push(if world.item_favorite(it.id) {
            ('f', "즐겨찾기 해제", "Remove favorite")
        } else {
            ('f', "즐겨찾기 추가", "Add favorite")
        });
    }
    if world.item_letters_enabled() {
        choices.push(('=', "글자 변경", "Reassign letter"));
    }
    if rules {
        choices.push(if pickup_rules::rule_of(world, it.kind).is_some() {
            ('-', "자동 줍기 (제거)", "Autopickup (remove)")
        } else {
            ('+', "자동 줍기 (추가)", "Autopickup (add)")
        });
    }
    choices
}

impl Session<'_> {
    /// The rating of each action of the open item, in the order of the list.
    pub(crate) fn item_ratings(&self) -> Vec<Rating> {
        let world = &self.mission.world;
        let open = self.menu.detail_cursor().and(self.menu.id);
        let Some(it) = open.and_then(|id| world.instance(id)) else {
            return Vec::new();
        };
        details(world, it)
            .into_iter()
            .map(|(key, ..)| self.rate(key, it))
            .collect()
    }

    fn refused(&self, action: Selector, it: ItemInstance) -> bool {
        let view = View {
            language: Language::En,
            color: false,
        };
        view.item_denial(self, action.id(), it).is_some()
    }

    /// The `rate_action_*` functions of BN.
    fn rate(&self, key: char, it: ItemInstance) -> Rating {
        use Rating::{Cant, Good, Iffy};
        let world = &self.mission.world;
        let either = |good, bad| if good { Good } else { bad };
        match key {
            'a' if usable(world, it.id) => either(
                direct_use(world, it.id)
                    || uses::gear_row(world, it.id).is_some()
                    || world
                        .item_uses()
                        .iter()
                        .any(|entry| entry.item == it.id && entry.denial.is_none()),
                Iffy,
            ),
            'a' if Selector::Eat.accepts(world, it)
                || Selector::Read.accepts(world, it)
                || garment(world, it) =>
            {
                Iffy
            }
            'a' => Cant,
            'R' if !Selector::Read.accepts(world, it) => Cant,
            'R' => either(!self.refused(Selector::Read, it), Iffy),
            'E' if !Selector::Eat.accepts(world, it) => Cant,
            'E' => either(!asks_before_eating(world, it.id), Iffy),
            'W' | 'T' if !garment(world, it) => Cant,
            'W' => either(
                matches!(world.gear_change(it.id), Outcome::Worn(_))
                    || matches!(world.wear_change(it.id), Outcome::Worn(_)),
                Iffy,
            ),
            'T' => either(
                matches!(world.gear_change(it.id), Outcome::Removed(_))
                    || asks_before_undressing(world, it.id),
                Iffy,
            ),
            'w' => match world.wield_check(it.id) {
                None | Some(Err(WieldDenial::HeldFast(_))) => Cant,
                Some(_) => Good,
            },
            't' => either(Selector::Throw.accepts(world, it), Cant),
            'c' if !worn(world, it.id) => Iffy,
            'c' => either(sided(world, it.id), Cant),
            'd' => either(
                Selector::Drop.accepts(world, it) || asks_before_undressing(world, it.id),
                Cant,
            ),
            'u' => either(
                self.fires_unloadable(it) || service::hosts(world, false).contains(&it.id),
                Cant,
            ),
            'r' if world.firing_weapon_id() == Some(it.id) && world.reload_cost().is_some() => Good,
            'r' => match service::supplied(world, it.id) {
                Some(ready) => either(ready, Iffy),
                None => Cant,
            },
            'D' if !Selector::Disassemble.accepts(world, it) => Cant,
            'D' => either(!self.refused(Selector::Disassemble, it), Iffy),
            '-' => Iffy,
            _ => Good,
        }
    }

    pub(super) fn fires_unloadable(&self, it: ItemInstance) -> bool {
        let world = &self.mission.world;
        world.firing_weapon_id() == Some(it.id)
            && world
                .wielded_ranged()
                .is_some_and(|gun| gun.rounds > 0 || gun.magazine_id.is_some())
    }

    /// Say why the action does nothing. The window stays open, and no time
    /// passes. False if the action can go on.
    pub(super) fn tell_no_effect(&mut self, key: char, it: ItemInstance) -> bool {
        let rating = self.rate(key, it);
        let on = worn(&self.mission.world, it.id);
        let denied = match key {
            'R' => Some(Selector::Read),
            'W' if !on => Some(Selector::Wear),
            'T' if on => Some(Selector::TakeOff),
            'w' => Some(Selector::Wield),
            'D' => Some(Selector::Disassemble),
            _ => None,
        };
        if rating != Rating::Cant || key == 'w' {
            if let Some(message) = denied.and_then(|action| self.refusal(action, it)) {
                self.observe_message(message);
                return true;
            }
        }
        let world = &self.mission.world;
        let stops = match (rating, key) {
            (Rating::Cant, _) | (Rating::Iffy, 'W' | 'c') => true,
            (Rating::Iffy, 'T') => !on,
            (Rating::Iffy, 'a') => !usable(world, it.id),
            _ => false,
        };
        if !stops {
            return false;
        }
        let ko = kind_name(Tongue::bundled_korean(), world, it.kind);
        let en = kind_name(Language::En, world, it.kind);
        let (ko, en) = match key {
            'R' => (
                format!("{ko}(은)는 읽기에 좋은 재질이 아닙니다."),
                format!("Your {en} is not good reading material."),
            ),
            'E' => (
                format!("{ko}(은)는 먹을 수 없습니다."),
                format!("You can't eat your {en}."),
            ),
            'W' if on => (
                "이미 착용하고 있다.".into(),
                "You are already wearing that.".into(),
            ),
            'W' => (
                format!("{ko}(을)를 착용하는건 꽤 까다로워보입니다."),
                format!("Putting on a {en} would be tricky."),
            ),
            'T' | 'c' if !on => (
                "해당 물품을 착용하고 있지 않습니다.".into(),
                "You are not wearing that item.".into(),
            ),
            'c' => (
                format!("{ko}의 착용 위치를 바꿀 수 없습니다."),
                format!("You cannot swap the side on which your {en} is worn."),
            ),
            'u' => (
                format!("{ko}의 내용물을 회수할 수 없습니다!"),
                format!("You can't unload a {en}!"),
            ),
            'r' => (
                format!("{ko}(을)를 장전할 수 없습니다!"),
                format!("You can't reload a {en}!"),
            ),
            'D' => (
                "분해할 수 없습니다.".into(),
                "You cannot disassemble this.".into(),
            ),
            'w' | 't' | 'd' => (
                format!("{ko}(을)를 손에서 놓을 수 없습니다."),
                format!("You cannot unwield your {en}."),
            ),
            _ => (
                format!("{ko}(으)로 할 수 있는 것이 없습니다."),
                format!("You can't do anything interesting with your {en}."),
            ),
        };
        self.observe_message(Message::new(Tone::Info, &ko, &en));
        true
    }

    /// The key that puts a shield or a splint on the other side.
    pub(super) fn other_side(&self, id: u64) -> char {
        use crt_core::BodyPart::{ArmL, LegL};
        let world = &self.mission.world;
        let left = if world.shield_instance() == Some(id) {
            world.shield_side() == Some(Side::Left)
        } else {
            world
                .splints()
                .iter()
                .any(|&(worn, limb)| worn == id && matches!(limb, ArmL | LegL))
        };
        if left {
            ']'
        } else {
            '['
        }
    }

    /// Add or remove the rule of this item type. BN then shows the inventory.
    pub(super) fn switch_pickup_rule(&mut self, it: ItemInstance) -> Result<()> {
        let world = &self.mission.world;
        let ko = kind_name(Tongue::bundled_korean(), world, it.kind).to_owned();
        let en = kind_name(Language::En, world, it.kind).to_owned();
        let had = pickup_rules::rule_of(world, it.kind).is_some();
        let mut menu = self.menu.clone();
        menu.selector = Some(Selector::Inventory);
        self.switch_rule_of(it)?;
        self.cancel();
        self.mode = Mode::Carried;
        self.menu = menu;
        let (ko, en) = if had {
            (
                format!("자동 줍기 목록에서 '{ko}' 제거됨."),
                format!("'{en}' removed from character pickup rules."),
            )
        } else {
            (
                format!("자동 줍기 목록에 '{ko}' 추가됨."),
                format!("'{en}' added to character pickup rules."),
            )
        };
        self.observe_message(Message::new(Tone::Info, &ko, &en));
        Ok(())
    }
}
