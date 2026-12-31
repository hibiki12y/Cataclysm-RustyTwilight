//! A live selection can ask about the old magazine. Earlier records of a
//! target/source pair still mean the original automatic exchange.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{MagazineDisposition, World};

use crate::view::messages::both;

use super::{
    kind_name, price, reloaded, After, Deed, Language, ListPanel, Message, Page, PanelMenu,
    PanelRow, Session, Step, Tone, RADIX, RELOAD,
};

/// The lower 52 bits keep both physical ids. A delayed click on the source
/// must not double as a response to this question.
pub(super) const CHOICE: u64 = RADIX * RADIX;
const STORE: u64 = CHOICE;
const DROP: u64 = 2 * CHOICE;
const WEAR: u64 = 3 * CHOICE;
const CANCEL: u64 = 4 * CHOICE;

impl PanelMenu {
    pub(crate) fn ejection_pair(&self) -> Option<u64> {
        let [page] = self.pages.as_slice() else {
            return None;
        };
        (self.id == RELOAD.id && (RADIX..CHOICE).contains(&page.key)).then_some(page.key)
    }
}

impl Session<'_> {
    /// Both a single automatic source and a chosen spare can replace a magazine.
    pub(in crate::controls) fn ask_to_eject(&mut self, pair: u64) -> Result<bool> {
        if !(RADIX..CHOICE).contains(&pair) {
            return Ok(false);
        }
        let Some(old) = self
            .mission
            .world
            .magazine_ejection(pair / RADIX, pair % RADIX)
        else {
            return Ok(false);
        };
        self.open_panel(RELOAD.id)?;
        self.panel.pages.push(Page {
            key: pair,
            row: old.id,
        });
        if old.store_moves.is_none() && old.can_drop {
            self.panel.row = Some(DROP | pair);
        }
        Ok(true)
    }

    pub(in crate::controls) fn cancel_ejection(&mut self) -> Result<()> {
        let pair = self.panel.ejection_pair().context("no magazine to eject")?;
        self.begin(RELOAD.id, CANCEL | pair, Deed::Act('.'))
    }
}

pub(super) fn valid(menu: &PanelMenu, world: &World, pair: u64) -> bool {
    menu.row.map_or(true, |row| {
        [STORE, DROP, WEAR].iter().any(|tag| row == tag | pair)
    }) && world
        .magazine_ejection(pair / RADIX, pair % RADIX)
        .is_some_and(|old| old.id == menu.pages[0].row)
}

pub(super) fn page(list: &mut ListPanel, lang: Language, world: &World, pair: u64) {
    let Some(old) = world.magazine_ejection(pair / RADIX, pair % RADIX) else {
        return;
    };
    let mag = kind_name(lang, world, old.kind);
    let gun = kind_name(lang, world, old.gun);
    list.title = if lang.korean() {
        format!("{gun}에서 탄창을 뺄까요? ({mag})")
    } else {
        format!("Eject {mag} from {gun}?")
    };
    let reload = price(lang, world, old.reload_moves);
    let detail = format!(
        "#{id} · {n}/{cap} · {label} {reload} · Esc {cancel}",
        id = old.id,
        n = old.rounds,
        cap = old.capacity,
        label = lang.text("장전", "Reload"),
        cancel = lang.text("취소", "Cancel")
    );
    for (tag, key, label, moves) in [
        (
            STORE,
            '1',
            lang.text("소지품에 보관", "Store in inventory"),
            old.store_moves,
        ),
        (
            DROP,
            '2',
            lang.text("내려놓기", "Drop item"),
            old.can_drop.then_some(0),
        ),
        (WEAR, '3', lang.text("착용", "Wear item"), None),
    ] {
        let cost = moves.map_or_else(String::new, |n| {
            // Speed rounds the entire action once. Two separately rounded
            // durations can be a move longer than the actual swap.
            let total = world.elapsed_cost(old.reload_moves.saturating_add(n));
            let extra = total.saturating_sub(world.elapsed_cost(old.reload_moves));
            let time = super::seconds(extra.into());
            format!("+{time}{} ({n})", lang.text("초", "s"))
        });
        let mut row = PanelRow::new(tag | pair, [label.to_owned(), cost]);
        row.enabled = moves.is_some();
        row.shortcut = Some(key);
        row.detail = detail.clone();
        list.rows.push(row);
    }
    list.action('.', lang.text("선택", "Select"));
}

pub(super) fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    ensure!(*deed == Deed::Act('.'), "choose a magazine destination");
    let pair = row % CHOICE;
    let target = pair / RADIX;
    let source = pair % RADIX;
    let choice = match row - pair {
        STORE => MagazineDisposition::Store,
        DROP => MagazineDisposition::Drop,
        CANCEL => MagazineDisposition::Cancel,
        _ => bail!("invalid magazine destination"),
    };
    let world = &mut game.mission.world;
    let gun = world
        .ammo_targets()
        .into_iter()
        .find(|t| t.id == target)
        .context("no reload target")?;
    let old = gun.installed.context("no magazine to eject")?;
    world.swap_magazine(target, source, choice)?;
    let message = match choice {
        MagazineDisposition::Cancel => {
            let ko = kind_name(Language::Ko, world, gun.kind);
            let en = kind_name(Language::En, world, gun.kind);
            Message::new(
                Tone::Plain,
                &format!("{ko} 재장전을 취소했습니다."),
                &format!("Can't reload the {en}."),
            )
        }
        MagazineDisposition::Store => reloaded(world, gun.kind, None, false),
        MagazineDisposition::Drop => {
            let reload = reloaded(world, gun.kind, None, false);
            let drop = both(Tone::Plain, |view| {
                Some(view.dropped(&game.mission, old, None))
            });
            let drop = drop.context("no words for a dropped magazine")?;
            let [ko, en] = [Language::Ko, Language::En]
                .map(|language| format!("{} {}", drop.text(language), reload.text(language)));
            Message::new(Tone::Plain, &ko, &en)
        }
    };
    game.tell(message);
    Ok(Step::Then(After::Map))
}
