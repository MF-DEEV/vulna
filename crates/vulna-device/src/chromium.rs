//! Finding and launching the Chromium that shows the app.
//!
//! Vulna never touches a browser profile of yours: every launch gets a fresh
//! profile in a temporary directory, removed when the browser stops.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
};
use tracing::debug;

use crate::types::Viewport;

/// How long Chromium gets to print its devtools address.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(20);
/// How long Chromium gets to exit after `Browser.close` before it is killed.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, thiserror::Error)]
pub enum LaunchError {
    #[error("could not create a profile directory: {0}")]
    Profile(std::io::Error),
    #[error("could not start {path}: {source}")]
    Spawn {
        path: String,
        source: std::io::Error,
    },
    #[error("Chromium exited before it was ready{0}")]
    Exited(String),
    #[error("Chromium did not start within {} s", LAUNCH_TIMEOUT.as_secs())]
    Timeout,
}

/// The Chromium to launch: `configured` when given, otherwise the newest
/// Chromium Playwright downloaded (`PLAYWRIGHT_BROWSERS_PATH`, or its cache).
#[must_use]
pub fn find(configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = configured {
        return path.is_file().then(|| path.to_path_buf());
    }
    let root = std::env::var_os("PLAYWRIGHT_BROWSERS_PATH")
        .filter(|p| !p.is_empty() && p != "0")
        .map(PathBuf::from)
        .or_else(playwright_cache)?;
    find_in(&root)
}

fn playwright_cache() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        Some(home?.join("Library/Caches/ms-playwright"))
    } else if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("ms-playwright"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(home?.join(".cache")))
            .map(|p| p.join("ms-playwright"))
    }
}

/// The newest full Chromium under a Playwright browsers directory, else the
/// newest headless shell.
fn find_in(root: &Path) -> Option<PathBuf> {
    let mut builds: Vec<(bool, u32, PathBuf)> = std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let (full, revision) = if let Some(rev) = name.strip_prefix("chromium-") {
                (true, rev)
            } else {
                (false, name.strip_prefix("chromium_headless_shell-")?)
            };
            Some((full, revision.parse().ok()?, entry.path()))
        })
        .collect();
    builds.sort_by_key(|(full, revision, _)| std::cmp::Reverse((*full, *revision)));
    builds.iter().find_map(|(_, _, dir)| executable_in(dir))
}

fn executable_in(build: &Path) -> Option<PathBuf> {
    for entry in std::fs::read_dir(build).ok()?.filter_map(Result::ok) {
        let dir = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !dir.is_dir() || !name.starts_with("chrome") {
            continue;
        }
        let candidates: Vec<PathBuf> = if name.starts_with("chrome-headless-shell") {
            vec![
                dir.join("chrome-headless-shell"),
                dir.join("chrome-headless-shell.exe"),
            ]
        } else if name.starts_with("chrome-mac") {
            std::fs::read_dir(&dir)
                .ok()?
                .filter_map(Result::ok)
                .filter_map(|app| {
                    let app_name = app.file_name().into_string().ok()?;
                    let stem = app_name.strip_suffix(".app")?.to_owned();
                    Some(app.path().join("Contents/MacOS").join(stem))
                })
                .collect()
        } else {
            vec![dir.join("chrome"), dir.join("chrome.exe")]
        };
        if let Some(found) = candidates.into_iter().find(|c| c.is_file()) {
            return Some(found);
        }
    }
    None
}

/// The next line Chromium printed, whatever its encoding; `None` at the end.
async fn next_line<R: tokio::io::AsyncBufRead + Unpin>(reader: &mut R) -> Option<String> {
    let mut line = Vec::new();
    match reader.read_until(b'\n', &mut line).await {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(String::from_utf8_lossy(&line).trim_end().to_owned()),
    }
}

/// A running Chromium with its throwaway profile.
#[derive(Debug)]
pub struct Chromium {
    child: Child,
    // Removed when this is dropped, after the browser is gone.
    _profile: TempDir,
}

impl Chromium {
    /// Starts headless Chromium on `about:blank` and returns it with its
    /// devtools WebSocket address.
    pub async fn launch(path: &Path, viewport: &Viewport) -> Result<(Self, String), LaunchError> {
        let profile = tempfile::Builder::new()
            .prefix("vulna-chromium-")
            .tempdir()
            .map_err(LaunchError::Profile)?;
        let mut child = Command::new(path)
            .args([
                "--headless=new",
                "--remote-debugging-port=0",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-default-apps",
                "--disable-extensions",
                "--disable-sync",
                "--metrics-recording-only",
                "--mute-audio",
                "--password-store=basic",
                "--use-mock-keychain",
                "--hide-scrollbars",
            ])
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .arg(format!(
                "--window-size={},{}",
                viewport.width, viewport.height
            ))
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|source| LaunchError::Spawn {
                path: path.display().to_string(),
                source,
            })?;
        let stderr = child.stderr.take().expect("stderr is piped");
        let mut lines = BufReader::new(stderr);
        let mut tail = Vec::new();
        let found = tokio::time::timeout(LAUNCH_TIMEOUT, async {
            while let Some(line) = next_line(&mut lines).await {
                if let Some(url) = line.split("DevTools listening on ").nth(1) {
                    return Some(url.trim().to_owned());
                }
                tail.push(line);
                if tail.len() > 5 {
                    tail.remove(0);
                }
            }
            None
        })
        .await;
        let url = match found {
            Ok(Some(url)) => url,
            Ok(None) => {
                let _ = child.kill().await;
                let said = tail.join(" ");
                return Err(LaunchError::Exited(if said.is_empty() {
                    String::new()
                } else {
                    format!(": {said}")
                }));
            }
            Err(_) => {
                let _ = child.kill().await;
                return Err(LaunchError::Timeout);
            }
        };
        // Keep reading, so a chatty browser never blocks on a full pipe.
        tokio::spawn(async move {
            while let Some(line) = next_line(&mut lines).await {
                debug!(target: "vulna_device::chromium", "{line}");
            }
        });
        Ok((
            Self {
                child,
                _profile: profile,
            },
            url,
        ))
    }

    /// Waits for the browser to exit after it was asked to close, and kills
    /// it if it doesn't. The profile goes with it.
    pub async fn close(mut self) {
        if tokio::time::timeout(CLOSE_TIMEOUT, self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
    }

    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    /// Whether the browser process is still running.
    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"").unwrap();
    }

    #[test]
    fn prefers_the_newest_full_chromium() {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        touch(&r.join("chromium-1194/chrome-linux/chrome"));
        touch(&r.join("chromium-1255/chrome-linux/chrome"));
        touch(&r.join(
            "chromium_headless_shell-1300/chrome-headless-shell-linux64/chrome-headless-shell",
        ));
        touch(&r.join("firefox-1572/firefox/firefox"));
        assert_eq!(
            find_in(r),
            Some(r.join("chromium-1255/chrome-linux/chrome"))
        );

        touch(&r.join(
            "chromium-1300/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
        ));
        assert_eq!(
            find_in(r),
            Some(r.join(
                "chromium-1300/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"
            ))
        );
    }

    #[test]
    fn falls_back_to_the_headless_shell() {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        let shell = r.join(
            "chromium_headless_shell-1255/chrome-headless-shell-mac-arm64/chrome-headless-shell",
        );
        touch(&shell);
        assert_eq!(find_in(r), Some(shell));
        assert_eq!(find_in(&r.join("missing")), None);
    }

    #[test]
    fn takes_a_configured_path_only_if_it_exists() {
        let root = tempfile::tempdir().unwrap();
        let exe = root.path().join("chrome");
        assert_eq!(find(Some(&exe)), None);
        touch(&exe);
        assert_eq!(find(Some(&exe)), Some(exe));
    }
}
