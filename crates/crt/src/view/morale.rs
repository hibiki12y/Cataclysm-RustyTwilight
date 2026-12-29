//! BN `player_morale::display`: the causes of the mood by their share, and
//! what they do to the focus.

use crt_core::character::{equilibrium, fatigue_cap};

use super::{
    look::sheet::SheetLine,
    panels::{ListPanel, PanelRow},
    Language, View,
};
use crate::controls::Session;

const GREEN: u8 = 2;
const GRAY: u8 = 7;
const DARK_GRAY: u8 = 8;
const LIGHT_RED: u8 = 9;
const WHITE: u8 = 15;

/// Zero is a dash, as in BN.
fn signed(points: i32) -> String {
    if points == 0 {
        "-".to_owned()
    } else {
        format!("{points:+}")
    }
}

fn color(points: i32) -> u8 {
    match points {
        0 => DARK_GRAY,
        1.. => GREEN,
        _ => LIGHT_RED,
    }
}

/// The shares of one side in percent, and its total. BN adds the squares.
fn shares(points: &[i32]) -> (Vec<u32>, i32) {
    let square = |p: i32| f64::from(p).powi(2);
    let sum: f64 = points.iter().copied().map(square).sum();
    let share = |&p: &i32| (square(p) / sum * 100.0) as u32;
    (points.iter().map(share).collect(), sum.sqrt() as i32)
}

pub(crate) fn list(game: &Session, language: Language, id: &'static str) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let mut list = ListPanel::new(id, tr("의욕", "Morale"));
    let view = View {
        language,
        color: false,
    };
    let causes = game.mood_causes();
    let mut next = 0;
    let mut add = |list: &mut ListPanel, left: &str, right: String, fg| {
        next += 1;
        let mut row = PanelRow::new(next, [left, &right]);
        let mut line = SheetLine::new(left, fg);
        line.right = Some((right, fg));
        row.lines.push(line);
        list.rows.push(row);
    };
    if !causes.is_empty() {
        add(
            &mut list,
            tr("원인", "Source"),
            tr("값", "Value").into(),
            GRAY,
        );
    }
    for good in [true, false] {
        if causes.is_empty() {
            break;
        }
        let side: Vec<_> = causes.iter().filter(|c| (c.points > 0) == good).collect();
        let points: Vec<_> = side.iter().map(|c| c.points).collect();
        let (shares, total) = shares(&points);
        let total = if good { total } else { -total };
        let caption = if good {
            tr("사기 긍정 변동치 총합", "Total positive morale")
        } else {
            tr("사기 부정 변동치 총합", "Total negative morale")
        };
        add(&mut list, caption, signed(total), color(total));
        let mut rows: Vec<_> = side
            .iter()
            .zip(shares)
            .map(|(cause, share)| (share, view.morale_name(&game.mission, cause, 72)))
            .collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let fg = if good { GREEN } else { LIGHT_RED };
        for (share, name) in rows {
            add(&mut list, &format!("  {name}"), format!("{share}%"), fg);
        }
    }
    list.empty = Some(tr("의욕에 영향 없음.", "Nothing affects your morale").into());
    let Some(training) = game.mission.training() else {
        return list;
    };
    let mut foot = |left: &str, right: String, fg| {
        let mut line = SheetLine::new(left, fg);
        line.right = Some((right, fg));
        list.foot.push(line);
    };
    let level = i32::from(training.effective_morale());
    let pain = if training.has_trait("CENOBITE") {
        0
    } else {
        i32::from(world.perceived_pain())
    };
    let fatigue = world.needs().map_or(0, |n| n.fatigue);
    foot(
        tr("사기 총합:", "Total morale:"),
        signed(level),
        color(level),
    );
    if pain != 0 {
        foot(tr("고통 수준:", "Pain level:"), signed(-pain), LIGHT_RED);
    }
    if fatigue_cap(fatigue) != 0 {
        foot(
            tr("피로로 인한 기분 최대치:", "Fatigue Morale Cap:"),
            fatigue_cap(fatigue).to_string(),
            LIGHT_RED,
        );
    }
    foot(
        tr("집중 수준 변동 경향:", "Focus trends towards:"),
        equilibrium(level - pain, fatigue).to_string(),
        WHITE,
    );
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: the share of each cause. Why: BN shows percentages of the squared
    /// points, not of the points. How: 3 and 4 make a total of 5.
    #[test]
    fn a_share_comes_from_the_squares() {
        assert_eq!(shares(&[3, 4]), (vec![36, 64], 5));
        assert_eq!(shares(&[]), (vec![], 0));
        assert_eq!([signed(0), signed(2), signed(-2)], ["-", "+2", "-2"]);
    }
}
