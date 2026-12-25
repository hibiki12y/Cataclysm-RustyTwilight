//! The craft screen's texts for tools of furniture.
use super::*;

/// The two new reasons for a stop must fit the craft screen in both
/// languages: the longest stop line that the screen already had is 20
/// columns wide.
#[test]
fn the_new_stops_are_short_in_both_languages() {
    let (data, _) = crate::client::tests::checkout();
    for (stop, ko, en) in [
        (CraftStop::Charges, "충전량 부족으로 중단", "Out of charges"),
        (CraftStop::Tool, "도구가 없어 중단", "Tool is gone"),
    ] {
        let outcome = CraftOutcome {
            stop: Some(stop),
            ..CraftOutcome::default()
        };
        for (language, text) in [(Language::Ko, ko), (Language::En, en)] {
            assert_eq!(language.craft_outcome(data, &outcome), text);
            assert!(text.width() <= 20, "{text}");
        }
    }
}
