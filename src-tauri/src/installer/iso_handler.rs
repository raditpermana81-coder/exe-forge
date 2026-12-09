use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use walkdir::WalkDir;

use crate::runner::find_executable_in_path;

/// Holds an active ISO mount (via `udisksctl`) or userspace extraction folder
/// and automatically cleans up when dropped.
pub struct IsoSession {
    pub root_dir: PathBuf,
    cleanup: IsoCleanup,
}

enum IsoCleanup {
    UdisksLoop { loop_dev: String },
    TempExtract { dir: PathBuf },
}

impl Drop for IsoSession {
    fn drop(&mut self) {
        match &self.cleanup {
            IsoCleanup::UdisksLoop { loop_dev } => {
                let _ = Command::new("udisksctl")
                    .args(["unmount", "-b", loop_dev, "--no-user-interaction"])
                    .status();
                let _ = Command::new("udisksctl")
                    .args(["loop-delete", "-b", loop_dev, "--no-user-interaction"])
                    .status();
            }
            IsoCleanup::TempExtract { dir } => {
                let _ = fs::remove_dir_all(dir);
            }
        }
    }
}

/// Checks whether at least one userspace Linux ISO mount/extraction tool is available.
pub fn has_iso_support() -> bool {
    ["udisksctl", "7z", "7zz", "bsdtar", "xorriso"]
        .iter()
        .any(|bin| find_executable_in_path(bin).is_some())
}

/// Mounts (preferred, zero-copy) or extracts an `.iso` file without requiring root privileges.
pub fn prepare_iso(iso_path: &Path, temp_base: &Path, job_id: &str) -> Result<IsoSession, String> {
    if !iso_path.is_file() {
        return Err(format!("File ISO tidak ditemukan: {}", iso_path.display()));
    }

    // Strategy 1: Zero-copy userspace mount via udisksctl (available on Ubuntu, Fedora, Arch, etc.)
    if find_executable_in_path("udisksctl").is_some() {
        if let Ok(session) = try_udisks_mount(iso_path) {
            return Ok(session);
        }
    }

    // Strategy 2: Extract in userspace via 7z / 7zz / bsdtar / xorriso
    let extract_dir = temp_base.join(format!("iso-{}", job_id));
    fs::create_dir_all(&extract_dir)
        .map_err(|e| format!("Gagal membuat folder sementara ISO: {}", e))?;

    if let Err(err) = extract_iso_userspace(iso_path, &extract_dir) {
        let _ = fs::remove_dir_all(&extract_dir);
        return Err(err);
    }

    Ok(IsoSession {
        root_dir: extract_dir.clone(),
        cleanup: IsoCleanup::TempExtract { dir: extract_dir },
    })
}

fn try_udisks_mount(iso_path: &Path) -> Result<IsoSession, String> {
    let loop_out = Command::new("udisksctl")
        .env("LC_ALL", "C")
        .args([
            "loop-setup",
            "-r",
            "-f",
            &iso_path.to_string_lossy(),
            "--no-user-interaction",
        ])
        .output()
        .map_err(|e| e.to_string())?;

    if !loop_out.status.success() {
        return Err(String::from_utf8_lossy(&loop_out.stderr).to_string());
    }

    let loop_stdout = String::from_utf8_lossy(&loop_out.stdout);
    let loop_dev = parse_udisks_loop_device(&loop_stdout)
        .ok_or_else(|| format!("Gagal membaca loop device dari udisksctl: {}", loop_stdout))?;

    let mount_out = Command::new("udisksctl")
        .env("LC_ALL", "C")
        .args(["mount", "-b", &loop_dev, "--no-user-interaction"])
        .output();

    let mount_out = match mount_out {
        Ok(out) if out.status.success() => out,
        _ => {
            let _ = Command::new("udisksctl")
                .args(["loop-delete", "-b", &loop_dev, "--no-user-interaction"])
                .status();
            return Err("udisksctl mount gagal".to_string());
        }
    };

    let mount_stdout = String::from_utf8_lossy(&mount_out.stdout);
    let Some(mount_point) = parse_udisks_mount_point(&mount_stdout) else {
        let _ = Command::new("udisksctl")
            .args(["unmount", "-b", &loop_dev, "--no-user-interaction"])
            .status();
        let _ = Command::new("udisksctl")
            .args(["loop-delete", "-b", &loop_dev, "--no-user-interaction"])
            .status();
        return Err(format!(
            "Gagal membaca mount point dari udisksctl: {}",
            mount_stdout
        ));
    };

    Ok(IsoSession {
        root_dir: PathBuf::from(mount_point),
        cleanup: IsoCleanup::UdisksLoop { loop_dev },
    })
}

fn extract_iso_userspace(iso_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let iso_str = iso_path.to_string_lossy().to_string();
    let dest_str = dest_dir.to_string_lossy().to_string();

    for bin in ["7z", "7zz"] {
        if find_executable_in_path(bin).is_some() {
            let out_flag = format!("-o{}", dest_str);
            let status = Command::new(bin)
                .args(["x", "-y", &out_flag, &iso_str])
                .status()
                .map_err(|e| e.to_string())?;
            if status.success() {
                return Ok(());
            }
        }
    }

    if find_executable_in_path("bsdtar").is_some() {
        let status = Command::new("bsdtar")
            .args(["-xf", &iso_str, "-C", &dest_str])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            return Ok(());
        }
    }

    if find_executable_in_path("xorriso").is_some() {
        let status = Command::new("xorriso")
            .args(["-osirrox", "on", "-indev", &iso_str, "-extract", "/", &dest_str])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            return Ok(());
        }
    }

    Err(
        "Tidak dapat membuka file .iso karena utilitas pembuka ISO (udisks2, 7z/p7zip, bsdtar, atau xorriso) tidak ditemukan di sistem Linux Anda."
            .to_string(),
    )
}

pub fn parse_udisks_loop_device(stdout: &str) -> Option<String> {
    stdout
        .split_whitespace()
        .map(|tok| tok.trim_end_matches('.'))
        .find(|tok| tok.starts_with("/dev/loop"))
        .map(|s| s.to_string())
}

pub fn parse_udisks_mount_point(stdout: &str) -> Option<String> {
    let idx = stdout.find(" at ")?;
    let rest = stdout[idx + 4..].trim();
    let cleaned = rest.trim_end_matches('.').trim();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_string())
    }
}

/// Searches the mounted/extracted ISO root for the main installer executable (`.exe` / `.msi`),
/// checking `autorun.inf` first and then ranking root-level installers.
pub fn find_iso_installer(iso_root: &Path) -> Result<PathBuf, String> {
    if let Some(autorun_exe) = check_autorun_inf(iso_root) {
        return Ok(autorun_exe);
    }

    let mut candidates: Vec<(i32, usize, u64, PathBuf)> = Vec::new();

    for entry in WalkDir::new(iso_root)
        .max_depth(3)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .unwrap_or_default();

        if ext != "exe" && ext != "msi" {
            continue;
        }

        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_lowercase();
        let rel = path
            .strip_prefix(iso_root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
            .to_lowercase();

        if rel.contains("$recycle.bin") || rel.contains("system volume information") {
            continue;
        }

        let depth = entry.depth();
        let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let mut score: i32 = 20;

        if depth == 1 {
            score += 45;
        } else if depth == 2 {
            score += 10;
        } else {
            score -= 15;
        }

        if name.starts_with("setup")
            || name.starts_with("install")
            || name.starts_with("autorun")
            || name.contains("installer")
        {
            score += 65;
        } else if ext == "msi" {
            score += 45;
        }

        if name.contains("redist")
            || name.contains("vcredist")
            || name.contains("dxsetup")
            || name.contains("directx")
            || name.contains("dotnet")
            || name.contains("unins")
            || name.contains("crash")
            || rel.contains("/redist")
            || rel.contains("/support")
            || rel.contains("/directx")
        {
            score -= 120;
        }

        candidates.push((score, depth, size, path.to_path_buf()));
    }

    candidates.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| b.2.cmp(&a.2))
    });

    candidates
        .into_iter()
        .next()
        .map(|(_, _, _, p)| p)
        .ok_or_else(|| {
            "Tidak ada file installer (.exe / .msi) yang ditemukan di dalam file .iso ini."
                .to_string()
        })
}

fn decode_autorun_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) && bytes.len() >= 4 {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn check_autorun_inf(iso_root: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(iso_root).ok()?;
    let autorun_path = entries
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("autorun.inf"))
        })?;

    let bytes = fs::read(&autorun_path).ok()?;
    let content = decode_autorun_bytes(&bytes);
    let rel_exe = parse_autorun_open(&content)?;
    resolve_case_insensitive_rel(iso_root, &rel_exe)
}

pub fn parse_autorun_open(content: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('[') {
            continue;
        }
        let lower = trimmed.to_lowercase();
        if lower.starts_with("open") {
            let (_, rhs) = trimmed.split_once('=')?;
            let val = rhs.trim();
            let exe_token = if let Some(stripped) = val.strip_prefix('"') {
                stripped.split('"').next().unwrap_or("")
            } else {
                // Split before optional flags while preserving `.exe`
                let lower_val = val.to_lowercase();
                if let Some(pos) = lower_val.find(".exe") {
                    &val[..pos + 4]
                } else if let Some(pos) = lower_val.find(".msi") {
                    &val[..pos + 4]
                } else {
                    val.split_whitespace().next().unwrap_or("")
                }
            };
            let normalized = exe_token.trim().replace('\\', "/");
            if !normalized.is_empty() {
                return Some(normalized);
            }
        }
    }
    None
}

fn resolve_case_insensitive_rel(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut current = root.to_path_buf();
    for segment in rel.split('/').filter(|s| !s.is_empty() && *s != ".") {
        let entries = fs::read_dir(&current).ok()?;
        let found = entries
            .flatten()
            .find(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case(segment))
            })?
            .path();
        current = found;
    }
    if current.is_file() {
        Some(current)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;

    #[test]
    fn test_parse_udisks_outputs() {
        assert_eq!(
            parse_udisks_loop_device("Mapped file /home/u/game.iso as /dev/loop14.\n").as_deref(),
            Some("/dev/loop14")
        );
        assert_eq!(
            parse_udisks_mount_point("Mounted /dev/loop14 at /run/media/u/GAME DISC.\n").as_deref(),
            Some("/run/media/u/GAME DISC")
        );
    }

    #[test]
    fn test_parse_autorun_open_variants() {
        let sample1 = "[autorun]\r\nopen=Setup\\GameSetup.exe /S\r\nicon=game.ico\r\n";
        assert_eq!(
            parse_autorun_open(sample1).as_deref(),
            Some("Setup/GameSetup.exe")
        );

        let sample2 = "[AutoRun]\nOPEN=\"Install Game.exe\" --quiet\n";
        assert_eq!(
            parse_autorun_open(sample2).as_deref(),
            Some("Install Game.exe")
        );
    }

    #[test]
    fn test_find_iso_installer_prefers_autorun_and_setup() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        fs::create_dir_all(root.join("Redist")).unwrap();
        File::create(root.join("Redist/vcredist_x64.exe")).unwrap();
        File::create(root.join("Setup.exe")).unwrap();

        let chosen = find_iso_installer(root).expect("should find Setup.exe");
        assert_eq!(chosen.file_name().unwrap(), "Setup.exe");

        // With autorun.inf pointing to nested launcher
        fs::create_dir_all(root.join("Bin")).unwrap();
        File::create(root.join("Bin/InstallerMain.exe")).unwrap();
        let mut ar = File::create(root.join("AUTORUN.INF")).unwrap();
        writeln!(ar, "[autorun]\nopen=bin\\installermain.exe").unwrap();

        let from_autorun = find_iso_installer(root).expect("autorun target");
        assert_eq!(from_autorun.file_name().unwrap(), "InstallerMain.exe");
    }

    #[test]
    fn test_decode_autorun_bytes_utf16le() {
        let text = "[autorun]\r\nopen=Setup\\Install.exe\r\n";
        let mut bytes = vec![0xFFu8, 0xFEu8];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let decoded = decode_autorun_bytes(&bytes);
        assert_eq!(
            parse_autorun_open(&decoded).as_deref(),
            Some("Setup/Install.exe")
        );
    }
}
