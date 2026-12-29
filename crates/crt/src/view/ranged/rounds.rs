//! What the item window says about the effects of a round.
use crate::view::Language;
use crt_core::{AmmoTrait, Catalog, Item};

impl Language {
    /// The lines of BN about the effects of a round.
    pub(in crate::view) fn ammo_notes(self, data: &Catalog, item: Item) -> Vec<String> {
        let line = |it| {
            match it {
            AmmoTrait::Recycled => self.text(
                "이 탄약은 수제로, 불발 확률이 약간 있습니다.",
                "This ammo has been hand-loaded and has a small chance to misfire.",
            ),
            AmmoTrait::Blackpowder => self.text(
                "이 탄약은 흑색화약으로 차 있으며, 손질되지 않았을 경우 대부분의 총기를 막아버리고 녹을 유발할 것입니다.",
                "This ammo has been loaded with blackpowder, and will quickly clog up most guns, and cause rust if the gun is not cleaned.",
            ),
            AmmoTrait::NeverMisfires => self.text(
                "이 탄약은 절대 불발하지 않습니다.",
                "This ammo never misfires.",
            ),
            AmmoTrait::Incendiary => self.text("이 탄약은 불을 붙입니다.", "This ammo starts fires."),
        }
        };
        let traits = data.ammo_traits(item).into_iter();
        traits.map(|it| line(it).to_owned()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: the item window names the effects of a round in both languages.
    /// Why: BN's item text tells that a round is hand-loaded or never
    /// misfires. How: read the lines of three rounds in the checkout.
    #[test]
    fn a_round_tells_its_effects() {
        let data = &crate::client::tests::checkout().0;
        let notes =
            |language: Language, id: &str| language.ammo_notes(data, data.item_kind(id).unwrap());
        let round = notes(Language::En, "762_m87");
        assert_eq!(round, ["This ammo never misfires."]);
        let round = notes(Language::Ko, "762_m87");
        assert_eq!(round, ["이 탄약은 절대 불발하지 않습니다."]);
        let powder = notes(Language::En, "bp_9mm");
        assert!(powder[0].contains("hand-loaded") && powder[1].contains("blackpowder"));
        assert_eq!(powder.len(), 2);
        assert!(notes(Language::En, "9mm").is_empty());
    }
}
