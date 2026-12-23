//! BN rules for learning a recipe: from the parts of its product, and from a
//! book that is in use. None of them needs a world.
use super::{Recipe, RecipeCatalog};
use serde::{Deserialize, Serialize};

/// What a completed disassembly taught about the recipe of the item.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lesson {
    Learned,
    Another,
    Unskilled,
}

/// The book that explains a recipe, and the skill level it asks for.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guide {
    pub book: String,
    pub level: u8,
}

/// A finished craft of a recipe that was not known. Without a guide the book
/// was out of reach at the end.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recall {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guide: Option<Guide>,
    pub learned: bool,
}

impl Recipe {
    /// The level at which `book` offers the recipe. `required` is the level
    /// that the book itself asks for. `None` if the book does not name it.
    pub fn book_level(&self, book: &str, required: u8) -> Option<u8> {
        let &level = self.book_learn.get(book)?;
        Some(match u8::try_from(level) {
            Ok(n) if n > 0 => n,
            _ => required.max(self.difficulty),
        })
    }

    /// BN exceeds_recipe_requirements. A secondary skill that is met exactly
    /// does not count.
    fn surplus(&self, level: impl Fn(&str) -> u8) -> i32 {
        let above = |id: &str, n: u8| i32::from(level(id)) - i32::from(n);
        let main = self
            .skill_used
            .as_ref()
            .map_or(0, |id| above(id, self.difficulty));
        self.required_skills
            .iter()
            .map(|(id, &n)| above(id, n))
            .filter(|&over| over != 0)
            .fold(main, i32::min)
    }

    /// Whether the levels allow a lesson from the parts at all.
    pub fn can_study_parts(&self, level: impl Fn(&str) -> u8) -> bool {
        !self.decomp_learn.is_empty() && self.decomp_learn.iter().all(|(id, &n)| level(id) >= n)
    }

    /// The chance of one disassembly to teach the recipe. It can be negative.
    pub fn parts_chance(&self, level: impl Fn(&str) -> u8, intelligence: u8) -> f64 {
        let factor = (0.9f32 + f32::from(intelligence) * 0.025).max(1.);
        f64::from((1f32 + self.surplus(level) as f32) * factor) / 4.
    }

    /// The chance of one finished craft to teach the recipe. `guide` is the
    /// level of the book, or `None` without a book, which BN computes as 1.
    pub fn recall_chance(&self, guide: Option<u8>, skill: u8, intelligence: u8) -> f64 {
        if self.time_moves == 0 {
            return 0.;
        }
        if self.skill_used.is_none() || guide == Some(0) {
            return 1.;
        }
        let level = f64::from(guide.unwrap_or(1));
        let speed = f64::from(skill.max(1)) * f64::from(intelligence.max(1));
        f64::from(self.time_moves) / (8000. * level.powi(4) / speed)
    }
}

impl RecipeCatalog {
    /// The book that counts among `books`, in the order in which BN visits
    /// them, for a survivor with `skill` levels in the skill of the recipe.
    pub fn guide(&self, recipe: &Recipe, books: &[&str], skill: u8) -> Option<Guide> {
        let skill = if recipe.skill_used.is_some() {
            skill
        } else {
            0
        };
        let mut best: Option<(&str, u8)> = None;
        for &book in books {
            let required = self.chapter(book).map_or(0, |c| c.required);
            let Some(level) = recipe.book_level(book, required).filter(|&n| n <= skill) else {
                continue;
            };
            // BN keeps the last of the levels below the difficulty, not the
            // lowest one.
            if best.map_or(true, |(_, old)| level < old.max(recipe.difficulty)) {
                best = Some((book, level));
            }
        }
        best.map(|(book, level)| Guide {
            book: book.to_owned(),
            level,
        })
    }

    /// Whether taking its product apart can teach this recipe.
    pub fn taught_by_parts(&self, id: &str) -> bool {
        self.get(id).is_some_and(|recipe| {
            !recipe.never_learn
                && self
                    .disassembly(&recipe.result)
                    .is_some_and(|d| d.id == id && !d.decomp_learn.is_empty())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn catalog() -> RecipeCatalog {
        RecipeCatalog::from_json(
            &json!([
                {"type":"BOOK","id":"easy","time":"1 m","required_level":1},
                {"type":"BOOK","id":"hard","time":"1 m","required_level":6},
                {"type":"recipe","result":"thing","time":"30 s","skill_used":"fabrication",
                    "difficulty":4,"skills_required":[["gun",3]],"reversible":true,"decomp_learn":6,
                    "book_learn":[["easy",3],["hard",2],["plain",0]]},
                {"type":"recipe","abstract":"old","time":"1 s","skill_used":"fabrication","decomp_learn":3},
                {"type":"recipe","result":"child","copy-from":"old","skill_used":"cooking"}
            ])
            .to_string(),
        )
        .unwrap()
    }

    /// The chances are those of BN: a level that is met exactly in a second
    /// skill does not lower the surplus, and the book level enters the recall
    /// in the fourth power. Each value is computed by hand from the formulas.
    #[test]
    fn chances_follow_the_formulas_of_bn() {
        let catalog = catalog();
        let thing = catalog.get("thing").unwrap();
        let at =
            |fabrication: u8, gun: u8| move |id: &str| if id == "gun" { gun } else { fabrication };
        let close = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} {b}");
        assert!(thing.parts_chance(at(6, 0), 8) <= 0.);
        close(thing.parts_chance(at(6, 3), 8), 0.825);
        close(thing.parts_chance(at(6, 4), 8), 0.55);
        close(thing.parts_chance(at(7, 3), 8), 1.1);
        close(thing.parts_chance(at(6, 3), 4), 0.75);
        close(thing.parts_chance(at(6, 3), 12), 0.9);
        assert!(!thing.can_study_parts(at(5, 9)) && thing.can_study_parts(at(6, 0)));
        close(thing.recall_chance(Some(3), 3, 8), 3000. / 27000.);
        close(thing.recall_chance(Some(2), 3, 8), 0.5625);
        close(thing.recall_chance(Some(2), 0, 0), 3000. / 128000.);
        close(thing.recall_chance(Some(0), 0, 8), 1.);
        close(thing.recall_chance(None, 0, 0), 0.375);
        close(thing.recall_chance(None, 3, 8), 9.);
    }

    /// BN takes the number of the book, or else the larger of the level of the
    /// book and the difficulty. Among levels below the difficulty the book
    /// that is visited last counts. An inherited integer keeps the skill of
    /// the parent.
    #[test]
    fn books_and_inherited_levels_follow_bn() {
        let catalog = catalog();
        let thing = catalog.get("thing").unwrap();
        assert_eq!(thing.book_level("easy", 1), Some(3));
        assert_eq!(thing.book_level("plain", 2), Some(4));
        assert_eq!(thing.book_level("plain", 7), Some(7));
        assert_eq!(thing.book_level("other", 0), None);
        let level = |books: &[&str], skill| catalog.guide(thing, books, skill).map(|g| g.level);
        assert_eq!(level(&["easy", "hard"], 3), Some(2));
        assert_eq!(level(&["hard", "easy"], 3), Some(3));
        assert_eq!(level(&["easy", "hard"], 2), Some(2));
        assert_eq!(level(&["easy", "hard"], 1), None);
        assert_eq!(catalog.get("child").unwrap().decomp_learn["fabrication"], 3);
        assert!(catalog.taught_by_parts("thing"));
        assert!(!catalog.taught_by_parts("child"));
        for bad in [
            json!({"type":"recipe","result":"a","decomp_learn":1}),
            json!({"type":"recipe","result":"a","book_learn":[["easy",1]]}),
        ] {
            assert!(RecipeCatalog::from_json(&json!([bad]).to_string()).is_err());
        }
    }
}
