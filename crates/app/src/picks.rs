//! Which images or sounds are selected in their list.

use crate::widgets::Look;
use ddmap::Id;
use eframe::egui::{Response, Ui};

#[derive(Default)]
pub struct Picks {
    /// The one that is shown or played
    current: Option<Id>,
    /// All that are selected, always with the current one
    all: Vec<Id>,
    /// Where a range starts
    anchor: Option<Id>,
    /// Where the current one was in the whole list
    index: usize,
}

impl Picks {
    pub fn current(&self) -> Option<Id> {
        self.current
    }

    pub fn contains(&self, id: Id) -> bool {
        self.all.contains(&id)
    }

    /// Those of a list that are selected, in its order
    pub fn among(&self, list: &[Id]) -> Vec<Id> {
        list.iter().copied().filter(|i| self.contains(*i)).collect()
    }

    pub fn select(&mut self, id: Id) {
        self.select_all(&[id]);
    }

    /// Keeps the current one if it is among them.
    pub fn select_all(&mut self, ids: &[Id]) {
        self.all = ids.to_vec();
        if !self.current.is_some_and(|c| ids.contains(&c)) {
            self.current = ids.first().copied();
        }
        self.anchor = self.current;
    }

    /// Adds one, or removes it unless it is the last one.
    pub fn toggle(&mut self, id: Id) {
        if !self.contains(id) {
            self.all.push(id);
            self.current = Some(id);
        } else if self.all.len() > 1 {
            self.all.retain(|i| *i != id);
            self.current = self.all.last().copied();
        }
        self.anchor = Some(id);
    }

    /// Selects everything of a list between the anchor and this one.
    pub fn extend_to(&mut self, id: Id, list: &[Id]) {
        let at = |id| list.iter().position(|i| *i == id);
        let Some(end) = at(id) else { return };
        let start = self.anchor.and_then(at).unwrap_or(end);
        self.all = list[start.min(end)..=start.max(end)].to_vec();
        self.anchor = Some(list[start]);
        self.current = Some(id);
    }

    /// The one that is some steps after the current one
    pub fn next(&self, step: i32, list: &[Id]) -> Option<Id> {
        crate::images::step(list, self.current, step)
    }

    /// Forgets what is gone. Something is always selected: the first entry, or what took the
    /// place of a removed one.
    pub fn update(&mut self, whole: &[Id]) {
        self.all.retain(|i| whole.contains(i));
        let position = |id: Option<Id>| whole.iter().position(|i| Some(*i) == id);
        if position(self.current).is_none() {
            let nearest = self.index.min(whole.len().saturating_sub(1));
            let next = self.all.last().or(whole.get(nearest)).copied();
            match next {
                Some(id) if self.contains(id) => self.current = Some(id),
                Some(id) => self.select(id),
                None => *self = Self::default(),
            }
        }
        self.index = position(self.current).unwrap_or(0);
    }

    /// Selects with the mouse like in other programs.
    pub fn click(&mut self, ui: &Ui, response: &Response, id: Id, list: &[Id]) {
        let modifiers = ui.input(|i| i.modifiers);
        if response.clicked() {
            match (modifiers.shift, modifiers.command) {
                (true, _) => self.extend_to(id, list),
                (_, true) => self.toggle(id),
                _ => self.select(id),
            }
        } else if response.secondary_clicked() {
            match self.contains(id) {
                true => self.current = Some(id),
                false => self.select(id),
            }
        }
    }
}

/// How an entry looks, with the colors of DDNet
pub fn look(selected: bool, used: bool, should_be_embedded: bool) -> Look {
    match (selected, used) {
        (true, true) => Look::Selected,
        (false, true) if should_be_embedded => Look::Wrong,
        (false, true) => Look::Normal,
        (true, false) => Look::SelectedUnused,
        (false, false) => Look::Unused,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(ids: &[u64]) -> Vec<Id> {
        ids.iter().map(|i| Id(*i)).collect()
    }

    #[test]
    fn something_is_always_selected() {
        let mut picks = Picks::default();
        picks.update(&[]);
        assert_eq!(picks.current(), None);
        picks.update(&ids(&[5, 3, 8, 1]));
        assert_eq!(picks.current(), Some(Id(5)));
        picks.select(Id(8));
        picks.update(&ids(&[5, 3, 8, 1]));
        // What comes after a removed one
        picks.update(&ids(&[5, 3, 1]));
        assert_eq!(picks.current(), Some(Id(1)));
        picks.update(&ids(&[5, 3]));
        assert_eq!(picks.current(), Some(Id(3)));
        assert_eq!(picks.among(&ids(&[5, 3])), ids(&[3]));
        picks.update(&[]);
        assert_eq!((picks.current(), picks.contains(Id(3))), (None, false));
    }

    #[test]
    fn several_can_be_selected() {
        let list = ids(&[1, 2, 3, 4, 5]);
        let mut picks = Picks::default();
        picks.update(&list);
        picks.toggle(Id(4));
        assert_eq!(picks.among(&list), ids(&[1, 4]));
        assert_eq!(picks.current(), Some(Id(4)));
        picks.toggle(Id(4));
        picks.toggle(Id(1));
        // The last one stays.
        assert_eq!(picks.among(&list), ids(&[1]));
        picks.select(Id(3));
        picks.extend_to(Id(5), &list);
        assert_eq!(picks.among(&list), ids(&[3, 4, 5]));
        picks.extend_to(Id(2), &list);
        assert_eq!(picks.among(&list), ids(&[2, 3]));
        // The others stay selected when one of them is removed.
        picks.select_all(&list);
        assert_eq!(picks.current(), Some(Id(2)));
        picks.update(&ids(&[1, 3, 4]));
        assert_eq!(picks.among(&list), ids(&[1, 3, 4]));
        assert!(picks.current().is_some_and(|c| picks.contains(c)));
    }
}
