use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    All,
    Approval,
    Input,
    History,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Section {
    Overview,
    Server,
    Manager,
    Clients,
    Invite,
    #[cfg(windows)]
    Services,
    Storage,
}
impl Section {
    pub fn root(self) -> bool {
        match self {
            Self::Overview | Self::Clients => true,
            #[cfg(windows)]
            Self::Services => true,
            _ => false,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Setup {
    Methods,
    #[cfg(windows)]
    Local,
    #[cfg(windows)]
    Manual,
    #[cfg(windows)]
    Target,
}
#[derive(Clone, Copy)]
pub(super) struct Controls {
    pub last: Signal<BTreeMap<String, String>>,
    pub source: Signal<Option<Page>>,
    pub folded: Signal<BTreeSet<(String, String)>>,
    pub switcher: Signal<bool>,
    pub scopes: Signal<bool>,
    pub filter: Signal<Filter>,
    pub scope: Signal<String>,
    pub search: Signal<String>,
    pub section: Signal<Section>,
    pub inspecting: Signal<String>,
    pub setup: Signal<Setup>,
    pub server: Signal<String>,
    pub server_draft: Signal<String>,
    pub editing_server: Signal<bool>,
    #[cfg(windows)]
    pub credentials: Signal<Zeroizing<String>>,
    #[cfg(windows)]
    pub manager: Signal<Zeroizing<String>>,
    pub draft_project: Signal<String>,
    pub archived: Signal<bool>,
    pub menu: Signal<bool>,
    pub expanded: Signal<bool>,
}

impl Controls {
    pub fn new() -> Self {
        Self {
            last: signal(BTreeMap::new()),
            source: signal(None),
            folded: signal(BTreeSet::new()),
            switcher: signal(false),
            scopes: signal(false),
            filter: signal(Filter::All),
            scope: signal(String::new()),
            search: signal(String::new()),
            section: signal(Section::Overview),
            inspecting: signal(String::new()),
            setup: signal(Setup::Methods),
            server: signal(String::new()),
            server_draft: signal(String::new()),
            editing_server: signal(false),
            #[cfg(windows)]
            credentials: signal(Zeroizing::new(String::new())),
            #[cfg(windows)]
            manager: signal(Zeroizing::new(String::new())),
            draft_project: signal(String::new()),
            archived: signal(false),
            menu: signal(false),
            expanded: signal(false),
        }
    }
    pub fn clear_secrets(self) {
        self.server.set(String::new());
        self.server_draft.set(String::new());
        self.editing_server.set(false);
        #[cfg(windows)]
        {
            self.credentials.set(Zeroizing::new(String::new()));
            self.manager.set(Zeroizing::new(String::new()));
        }
    }
    pub fn dismiss(self) {
        self.switcher.set(false);
        self.scopes.set(false);
        self.menu.set(false);
        self.expanded.set(false);
    }
    pub fn clear(self) {
        self.dismiss();
        self.clear_secrets();
        self.last.set(BTreeMap::new());
        self.source.set(None);
        self.folded.set(BTreeSet::new());
        self.filter.set(Filter::All);
        self.scope.set(String::new());
        self.search.set(String::new());
        self.section.set(Section::Overview);
        self.inspecting.set(String::new());
        self.setup.set(Setup::Methods);
        self.draft_project.set(String::new());
        self.archived.set(false);
    }
}

impl Ui {
    pub(super) fn home(self) {
        self.nav.source.set(None);
        self.go(Page::Workspace);
    }
    pub(super) fn choose(self, id: &str) {
        self.nav.dismiss();
        self.nav.source.set(None);
        let snapshot = self.status.get_untracked();
        if !snapshot.spaces.iter().any(|s| s.id == id) {
            return;
        }
        if !self.compact.get()
            && let Some(session) = self.nav.last.with_untracked(|last| last.get(id).cloned())
        {
            let destination = Destination::session(id, &session);
            if permitted(&snapshot, &destination) {
                self.navigate(destination, false);
                return;
            }
        }
        self.home();
        if !snapshot.view.as_ref().is_some_and(|v| v.id == id) {
            self.pending.set(None);
            self.send(Event::Choose(id.to_owned()));
        }
    }
    pub(super) fn visit(self, destination: Destination) {
        self.nav.source.set(Some(self.page.get_untracked()));
        self.follow(destination);
    }
    pub(super) fn open_section(self, section: Section, id: &str) {
        self.go(Page::Manage);
        self.access.set(None);
        self.confirmation.set(String::new());
        #[cfg(windows)]
        resources::clear(self);
        self.nav.inspecting.set(id.into());
        self.nav.section.set(section);
    }
    pub(super) fn start_in(self, project: &str) {
        self.go(Page::Compose);
        self.nav.draft_project.set(project.to_owned());
    }
    pub(super) fn exit_setup(self) {
        self.invitation.cancel();
        self.nav.clear_secrets();
        self.nav.setup.set(Setup::Methods);
        self.folder.set(String::new());
        #[cfg(windows)]
        {
            self.lan.set(false);
            if self
                .status
                .with_untracked(|s| s.enrollment.is_some() || s.busy)
            {
                self.send(Event::ClearEnrollment);
            }
        }
    }
    pub(super) fn leave_pair(self) {
        self.invitation.cancel();
        self.scanner.set(0);
        self.code.set(String::new());
        self.nav.clear_secrets();
        self.send(Event::Cancel);
    }

    pub(super) fn close_server_editor(self) {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        dismiss_keyboard();
        self.nav.server_draft.set(String::new());
        self.nav.editing_server.set(false);
        self.alert.set(String::new());
    }

    pub(super) fn back(self) -> bool {
        if self.page.get_untracked() == Page::Pair && self.nav.editing_server.get_untracked() {
            self.close_server_editor();
            return true;
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if keyboard_height().0 > 0.0 {
            dismiss_keyboard();
            return true;
        }
        if self.nav.switcher.get_untracked()
            || self.nav.menu.get_untracked()
            || self.nav.scopes.get_untracked()
        {
            self.nav.dismiss();
            return true;
        }
        let page = self.page.get_untracked();
        if page == Page::Manage {
            if self.access.get_untracked().is_some() {
                self.access.set(None);
                return true;
            }
            #[cfg(windows)]
            if self.resource.with_untracked(|s| s.is_some()) {
                resources::clear(self);
                return true;
            }
            match self.nav.section.get_untracked() {
                Section::Invite => {
                    self.send(Event::ClearInvite);
                    self.nav.section.set(Section::Clients);
                    return true;
                }
                Section::Storage => {
                    self.go(Page::Settings);
                    return true;
                }
                Section::Overview => {}
                _ => {
                    self.nav.section.set(Section::Overview);
                    self.nav.inspecting.set(String::new());
                    self.confirmation.set(String::new());
                    return true;
                }
            }
        }
        if page == Page::Setup {
            #[cfg(windows)]
            if self.nav.setup.get_untracked() == Setup::Target
                && !self.status.with_untracked(|s| s.enrollment.is_some())
            {
                self.invitation.cancel();
                self.nav.manager.set(Zeroizing::new(String::new()));
                self.nav.setup.set(Setup::Manual);
                self.alert.set(String::new());
                return true;
            }
            #[cfg(windows)]
            if self.nav.setup.get_untracked() != Setup::Methods
                || self.status.with_untracked(|s| s.enrollment.is_some())
            {
                self.exit_setup();
                return true;
            }
            if self.status.with_untracked(|s| s.view.is_none()) {
                return false;
            }
        }
        if page == Page::Pair {
            self.go(Page::Setup);
            return true;
        }
        if matches!(page, Page::Plans | Page::Receipts) {
            self.page.set(Page::Workspace);
            self.confirmation.set(String::new());
            return true;
        }
        if matches!(page, Page::Workspace | Page::Project | Page::Manage)
            && let Some(from) = self.nav.source.get_untracked()
        {
            self.nav.source.set(None);
            self.go(from);
            return true;
        }
        if page != Page::Workspace {
            self.home();
            return true;
        }
        if !self.selected.get_untracked().is_empty() {
            self.selected.set(String::new());
            self.split.set(None);
            self.message.set(String::new());
            self.anchor.set(None);
            return true;
        }
        false
    }
}
