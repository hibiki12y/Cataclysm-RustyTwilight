//! Extra information for the visible terrain and furniture tabs of LOOK.

use super::Look;
use crt_core::{Deconstruct, Definition};

impl Look<'_, '_> {
    /// Keep the season highlight in a plain-text snapshot by putting the
    /// current season in brackets. BN uses the maximum for the plural form.
    pub(super) fn describe_harvest(&self, tile: &Definition, detail: &mut String) {
        let world = self.world();
        let mut harvests = tile.seasonal_harvest(world.skill("survival")).peekable();
        if harvests.peek().is_none() {
            return;
        }
        let language = self.view.language;
        let current = self.mission.clock().map(|now| now.season);
        let catalog = world.map().catalog();
        // Panel text is sanitized to a single line before web serialization.
        if !detail.is_empty() {
            detail.push_str("  ·  ");
        }
        let header = "You could harvest the following things from it:";
        detail.push_str(
            language
                .lookup_inline(header, None, None)
                .unwrap_or(self.tr("수확할 수 있는 물품", header)),
        );
        for (index, harvest) in harvests.enumerate() {
            let seasons = harvest
                .seasons
                .into_iter()
                .map(|season| {
                    let name = language.season_name(season);
                    if current == Some(season) {
                        format!("[{name}]")
                    } else {
                        name.to_owned()
                    }
                })
                .collect::<Vec<_>>();
            let drops = harvest
                .drops
                .into_iter()
                .map(|(id, range)| {
                    let (min, max) = range.into_inner();
                    let name = catalog
                        .item_definition(id)
                        .map_or(id, |def| language.item_name_count(def, u64::from(max)));
                    match (min, max) {
                        (0, 1000..) => name.to_owned(),
                        _ if min == max => format!("{name}: {min}"),
                        (_, 1000..) => format!("{name}: {min}+"),
                        _ => format!("{name}: {min}-{max}"),
                    }
                })
                .collect::<Vec<_>>();
            detail.push_str(if index == 0 { "  " } else { "  |  " });
            detail.push_str(&format!("{}: {}", seasons.join(", "), drops.join(", ")));
        }
    }

    /// What taking the tile apart can give, in the words of BN's
    /// `map_data_common_t::extended_description`. It names no numbers.
    pub(super) fn describe_takedown(&self, block: Option<&Deconstruct>, detail: &mut String) {
        let Some(block) = block else {
            return;
        };
        let catalog = self.world().map().catalog();
        let mut names = Vec::new();
        for (id, ..) in block.ranges(catalog) {
            let name = catalog
                .item_definition(&id)
                .map_or(id.as_str(), |def| {
                    self.view.language.item_name_count(def, 1)
                })
                .to_owned();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        if !detail.is_empty() {
            detail.push_str("  ·  ");
        }
        if names.is_empty() {
            detail.push_str(self.tr(
                "분해할 수 있지만, 쓸만한 것을 얻지는 못할 것입니다.",
                "It can be deconstructed, but won't yield any resources.",
            ));
            return;
        }
        detail.push_str(self.tr(
            "분해하여 이하의 물품들을 얻을 수 있습니다:",
            "You could deconstruct it to get some of those items:",
        ));
        detail.push_str("  ");
        detail.push_str(&names.join(", "));
    }
}
