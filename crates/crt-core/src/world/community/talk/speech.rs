//! What a resident says, in the pieces that Bright Nights translates one by
//! one: a text of the data and the words that stand for its tags. The rules
//! and the saves use the English text. A screen puts its language in place of
//! each piece, and the same variants stay chosen.
use std::borrow::Cow;

/// The texts that the rules add to those of the data.
pub(super) const WORDS: [&str; 14] = [
    "&You are deaf and can't talk.",
    "&You can't talk without your face.",
    "Bye.",
    "Currently, I'm guarding this location.  Overall, %s",
    "He",
    "I have news.",
    "I run the shop here.",
    "She",
    "Tell me about it.",
    "a long while",
    "ammo",
    "doing this and that",
    "fists",
    "survivor",
];

/// One piece for a screen to put into its language.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Piece<'a> {
    /// A text of the data, with its tags.
    Text(&'a str),
    /// The id of an item.
    Item(&'a str),
    /// A name or a number, the same in every language.
    Name(&'a str),
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Speech {
    pub(in crate::world::community) phrases: Vec<Phrase>,
    /// Bright Nights words some lines after the gender of the speaker.
    pub woman: bool,
    /// Who takes the place of a leading `*`. A reply of the player has an
    /// empty name. Without a scene the marks of the data stay.
    pub(in crate::world::community) speaker: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::world::community) struct Phrase {
    pub text: String,
    /// The word for each tag, in the order of the text.
    pub words: Vec<(String, Word)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::world::community) enum Word {
    Phrase(Phrase),
    /// The id and the English name.
    Item(String, String),
    Name(String),
}

impl From<&str> for Speech {
    fn from(text: &str) -> Self {
        Self {
            phrases: vec![text.into()],
            ..Self::default()
        }
    }
}

impl From<&str> for Phrase {
    fn from(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            words: Vec::new(),
        }
    }
}

/// The first tag from `from` on. Bright Nights looks for the end first.
pub(in crate::world::community) fn tag(text: &str, from: usize) -> Option<std::ops::Range<usize>> {
    let end = from + text[from..].find('>')?;
    let start = from + text[from..end].rfind('<')?;
    Some(start..end + 1)
}

impl Phrase {
    /// A translation may drop a tag or change the order, so each one takes
    /// the first word of its own name that is left.
    fn put(&self, say: &dyn Fn(Piece) -> String) -> String {
        let text = say(Piece::Text(&self.text));
        let mut left: Vec<_> = self.words.iter().collect();
        let mut out = String::with_capacity(text.len());
        let mut from = 0;
        while let Some(at) = next(&text, from, &left) {
            let found = left.iter().position(|(tag, _)| *tag == text[at.clone()]);
            out.push_str(&text[from..at.start]);
            match found {
                Some(index) => out.push_str(&left.remove(index).1.put(say)),
                None => out.push_str(&text[at.clone()]),
            }
            from = at.end;
        }
        out + &text[from..]
    }
}

/// The next place for a word: a tag, or the `%s` of a text that has one.
fn next(text: &str, from: usize, left: &[&(String, Word)]) -> Option<std::ops::Range<usize>> {
    let filled = left.iter().any(|(tag, _)| tag == "%s");
    let slot = filled.then(|| text[from..].find("%s")).flatten();
    let slot = slot.map(|at| from + at..from + at + 2);
    let first = [tag(text, from), slot].into_iter().flatten();
    first.min_by_key(|at| at.start)
}

impl Word {
    fn put(&self, say: &dyn Fn(Piece) -> String) -> String {
        match self {
            Self::Phrase(phrase) => phrase.put(say),
            Self::Item(id, _) => say(Piece::Item(id)),
            Self::Name(name) => say(Piece::Name(name)),
        }
    }

    fn english(&self) -> Cow<'_, str> {
        match self {
            Self::Phrase(phrase) => phrase.english(),
            Self::Item(_, name) | Self::Name(name) => name.into(),
        }
    }
}

impl Phrase {
    fn english(&self) -> Cow<'_, str> {
        if self.words.is_empty() {
            return (&self.text).into();
        }
        let mut out = String::new();
        let mut from = 0;
        for (tag, word) in &self.words {
            let Some(at) = self.text[from..].find(tag.as_str()) else {
                continue;
            };
            out.push_str(&self.text[from..from + at]);
            out.push_str(&word.english());
            from += at + tag.len();
        }
        (out + &self.text[from..]).into()
    }
}

impl Speech {
    /// The English text of the data, as the rules and the saves have it.
    pub fn text(&self) -> String {
        let line = self.phrases.iter().map(Phrase::english).collect();
        finish(line, self.speaker.as_deref())
    }

    /// The whole speech from the pieces in the language of `say`. A
    /// translation often lacks the space before the next text.
    pub fn put(&self, say: &dyn Fn(Piece) -> String) -> String {
        let mut line = String::new();
        let mut gap = false;
        for phrase in &self.phrases {
            let text = phrase.put(say);
            if gap && !line.ends_with(char::is_whitespace) && !text.starts_with(char::is_whitespace)
            {
                line.push(' ');
            }
            line.push_str(&text);
            gap = phrase.text.ends_with(char::is_whitespace);
        }
        let speaker = self.speaker.as_deref();
        finish(line, speaker.map(|name| say(Piece::Name(name))).as_deref())
    }

    pub fn is_empty(&self) -> bool {
        self.text().is_empty()
    }

    /// The mark that `finish` dropped from the front of the line: `&` for a
    /// line that nobody speaks, `*` for one about the speaker. None for a
    /// spoken line, and for a line without a scene, which keeps its marks.
    pub fn leading_mark(&self) -> Option<char> {
        let mark = self.phrases.first()?.text.chars().next()?;
        let named = self.speaker.as_deref().is_some_and(|name| !name.is_empty());
        (named && matches!(mark, '&' | '*')).then_some(mark)
    }
}

/// `&` starts a line that nobody speaks, and `*` one about the speaker. A
/// reply of the player loses both.
fn finish(line: String, speaker: Option<&str>) -> String {
    match (line.chars().next(), speaker) {
        (Some('&' | '*'), Some("")) => line.trim_start_matches(['&', '*']).to_owned(),
        (Some('&'), Some(_)) => line[1..].to_owned(),
        (Some('*'), Some(name)) => format!("{name} {}", &line[1..]),
        _ => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(tag: &str, text: &str) -> (String, Word) {
        (tag.to_owned(), Word::Phrase(text.into()))
    }

    /// A translation has the words in another order, drops one and has no
    /// space at its end. Each word must still land at its own tag, in the
    /// language of the screen, while the English text keeps its form.
    #[test]
    fn a_translation_takes_the_words_in_its_own_order() {
        let mut inner = Phrase::from("my <kin>");
        inner.words.push(said("<kin>", "friend"));
        let speech = Speech {
            phrases: vec![
                Phrase {
                    text: "*gives <who> <topic_item><punc>  ".to_owned(),
                    words: vec![
                        ("<who>".to_owned(), Word::Phrase(inner)),
                        (
                            "<topic_item>".to_owned(),
                            Word::Item("rock".to_owned(), "stone".to_owned()),
                        ),
                        ("<punc>".to_owned(), Word::Name("!".to_owned())),
                    ],
                },
                Phrase {
                    text: "Overall, %s".to_owned(),
                    words: vec![said("%s", "good")],
                },
            ],
            woman: false,
            speaker: Some("Ann".to_owned()),
        };
        assert_eq!(speech.text(), "Ann gives my friend stone!  Overall, good");
        let other = speech.put(&|piece| match piece {
            Piece::Text("*gives <who> <topic_item><punc>  ") => "*<topic_item> <who>.".to_owned(),
            Piece::Text("my <kin>") => "<kin>-MY".to_owned(),
            Piece::Text("Overall, %s") => "%s: ALL".to_owned(),
            Piece::Text(text) | Piece::Name(text) => text.to_uppercase(),
            Piece::Item(id) => format!("[{id}]"),
        });
        assert_eq!(other, "ANN [rock] FRIEND-MY. GOOD: ALL");
    }

    /// A word that no rule knows, a broken tag, a percent sign and, without a
    /// scene, the first mark of the data stay as they are. So a translation can
    /// never hang or panic, and the rules read the text that they always had.
    #[test]
    fn unknown_marks_stay_in_the_text() {
        for text in [
            "a > b < c",
            "50% <nothing> %s",
            "<",
            ">",
            "",
            "*sits.",
            "&Hm.",
        ] {
            let speech = Speech::from(text);
            assert_eq!(speech.text(), text);
            let same = speech.put(&|piece| match piece {
                Piece::Text(text) | Piece::Item(text) | Piece::Name(text) => text.to_owned(),
            });
            assert_eq!(same, text);
        }
    }
}
