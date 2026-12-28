//! Metadata comes from a single public repository. Package locations and
//! digests are never accepted from the WebView or automation clients.
use crate::installation::ID;
use gso_control::UpdateChannel;
use semver::{BuildMetadata, Version};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const RELEASES: &str = "https://api.github.com/repos/bezoro/game-session-overlay/releases";
const LIMIT: usize = 6;
pub(super) const MAX_BYTES: u64 = 64 * 1024 * 1024;
const BAD_LIST: &str = "GitHub returned an invalid release list.";
const OFFLINE: &str = "Could not reach GitHub Releases. Try again later.";

#[derive(Deserialize)]
struct Published {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    id: u64,
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Clone, Serialize, Debug, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub version: String,
    pub channel: UpdateChannel,
    pub size: u64,
    pub notes: String,
    pub digest: String,
    #[serde(skip)]
    pub(super) asset_id: u64,
    #[serde(skip)]
    pub package: String,
    #[serde(skip)]
    pub package_version: String,
}

impl Release {
    pub(super) fn download_url(&self) -> String {
        format!("{RELEASES}/assets/{}", self.asset_id)
    }
}

pub(super) fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(timeout))
        .max_redirects(4)
        .user_agent("Game-Session-Overlay")
        .build()
        .into()
}

pub(super) fn query(channel: UpdateChannel) -> Result<Vec<Release>, String> {
    let mut response = agent(Duration::from_millis(3400))
        .get(format!("{RELEASES}?per_page=30"))
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| OFFLINE)?;
    let data = response
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_vec()
        .map_err(|_| BAD_LIST)?;
    parse(&data, channel)
}

fn tag_version(tag: &str, channel: UpdateChannel) -> Option<Version> {
    let name = tag.strip_prefix('v')?;
    let mut version = Version::parse(name).ok()?;
    match channel {
        UpdateChannel::Stable if version.pre.is_empty() && version.build.is_empty() => {}
        UpdateChannel::Testing => {
            let mut parts = version.pre.split('.');
            if parts.next() != Some("preview")
                || !(0..2).all(|_| {
                    parts
                        .next()
                        .and_then(|n| n.parse::<u32>().ok())
                        .is_some_and(|n| n > 0)
                })
                || parts.next().is_some()
                || version.build.len() != 7
                || !version
                    .build
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            {
                return None;
            }
        }
        _ => return None,
    }
    version.build = BuildMetadata::EMPTY;
    Some(version)
}

fn parse(bytes: &[u8], channel: UpdateChannel) -> Result<Vec<Release>, String> {
    let index: Vec<Published> = serde_json::from_slice(bytes).map_err(|_| BAD_LIST)?;
    let mut sorted = std::collections::BTreeMap::new();
    for row in index {
        if row.draft || row.prerelease != (channel == UpdateChannel::Testing) {
            continue;
        }
        let Some(version) = tag_version(&row.tag_name, channel) else {
            continue;
        };
        let name = format!("{ID}-{version}-{}-full.nupkg", channel.name());
        let mut found = row.assets.iter().filter(|a| a.name == name);
        let Some(asset) = found.next() else {
            continue;
        };
        let hash = asset
            .digest
            .as_deref()
            .and_then(|v| v.strip_prefix("sha256:"))
            .filter(|v| v.len() == 64 && v.bytes().all(|c| c.is_ascii_hexdigit()))
            .ok_or("No verified SHA-256 digest is available for this release.")?;
        if asset.id == 0
            || found.next().is_some()
            || asset.state != "uploaded"
            || !(1..=MAX_BYTES).contains(&asset.size)
            || sorted.contains_key(&version)
        {
            return Err(BAD_LIST.into());
        }
        let release = Release {
            version: row.tag_name[1..].to_owned(),
            channel,
            size: asset.size,
            notes: row
                .body
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_control() || *c == '\n')
                .take(1200)
                .collect(),
            digest: hash.to_ascii_lowercase(),
            asset_id: asset.id,
            package: name,
            package_version: version.to_string(),
        };
        sorted.insert(version, release);
    }
    Ok(sorted.into_values().rev().take(LIMIT).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn sample(v: &str) -> Value {
        let plain = v.split('+').next().unwrap();
        let testing = v.contains('-');
        let channel = if testing { "testing" } else { "stable" };
        json!({"draft":false,"prerelease":testing,"tag_name":format!("v{v}"),"body":"Local test",
               "assets":[{"id":150,"name":format!("{ID}-{plain}-{channel}-full.nupkg"),"state":"uploaded","size":1024,"digest":format!("sha256:{}","cd".repeat(32))}]})
    }
    fn from(rows: Value, c: UpdateChannel) -> Result<Vec<Release>, String> {
        parse(&serde_json::to_vec(&rows).unwrap(), c)
    }
    #[test]
    fn lists_native_packages_by_version_and_channel_only() {
        let mut legacy = sample("3.0.0");
        legacy["assets"][0]["name"] = json!("GameSessionOverlay-3.0.0-stable-full.nupkg");
        let mut draft = sample("3.1.0");
        draft["draft"] = json!(true);
        let rows = json!([
            legacy,
            draft,
            sample("1.0.2"),
            sample("1.0.10"),
            sample("1.1.0-preview.145.1+feedcab"),
            sample("1.2.0-preview.145.1+zzzzzzz")
        ]);
        let stable = from(rows.clone(), UpdateChannel::Stable).unwrap();
        assert_eq!(
            stable
                .iter()
                .map(|r| r.version.as_str())
                .collect::<Vec<_>>(),
            ["1.0.10", "1.0.2"]
        );
        let other = from(rows, UpdateChannel::Testing).unwrap();
        assert_eq!(other.len(), 1);
        assert_eq!(other[0].version, "1.1.0-preview.145.1+feedcab");
        assert_eq!(other[0].package_version, "1.1.0-preview.145.1");
        assert_eq!(other[0].download_url(), format!("{RELEASES}/assets/150"));
    }

    #[test]
    fn rejects_ambiguous_unverified_and_oversized_assets() {
        for (key, value) in [
            ("digest", json!(null)),
            ("digest", json!("sha256:bad")),
            ("size", json!(MAX_BYTES + 1)),
            ("state", json!("new")),
        ] {
            let mut row = sample("1.0.0");
            row["assets"][0][key] = value;
            assert!(from(json!([row]), UpdateChannel::Stable).is_err());
        }
        assert!(from(
            json!([sample("1.0.0"), sample("1.0.0")]),
            UpdateChannel::Stable
        )
        .is_err());
        assert!(from(
            json!([
                sample("1.0.0-preview.1.1+abcdef0"),
                sample("1.0.0-preview.1.1+abcdef1")
            ]),
            UpdateChannel::Testing
        )
        .is_err());
        for tag in [
            "v1.0.1+abc1234",
            "v1.0.1-unstable",
            "v1.0.1-preview.0.1+abcdef0",
            "v1.1.0-preview.1.1+deadbee1",
            "v1.0.0/../../x",
            "1.0.0",
        ] {
            assert!(tag_version(tag, UpdateChannel::Stable).is_none());
            assert!(tag_version(tag, UpdateChannel::Testing).is_none());
        }
    }

    #[test]
    #[ignore = "queries the public project release list, without downloading packages"]
    fn published_native_releases() {
        for channel in [UpdateChannel::Stable, UpdateChannel::Testing] {
            let rows = query(channel).unwrap();
            println!("{}: {} native releases.", channel.name(), rows.len());
            assert!(rows.iter().all(|row| row.package.starts_with(ID)));
        }
    }
}
