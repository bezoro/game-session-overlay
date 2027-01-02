//! The UI can select a published version. It cannot supply an updater path,
//! manifest, checksum or download URL. The cache is untouched until consent.
use super::catalog::{self, Release};
use crate::installation::ID;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Cursor, Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    time::Duration,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
};
use zip::ZipArchive;

const INVALID: &str = "The package did not match the published native release.";
const CACHE: &str = "Could not prepare the update cache. Check disk space and file access.";
const INTERRUPTED: &str = "Download interrupted. Check your connection and try again.";

pub(super) fn download(
    release: &Release,
    mut progress: impl FnMut(u8) -> Result<(), String>,
) -> Result<Vec<u8>, String> {
    progress(0)?;
    let mut response = catalog::agent(Duration::from_secs(80))
        .get(release.download_url())
        .header("Accept", "application/octet-stream")
        .call()
        .map_err(|_| INTERRUPTED)?;
    let mut reader = response.body_mut().as_reader();
    let bytes = transfer(&mut reader, release, progress)?;
    verify(&bytes, release)?;
    Ok(bytes)
}

fn transfer(
    reader: &mut impl Read,
    release: &Release,
    mut progress: impl FnMut(u8) -> Result<(), String>,
) -> Result<Vec<u8>, String> {
    if !(1..=catalog::MAX_BYTES).contains(&release.size) {
        return Err(INVALID.into());
    }
    let mut output = Vec::with_capacity(release.size as usize);
    let mut buffer = [0u8; 32768];
    loop {
        progress((output.len() as u64 * 100 / release.size) as u8)?;
        let count = reader.read(&mut buffer).map_err(|_| INTERRUPTED)?;
        if count == 0 {
            break;
        }
        if (output.len() + count) as u64 > release.size {
            return Err(INVALID.into());
        }
        output.extend_from_slice(&buffer[..count]);
    }
    if output.len() as u64 != release.size || digest(&output) != release.digest {
        return Err(INVALID.into());
    }
    Ok(output)
}

fn digest(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hex(data: &[u8]) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(data.len() * 2);
    for byte in data {
        write!(&mut result, "{byte:02x}").unwrap();
    }
    result
}

#[derive(Deserialize)]
struct Package {
    metadata: Metadata,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    id: String,
    version: String,
    channel: String,
    main_exe: String,
    rid: String,
    runtime_dependencies: String,
}
#[derive(Deserialize)]
struct Build {
    version: String,
    configuration: String,
    commit: String,
    binaries: Vec<Binary>,
}
#[derive(Deserialize)]
struct Binary {
    name: String,
    bytes: u64,
    sha256: String,
}

// Limit decompression to the declared executable size. Do not allocate
// another executable-sized buffer alongside the verified download.
fn verify_stream(mut file: impl Read, size: u64, expected: &str) -> Result<(), String> {
    if !(1..=catalog::MAX_BYTES).contains(&size) {
        return Err(INVALID.into());
    }
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 32768];
    let mut read = 0;
    loop {
        let count = file.read(&mut buffer).map_err(|_| INVALID)?;
        if count == 0 {
            break;
        }
        read += count as u64;
        if read > size {
            return Err(INVALID.into());
        }
        hash.update(&buffer[..count]);
    }
    if read != size || !hex(&hash.finalize()).eq_ignore_ascii_case(expected) {
        return Err(INVALID.into());
    }
    Ok(())
}

fn verify(bytes: &[u8], release: &Release) -> Result<(), String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| INVALID)?;
    let mut entry = |name: &str, limit: u64| -> Result<Vec<u8>, String> {
        let mut file = archive.by_name(name).map_err(|_| INVALID)?;
        let size = file.size();
        if size == 0 || size > limit {
            return Err(INVALID.into());
        }
        let mut data = Vec::with_capacity(size as usize);
        file.by_ref()
            .take(size + 1)
            .read_to_end(&mut data)
            .map_err(|_| INVALID)?;
        if data.len() as u64 != size {
            return Err(INVALID.into());
        }
        Ok(data)
    };
    let xml = entry("lib/app/sq.version", 32768)?;
    if xml != entry(&format!("{ID}.nuspec"), 32768)? {
        return Err(INVALID.into());
    }
    let manifest: Package = quick_xml::de::from_reader(xml.as_slice()).map_err(|_| INVALID)?;
    let meta = manifest.metadata;
    let metadata = entry("lib/app/build-info.json", 16384)?;
    let build: Build = serde_json::from_slice(&metadata).map_err(|_| INVALID)?;
    if meta.id != ID
        || meta.version != release.package_version
        || meta.channel != release.channel.name()
        || meta.main_exe != "game-session-overlay.exe"
        || meta.rid != "win-x64"
        || meta.runtime_dependencies != "webview2"
        || build.version != release.version
        || build.configuration != "release"
        || build.binaries.len() != 2
        || build.commit.len() != 40
        || !build.commit.bytes().all(|c| c.is_ascii_hexdigit())
        || release
            .version
            .split_once('+')
            .is_some_and(|(_, hash)| !build.commit.starts_with(hash))
    {
        return Err(INVALID.into());
    }
    for name in ["game-session-overlay.exe", "gso.exe"] {
        let binary = build
            .binaries
            .iter()
            .find(|f| f.name == name)
            .ok_or(INVALID)?;
        let file = archive
            .by_name(&format!("lib/app/{name}"))
            .map_err(|_| INVALID)?;
        if file.size() != binary.bytes {
            return Err(INVALID.into());
        }
        verify_stream(file, binary.bytes, &binary.sha256)?;
    }
    Ok(())
}

// Use the SDK's package directory. Never replace an existing file with the
// same version. Hold a read handle denying writes and deletion through launch.
pub(super) fn stage(directory: &Path, release: &Release, bytes: &[u8]) -> Result<File, String> {
    let info = directory.symlink_metadata().map_err(|_| CACHE)?;
    if !info.is_dir() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(CACHE.into());
    }
    let target = directory.join(&release.package);
    if !target.try_exists().map_err(|_| CACHE)? {
        let temporary = directory.join(format!(
            ".gso-{}-{}.partial",
            std::process::id(),
            release.digest
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&temporary)
            .map_err(|_| CACHE)?;
        let written = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        // A hard link publishes the completed file atomically without replacing
        // a package created between the existence check and the write.
        let published = written.and_then(|_| fs::hard_link(&temporary, &target));
        let _ = fs::remove_file(&temporary);
        published.map_err(|_| CACHE)?;
    }
    let mut guard = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&target)
        .map_err(|_| CACHE)?;
    let info = guard.metadata().map_err(|_| CACHE)?;
    if !info.is_file()
        || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || info.len() != release.size
    {
        return Err(INVALID.into());
    }
    verify_stream(&mut guard, release.size, &release.digest)?;
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gso_control::UpdateChannel;
    fn example(data: &[u8]) -> Release {
        Release {
            channel: UpdateChannel::Stable,
            version: "1.0.0".into(),
            package_version: "1.0.0".into(),
            notes: String::new(),
            size: data.len() as u64,
            digest: digest(data),
            asset_id: 1,
            package: format!("{ID}-1.0.0-stable-full.nupkg"),
        }
    }
    #[test]
    fn executable_verification_is_bounded_and_counts_every_byte() {
        let data = vec![44; 90000];
        let bytes = data.len() as u64;
        let expected = digest(&data);
        verify_stream(&data[..], bytes, &expected.to_uppercase()).unwrap();
        assert!(verify_stream(&data[..], bytes - 1, &expected).is_err());
        assert!(verify_stream(&data[..], bytes + 1, &expected).is_err());
        assert!(verify_stream(&data[..], bytes, &"b".repeat(64)).is_err());
        assert!(verify_stream(&data[..], catalog::MAX_BYTES + 1, &expected).is_err());
    }

    #[test]
    fn never_accepts_incomplete_modified_or_cancelled_transfers() {
        let bytes = vec![0x75; 128 * 1024];
        let release = example(&bytes);
        let mut read = &bytes[..];
        let result = transfer(&mut read, &release, |p| {
            if p >= 50 {
                Err("stopped".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(result, Err("stopped".into()));
        assert_eq!(read.len(), bytes.len() / 2);
        for bad in [
            vec![0; bytes.len()],
            bytes[1..].to_vec(),
            vec![0x75; bytes.len() + 1],
        ] {
            assert!(transfer(&mut &bad[..], &release, |_| Ok(())).is_err());
        }
        assert_eq!(
            transfer(&mut &bytes[..], &release, |_| Ok(())).unwrap(),
            bytes
        );
        assert!(verify(&bytes, &release).is_err());
    }

    #[test]
    fn cached_package_must_still_match_without_replacing_or_removing_unknown_bytes() {
        let root = std::env::temp_dir().join(format!(
            "native-staging-{}-{}",
            std::process::id(),
            gso_control::now()
        ));
        fs::create_dir(&root).unwrap();
        let bytes = b"package fixture";
        let release = example(bytes);
        let destination = root.join(&release.package);
        let lock = stage(&root, &release, bytes).unwrap();
        assert!(fs::write(&destination, b"corrupt fixture").is_err());
        assert!(fs::remove_file(&destination).is_err());
        drop(lock);
        drop(stage(&root, &release, bytes).unwrap());
        fs::write(&destination, b"corrupt fixture").unwrap();
        assert!(stage(&root, &release, bytes).is_err());
        assert_eq!(fs::read(&destination).unwrap(), b"corrupt fixture");
        fs::remove_file(destination).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    #[ignore = "requires the private package directory created by pack.ps1"]
    fn validate_unpublished_native_package() {
        let directory = std::path::PathBuf::from(
            std::env::var_os("GSO_NATIVE_FIXTURE").expect("Set GSO_NATIVE_FIXTURE"),
        );
        let build: Build =
            serde_json::from_slice(&fs::read(directory.join("build-info.json")).unwrap()).unwrap();
        let mut release = example(b"fixture");
        release.version = build.version;
        release.package_version = release.version.split('+').next().unwrap().into();
        if release.package_version.contains("-preview.") {
            release.channel = UpdateChannel::Testing;
        }
        release.package = format!(
            "{ID}-{}-{}-full.nupkg",
            release.package_version,
            release.channel.name()
        );
        let feed: serde_json::Value = serde_json::from_slice(
            &fs::read(directory.join(format!("releases.{}.json", release.channel.name()))).unwrap(),
        )
        .unwrap();
        let asset = &feed["Assets"][0];
        release.size = asset["Size"].as_u64().unwrap();
        release.digest = asset["SHA256"].as_str().unwrap().to_ascii_lowercase();
        let mut file = File::open(directory.join(&release.package)).unwrap();
        let bytes = transfer(&mut file, &release, |_| Ok(())).unwrap();
        verify(&bytes, &release).unwrap();
        println!(
            "Verified native archive {} and both executable hashes.",
            release.version
        );
        let published_channel = release.channel;
        release.channel = match release.channel {
            UpdateChannel::Stable => UpdateChannel::Testing,
            UpdateChannel::Testing => UpdateChannel::Stable,
        };
        assert!(verify(&bytes, &release).is_err());
        release.channel = published_channel;
        release.version = "9.0.0".into();
        assert!(verify(&bytes, &release).is_err());
    }
}
