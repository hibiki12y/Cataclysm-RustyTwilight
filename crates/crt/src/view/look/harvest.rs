//! Extra information for the visible terrain and furniture tabs of LOOK.

use super::Look;
use crt_core::Definition;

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
}
