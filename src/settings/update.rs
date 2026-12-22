//! 检查更新: the newest release of Kernova on GitHub, against this one.
//!
//! The check asks GitHub's API for the latest release and sends nothing but
//! Kernova's version, in the User-Agent GitHub requires. It only finds out:
//! a newer release is shown with its notes and a button that opens its page
//! in the browser, where the person downloads it themselves. Kernova does not
//! download or replace itself, since it is neither signed nor installed by
//! an installer yet.
//!
//! The request goes by the system's `curl`, which Windows 10 and later,
//! macOS and nearly every Linux have, so that Kernova needs no HTTP library
//! of its own for one request a day.

use serde::Deserialize;
use std::cmp::Ordering;
use std::time::Duration;

/// The latest release, as GitHub's API gives it.
pub(crate) const RELEASES_API: &str =
    "https://api.github.com/repos/EggFine/Kernova/releases/latest";

/// Where the releases are, for a release whose own page is not on GitHub.
pub(crate) const RELEASES_PAGE: &str = "https://github.com/EggFine/Kernova/releases/latest";

/// The start of every release page of Kernova's own.
const RELEASE_PAGES: &str = "https://github.com/EggFine/Kernova/releases/";

/// How long the request may take before it counts as no connection.
const TIMEOUT: Duration = Duration::from_secs(15);

/// A version: three numbers, and what follows a `-`, such as `beta.1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Version {
    numbers: [u64; 3],
    pre: Option<String>,
}

impl Version {
    /// `0.2.0`, `v0.3.0` or `0.3.0-beta.1`; a missing number is 0.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let (numbers_text, pre) = match text.split_once('-') {
            Some((numbers, pre)) if !pre.is_empty() => (numbers, Some(pre.to_owned())),
            Some(_) => return None,
            None => (text, None),
        };
        let numbers_text = numbers_text.split('+').next()?;
        let mut numbers = [0u64; 3];
        let mut parts = numbers_text.split('.');
        for number in &mut numbers {
            if let Some(part) = parts.next() {
                *number = part.parse().ok()?;
            }
        }
        if parts.next().is_some() || numbers_text.is_empty() {
            return None;
        }
        Some(Version { numbers, pre })
    }

    /// This Kernova's own version.
    pub(crate) fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("Cargo's version is a version")
    }
}

impl Ord for Version {
    /// By the numbers; a test release (`0.3.0-beta.1`) before the release of
    /// the same numbers (`0.3.0`), test releases by their text.
    fn cmp(&self, other: &Self) -> Ordering {
        self.numbers
            .cmp(&other.numbers)
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [major, minor, patch] = self.numbers;
        write!(f, "{major}.{minor}.{patch}")?;
        if let Some(pre) = &self.pre {
            write!(f, "-{pre}")?;
        }
        Ok(())
    }
}

/// A release on GitHub.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Release {
    pub(crate) version: Version,
    /// What its page says about it, as written.
    pub(crate) notes: String,
    /// Its page, where it is downloaded.
    pub(crate) page: String,
}

/// What a check found.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Found {
    Newer(Release),
    UpToDate,
}

/// Why a check found nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CheckError {
    /// No answer: no connection, or no `curl`.
    Offline,
    /// GitHub asked to wait, as it does past 60 requests an hour.
    Limited,
    /// Kernova has no release on GitHub yet.
    NoRelease,
    /// An answer that is not a release.
    Garbled,
}

impl CheckError {
    /// What the About page says.
    pub(crate) fn said(&self) -> &'static str {
        match self {
            Self::Offline => "连不上 GitHub，检查一下网络，过一会儿再试。",
            Self::Limited => "GitHub 暂时不让查了（每小时有次数限制），过一会儿再试。",
            Self::NoRelease => "GitHub 上还没有 Kernova 的正式版。",
            Self::Garbled => "GitHub 的回答看不懂，过一会儿再试。",
        }
    }
}

#[derive(Deserialize)]
struct ReleaseJson {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    draft: bool,
}

/// The release in the API's answer. Its page is kept only if it is one of
/// Kernova's own release pages, so the button opens nothing else.
pub(crate) fn parse_release(json: &[u8]) -> Result<Release, CheckError> {
    let release: ReleaseJson = serde_json::from_slice(json).map_err(|_| CheckError::Garbled)?;
    if release.draft {
        return Err(CheckError::Garbled);
    }
    let version = Version::parse(&release.tag_name).ok_or(CheckError::Garbled)?;
    let page = release
        .html_url
        .filter(|page| page.starts_with(RELEASE_PAGES) && !page.contains(['?', '#', '@']))
        .unwrap_or_else(|| RELEASES_PAGE.to_owned());
    Ok(Release {
        version,
        notes: release.body.unwrap_or_default().trim().to_owned(),
        page,
    })
}

/// What an answer of `status` with `body` means for `current`.
pub(crate) fn interpret(status: u16, body: &[u8], current: &Version) -> Result<Found, CheckError> {
    match status {
        200 => {
            let release = parse_release(body)?;
            Ok(if release.version > *current {
                Found::Newer(release)
            } else {
                Found::UpToDate
            })
        }
        403 | 429 => Err(CheckError::Limited),
        404 => Err(CheckError::NoRelease),
        0 => Err(CheckError::Offline),
        _ => Err(CheckError::Garbled),
    }
}

/// Asks GitHub, by `curl`, and says what came back: the status and the
/// body. Blocks until the answer or the timeout, so run it off the main
/// thread.
pub(crate) fn fetch() -> Result<(u16, Vec<u8>), CheckError> {
    let mut command = std::process::Command::new("curl");
    command.args([
        "--silent",
        "--location",
        "--max-time",
        &TIMEOUT.as_secs().to_string(),
        "--user-agent",
        &format!("Kernova/{}", env!("CARGO_PKG_VERSION")),
        "--header",
        "Accept: application/vnd.github+json",
        "--write-out",
        "\n%{http_code}",
        RELEASES_API,
    ]);
    #[cfg(windows)]
    {
        // No console window flashing up over Kernova's.
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().map_err(|_| CheckError::Offline)?;
    split_status(&output.stdout).ok_or(CheckError::Offline)
}

/// The body and the status `curl --write-out "\n%{http_code}"` printed.
fn split_status(out: &[u8]) -> Option<(u16, Vec<u8>)> {
    let at = out.iter().rposition(|byte| *byte == b'\n')?;
    let status = std::str::from_utf8(&out[at + 1..])
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some((status, out[..at].to_vec()))
}

/// Checks now: blocks, so run it off the main thread.
pub(crate) fn check() -> Result<Found, CheckError> {
    let (status, body) = fetch()?;
    interpret(status, &body, &Version::current())
}

#[cfg(test)]
mod tests {
    use super::{
        CheckError, Found, RELEASES_PAGE, Version, interpret, parse_release, split_status,
    };

    fn version(text: &str) -> Version {
        Version::parse(text).expect(text)
    }

    #[::core::prelude::v1::test]
    fn versions_compare_by_their_numbers_and_test_releases_come_first() {
        assert!(version("0.10.0") > version("0.2.0"));
        assert!(version("v0.3.0") > version("0.2.9"));
        assert!(version("1.0") > version("0.99.99"));
        assert_eq!(version("0.2"), version("0.2.0"));
        assert!(version("0.3.0-beta.1") < version("0.3.0"));
        assert!(version("0.3.0-beta.2") > version("0.3.0-beta.1"));
        assert!(version("0.3.0-beta.1") > version("0.2.0"));
        assert_eq!(version("0.2.0+build.5"), version("0.2.0"));
        assert_eq!(version("0.3.0-beta.1").to_string(), "0.3.0-beta.1");
        for bad in ["", "v", "0.2.x", "0.2.0.1", "gallery-v0.2.0", "0.2.0-"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
        assert_eq!(Version::current().to_string(), env!("CARGO_PKG_VERSION"));
    }

    #[::core::prelude::v1::test]
    fn a_release_is_read_with_its_notes_and_only_its_own_page() {
        let json = r#"{"tag_name":"v0.3.0","body":"  新功能：表格和演示文稿。\n","html_url":"https://github.com/EggFine/Kernova/releases/tag/v0.3.0","draft":false,"prerelease":false}"#;
        let release = parse_release(json.as_bytes()).expect("a release");
        assert_eq!(release.version, version("0.3.0"));
        assert_eq!(release.notes, "新功能：表格和演示文稿。");
        assert_eq!(
            release.page,
            "https://github.com/EggFine/Kernova/releases/tag/v0.3.0"
        );
        // A page anywhere else is not opened: the releases page is.
        for page in [
            "https://example.com/EggFine/Kernova/releases/tag/v0.3.0",
            "https://github.com/someone/Kernova/releases/tag/v0.3.0",
            "https://github.com/EggFine/Kernova/releases/tag/v0.3.0?go=https://example.com",
        ] {
            let json = format!(r#"{{"tag_name":"v0.3.0","html_url":"{page}"}}"#);
            assert_eq!(
                parse_release(json.as_bytes()).expect("a release").page,
                RELEASES_PAGE
            );
        }
        assert_eq!(parse_release(b"not json"), Err(CheckError::Garbled));
        assert_eq!(
            parse_release(br#"{"tag_name":"latest"}"#),
            Err(CheckError::Garbled)
        );
        assert_eq!(
            parse_release(br#"{"tag_name":"v0.3.0","draft":true}"#),
            Err(CheckError::Garbled)
        );
    }

    #[::core::prelude::v1::test]
    fn what_github_answers_means_newer_up_to_date_or_why_not() {
        let current = version("0.2.0");
        let newer = r#"{"tag_name":"v0.3.0","body":"说明"}"#.as_bytes();
        assert!(
            matches!(interpret(200, newer, &current), Ok(Found::Newer(release)) if release.notes == "说明")
        );
        let same = br#"{"tag_name":"v0.2.0"}"#;
        assert_eq!(interpret(200, same, &current), Ok(Found::UpToDate));
        let older = br#"{"tag_name":"v0.1.0"}"#;
        assert_eq!(interpret(200, older, &current), Ok(Found::UpToDate));
        assert_eq!(interpret(403, b"{}", &current), Err(CheckError::Limited));
        assert_eq!(interpret(429, b"", &current), Err(CheckError::Limited));
        assert_eq!(interpret(404, b"", &current), Err(CheckError::NoRelease));
        assert_eq!(interpret(0, b"", &current), Err(CheckError::Offline));
        assert_eq!(interpret(500, b"", &current), Err(CheckError::Garbled));
        assert_eq!(
            interpret(200, b"<html>", &current),
            Err(CheckError::Garbled)
        );
        // curl's own output: the body, then the status on a line of its own.
        assert_eq!(
            split_status(b"{\"a\":1}\n200"),
            Some((200, b"{\"a\":1}".to_vec()))
        );
        assert_eq!(split_status(b"\n000"), Some((0, Vec::new())));
        assert_eq!(split_status(b""), None);
    }
}
