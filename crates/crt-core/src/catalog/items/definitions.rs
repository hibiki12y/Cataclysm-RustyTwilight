//! The definitions of a catalog by their compact key. The keys are small
//! numbers, and most rules look at every item once when a game starts.

use super::ItemDefinition;
use crate::Item;

#[derive(Debug, Default)]
pub(super) struct Definitions {
    builtin: [Option<Box<ItemDefinition>>; Item::ALL.len()],
    dynamic: Vec<Option<Box<ItemDefinition>>>,
}

impl Definitions {
    pub(super) fn get(&self, item: Item) -> Option<&ItemDefinition> {
        match item {
            Item::Dynamic(key) => self.dynamic.get(key as usize)?.as_deref(),
            _ => self.builtin[Self::place(item)].as_deref(),
        }
    }

    pub(super) fn insert(&mut self, item: Item, definition: Box<ItemDefinition>) {
        let slot = match item {
            Item::Dynamic(key) => {
                let key = key as usize;
                if key >= self.dynamic.len() {
                    self.dynamic.resize_with(key + 1, || None);
                }
                &mut self.dynamic[key]
            }
            _ => &mut self.builtin[Self::place(item)],
        };
        *slot = Some(definition);
    }

    pub(super) fn values(&self) -> impl Iterator<Item = &ItemDefinition> {
        self.builtin
            .iter()
            .chain(&self.dynamic)
            .flatten()
            .map(Box::as_ref)
    }

    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut ItemDefinition> {
        let all = self.builtin.iter_mut().chain(&mut self.dynamic).flatten();
        all.map(Box::as_mut)
    }

    pub(super) fn len(&self) -> usize {
        self.builtin.iter().chain(&self.dynamic).flatten().count()
    }

    /// In the order of the keys.
    pub(super) fn into_entries(self) -> impl Iterator<Item = (Item, Box<ItemDefinition>)> {
        let dynamic = (0..).map(Item::Dynamic).zip(self.dynamic);
        Item::ALL
            .into_iter()
            .zip(self.builtin)
            .chain(dynamic)
            .filter_map(|(item, definition)| Some((item, definition?)))
    }

    fn place(item: Item) -> usize {
        Item::ALL
            .iter()
            .position(|&known| known == item)
            .expect("built-in item")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rules and checksums walk the items in the order of their keys, first
    /// the built-in ones. Insert them in another order and leave a gap.
    #[test]
    fn entries_follow_the_order_of_the_keys() {
        let mut table = Definitions::default();
        let keys = [
            Item::Dynamic(3),
            Item::ALL[1],
            Item::Dynamic(0),
            Item::ALL[0],
        ];
        for key in keys {
            assert!(table.get(key).is_none());
            table.insert(key, Box::default());
            assert!(table.get(key).is_some());
        }
        assert!(table.get(Item::Dynamic(1)).is_none());
        assert!(table.get(Item::Dynamic(9)).is_none());
        assert_eq!(table.len(), 4);
        let order: Vec<_> = table.into_entries().map(|(key, _)| key).collect();
        assert_eq!(
            order,
            [
                Item::ALL[0],
                Item::ALL[1],
                Item::Dynamic(0),
                Item::Dynamic(3)
            ]
        );
    }
}
