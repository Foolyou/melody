use crate::{sdk::Notebook, transport::now};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Focus {
    Session(String),
    Project(String),
    Manage,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Destination {
    pub space: String,
    pub focus: Focus,
}
impl Destination {
    pub fn session(space: &str, session: &str) -> Self {
        Self {
            space: space.to_string(),
            focus: Focus::Session(session.into()),
        }
    }
    pub fn session_id(&self) -> Option<&str> {
        match &self.focus {
            Focus::Session(key) => Some(key),
            _ => None,
        }
    }
    fn visible(&self, book: &Notebook, actor: &str, at: u64) -> bool {
        let Some(cache) = book.spaces.get(&self.space) else {
            return false;
        };
        let v = &cache.view;
        let Ok(access) = v.grant(actor, at) else {
            return false;
        };
        match &self.focus {
            Focus::Session(id) => v.sessions.get(id).is_some_and(|s| access.allows(s)),
            Focus::Project(id) => v.projects.contains_key(id) && access.may_project(id),
            Focus::Manage => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pane {
    pub slot: u8,
    pub sidebar: u16,
    pub collapsed: bool,
    pub timeline: bool,
    pub tabs: Vec<Destination>,
    pub active: Option<Destination>,
    pub split: Option<Destination>,
    pub positions: Vec<(Destination, usize)>,
}
impl Pane {
    pub fn new(slot: u8) -> Self {
        Self {
            slot,
            sidebar: 286,
            collapsed: false,
            timeline: false,
            tabs: vec![],
            active: None,
            split: None,
            positions: vec![],
        }
    }
    pub fn tidy(&mut self, mut authorized: impl FnMut(&Destination) -> bool) {
        self.sidebar = self.sidebar.clamp(214, 480);
        let mut tabs = BTreeSet::new();
        self.tabs
            .retain(|item| authorized(item) && tabs.insert(item.clone()));
        if !self.active.as_ref().is_some_and(|dest| tabs.contains(dest)) {
            self.active = None;
        }
        self.split = self.split.take().filter(|item| {
            item.session_id().is_some()
                && authorized(item)
                && self
                    .active
                    .as_ref()
                    .is_some_and(|active| active.session_id().is_some() && active != item)
        });
        self.positions.retain(|(item, _)| {
            item.session_id().is_some()
                && (tabs.contains(item) || self.split.as_ref() == Some(item))
        });
    }
}
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub windows: Vec<Pane>,
    pub exit_on_close: bool,
}
impl Layout {
    pub const LIMIT: u8 = 12;
    pub(crate) fn prune(&mut self, book: &Notebook, actor: &str) {
        let at = now();
        let mut slots = BTreeSet::new();
        self.windows.retain_mut(|window| {
            if window.slot >= Self::LIMIT || !slots.insert(window.slot) {
                return false;
            }
            window.tidy(|item| item.visible(book, actor, at));
            window.slot == 0 || !window.tabs.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_restore_drops_inaccessible_tabs_splits_and_positions() {
        let alpha = Destination::session("work", "one");
        let beta = Destination::session("work", "two");
        let home = Destination::session("personal", "one");
        let mut pane = Pane::new(1);
        pane.tabs = vec![alpha.clone(), home.clone(), alpha.clone(), beta.clone()];
        pane.active = Some(alpha.clone());
        pane.split = Some(home.clone());
        pane.positions = vec![(alpha.clone(), 14), (home.clone(), 22)];
        pane.tidy(|_| true);
        assert_eq!(pane.split, Some(home.clone()));
        assert_eq!(pane.tabs.len(), 3);
        pane.tidy(|item| item.space == "work");
        assert_eq!(pane.split, None);
        assert!(!pane.tabs.contains(&home));
        pane.split = Some(beta.clone());
        pane.tidy(|item| item.space == "work");
        assert_eq!(pane.split, Some(beta.clone()));
        assert_eq!(pane.positions, vec![(alpha.clone(), 14)]);
        pane.tidy(|item| item != &alpha);
        assert_eq!(pane.tabs, vec![beta]);
        assert_eq!(pane.active, None);
        assert!(pane.positions.is_empty() && pane.split.is_none());
    }
}
