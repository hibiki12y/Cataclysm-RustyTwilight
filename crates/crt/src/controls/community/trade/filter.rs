//! Each side of a trade has its own search. Filtering never changes the
//! order used for the deal, and cancelling an edit leaves the cursor alone.
use super::{CommunityMenu, Mission, Npc, TradeRow, World};
use crate::{
    client::keys::PAGE,
    view::{screen::unprintable, Language},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(in crate::controls::community) struct Filters {
    active: String,
    other: String,
    pending: Option<String>,
}

impl Filters {
    pub(in crate::controls::community) fn is_empty(&self) -> bool {
        self.active.is_empty() && self.other.is_empty() && self.pending.is_none()
    }

    pub(in crate::controls::community) fn switch(&mut self) {
        std::mem::swap(&mut self.active, &mut self.other);
    }
}

impl CommunityMenu {
    pub(crate) const TRADE_FILTER_LIMIT: usize = 128;

    pub(crate) fn trade_filter(&self) -> &str {
        &self.trade_filters.active
    }

    pub(crate) fn trade_query(&self) -> Option<&str> {
        self.trade_filters.pending.as_deref()
    }

    /// Each trading partner has separate buying and selling lists. Use
    /// the resident's persistent id, not their index among the neighbors.
    pub(crate) fn trade_editor(&self, world: &World) -> Option<(String, &str)> {
        let text = self.trade_query()?;
        if !self.drafting(world) {
            return None;
        }
        let id = self.selected(world)?.id;
        Some((format!("trade:{id}:{}", self.input.key()), text))
    }

    pub(in crate::controls::community) fn valid_trade_filters(&self, game: &Mission) -> bool {
        let filters = &self.trade_filters;
        let valid = |s: &str| s.len() <= Self::TRADE_FILTER_LIMIT && !s.chars().any(unprintable);
        filters.is_empty()
            || game.scenario_world()
                && self.drafting(&game.world)
                && valid(&filters.active)
                && valid(&filters.other)
                && self.trade_query().map_or(true, |text| {
                    valid(text) && !self.typing && !self.confirm && self.accost.is_none()
                })
    }

    /// Validate the whole paste before appending. Quotes, slashes and
    /// periods are literal text, even when they could close another menu.
    pub(crate) fn append_trade_query(&mut self, text: &str) -> Result<()> {
        let input = self
            .trade_filters
            .pending
            .as_mut()
            .context("no trade filter")?;
        ensure!(
            input.len() + text.len() <= Self::TRADE_FILTER_LIMIT && !text.chars().any(unprintable),
            "invalid trade filter"
        );
        input.push_str(text);
        Ok(())
    }

    pub(crate) fn replace_trade_query(
        &mut self,
        world: &World,
        editor: &str,
        previous: &str,
        text: &str,
    ) -> Result<()> {
        ensure!(
            self.trade_editor(world)
                .is_some_and(|(id, draft)| id == editor && draft == previous)
                && text.len() <= Self::TRADE_FILTER_LIMIT
                && !text.contains(unprintable),
            "invalid trade filter"
        );
        self.trade_filters.pending = Some(text.into());
        Ok(())
    }

    pub(crate) fn trade_query_key(&mut self, key: char) -> Result<()> {
        let pending = &mut self.trade_filters.pending;
        match key {
            '\u{1b}' => *pending = None,
            '\n' => {
                self.trade_filters.active = pending.take().context("no trade filter")?;
                self.index = 0;
            }
            '\u{8}' => {
                pending.as_mut().context("no trade filter")?.pop();
            }
            _ => return self.append_trade_query(key.encode_utf8(&mut [0; 4])),
        }
        Ok(())
    }

    pub(super) fn browse_trade(&mut self, key: char, count: usize) {
        self.typing = false;
        match key {
            '/' => self.trade_filters.pending = Some(self.trade_filters.active.clone()),
            '!' => {
                self.trade_filters.active.clear();
                self.index = 0;
            }
            '<' => self.index = (self.index / PAGE).saturating_sub(1) * PAGE,
            '>' => {
                let last = count.saturating_sub(1) / PAGE;
                self.index = (self.index / PAGE + 1).min(last) * PAGE;
            }
            _ => unreachable!(),
        }
    }

    /// Search names in either language so a locale change or a restored
    /// checkpoint cannot silently move a bid onto a different item.
    pub fn goods(&self, world: &World, npc: &Npc) -> Vec<TradeRow> {
        let mut rows = self.all_goods(world, npc);
        let filter = self.trade_filter().trim();
        if !filter.is_empty() {
            let data = world.map().catalog();
            rows.retain(|row| {
                let name = Language::Ko.item_name_by_id(data, &row.name);
                world.trade_filter_matches(filter, &row.name, row.physical, name)
            });
        }
        rows
    }
}
