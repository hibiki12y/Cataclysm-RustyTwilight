//! show_worldgen_tab_confirm: the name of the world and the last question.
//! The switch of BN's save format has no meaning here.

use crossterm::event::KeyCode;
use crt_core::setup::{random_world_name, Bilingual, WorldSetup, MAX_WORLD_NAME};

use super::{Area, Ask, Page, Pages, Popup};
use crate::worldgen::{
    canvas::{wrap, Canvas, LIGHT_GRAY, WHITE, YELLOW},
    line::Line,
};

impl Pages<'_> {
    pub(super) fn press_finish(&mut self, key: KeyCode) {
        match key {
            KeyCode::Tab => self.ask_finish(),
            KeyCode::BackTab => self.page = Page::Options,
            KeyCode::Esc => self.ask_abort(),
            KeyCode::Char('*') => self.name = Line::new(self.random_name(), MAX_WORLD_NAME),
            _ => {
                self.name.press(key);
            }
        }
    }

    pub(super) fn random_name(&self) -> &'static str {
        random_world_name(self.language.korean(), (self.rolls)())
    }

    /// Without spaces at the ends, which BN's saves cannot have either.
    fn typed_name(&self) -> String {
        self.name.text().trim().to_owned()
    }

    fn named(&self, name: String) -> Result<WorldSetup, Bilingual> {
        let mut setup = self.setup.clone();
        setup.name = Some(name);
        setup.checked()
    }

    fn ask_finish(&mut self) {
        let name = self.typed_name();
        let text = if name.is_empty() {
            Bilingual::new(
                "정말 이대로 끝내겠습니까? 월드맵 이름이 무작위로 생성될 것입니다.",
                "Are you SURE you're finished?  World name will be randomly generated.",
            )
        } else {
            if let Err(why) = self.named(name) {
                return self.say(why);
            }
            Bilingual::new("정말 이대로 끝냅니까?", "Are you SURE you're finished?")
        };
        self.popup = Some(Popup::Question(Ask::Finish, text));
    }

    /// The player said yes. False if the setup is not usable after all.
    pub(super) fn finish(&mut self) -> bool {
        let mut name = self.typed_name();
        if name.is_empty() {
            name = self.random_name().to_owned();
        }
        match self.named(name) {
            Ok(setup) => {
                self.setup = setup;
                true
            }
            Err(why) => {
                self.say(why);
                false
            }
        }
    }

    pub(super) fn draw_finish(&self, canvas: &mut Canvas, area: Area) {
        let Area {
            left,
            right,
            height,
        } = area;
        let label = self.language.text("월드맵 이름: ", "World Name: ");
        let x = canvas.print((left + 2, 4), right, label, WHITE);
        // BN's field holds 32 characters, which can be two columns wide.
        let end = right.min(x + 2 * MAX_WORLD_NAME + 1);
        canvas.print((x, 4), end, &"_".repeat(end - x), LIGHT_GRAY);
        self.name.draw(canvas, (x, 4), end);
        let key = |key: &str| (format!("[{key}]"), YELLOW);
        let gray = |ko: &str, en: &str| (self.language.text(ko, en).to_owned(), LIGHT_GRAY);
        let name = vec![
            gray("", "Press "),
            key("*"),
            gray(
                "를 눌러 월드의 이름을 무작위로 설정",
                " to pick a random name for your world.",
            ),
        ];
        let ready = vec![
            gray("현재 월드 설정에 만족하고 계속하고 싶다면 ", "Press "),
            key("Tab"),
            gray(
                "을 누르세요. 아니라면 ",
                " when you are satisfied with the world as it is and are ready to continue, or ",
            ),
            key("Shift+Tab"),
            gray(
                "을 눌러 되돌아가 월드 설정을 검토하십시오.",
                " to go back and review your world.",
            ),
        ];
        for (y, text) in [(6, name), (height / 2 + 1, ready)] {
            for (i, line) in wrap(&text, right - left - 4).iter().enumerate() {
                canvas.spans((left + 2, y + i), right, line);
            }
        }
    }
}
