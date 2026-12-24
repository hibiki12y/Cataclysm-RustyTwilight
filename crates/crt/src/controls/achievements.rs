//! Scroll state for the achievements screen.

/// Selection and scroll offset for viewing the achievements list.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AchievementsPanel {
    pub selected: usize,
    pub scroll: usize,
}

#[allow(dead_code)]
impl AchievementsPanel {
    pub fn move_by(&mut self, delta: isize, total: usize, height: usize) {
        if total == 0 {
            self.selected = 0;
            self.scroll = 0;
            return;
        }
        let max = total.saturating_sub(1);
        let next = self.selected.saturating_add_signed(delta).min(max);
        self.selected = next;
        let visible = height.max(1);
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + visible {
            self.scroll = self.selected + 1 - visible;
        }
    }
}
