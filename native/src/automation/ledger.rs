//! One queued change at a time. Queries and cancellation stay available while
//! the UI is busy. Only changes have receipts, kept in memory for this run.
use super::*;
use std::collections::VecDeque;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Panel {
    pub token: u32,
    pub route: String,
    pub current: String,
    pub profiles: Vec<String>,
    pub busy: bool,
}

pub(super) struct Pending {
    pub id: String,
    pub client: std::sync::Weak<Client>,
    pub action: Action,
    pub revision: u64,
    pub dispatched: bool,
}

pub(super) struct Ledger {
    pub panel: Panel,
    pub revision: u64,
    pub visible: bool,
    pub generation: u32,
    pub selected: Option<Identity>,
    pub pending: Option<Pending>,
    pub receipts: VecDeque<Value>,
}

impl Ledger {
    pub fn new(panel: Panel) -> Self {
        Self {
            panel,
            revision: now(),
            visible: false,
            generation: 0,
            selected: None,
            pending: None,
            receipts: VecDeque::new(),
        }
    }

    pub fn observe(&mut self, visible: bool, generation: u32) {
        if self.visible != visible || self.generation != generation {
            self.visible = visible;
            self.generation = generation;
            self.revision += 1;
        }
    }

    pub fn report(&mut self, panel: Panel) {
        if panel != self.panel && panel.token == self.generation && self.visible {
            self.panel = panel;
            self.revision += 1;
        }
    }

    pub fn busy(&self) -> bool {
        focus::closing()
            || (self.visible && (self.panel.token != self.generation || self.panel.busy))
    }

    pub fn select(&mut self, selected: Option<Identity>) {
        if self.selected != selected {
            self.selected = selected;
            self.revision += 1;
        }
    }

    pub fn validate(&self, action: &Action, revision: Option<u64>) -> Result<(), &'static str> {
        if revision.is_some_and(|r| r != self.revision) {
            return Err("Session changed. Refresh status.");
        }
        if let Action::SelectProfile { name } = action {
            if !self.panel.profiles.contains(name) {
                return Err("Profile is no longer available.");
            }
        }
        if self.busy() {
            return Err("Finish the current interaction first.");
        }
        Ok(())
    }

    pub fn request(&self, id: &str) -> Option<&Pending> {
        self.pending.as_ref().filter(|p| p.id == id)
    }

    // Check again at the dispatch boundary, after native or WebView queues.
    pub fn claim(&mut self, id: &str) -> bool {
        let Some(job) = self.request(id).filter(|job| !job.dispatched) else {
            return false;
        };
        if let Err(reason) = self.validate(&job.action, Some(job.revision)) {
            self.finish(id, "Rejected", reason);
            return false;
        }
        if !job.client.upgrade().is_some_and(|c| c.present()) {
            self.finish(id, "Cancelled", "Request expired or client disconnected.");
            return false;
        }
        self.pending.as_mut().unwrap().dispatched = true;
        true
    }

    pub fn cancel(&mut self, id: &str) -> Value {
        match self.request(id) {
            Some(job) if !job.dispatched => {
                self.finish(id, "Cancelled", "Cancelled before dispatch.")
            }
            Some(_) => reply("Rejected", "The action was already dispatched."),
            None => reply("Rejected", "No matching pending action."),
        }
    }

    pub fn finish(&mut self, id: &str, outcome: &str, reason: &str) -> Value {
        let Some(job) = self.request(id) else {
            return self.result(id);
        };
        let mut result = reply(outcome, reason);
        result["Dispatched"] = job.dispatched.into();
        result["RequestId"] = id.into();
        result["Revision"] = self.revision.into();
        self.pending = None;
        self.receipts.push_front(result.clone());
        self.receipts.truncate(16);
        result
    }

    pub fn result(&self, id: &str) -> Value {
        if let Some(job) = self.request(id) {
            return json!({"Outcome":"Pending","RequestId":id,"Terminal":false,"Dispatched":job.dispatched});
        }
        self.receipts
            .iter()
            .find(|v| v["RequestId"] == id)
            .cloned()
            .unwrap_or_else(|| reply("Unavailable", "No recent receipt with this ID."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_panel_callbacks_cannot_change_new_or_hidden_sessions() {
        let mut state = Ledger::new(Panel::default());
        let original = state.revision;
        let mut panel = Panel {
            token: 2,
            current: "TV".into(),
            profiles: vec!["TV".into()],
            ..Panel::default()
        };
        state.observe(true, 2);
        assert!(state.busy());
        state.report(panel.clone());
        assert!(!state.busy());
        assert!(state.validate(&Action::Hide, Some(original)).is_err());
        let revision = state.revision;
        state.report(panel.clone());
        assert_eq!(revision, state.revision);
        panel.token = 1;
        panel.current = "Other".into();
        state.report(panel.clone());
        state.observe(false, 3);
        panel.token = 3;
        state.report(panel);
        assert_eq!(state.panel.current, "TV");
        assert!(state
            .validate(
                &Action::SelectProfile {
                    name: "Other".into()
                },
                None
            )
            .is_err());
    }

    fn queue(book: &mut Ledger, id: &str, dispatched: bool) {
        book.pending = Some(Pending {
            id: id.into(),
            client: std::sync::Weak::new(),
            action: Action::Hide,
            revision: book.revision,
            dispatched,
        });
    }

    #[test]
    fn cancellation_rejects_late_dispatch_and_does_not_cancel_a_new_job() {
        let mut book = Ledger::new(Panel::default());
        queue(&mut book, "old", false);
        assert_eq!(book.result("old")["Terminal"], false);
        assert_eq!(book.cancel("old")["Outcome"], "Cancelled");
        queue(&mut book, "new", true);
        assert!(!book.claim("old"));
        assert_eq!(book.cancel("new")["Outcome"], "Rejected");
        assert_eq!(book.result("old")["Dispatched"], false);
        assert_eq!(book.finish("new", "Completed", "")["Dispatched"], true);
    }

    #[test]
    fn expired_or_stale_requests_never_reach_the_window_and_history_is_bounded() {
        let mut book = Ledger::new(Panel::default());
        queue(&mut book, "stale", false);
        book.observe(true, 2);
        assert!(!book.claim("stale"));
        assert_eq!(book.result("stale")["Outcome"], "Rejected");
        book.observe(false, 3);
        for index in 0..17 {
            let id = index.to_string();
            queue(&mut book, &id, false);
            assert!(!book.claim(&id));
            assert_eq!(book.result(&id)["Outcome"], "Cancelled");
        }
        assert_eq!(book.receipts.len(), 16);
        assert_eq!(book.result("0")["Outcome"], "Unavailable");
    }
}
