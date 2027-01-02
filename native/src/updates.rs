//! Only metadata is exposed through CLI and MCP. Interactive installation
//! requires an explicit choice in the native overlay.
mod catalog;
mod package;

use crate::{desktop, flag, focus, handle, installation};
use catalog::Release;
use game_session_overlay::targets;
use gso_control::UpdateChannel;
use serde::Serialize;
use std::sync::Mutex;
use tauri::{ipc::Channel, Manager, WebviewWindow};
use velopack::{
    locator::{auto_locate_app_manifest, LocationContext},
    sources::NoneSource,
    UpdateManager, VelopackAsset,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    installed: bool,
    channel: UpdateChannel,
    can_install: bool,
}

fn can_install() -> bool {
    installation::installed()
        && !flag("--demo")
        && !flag("--verify")
        && targets::own_elevation() == Some(false)
}

#[tauri::command]
pub fn update_status(app: tauri::AppHandle) -> Status {
    Status {
        installed: installation::installed(),
        channel: if app.package_info().version.pre.starts_with("preview.") {
            UpdateChannel::Testing
        } else {
            UpdateChannel::Stable
        },
        can_install: can_install(),
    }
}

// Keep this lock through the blocking read, including if an automation
// client times out. Neither the window nor another client waits for it.
static SOURCE: Mutex<()> = Mutex::new(());
#[derive(Serialize)]
pub struct Entry {
    #[serde(flatten)]
    release: Release,
    relation: &'static str,
}

pub fn releases(channel: UpdateChannel, current: &semver::Version) -> Result<Vec<Entry>, String> {
    let _source = SOURCE
        .try_lock()
        .map_err(|_| "Another release check is in progress.")?;
    catalog::query(channel)?
        .into_iter()
        .map(|release| {
            let version = semver::Version::parse(&release.version).map_err(|_| STALE)?;
            let relation = match version.cmp_precedence(current) {
                std::cmp::Ordering::Equal => "current",
                std::cmp::Ordering::Less => "earlier",
                std::cmp::Ordering::Greater => "newer",
            };
            Ok(Entry { release, relation })
        })
        .collect()
}

#[tauri::command]
pub async fn update_catalog(
    app: tauri::AppHandle,
    channel: UpdateChannel,
) -> Result<Vec<Entry>, String> {
    if flag("--demo") {
        return Err("Live updates are disabled in demo mode.".into());
    }
    tauri::async_runtime::spawn_blocking(move || releases(channel, &app.package_info().version))
        .await
        .map_err(|_| "The release check stopped.")?
}

const CANCELLED: &str = "Download cancelled.";
const DISABLED: &str = "Open the installed overlay in standard mode to update.";
const STALE: &str = "This release changed. Check for updates again.";

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selection {
    channel: UpdateChannel,
    version: String,
    digest: String,
}

impl Selection {
    fn resolve(self, rows: Vec<Release>, current: &semver::Version) -> Result<Release, String> {
        rows.into_iter()
            .find(|r| {
                r.channel == self.channel
                    && r.version == self.version
                    && r.digest == self.digest
                    && semver::Version::parse(&r.version)
                        .is_ok_and(|v| !v.cmp_precedence(current).is_eq())
            })
            .ok_or_else(|| STALE.into())
    }
}

struct Pending {
    token: u32,
    request: u32,
    ready: Option<(Release, Vec<u8>)>,
}

static JOB: Mutex<Option<Pending>> = Mutex::new(None);

pub fn forget() {
    JOB.lock().unwrap().take();
}

#[tauri::command]
pub fn cancel_update(token: u32, request: u32) {
    let mut slot = JOB.lock().unwrap();
    if slot
        .as_ref()
        .is_some_and(|j| j.token == token && j.request == request)
    {
        slot.take();
    }
}

fn with_job<T>(
    token: u32,
    request: u32,
    action: impl FnOnce(&mut Pending) -> T,
) -> Result<T, String> {
    JOB.lock()
        .unwrap()
        .as_mut()
        .filter(|j| j.token == token && j.request == request)
        .map(action)
        .ok_or_else(|| CANCELLED.into())
}

#[tauri::command]
pub async fn download_update(
    window: WebviewWindow,
    token: u32,
    selection: Selection,
    progress: Channel<u8>,
) -> Result<(), String> {
    let owner = handle(&window) as usize;
    let request = progress.id();
    let current = window.app_handle().package_info().version.clone();
    {
        let mut slot = JOB.lock().unwrap();
        if slot.is_some() {
            return Err("An update is already in progress.".into());
        }
        if !desktop::owns_dispatch(token, owner) || !can_install() {
            return Err(DISABLED.into());
        }
        *slot = Some(Pending {
            token,
            request,
            ready: None,
        });
    }
    let task = tauri::async_runtime::spawn_blocking(move || {
        let _source = SOURCE
            .try_lock()
            .map_err(|_| "Another release check is in progress.")?;
        // The same version and digest must still be present when downloading.
        let published = catalog::query(selection.channel)?;
        let selected = selection.resolve(published, &current)?;
        let mut last = None;
        let bytes = package::download(&selected, |percent| {
            with_job(token, request, |_| ())?;
            if last != Some(percent) {
                progress.send(percent).map_err(|_| CANCELLED)?;
                last = Some(percent);
            }
            Ok(())
        })?;
        with_job(token, request, |job| job.ready = Some((selected, bytes)))
    })
    .await
    .unwrap_or_else(|_| Err("Download stopped.".into()));
    if task.is_err() {
        cancel_update(token, request);
    }
    task
}

// Only the foreground overlay can initiate a restart. A caller never supplies
// file data, a local path, a replacement executable or arbitrary arguments.
#[tauri::command]
pub async fn install_update(window: WebviewWindow, token: u32, request: u32) -> Result<(), String> {
    let handoff = focus::Handoff::capture();
    let owner = handle(&window) as usize;
    let task = tauri::async_runtime::spawn_blocking(move || {
        let (release, bytes) = with_job(token, request, |j| j.ready.take())?.ok_or(STALE)?;
        if !desktop::owns_dispatch(token, owner) || !can_install() {
            return Err(DISABLED.to_string());
        }
        // The user may leave the confirmation screen open. A withdrawn
        // release or a replacement asset invalidates the earlier download.
        {
            let _source = SOURCE
                .try_lock()
                .map_err(|_| "Another release check is in progress.")?;
            if !catalog::query(release.channel)?.contains(&release) {
                return Err(STALE.into());
            }
        }
        with_job(token, request, |_| ())?;
        if !desktop::owns_dispatch(token, owner) {
            return Err(CANCELLED.into());
        }
        let locator =
            auto_locate_app_manifest(LocationContext::FromCurrentExe).map_err(|_| DISABLED)?;
        let manager = UpdateManager::new(NoneSource {}, None, None).map_err(|_| DISABLED)?;
        if manager.get_app_id() != installation::ID || manager.get_is_portable() {
            return Err(DISABLED.to_string());
        }
        let _verified = package::stage(&locator.get_packages_dir(), &release, &bytes)?;
        let target = VelopackAsset {
            PackageId: installation::ID.into(),
            Version: release.package_version,
            Type: "Full".into(),
            FileName: release.package,
            SHA256: release.digest,
            Size: release.size,
            ..Default::default()
        };
        handoff.before_switch(token, owner)?;
        with_job(token, request, |_| ())?;
        if !handoff.current() || !desktop::owns_dispatch(token, owner) || !can_install() {
            return Err(DISABLED.to_string());
        }
        manager
            .wait_exit_then_apply_updates(&target, false, true, ["--startup"])
            .map_err(|_| "The Windows updater did not start.")?;
        window.app_handle().exit(0);
        Ok(())
    })
    .await
    .unwrap_or_else(|_| Err("The update worker stopped.".into()));
    cancel_update(token, request);
    task
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_requires_the_same_public_artifact_and_a_different_package_version() {
        let row = Release {
            version: "1.0.0-preview.1.2+0123456".into(),
            package_version: "1.0.0-preview.1.2".into(),
            channel: UpdateChannel::Testing,
            asset_id: 12,
            package: "example.nupkg".into(),
            size: 1500,
            digest: "0".repeat(64),
            notes: String::new(),
        };
        let choice = || Selection {
            channel: row.channel,
            version: row.version.clone(),
            digest: row.digest.clone(),
        };
        let current = semver::Version::parse("1.0.0").unwrap();
        let same = semver::Version::parse("1.0.0-preview.1.2+abcdef0").unwrap();
        assert!(choice().resolve(vec![], &current).is_err());
        assert!(choice().resolve(vec![row.clone()], &same).is_err());
        let mut changed = row.clone();
        changed.digest = "a".repeat(64);
        assert!(choice().resolve(vec![changed], &current).is_err());
        let mut changed = row.clone();
        changed.channel = UpdateChannel::Stable;
        assert!(choice().resolve(vec![changed], &current).is_err());
        assert_eq!(choice().resolve(vec![row.clone()], &current).unwrap(), row);
    }

    #[test]
    fn old_progress_and_cancellation_cannot_touch_a_new_download() {
        *JOB.lock().unwrap() = Some(Pending {
            token: 9,
            request: 12,
            ready: None,
        });
        cancel_update(8, 12);
        cancel_update(9, 11);
        assert!(with_job(8, 12, |_| ()).is_err());
        assert!(with_job(9, 11, |_| ()).is_err());
        assert!(with_job(9, 12, |_| ()).is_ok());
        forget();
        assert!(with_job(9, 12, |_| ()).is_err());
    }
}
