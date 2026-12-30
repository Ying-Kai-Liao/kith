//! Who owns which tab. Routing asks this table; nothing here talks to Chrome.
//!
//! A tab's id is stable for its life: a navigation that moves the page to a new target keeps it, and so does a change
//! of owner. Every frame of a tab is remembered, because a popup, a download or a child target names a frame, not a tab.

use crate::message::TargetInfo;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct ClientId(pub u64);

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct TabId(pub u64);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Owner {
    Client(ClientId),
    Person,
}

#[derive(Clone, Debug)]
pub struct Tab {
    pub id: TabId,
    pub target: String,
    /// The host of the page's address, empty for one without (`about:blank`, `data:`).
    pub site: String,
    pub context: Option<String>,
    pub owner: Owner,
    /// Of the client that opened it; kept when the tab passes to someone else.
    pub agent: String,
    pub run: String,
}

/// The one question "a client left" and "Chrome is idle" both ask before a tab is closed. A client's tab always may
/// (a later rule, such as a question waiting on the tab, belongs here); a person's never.
pub fn may_close(tab: &Tab) -> bool {
    match tab.owner {
        Owner::Client(_) => true,
        Owner::Person => false,
    }
}

#[derive(Default)]
pub(crate) struct TabTable {
    next: u64,
    tabs: BTreeMap<TabId, Tab>,
    frames: HashMap<String, TabId>,
    contexts: HashMap<String, ClientId>,
    /// Outlives the client: a popup can arrive after it left, and is still its own to close.
    identities: HashMap<ClientId, (String, String)>,
}

impl TabTable {
    pub fn client(&mut self, id: ClientId, agent: String, run: String) {
        self.identities.insert(id, (agent, run));
    }

    pub fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.values()
    }

    /// The tab a frame or target id belongs to.
    pub fn tab_of(&self, frame: &str) -> Option<&Tab> {
        self.tabs.get(self.frames.get(frame)?)
    }

    /// Whether `client` may name this target or frame. Default no.
    pub fn owns(&self, client: ClientId, frame: &str) -> bool {
        self.tab_of(frame)
            .is_some_and(|t| t.owner == Owner::Client(client))
    }

    /// Whose a target is: its own tab, its opener's, its parent frame's, or its browser context's. `None` is nobody
    /// we know of, which no client may see.
    pub fn owner_of(&self, info: &TargetInfo) -> Option<Owner> {
        let links = [
            Some(&info.target_id),
            info.opener_id.as_ref(),
            info.opener_frame_id.as_ref(),
        ];
        links
            .into_iter()
            .chain([info.parent_frame_id.as_ref()])
            .flatten()
            .find_map(|frame| self.tab_of(frame))
            .map(|t| t.owner)
            .or_else(|| {
                self.context_owner(info.browser_context_id.as_deref()?)
                    .map(Owner::Client)
            })
    }

    /// Records a page as `owner`'s, or brings an already known one up to date. Returns true for a new tab.
    pub fn adopt(&mut self, info: &TargetInfo, owner: Owner) -> bool {
        let site = site_of(&info.url);
        // A page whose id is already a frame of a tab is that tab after its page moved to a new target.
        if let Some(tab) = self
            .frames
            .get(&info.target_id)
            .and_then(|id| self.tabs.get_mut(id))
        {
            tab.target.clone_from(&info.target_id);
            if !info.url.is_empty() {
                tab.site = site;
            }
            if info.browser_context_id.is_some() {
                tab.context.clone_from(&info.browser_context_id);
            }
            return false;
        }
        let (agent, run) = match owner {
            Owner::Client(c) => self.identities.get(&c).cloned().unwrap_or_default(),
            Owner::Person => info
                .opener_id
                .as_deref()
                .and_then(|o| self.tab_of(o))
                .map(|t| (t.agent.clone(), t.run.clone()))
                .unwrap_or_default(),
        };
        self.next += 1;
        let id = TabId(self.next);
        let tab = Tab {
            id,
            target: info.target_id.clone(),
            site,
            context: info.browser_context_id.clone(),
            owner,
            agent,
            run,
        };
        self.tabs.insert(id, tab);
        self.frames.insert(info.target_id.clone(), id);
        true
    }

    pub fn add_frame(&mut self, tab: TabId, frame: &str) {
        // First writer wins: a frame never moves from one tab to another.
        if self.tabs.contains_key(&tab) {
            self.frames.entry(frame.to_owned()).or_insert(tab);
        }
    }

    pub fn set_owner(&mut self, id: TabId, owner: Owner) -> bool {
        self.tabs.get_mut(&id).map(|t| t.owner = owner).is_some()
    }

    /// A target is gone. Only the tab's current target ends the tab: the one it moved away from does not.
    pub fn destroyed(&mut self, target: &str) {
        let Some(id) = self.frames.get(target).copied() else {
            return;
        };
        if self.tabs.get(&id).is_some_and(|t| t.target == target) {
            self.tabs.remove(&id);
            self.frames.retain(|_, t| *t != id);
        }
    }

    pub fn add_context(&mut self, context: String, client: ClientId) {
        self.contexts.insert(context, client);
    }

    pub fn context_owner(&self, context: &str) -> Option<ClientId> {
        self.contexts.get(context).copied()
    }

    /// Forgets and returns the client's contexts that can be disposed: disposing closes every page in one, so a
    /// context holding a tab that may not close stays.
    pub fn take_contexts(&mut self, client: ClientId) -> Vec<String> {
        let mine: Vec<String> = self
            .contexts
            .iter()
            .filter(|&(context, &owner)| owner == client && self.context_may_close(context))
            .map(|(context, _)| context.clone())
            .collect();
        for context in &mine {
            self.contexts.remove(context);
        }
        mine
    }

    pub fn context_may_close(&self, context: &str) -> bool {
        self.tabs
            .values()
            .filter(|t| t.context.as_deref() == Some(context))
            .all(may_close)
    }

    pub fn remove_context(&mut self, context: &str) {
        self.contexts.remove(context);
    }
}

/// The host part of an address.
fn site_of(url: &str) -> String {
    let Some((_, rest)) = url.split_once("://") else {
        return String::new();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    host.to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(id: &str, url: &str) -> TargetInfo {
        TargetInfo {
            target_id: id.into(),
            kind: "page".into(),
            url: url.into(),
            ..TargetInfo::default()
        }
    }

    #[test]
    fn a_clients_tab_may_close_and_a_persons_never() {
        let mut t = TabTable::default();
        t.client(ClientId(1), "agent".into(), "run-1".into());
        t.adopt(
            &page("A", "https://user@Example.test:8443/x?y"),
            Owner::Client(ClientId(1)),
        );
        let tab = t.tab_of("A").unwrap().clone();
        assert_eq!(
            (tab.site.as_str(), tab.agent.as_str(), tab.run.as_str()),
            ("example.test", "agent", "run-1")
        );
        assert!(may_close(&tab));
        assert!(t.set_owner(tab.id, Owner::Person));
        assert!(!may_close(t.tab_of("A").unwrap()));
        assert!(!t.owns(ClientId(1), "A"));
    }

    #[test]
    fn popups_frames_and_contexts_lead_back_to_the_owner() {
        let mut t = TabTable::default();
        let me = Owner::Client(ClientId(1));
        t.adopt(&page("A", "about:blank"), me);
        let id = t.tab_of("A").unwrap().id;
        t.add_frame(id, "frame");
        for info in [
            TargetInfo {
                opener_id: Some("A".into()),
                ..page("B", "")
            },
            TargetInfo {
                opener_frame_id: Some("frame".into()),
                ..page("C", "")
            },
            TargetInfo {
                parent_frame_id: Some("frame".into()),
                ..page("D", "")
            },
        ] {
            assert_eq!(t.owner_of(&info), Some(me));
        }
        assert_eq!(t.owner_of(&page("E", "")), None);
        t.add_context("ctx".into(), ClientId(2));
        let inside = TargetInfo {
            browser_context_id: Some("ctx".into()),
            ..page("F", "")
        };
        assert_eq!(t.owner_of(&inside), Some(Owner::Client(ClientId(2))));
    }

    #[test]
    fn a_page_that_moves_to_a_new_target_keeps_its_tab() {
        let mut t = TabTable::default();
        t.adopt(&page("A", "http://one.test/"), Owner::Client(ClientId(1)));
        let id = t.tab_of("A").unwrap().id;
        t.add_frame(id, "B");
        assert!(!t.adopt(&page("B", "http://two.test/"), Owner::Client(ClientId(1))));
        t.destroyed("A");
        let tab = t.tab_of("B").unwrap();
        assert_eq!(
            (tab.id, tab.target.as_str(), tab.site.as_str()),
            (id, "B", "two.test")
        );
        t.destroyed("B");
        assert!(t.tab_of("B").is_none() && t.tab_of("A").is_none());
    }

    #[test]
    fn a_context_holding_a_persons_tab_is_not_disposed() {
        let mut t = TabTable::default();
        t.add_context("ctx".into(), ClientId(1));
        let info = TargetInfo {
            browser_context_id: Some("ctx".into()),
            ..page("A", "")
        };
        t.adopt(&info, Owner::Client(ClientId(1)));
        t.set_owner(t.tab_of("A").unwrap().id, Owner::Person);
        assert!(t.take_contexts(ClientId(1)).is_empty());
    }
}
