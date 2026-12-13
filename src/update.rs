//! Self-update from GitHub Releases: check once a day, download on request, verify the SHA-256, swap, relaunch.
//! The check sends only a plain GET with a generic User-Agent; nothing about the user or their screen.

use crate::state::Shared;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub const REPO: &str = match option_env!("PORTAL_REPO") {
    Some(r) => r,
    None => "Gabriel-is/portal",
};

pub const TARGET: &str = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    "aarch64-apple-darwin"
} else if cfg!(target_os = "macos") {
    "x86_64-apple-darwin"
} else if cfg!(windows) {
    "x86_64-pc-windows-msvc"
} else {
    "unsupported"
};

#[derive(Clone, Debug, Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    UpToDate,
    /// The release page doesn't exist yet (no published release, or the repo isn't public).
    NoReleases,
    Available { version: String, notes: String, zip: String, sums: String },
    Installing(String),
    Failed(String),
}

fn agent() -> ureq::Agent {
    // ring: smaller and simpler to build than aws-lc on Windows.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .user_agent(concat!("portal/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// Same as `agent` but with room for large downloads (speech models).
pub fn agent_long() -> ureq::Agent {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(3600)))
        .user_agent(concat!("portal/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn version_tuple(v: &str) -> (u32, u32, u32) {
    let mut it = v.trim_start_matches('v').split(|c: char| !c.is_ascii_digit()).map(|x| x.parse().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

pub fn newer(remote: &str, local: &str) -> bool {
    version_tuple(remote) > version_tuple(local)
}

/// Check now (blocking). Updates `shared.update`.
pub fn check(shared: &Shared) {
    *shared.update.lock().unwrap() = Status::Checking;
    shared.repaint();
    let s = match fetch_latest() {
        Ok(Some(s)) => s,
        Ok(None) => Status::UpToDate,
        Err(e) if e.contains("404") => Status::NoReleases,
        Err(e) => Status::Failed(format!("update check failed: {e}")),
    };
    *shared.update.lock().unwrap() = s;
    shared.repaint();
}

fn fetch_latest() -> Result<Option<Status>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let body = agent()
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let tag = v["tag_name"].as_str().ok_or("no tag in latest release")?;
    if !newer(tag, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    let asset = |name: &str| {
        v["assets"].as_array().and_then(|a| {
            a.iter().find(|x| x["name"].as_str() == Some(name)).and_then(|x| x["browser_download_url"].as_str().map(String::from))
        })
    };
    let zip_name = format!("portal-{TARGET}.zip");
    let zip = asset(&zip_name).ok_or(format!("release {tag} has no {zip_name}"))?;
    let sums = asset("SHA256SUMS").ok_or(format!("release {tag} has no SHA256SUMS"))?;
    Ok(Some(Status::Available {
        version: tag.trim_start_matches('v').to_string(),
        notes: v["body"].as_str().unwrap_or("").to_string(),
        zip,
        sums,
    }))
}

/// Check at launch and then once a day while `ui.check_updates` is on.
pub fn spawn_daily(shared: Arc<Shared>) {
    std::thread::Builder::new()
        .name("update".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(15));
            loop {
                if shared.cfg().ui.check_updates {
                    check(&shared);
                }
                std::thread::sleep(Duration::from_secs(24 * 3600));
            }
        })
        .expect("spawn update thread");
}

/// Download, verify and install the available update, then relaunch. Runs in the background.
pub fn install(shared: Arc<Shared>) {
    let Status::Available { version, zip, sums, .. } = shared.update.lock().unwrap().clone() else { return };
    std::thread::spawn(move || {
        let step = |m: &str| {
            *shared.update.lock().unwrap() = Status::Installing(m.into());
            shared.repaint();
        };
        let result = (|| -> Result<(), String> {
            step(&format!("downloading {version}…"));
            let a = agent();
            let bytes = a.get(&zip).call().map_err(|e| e.to_string())?.body_mut().with_config().limit(200 << 20).read_to_vec().map_err(|e| e.to_string())?;
            let sums = a.get(&sums).call().map_err(|e| e.to_string())?.body_mut().read_to_string().map_err(|e| e.to_string())?;
            step("verifying…");
            let want = sums
                .lines()
                .find(|l| l.ends_with(&format!("portal-{TARGET}.zip")))
                .and_then(|l| l.split_whitespace().next())
                .ok_or("checksum missing for this platform")?
                .to_lowercase();
            let got = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect::<String>();
            if got != want {
                return Err("checksum mismatch; update discarded".into());
            }
            step("installing…");
            let dir = std::env::temp_dir().join(format!("portal-update-{version}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let zip_path = dir.join("update.zip");
            std::fs::write(&zip_path, &bytes).map_err(|e| e.to_string())?;
            swap_and_relaunch(&dir, &zip_path)
        })();
        if let Err(e) = result {
            *shared.update.lock().unwrap() = Status::Failed(e);
            shared.repaint();
        }
    });
}

fn run(cmd: &mut std::process::Command) -> Result<(), String> {
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

#[cfg(target_os = "macos")]
fn swap_and_relaunch(dir: &Path, zip: &Path) -> Result<(), String> {
    run(std::process::Command::new("ditto").args(["-x", "-k"]).arg(zip).arg(dir))?;
    let new_app = dir.join("Portal.app");
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // Running from Portal.app/Contents/MacOS/portal: replace the whole bundle.
    let bundle: Option<PathBuf> = exe.ancestors().nth(3).filter(|p| p.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf);
    match bundle {
        Some(bundle) => {
            let old = bundle.with_extension("app.old");
            let _ = std::fs::remove_dir_all(&old);
            std::fs::rename(&bundle, &old).map_err(|e| format!("can't replace {}: {e}", bundle.display()))?;
            if let Err(e) = run(std::process::Command::new("ditto").arg(&new_app).arg(&bundle)) {
                let _ = std::fs::rename(&old, &bundle);
                return Err(e);
            }
            let _ = std::fs::remove_dir_all(&old);
            run(std::process::Command::new("open").arg("-n").arg(&bundle).args(["--args", "--after-update"]))?;
        }
        None => {
            let new_bin = new_app.join("Contents/MacOS/portal");
            replace_file(&exe, &new_bin)?;
            std::process::Command::new(&exe).arg("--after-update").spawn().map_err(|e| e.to_string())?;
        }
    }
    std::process::exit(0);
}

#[cfg(windows)]
fn swap_and_relaunch(dir: &Path, zip: &Path) -> Result<(), String> {
    run(std::process::Command::new("powershell").args(["-NoProfile", "-Command", "Expand-Archive", "-Force", "-Path"]).arg(zip).arg("-DestinationPath").arg(dir))?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    replace_file(&exe, &dir.join("portal.exe"))?;
    std::process::Command::new(&exe).arg("--after-update").spawn().map_err(|e| e.to_string())?;
    std::process::exit(0);
}

#[cfg(not(any(target_os = "macos", windows)))]
fn swap_and_relaunch(_dir: &Path, _zip: &Path) -> Result<(), String> {
    Err("self-update isn't supported on this platform".into())
}

/// Replace a (possibly running) executable: move it aside, then copy the new one in.
#[allow(dead_code)]
fn replace_file(exe: &Path, new: &Path) -> Result<(), String> {
    let old = exe.with_extension("old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).map_err(|e| format!("can't move {}: {e}", exe.display()))?;
    if let Err(e) = std::fs::copy(new, exe) {
        let _ = std::fs::rename(&old, exe);
        return Err(e.to_string());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(exe, std::fs::Permissions::from_mode(0o755));
    }
    Ok(())
}

/// Remove what a previous update left behind.
pub fn cleanup() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("old"));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn compares_versions() {
        assert!(super::newer("v0.10.0", "0.9.9"));
        assert!(!super::newer("v0.3.0", "0.3.0"));
        assert!(!super::newer("0.2.9", "0.3.0"));
    }
}
