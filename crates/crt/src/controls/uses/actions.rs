//! BN's % menu chooses one carried tool for each available registered use.
//! The a menu still offers every item, including unavailable uses and reasons.

use std::collections::BTreeMap;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    work::{Order, Target, Words, Worker},
    ItemUse, World, CAMERA_WIPE_SLOT,
};

use crate::{
    controls::{
        gadget_uses, gear, homestead,
        panels::{After, Deed, PanelDef, Step},
        tool_uses, Session,
    },
    view::{panels::PanelRow, Language},
};

pub(crate) mod repair;

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "item-actions",
    key: None,
    label: ("물품 행동 메뉴", "Item action menu"),
    available: |game| game.mission.scenario_world() && (super::PANEL.available)(game),
    open: |_| Step::Free,
    content: crate::view::uses::actions::list,
    choose,
};

/// ITEM_ACTIONS has four default bindings, including entries that BN
/// keeps visible without an eligible tool.
pub(crate) const BINDINGS: [(&str, char, &str, &str); 4] = [
    (
        "repair_fabric",
        's',
        "천·가죽·울·노멕스·모피 수선",
        "Repair cotton/leather/wool/Nomex/fur",
    ),
    (
        "repair_metal",
        'w',
        "금속·플라스틱·케블라 수리",
        "Repair metal/plastic/kevlar",
    ),
    (
        "firestarter",
        'f',
        "빠르게 불 피우기",
        "Start a fire quickly",
    ),
    ("holster", 'h', "홀스터 사용", "Use holster"),
];

/// The row already identifies the physical item and the exact use slot.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Candidate<'a> {
    pub action: &'a str,
    pub row: u64,
    pub item: u64,
    pub required: u32,
    pub remaining: u32,
}

impl<'a> Candidate<'a> {
    fn from_use(world: &'a World, it: &'a ItemUse) -> Option<Self> {
        if it.denial.is_some() || it.slot >= CAMERA_WIPE_SLOT {
            return None;
        }
        let def = world.item_definition(it.kind)?;
        // A phone's flashlight and music player are both transform actors.
        // BN indexes methods by internal_name. Local bow adjustment keys
        // have no registered item action, but the phone's music_player does.
        let (key, _) = def
            .uses
            .iter()
            .find(|(_, used)| std::ptr::eq(*used, it.action))?;
        let action = match key.as_str() {
            "~cauterize" => "cauterize",
            key if key == it.action.action || key == "music_player" => key,
            _ => return None,
        };
        let required = if it.item == 0 { 0 } else { def.charges_per_use };
        let remaining = world.running_charges(it.item).unwrap_or(0);
        (remaining >= required).then_some(Self {
            action,
            row: super::row(it)?,
            item: it.item,
            required,
            remaining,
        })
    }

    fn from_gear(world: &World, row: &PanelRow) -> Option<Self> {
        let item = gear::entry_item(row.id)?;
        let (action, remaining) = if world.sewing_spec(item).is_some() {
            ("sew_advanced", world.sewing_thread(item))
        } else if world.holster_spec(item).is_some() {
            ("holster", 0)
        } else {
            world.bandolier_spec(item)?;
            ("bandolier", 0)
        };
        row.enabled.then_some(Self {
            action,
            row: row.id,
            item,
            required: 0,
            remaining,
        })
    }

    fn from_tool(world: &World, it: &crt_core::ToolUse) -> Option<Self> {
        let required = world.item_definition(it.kind)?.charges_per_use;
        let remaining = world.running_charges(it.item).unwrap_or(0);
        (remaining >= required).then_some(Self {
            action: it.action,
            row: tool_uses::row_for(it.item, it.action)?,
            item: it.item,
            required,
            remaining,
        })
    }

    /// The firestarter actor belongs to the work system. It still has
    /// a real use slot, so the saved choice can keep this exact lighter.
    fn firestarter(world: &World, item: u64) -> Option<Self> {
        let def = world.item_definition(world.instance(item)?.kind)?;
        let slot = def.uses.keys().position(|key| key == "firestarter")?;
        world.fire_tool_ready(item).then_some(Self {
            action: "firestarter",
            row: super::row_for(item, slot)?,
            item,
            required: def.charges_per_use,
            remaining: world.running_charges(item).unwrap_or(0),
        })
    }

    /// BN keeps the first no-cost tool. Otherwise a replacement must
    /// consume no more per use and have fewer charges remaining.
    fn preferred_to(self, other: Self) -> bool {
        other.required != 0 && self.required <= other.required && self.remaining < other.remaining
    }
}

/// Follow Character::inv_dump order before comparing charges. Keep implants
/// after physical equipment and a stable physical id when two tools tie.
pub(crate) fn candidates<'a>(
    game: &'a Session,
    uses: &'a [ItemUse],
    rows: &[PanelRow],
) -> BTreeMap<u64, Candidate<'a>> {
    let world = &game.mission.world;
    let mut options: Vec<_> = uses
        .iter()
        .filter_map(|it| Candidate::from_use(world, it))
        .chain(
            rows.iter()
                .filter_map(|row| Candidate::from_gear(world, row)),
        )
        .chain(
            world
                .tool_uses()
                .iter()
                .filter_map(|it| Candidate::from_tool(world, it)),
        )
        .chain(repair::available(game).into_iter().map(|work| work.tool))
        .collect();
    if world.lights_by_job() {
        options.extend(
            world
                .instances()
                .filter(|it| it.position.is_none())
                .filter_map(|it| Candidate::firestarter(world, it.id)),
        );
    }
    let wielded = world.weapon_instance();
    options.sort_by_cached_key(|choice| {
        let group = if choice.item == 0 {
            3
        } else if Some(choice.item) == wielded {
            0
        } else if world
            .instance(choice.item)
            .is_some_and(|item| item.equipped)
        {
            1
        } else {
            2
        };
        (group, choice.item)
    });
    let mut best = BTreeMap::new();
    for choice in options {
        let selected = best.entry(choice.action).or_insert(choice);
        if choice.preferred_to(*selected) {
            *selected = choice;
        }
    }
    best.into_values().map(|c| (c.row, c)).collect()
}

/// The work menu groups identical tools, so its first lighter may be empty.
/// Keep the selected copy and let start_work check it against this square.
fn light(game: &mut Session, item: u64, deed: &Deed) -> Result<Step> {
    let world = &game.mission.world;
    let at = match *deed {
        Deed::Act('.') => {
            return Ok(Step::Square {
                from: world.player(),
            })
        }
        Deed::Square(at) => at,
        _ => bail!("choose a square to light"),
    };
    let offer = world
        .work_offers(Worker::Survivor, &Target::Square(at))
        .into_iter()
        .find(|offer| offer.job.id == "start_fire")
        .ok_or_else(|| {
            Words::new(
                "불을 붙일 수 있는 인접한 칸을 선택하세요.",
                "Choose an adjacent square with something to light.",
            )
        })?;
    let order = Order {
        tool: Some(item),
        ..offer.order
    };
    homestead::work::begin(game, offer.job.id, order, u32::MAX)
}

/// Gear and gadget subpages encode the complete choice in their own rows.
/// Recompute the tool for a direct use even during replay without an open list.
fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let (item, slot) = super::unpacked(row)?;
    if tool_uses::is_page(row) {
        return tool_uses::choose(game, row, deed);
    }
    let world = &game.mission.world;
    let next = if repair::owns(row) {
        repair::choose(game, row, deed)?
    } else if gear::Choice::read(row).is_some()
        || (world.use_action(item, slot).is_none() && gadget_uses::owns(world, row, item, slot))
    {
        super::choose(game, row, deed)?
    } else {
        let uses = world.item_uses();
        let gear = crate::view::gear::entries(game, Language::En);
        let choices = candidates(game, &uses, &gear);
        let choice = choices
            .get(&row)
            .context("that tool is no longer selected")?;
        match choice.action {
            "firestarter" => light(game, item, deed)?,
            action if repair::actor(action) => {
                ensure!(matches!(deed, Deed::Act('.')), "choose a repair tool");
                Step::Page(row)
            }
            _ => super::choose(game, row, deed)?,
        }
    };
    match next {
        Step::Changed => Ok(Step::Then(After::Map)),
        step => Ok(step),
    }
}

#[cfg(test)]
mod tests;
