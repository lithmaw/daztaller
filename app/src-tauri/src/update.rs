//! Replaces the running .exe with the latest release. The app has no installer, so Tauri's own updater doesn't fit.

use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use sha2::{Digest, Sha256};

const LATEST: &str = "https://api.github.com/repos/lithmaw/daztaller/releases/latest";
const ASSET: &str = "Daztaller.exe";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Runs the curl that comes with Windows 10 and 11.
fn curl(args: &[&str]) -> Result<Vec<u8>, String> {
    let exe = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join(r"System32\curl.exe");
    let out = Command::new(exe)
        .args(["-fsSL", "--proto", "=https", "--connect-timeout", "15", "--max-time", "600"])
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() { Ok(out.stdout) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

/// The download address and SHA-256 of the app in GitHub's answer.
fn find_asset(release: &[u8]) -> Option<(String, String)> {
    let release: serde_json::Value = serde_json::from_slice(release).ok()?;
    let asset = release["assets"].as_array()?.iter().find(|a| a["name"] == ASSET)?;
    let hash = asset["digest"].as_str()?.strip_prefix("sha256:")?;
    Some((asset["browser_download_url"].as_str()?.into(), hash.into()))
}

fn sha256(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn with_suffix(exe: &Path, suffix: &str) -> PathBuf {
    let mut p = exe.as_os_str().to_owned();
    p.push(suffix);
    p.into()
}

/// Windows can't overwrite a running .exe, but it can rename it.
fn swap(exe: &Path, new: &Path) -> io::Result<()> {
    let old = with_suffix(exe, ".old");
    fs::rename(exe, &old)?;
    fs::rename(new, exe).inspect_err(|_| {
        let _ = fs::rename(&old, exe);
    })
}

/// Downloads the latest release and puts it in place of `exe`. The running app is not affected until it restarts.
pub fn install_latest(exe: &Path) -> Result<(), String> {
    let (url, hash) = find_asset(&curl(&[LATEST])?).ok_or("The latest release has no app to download")?;
    let new = with_suffix(exe, ".new");
    let result = curl(&["-o", &new.to_string_lossy(), &url])
        .and_then(|_| fs::read(&new).map_err(|e| e.to_string()))
        .and_then(|data| if sha256(&data).eq_ignore_ascii_case(&hash) { Ok(()) } else { Err("The download is damaged".into()) })
        .and_then(|_| swap(exe, &new).map_err(|e| e.to_string()));
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

/// Removes the version that was replaced. It may still be closing, so this tries for a while.
pub fn remove_old(exe: &Path) {
    let old = with_suffix(exe, ".old");
    std::thread::spawn(move || {
        for _ in 0..20 {
            if !old.exists() || fs::remove_file(&old).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_app_in_a_release() {
        let json = br#"{"assets":[{"name":"NOTICES.txt","digest":"sha256:00","browser_download_url":"https://x/n"},
            {"name":"Daztaller.exe","digest":"sha256:ab","browser_download_url":"https://x/d"}]}"#;
        assert_eq!(find_asset(json), Some(("https://x/d".into(), "ab".into())));
        assert_eq!(find_asset(br#"{"assets":[]}"#), None);
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn a_running_exe_is_replaced_and_a_failed_swap_undone() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("App.exe");
        let new = with_suffix(&exe, ".new");
        fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        let mut running = Command::new(&exe).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();

        assert!(swap(&exe, &new).is_err()); // there is no new file
        assert!(exe.exists());

        fs::write(&new, b"new").unwrap();
        swap(&exe, &new).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        running.kill().unwrap();
        running.wait().unwrap();
    }

    /// Needs the internet: cargo test -- --ignored
    #[test]
    #[ignore]
    fn installs_the_real_release() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Daztaller.exe");
        fs::write(&exe, b"old").unwrap();
        install_latest(&exe).unwrap();
        assert!(fs::read(&exe).unwrap().starts_with(b"MZ"));
        assert_eq!(fs::read(with_suffix(&exe, ".old")).unwrap(), b"old");
    }
}
