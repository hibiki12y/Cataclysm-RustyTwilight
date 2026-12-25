//! The words of legacy artifacts.
use crt_core::{work::Words, ArtifactNote, World};

use super::panels::{ListPanel, Passage};
use crate::view::Language;

impl Language {
    /// The analysis of one artifact as a page of text.
    pub(crate) fn artifact_report(self, lines: Vec<Words>) -> ListPanel {
        let tr = |ko, en| self.text(ko, en);
        let mut list = ListPanel::new("work", tr("유물 분석", "Artifact analyzer"));
        list.passage = Some(Passage {
            paragraphs: lines
                .iter()
                .map(|w| self.text(&w.ko, &w.en).to_owned())
                .collect(),
            words: [tr("줄", "line").to_owned(), tr("쪽", "page").to_owned()],
            ..Passage::default()
        });
        list
    }
}

/// The sentence of an artifact, with the name of its item.
pub(super) fn note_words(language: Language, world: &World, note: ArtifactNote) -> String {
    let item = note.item.and_then(|kind| world.item_definition(kind));
    let item = item.map_or("?", |def| language.item_name(def));
    language.text(note.ko, note.en).replace("{}", item)
}
