//! Shared, local-only automation contract. Only the native host can apply actions.
mod peer;
mod wire;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};
pub use wire::{call, serve, Client};

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Command {
    Status,
    Actions,
    Targets,
    Trace,
    Result {
        request_id: String,
    },
    Cancel {
        request_id: String,
    },
    Execute {
        action: Action,
        revision: Option<u64>,
        dry_run: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Action {
    ListUpdates { channel: UpdateChannel },
    ControllerGet,
    Show,
    Hide,
    SelectProfile { name: String },
    SelectWindow { target: String },
    ClearWindow,
    AudioGet,
    MediaGet,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    Stable,
    Testing,
}

impl UpdateChannel {
    pub fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Testing => "testing",
        }
    }
}

impl Action {
    pub fn parse(id: &str, target: Option<String>) -> Option<Self> {
        match (id, target) {
            ("overlay-show", None) => Some(Self::Show),
            ("overlay-hide", None) => Some(Self::Hide),
            ("controller-get", None) => Some(Self::ControllerGet),
            ("audio-get", None) => Some(Self::AudioGet),
            ("media-get", None) => Some(Self::MediaGet),
            ("updates-stable", None) => Some(Self::ListUpdates {
                channel: UpdateChannel::Stable,
            }),
            ("updates-testing", None) => Some(Self::ListUpdates {
                channel: UpdateChannel::Testing,
            }),
            ("session-clear", None) => Some(Self::ClearWindow),
            ("session-select", Some(target)) if !target.is_empty() => {
                Some(Self::SelectWindow { target })
            }
            (id, None) => {
                let name = id.strip_prefix("profile:")?;
                (!name.is_empty()).then(|| Self::SelectProfile {
                    name: name.to_string(),
                })
            }
            _ => None,
        }
    }
}

/// Discovery and execution use the same identifiers on both transports.
pub fn catalog(profiles: &[String]) -> Vec<Value> {
    let mut actions = Vec::new();
    let mut add = |id: &str, target: bool, read: bool| {
        actions.push(json!({"Id":id,"Scope":"Session","TargetRequired":target,"ReadOnly":read}));
    };
    for id in ["overlay-show", "overlay-hide", "session-clear"] {
        add(id, false, false);
    }
    add("session-select", true, false);
    for id in [
        "audio-get",
        "media-get",
        "controller-get",
        "updates-stable",
        "updates-testing",
    ] {
        add(id, false, true);
    }
    for name in profiles {
        add(&format!("profile:{name}"), false, false);
    }
    actions
}

#[test]
fn discovery_only_advertises_executable_actions() {
    let actions = catalog(&["Living room".into(), "Desktop".into()]);
    assert_eq!(actions.len(), 11);
    for action in actions {
        let id = action["Id"].as_str().unwrap();
        let target = action["TargetRequired"]
            .as_bool()
            .unwrap()
            .then(|| "id".to_owned());
        assert!(Action::parse(id, target).is_some(), "{id}");
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn reply(outcome: &str, reason: &str) -> Value {
    json!({"Outcome":outcome, "Reason":reason, "Terminal":true, "Dispatched":false})
}

pub fn succeeded(receipt: &Value) -> bool {
    matches!(
        receipt["Outcome"].as_str(),
        Some("Completed" | "Snapshot" | "DryRun")
    )
}

#[test]
fn actions_have_no_implicit_window_or_command_fallback() {
    assert!(Action::parse("session-select", None).is_none());
    assert!(Action::parse("overlay-show", Some("extra".into())).is_none());
    assert!(Action::parse("profile:", None).is_none());
    assert!(Action::parse("launch", None).is_none());
    for invalid in [
        r#"{"execute":{"action":"show"}}"#,
        r#"{"execute":{"action":{"show":{"path":"x"}},"dry_run":false}}"#,
        r#"{"execute":{"action":"show","path":"x","dry_run":false}}"#,
    ] {
        assert!(
            serde_json::from_str::<Command>(invalid).is_err(),
            "{invalid}"
        );
    }
    let command = Command::Execute {
        action: Action::Show,
        revision: None,
        dry_run: true,
    };
    assert_eq!(
        serde_json::from_slice::<Command>(&serde_json::to_vec(&command).unwrap()).unwrap(),
        command
    );
}
