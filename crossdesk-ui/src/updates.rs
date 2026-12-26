//! Check only public release metadata. Opening a release requires a user click.
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

use eframe::egui;
use semver::Version;
use serde_json::Value;

const API: &str = "https://api.github.com/repos/joyboy123456/crossdesk/releases?per_page=100";
const RELEASES: &str = "https://github.com/joyboy123456/crossdesk/releases/tag/";
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

fn platform_asset() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("CrossDesk-Setup-x86_64.exe"),
        ("linux", "x86_64") => Some("CrossDesk-linux-amd64.tar.gz"),
        ("linux", "aarch64") => Some("CrossDesk-linux-arm64.tar.gz"),
        ("macos", "x86_64" | "aarch64") => Some("CrossDesk-macos-universal.dmg"),
        _ => None,
    }
}

#[derive(Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    tag: String,
}

impl Release {
    pub fn url(&self) -> String {
        format!("{RELEASES}{}", self.tag)
    }
}

// Hybrid previews are tagged preview-X.Y.Z-N. Their build numbers are
// independent of the legacy Windows snapshot job, so never compare the two.
fn parse_version(tag: &str, preview: bool) -> Option<Version> {
    let (base, build) = if preview {
        let (base, n) = tag.strip_prefix("preview-")?.rsplit_once('-')?;
        (base, Some(n.parse::<u64>().ok()?))
    } else {
        (tag.strip_prefix('v')?, None)
    };
    let mut version = Version::parse(base).ok()?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return None;
    }
    if let Some(n) = build {
        version.pre = semver::Prerelease::new(&format!("preview.{n}")).ok()?;
    }
    Some(version)
}

fn latest(entries: &[Value], asset: &str, current: &Version, commit: &str) -> Option<Release> {
    // Hybrid releases point at an exact commit. Determine the installed
    // preview number without relying on separate Jenkins and Actions counters.
    let installed = entries
        .iter()
        .filter_map(|entry| {
            let sha = entry["target_commitish"].as_str()?;
            if sha.len() != 40
                || commit.len() != 8
                || !sha.starts_with(commit)
                || entry["draft"].as_bool()?
            {
                return None;
            }
            let v = parse_version(entry["tag_name"].as_str()?, entry["prerelease"].as_bool()?)?;
            ((v.major, v.minor, v.patch) == (current.major, current.minor, current.patch))
                .then_some(v)
        })
        .max()
        .unwrap_or_else(|| current.clone());
    entries
        .iter()
        .filter_map(|entry| {
            let preview = entry["prerelease"].as_bool()?;
            if entry["draft"].as_bool()? || (preview && installed.pre.is_empty()) {
                return None;
            }
            let tag = entry["tag_name"].as_str()?;
            let version = parse_version(tag, preview)?;
            entry["assets"]
                .as_array()?
                .iter()
                .any(|a| {
                    a["name"] == asset
                        && a["state"] == "uploaded"
                        && a["size"].as_u64().unwrap_or(0) > 0
                })
                .then(|| Release {
                    version,
                    tag: tag.to_owned(),
                })
        })
        .filter(|r| r.version > installed)
        .max_by(|a, b| a.version.cmp(&b.version))
}

fn fetch(
    asset: &str,
    current: &Version,
    commit: &str,
) -> Result<Option<Release>, Box<dyn std::error::Error>> {
    let body = ureq::get(API)
        .header("User-Agent", "CrossDesk-Update-Check")
        .config()
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .call()?
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_string()?;
    let entries: Vec<Value> = serde_json::from_str(&body)?;
    Ok(latest(&entries, asset, current, commit))
}

type CheckResult = Result<Option<Release>, &'static str>;

pub struct Updates {
    pub current: Version,
    commit: String,
    pub automatic: bool,
    pub available: Option<Release>,
    pub status: &'static str,
    pending: Option<Receiver<CheckResult>>,
    next: Instant,
}

impl Updates {
    pub fn new(base: &str, commit: [u8; 8], automatic: bool) -> Self {
        let current = Version::parse(base).expect("Cargo package version");
        Self {
            current,
            commit: String::from_utf8_lossy(&commit).into_owned(),
            automatic,
            available: None,
            status: "尚未检查",
            pending: None,
            next: Instant::now() + Duration::from_secs(5),
        }
    }

    pub fn checking(&self) -> bool {
        self.pending.is_some()
    }

    pub fn start(&mut self, ctx: &egui::Context) {
        if self.checking() {
            return;
        }
        self.next = Instant::now() + INTERVAL;
        let Some(asset) = platform_asset() else {
            self.status = "当前平台暂不支持更新检查";
            return;
        };
        let current = self.current.clone();
        let commit = self.commit.clone();
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let worker = thread::Builder::new()
            .name("crossdesk-update".into())
            .spawn(move || {
                let result = fetch(asset, &current, &commit).map_err(|error| {
                    log::warn!("release check failed: {error}");
                    "检查失败，请稍后重试"
                });
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        if worker.is_ok() {
            self.status = "正在检查…";
            self.pending = Some(rx);
        } else {
            self.status = "无法启动更新检查";
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        if self.automatic && Instant::now() >= self.next {
            self.start(ctx);
        }
        let Some(rx) = &self.pending else {
            return false;
        };
        let result = match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("更新检查已中断"),
            Ok(result) => result,
        };
        self.pending = None;
        match result {
            Ok(Some(release)) => {
                let changed = self.available.as_ref() != Some(&release);
                self.available = Some(release);
                self.status = "有新版本";
                return changed;
            }
            Ok(None) => {
                self.available = None;
                self.status = "未发现更新";
            }
            Err(message) => self.status = message,
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(tag: &str) -> Value {
        json!({"tag_name":tag, "draft":false,"prerelease":tag.starts_with("preview-"),
            "assets":[{"name":"app","state":"uploaded","size":42}]})
    }

    #[test]
    fn preview_numbers_are_numeric_and_stable_takes_precedence() {
        let v = Version::new(0, 11, 0);
        let mut installed = item("preview-0.11.0-2");
        installed["target_commitish"] = json!("17c460beb528cb93f1a16efb2536199c2502a42c");
        let mut items = vec![installed, item("preview-0.11.0-1")];
        assert!(latest(&items, "app", &v, "17c460be").is_none());
        items.push(item("preview-0.11.0-10"));
        assert_eq!(
            latest(&items, "app", &v, "17c460be").unwrap().tag,
            "preview-0.11.0-10"
        );
        assert!(latest(&items, "app", &v, "ffffffff").is_none());
        items.push(item("v0.11.0"));
        assert_eq!(
            latest(&items, "app", &v, "17c460be").unwrap().tag,
            "v0.11.0"
        );
    }

    #[test]
    fn ignores_unavailable_and_unrelated_releases() {
        let mut draft = item("v9.0.0");
        draft["draft"] = json!(true);
        let mut partial = item("v8.0.0");
        partial["assets"][0]["state"] = json!("new");
        let mut other = item("v7.0.0");
        other["assets"][0]["name"] = json!("other");
        let items = [
            draft,
            partial,
            other,
            item("v6.0.0/../../other"),
            item("v1.2.0"),
            item("v1.10.0"),
        ];
        let release = latest(&items, "app", &Version::new(1, 9, 0), "ffffffff").unwrap();
        assert_eq!(release.url(), format!("{RELEASES}v1.10.0"));
    }

    #[test]
    fn disabled_auto_check_and_transient_failure() {
        let mut updates = Updates::new("1.0.0", *b"00000000", false);
        let ctx = egui::Context::default();
        updates.next = Instant::now();
        assert!(!updates.poll(&ctx));
        assert!(!updates.checking());
        let (tx, rx) = mpsc::channel();
        updates.pending = Some(rx);
        tx.send(Err("offline")).unwrap();
        updates.poll(&ctx);
        assert_eq!(updates.status, "offline");
        assert!(!updates.checking());
    }

    #[test]
    #[ignore = "requires GitHub access"]
    fn github_release_check() {
        let release = fetch(
            platform_asset().unwrap(),
            &Version::new(0, 11, 0),
            "17c460be",
        )
        .unwrap();
        println!("Newer release: {release:?}");
    }
}
