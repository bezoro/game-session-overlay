//! Only the per-user native package owns these hooks. A portable launch
//! never consults another application's package directory.
use std::{env, path::Path, sync::OnceLock};
use velopack::{sources::NoneSource, UpdateManager, VelopackApp};

pub(crate) const ID: &str = "com.bezoro.gamesessionoverlay.native";
static INSTALLED: OnceLock<bool> = OnceLock::new();

fn has_native_manifest(exe: &Path) -> bool {
    let Some(current) = exe.parent() else {
        return false;
    };
    current
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("current"))
        && current.join("sq.version").is_file()
        && current
            .parent()
            .is_some_and(|root| root.join("Update.exe").is_file())
        && UpdateManager::new(NoneSource {}, None, None)
            .is_ok_and(|manager| manager.get_app_id() == ID)
}

pub fn installed() -> bool {
    *INSTALLED.get_or_init(|| env::current_exe().is_ok_and(|exe| has_native_manifest(&exe)))
}

pub fn start() {
    let hook = env::args()
        .nth(1)
        .is_some_and(|arg| arg.to_ascii_lowercase().starts_with("--veloapp-"));
    if !installed() {
        if hook {
            std::process::exit(0);
        }
        return;
    }
    // Setup and Update invoke short-lived commands before the normal launch.
    // Never claim the Guide listener or open the WebView from those callbacks.
    VelopackApp::build()
        .set_auto_apply_on_startup(false)
        .on_before_uninstall_fast_callback(|_| super::integration::unregister_on_uninstall())
        .run();
    if hook {
        std::process::exit(0);
    }
}

#[test]
fn package_name_matches_the_native_identifier() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    assert_eq!(config["identifier"], ID);
    assert_ne!(ID, "GameSessionOverlay");
}
