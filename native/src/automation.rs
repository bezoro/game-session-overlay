//! Opt-in automation for a standard, local Windows logon. The WebView owns
//! profiles. Native code owns visibility, session identity and the request queue.
mod ledger;
use super::{budget, desktop, flag, focus, handle, log, open, Destination};
use game_session_overlay::{
    media, outputs,
    targets::{self, Identity, Target},
};
use gso_control::{now, reply, Action, Client, Command};
pub(crate) use ledger::Panel;
use ledger::{Ledger, Pending};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    sync::{atomic::Ordering, Arc, Mutex, MutexGuard, OnceLock},
    time::Duration,
};
use tauri::{Manager, WebviewWindow};
use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;

struct Host {
    window: WebviewWindow,
    hwnd: usize,
    demo: bool,
    state: Mutex<Ledger>,
}
static HOST: OnceLock<Host> = OnceLock::new();

pub fn enabled() -> bool {
    HOST.get().is_some()
}

pub fn start(window: &WebviewWindow, panel: Panel) {
    if !flag("--automation") || flag("--handoff") || targets::own_elevation() != Some(false) {
        return;
    }
    if HOST
        .set(Host {
            window: window.clone(),
            hwnd: handle(window) as usize,
            demo: flag("--demo"),
            state: Mutex::new(Ledger::new(panel)),
        })
        .is_ok()
    {
        tauri::async_runtime::spawn(async {
            if gso_control::serve(request).await.is_err() {
                log("Automation unavailable");
            }
        });
    }
}

impl Host {
    fn book(&self) -> MutexGuard<'_, Ledger> {
        let mut book = self.state.lock().unwrap();
        let visible = unsafe { IsWindowVisible(self.hwnd as _) != 0 };
        book.observe(visible, desktop::GENERATION.load(Ordering::Acquire));
        book
    }

    fn status(&self) -> Value {
        let book = self.book();
        let route = if !book.visible {
            "Hidden"
        } else if book.panel.token != book.generation {
            "Opening"
        } else {
            &book.panel.route
        };
        snapshot(json!({
            "Pid":std::process::id(),"Version":self.window.app_handle().package_info().version.to_string(),
            "Demo":self.demo, "Visible":book.visible, "Route":route, "Revision":book.revision,
            "Diagnostics":super::diagnostics::health(),
            "Profile":book.panel.current,"Profiles":book.panel.profiles,
            "SessionTargetId":book.selected.map(Identity::key),
            "Busy":book.busy() || book.pending.is_some(),
            "PendingRequestId":book.pending.as_ref().map(|p|&p.id),
        }))
    }
}

fn snapshot(data: Value) -> Value {
    let mut result = reply("Snapshot", "");
    result["Snapshot"] = data;
    result
}

/// A session pin changes the card and its shortcuts, never the return window
/// or Guide display. A replaced window cannot inherit the pin.
pub fn card(windows: &[Target], previous: Option<Identity>) -> Option<&Target> {
    if let Some(host) = HOST.get() {
        let selected = host.book().selected;
        if let Some(id) = selected {
            if let Some(window) = windows.iter().find(|t| t.identity == id) {
                return Some(window);
            }
            if !id.current() {
                let mut book = host.book();
                if book.selected == selected {
                    book.select(None);
                }
            }
        }
    }
    targets::card_target(windows, previous)
}

fn available(demo: bool) -> Result<Vec<Target>, String> {
    if demo {
        Ok(Vec::new())
    } else {
        targets::discover()
    }
}

async fn request(command: Command, client: Arc<Client>) -> Value {
    let host = HOST.get().unwrap();
    match command {
        Command::Status => {
            let selected = host.book().selected;
            if let Some(id) = selected {
                if matches!(
                    tauri::async_runtime::spawn_blocking(move || id.current()).await,
                    Ok(false)
                ) {
                    let mut book = host.book();
                    if book.selected == selected {
                        book.select(None);
                    }
                }
            }
            host.status()
        }
        Command::Trace => snapshot(json!({"Receipts":host.book().receipts})),
        Command::Result { request_id } => host.book().result(&request_id),
        Command::Cancel { request_id } => {
            let result = host.book().cancel(&request_id);
            if result["Outcome"] == "Cancelled" {
                snapshot(json!({"Receipt":result}))
            } else {
                result
            }
        }
        Command::Actions => {
            let book = host.book();
            snapshot(
                json!({"Revision":book.revision,"Actions":gso_control::catalog(&book.panel.profiles)}),
            )
        }
        Command::Targets => {
            read_worker(move || {
                let Ok(windows) = available(host.demo) else {
                    return reply("Unavailable", "Window discovery failed.");
                };
                let targets: Vec<_> = windows
                    .iter()
                    .map(|w| json!({"Id":w.id,"Process":w.process,"Pid":w.pid}))
                    .collect();
                snapshot(json!({"Revision":host.book().revision,"Targets":targets}))
            })
            .await
        }
        Command::Execute {
            action,
            revision,
            dry_run,
        } => {
            if matches!(
                action,
                Action::AudioGet
                    | Action::MediaGet
                    | Action::ControllerGet
                    | Action::ListUpdates { .. }
            ) {
                if revision.is_some_and(|r| host.book().revision != r) {
                    return reply("Rejected", "Session changed. Refresh status.");
                }
                if dry_run {
                    return reply("DryRun", "");
                }
                return read_worker(move || read_session(host, action, client)).await;
            }
            change(host, client, action, revision, dry_run).await
        }
    }
}

async fn read_worker(read: impl FnOnce() -> Value + Send + 'static) -> Value {
    // A timed-out COM call can continue running. Bound the workers themselves,
    // not just connections waiting for replies.
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
    let Ok(permit) = SLOTS.try_acquire() else {
        return reply("Unavailable", "Windows providers are busy.");
    };
    match tokio::time::timeout(
        Duration::from_secs(4),
        tauri::async_runtime::spawn_blocking(move || {
            let _permit = permit;
            read()
        }),
    )
    .await
    {
        Ok(Ok(value)) => value,
        _ => reply("Unavailable", "Windows did not respond in time."),
    }
}

fn read_session(host: &Host, action: Action, client: Arc<Client>) -> Value {
    if host.demo {
        return reply("Unavailable", "Live providers are disabled in demo mode.");
    }
    if !client.present() {
        return reply("Cancelled", "Session ended.");
    }
    match action {
        Action::ListUpdates { channel } => match super::updates::releases(
            channel,
            &host.window.app_handle().package_info().version,
        ) {
            Ok(rows) => snapshot(json!({"Channel":channel,"Releases":rows})),
            Err(message) => reply("Unavailable", &message),
        },
        Action::ControllerGet => snapshot(json!({"Controller":super::battery::current()})),
        Action::AudioGet => match outputs::snapshot().ok().and_then(|o| o.master) {
            Some(master) => snapshot(json!({"Percent":master.percent, "Muted":master.muted})),
            None => reply("Unavailable", "No default output available."),
        },
        Action::MediaGet => match media::session(None, None, || client.present()) {
            Ok(data) => snapshot(json!({"Media":data})),
            Err(_) => reply("Unavailable", "No current media session available."),
        },
        _ => unreachable!(),
    }
}

// Removing a job invalidates every copy of its ID still queued on a worker,
// the window thread or in JavaScript. Also clean up if the transport times out.
struct Guard {
    host: &'static Host,
    id: String,
    restore_budget: bool,
}
impl Drop for Guard {
    fn drop(&mut self) {
        let host = self.host;
        {
            let mut book = host.book();
            if let Some(job) = book.request(&self.id) {
                if job.dispatched {
                    book.finish(&self.id, "Unknown", "The effect could not be confirmed.");
                } else {
                    book.finish(&self.id, "Cancelled", "Request ended before dispatch.");
                }
            }
        }
        if self.restore_budget {
            let _ = host.window.run_on_main_thread(move || {
                let idle = {
                    let book = host.book();
                    !book.visible && book.pending.is_none()
                };
                if idle {
                    budget(&host.window, true);
                }
            });
        }
    }
}

async fn change(
    host: &'static Host,
    client: Arc<Client>,
    action: Action,
    revision: Option<u64>,
    dry_run: bool,
) -> Value {
    let id = client.id.clone();
    let generation;
    let mut guard = None;
    {
        let mut book = host.book();
        if let Err(reason) = book.validate(&action, revision) {
            return reply("Rejected", reason);
        }
        if book.pending.is_some() {
            return reply("Rejected", "Another change is in progress.");
        }
        if !client.present() {
            return reply("Cancelled", "Request expired.");
        }
        generation = book.generation;
        if !dry_run {
            guard = Some(Guard {
                host,
                id: id.clone(),
                restore_budget: !book.visible && matches!(action, Action::SelectProfile { .. }),
            });
            book.pending = Some(Pending {
                id: id.clone(),
                client: Arc::downgrade(&client),
                action: action.clone(),
                revision: book.revision,
                dispatched: false,
            });
        }
    }

    if let Action::SelectWindow { target } = action {
        let requested = target;
        let find = tauri::async_runtime::spawn_blocking(move || {
            let identity = available(host.demo)
                .ok()?
                .into_iter()
                .find(|w| w.id == requested)?
                .identity;
            identity.current().then_some(identity)
        });
        let found = tokio::time::timeout(Duration::from_secs(4), find).await;
        let mut book = host.book();
        let Ok(Ok(Some(identity))) = found else {
            let reason = "Target is missing or changed. Refresh targets.";
            return if dry_run {
                reply("Rejected", reason)
            } else {
                book.finish(&id, "Rejected", reason)
            };
        };
        if dry_run {
            return reply("DryRun", "");
        }
        if !book.claim(&id) {
            return book.result(&id);
        }
        book.select(Some(identity));
        return book.finish(&id, "Completed", "");
    }
    if dry_run {
        return reply("DryRun", "");
    }
    let _guard = guard.unwrap();
    if action == Action::ClearWindow {
        let mut book = host.book();
        if !book.claim(&id) {
            return book.result(&id);
        }
        book.select(None);
        return book.finish(&id, "Completed", "");
    }

    let ticket = id.clone();
    if host
        .window
        .run_on_main_thread(move || dispatch(host, &ticket))
        .is_err()
    {
        return host
            .book()
            .finish(&id, "Rejected", "Window is shutting down.");
    }
    // Only a rendered opening or an observed Windows hide completes a request.
    // A profile needs a separate storage acknowledgement from the WebView.
    loop {
        {
            let mut book = host.book();
            let Some(job) = book.request(&id) else {
                return book.result(&id);
            };
            if job.dispatched {
                let expected = generation.wrapping_add(1);
                let confirmed = match action {
                    Action::Show => {
                        book.visible
                            && book.panel.token == expected
                            && book.generation == expected
                            && super::OPEN.lock().unwrap().is_none()
                            && !focus::closing()
                    }
                    Action::Hide => !book.visible && book.generation == expected,
                    _ => false,
                };
                if confirmed {
                    return book.finish(&id, "Completed", "");
                }
                if !client.present() || client.expires <= now() + 150 {
                    return book.finish(
                        &id,
                        "Unknown",
                        "Dispatched but the effect could not be confirmed.",
                    );
                }
            } else if !client.present() || client.expires <= now() + 150 {
                return book.finish(&id, "Cancelled", "Request expired before dispatch.");
            }
        }
        tokio::time::sleep(Duration::from_millis(16)).await;
    }
}

fn dispatch(host: &'static Host, id: &str) {
    let mut book = host.book();
    let Some(job) = book.request(id) else { return };
    match &job.action {
        Action::Show if book.visible => {
            book.finish(id, "Completed", "Already visible.");
        }
        Action::Hide if !book.visible => {
            book.finish(id, "Completed", "Already hidden.");
        }
        Action::Show => {
            if book.claim(id) {
                drop(book);
                open(&host.window, Destination::Foreground, "automation", None);
            }
        }
        Action::Hide | Action::SelectProfile { .. } => {
            let resume = !book.visible;
            drop(book);
            if resume {
                budget(&host.window, false);
            }
            // Only the server-generated hexadecimal nonce enters the script.
            if host
                .window
                .eval(format!("window.nativeAutomation?.('{id}')"))
                .is_err()
            {
                host.book().finish(id, "Rejected", "WebView unavailable.");
            }
        }
        _ => unreachable!(),
    }
}

#[tauri::command]
pub fn automation_panel(panel: Panel) {
    if let Some(host) = HOST.get() {
        host.book().report(panel);
    }
}

#[tauri::command]
pub fn automation_claim(id: String, busy: bool, panel: Panel) -> Option<(String, u64)> {
    let host = HOST.get()?;
    let mut book = host.book();
    book.report(panel);
    let job = book.request(&id)?;
    if job.dispatched {
        return None;
    }
    if busy {
        book.finish(&id, "Rejected", "Finish the current interaction first.");
        return None;
    }
    let profile = match &job.action {
        Action::SelectProfile { name } => Some((name.clone(), job.client.upgrade()?.expires)),
        Action::Hide => None,
        _ => return None,
    };
    if !book.claim(&id) {
        return None;
    }
    drop(book);
    if profile.is_none() {
        focus::dismiss(host.window.clone(), "automation");
    }
    profile
}

#[tauri::command]
pub fn automation_applied(id: String, stored: Option<String>) {
    let Some(host) = HOST.get() else { return };
    let mut book = host.book();
    let Some(job) = book.request(&id).filter(|job| job.dispatched) else {
        return;
    };
    let Action::SelectProfile { name } = &job.action else {
        return;
    };
    if stored.as_ref() == Some(name) {
        if book.panel.current != *name {
            book.panel.current = name.clone();
            book.revision += 1;
        }
        book.finish(&id, "Completed", "");
    } else {
        book.finish(&id, "Unknown", "Profile storage could not be confirmed.");
    }
}
