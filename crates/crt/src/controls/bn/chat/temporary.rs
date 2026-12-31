//! BN keeps the temporary order menu open while the player changes rules.
//! Finishing it once costs 100 moves. No individual toggle is a shout.
use crate::view::community::orders::rule_label;
use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    community::{AllyRule, Order, RuleEdit, Who},
    World,
};

use super::{
    control, entry, quiet_turn, After, Deed, Language, ListPanel, Message, PanelMenu, Session,
    Step, Tone, CHAT,
};

#[cfg(test)]
mod tests;

pub(super) const PAGE: u64 = b'o' as u64;
const WAKE: u64 = b'w' as u64;
const DANGER: u64 = b'D' as u64;
const RELAX: u64 = b'r' as u64;

const fn choice(key: char) -> u64 {
    (PAGE << 32) | key as u64
}

pub(super) fn handles(row: u64) -> bool {
    matches!(row, PAGE | WAKE | DANGER | RELAX) || row >> 32 == PAGE
}

impl PanelMenu {
    pub(in crate::controls) fn issuing_temporary_orders(&self) -> bool {
        self.id == CHAT.id && self.pages.last().is_some_and(|page| page.key == PAGE)
    }
}

impl Session<'_> {
    /// Esc leaves the same completed order session as 'd', even if a filter
    /// happens to hide that row. Esc in the filter itself still cancels it.
    pub(in crate::controls) fn finish_temporary_orders(&mut self) -> Result<()> {
        self.choose(CHAT.id, choice('d'), Deed::Act('.'))
    }
}

fn rule(key: char) -> Option<(AllyRule, bool)> {
    use AllyRule::*;
    Some(match key {
        'f' => (ForbidEngage, true),
        'g' => (UseGuns, false),
        'p' => (AllowPulp, false),
        'c' => (FollowClose, true),
        'm' => (FollowClose, false),
        's' => (AllowSleep, true),
        _ => return None,
    })
}

pub(super) fn content(world: &World, lang: Language) -> ListPanel {
    let tr = |ko, en| lang.text(ko, en);
    let mut list = ListPanel::new(
        CHAT.id,
        tr(
            "어떤 임시 명령을 내리겠습니까?",
            "Issue what temporary order?",
        ),
    );
    let ids = world.followers_in_earshot();
    let Some(npc) = ids.first().and_then(|&id| world.npc(id)) else {
        return list;
    };
    let name = control::shown_name(world, npc.id, &npc.name, lang);
    let rules = npc.rules();
    let active = rules
        .forced
        .iter()
        .map(|(&rule, &on)| {
            let flag = if on {
                tr("켬", "on")
            } else {
                tr("끔", "off")
            };
            format!("{} {flag}", rule_label(lang, rule))
        })
        .collect::<Vec<_>>()
        .join(", ");
    let orders = if active.is_empty() {
        tr("없음", "None")
    } else {
        &active
    };
    let mut status = format!(
        "{name} · {} · {orders}",
        tr("임시 명령", "Temporary orders")
    );
    if ids.len() > 1 {
        status.push_str(tr(
            " · 다른 동료의 임시 명령은 다를 수 있습니다.",
            " · Other followers might have different temporary orders.",
        ));
    }
    let distance = tr(
        "평소에 하던대로 거리를 유지해",
        "Go back to keeping your usual distance",
    );
    for (key, label, undo) in [
        ('d', tr("명령 완료", "Done issuing orders"), ""),
        (
            'f',
            tr(
                "당분간 적과 교전하지 마",
                "Don't engage hostiles for the time being",
            ),
            tr(
                "평소의 교전 수칙으로 돌아가",
                "Go back to your usual engagement habits",
            ),
        ),
        (
            'g',
            tr(
                "당분간 원거리 무기를 사용하지마",
                "Don't use ranged weapons for a while",
            ),
            tr(
                "평소 사용하던 무기를 사용해",
                "Use whatever weapon you normally would",
            ),
        ),
        (
            'p',
            tr(
                "당분간 좀비를 부수지 마",
                "Hold off on pulping zombies for a while",
            ),
            tr("원한다면 좀비를 부숴", "Pulp zombies if you like"),
        ),
        (
            'c',
            tr("당장은 내 옆에 붙어있어", "Stick close to me for now"),
            distance,
        ),
        (
            'm',
            tr(
                "필요하면 내게서 떨어져도 돼",
                "Move farther from me if you need to",
            ),
            distance,
        ),
        (
            's',
            tr("필요하면 낮잠을 자", "Take a nap if you need it"),
            tr(
                "평소 수면 습관으로 돌아가",
                "Go back to your usual sleeping habits",
            ),
        ),
        (
            'o',
            tr(
                "평소 하던 행동방식으로 돌아가",
                "Let's go back to your usual behaviors",
            ),
            "",
        ),
    ] {
        let active = rule(key).is_some_and(|(rule, state)| rules.forced.get(&rule) == Some(&state));
        entry(
            &mut list,
            choice(key),
            Some(key),
            if active { undo } else { label },
        );
    }
    for row in &mut list.rows {
        row.detail.clone_from(&status);
    }
    list
}

pub(super) fn choose(game: &mut Session, row: u64) -> Result<Step> {
    let world = &mut game.mission.world;
    let ids = world.followers_in_earshot();
    ensure!(!ids.is_empty(), "no following companions can hear you");
    let (order, ko, en) = match row {
        PAGE => return Ok(Step::Page(PAGE)),
        WAKE => (Order::Awake, "자지마!", "Stay awake!"),
        DANGER => (
            Order::Danger,
            "위험해! 깨어 있고, 곁에 있고, 문을 열지 마!",
            "Danger! Stay awake, stay close, open no doors!",
        ),
        RELAX => (Order::AsYouWere, "그대로 있어.", "As you were."),
        n if n >> 32 == PAGE => {
            let key = char::from_u32(n as u32).context("invalid temporary order")?;
            let edit = match key {
                'd' => {
                    quiet_turn(world)?;
                    return Ok(Step::Then(After::Map));
                }
                'o' => {
                    if !ids.iter().any(|&id| {
                        world
                            .npc(id)
                            .is_some_and(|npc| !npc.rules().forced.is_empty())
                    }) {
                        return Ok(Step::Free);
                    }
                    RuleEdit::ClearOverrides
                }
                _ => {
                    let (rule, state) = rule(key).context("invalid temporary order")?;
                    RuleEdit::Force(rule, state)
                }
            };
            world
                .edit_companion_rules(Who::Followers, edit)
                .map_err(|e| anyhow::anyhow!("{e:?}"))?;
            return Ok(Step::Changed);
        }
        _ => bail!("unknown group order"),
    };
    world
        .command(Who::Followers, order)
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    game.tell(Message::new(Tone::Good, ko, en));
    Ok(Step::Then(After::Map))
}
