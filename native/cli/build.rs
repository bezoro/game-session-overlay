use tauri_winres::{VersionInfo, WindowsResource};

fn main() {
    // Match the Tauri host. Clean Windows installs may have only the OS UCRT.
    static_vcruntime::metabuild();
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    let config: serde_json::Value =
        serde_json::from_str(&std::env::var("TAURI_CONFIG").unwrap_or_else(|_| "{}".to_owned()))
            .expect("valid TAURI_CONFIG");
    let version = config["version"].as_str().unwrap_or("0.0.0");
    let core = version.split(['-', '+']).next().unwrap();
    let mut parts = core
        .split('.')
        .map(|part| part.parse::<u16>().expect("numeric version component"));
    let mut number = 0u64;
    for shift in [48, 32, 16] {
        number |= (parts.next().expect("semantic version") as u64) << shift;
    }
    assert!(parts.next().is_none());
    println!("cargo:rustc-env=GSO_VERSION={version}");
    WindowsResource::new()
        .set("ProductName", "Game Session Overlay")
        .set("FileDescription", "Game Session Overlay CLI and MCP")
        .set("OriginalFilename", "gso.exe")
        .set("ProductVersion", version)
        .set("FileVersion", version)
        .set_version_info(VersionInfo::FILEVERSION, number)
        .set_version_info(VersionInfo::PRODUCTVERSION, number)
        .compile()
        .expect("stamp Windows CLI resources");
}
