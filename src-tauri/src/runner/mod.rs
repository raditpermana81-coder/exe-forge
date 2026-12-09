use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use flate2::read::GzDecoder;
use futures_util::StreamExt;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tar::Archive;
use tauri::{AppHandle, Emitter};
use walkdir::WalkDir;

use crate::db::{Database, Runner};
use crate::paths::AppPaths;

const GE_PROTON_RELEASES_URL: &str =
    "https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases?per_page=12";
const UMU_RELEASES_URL: &str =
    "https://api.github.com/repos/Open-Wine-Components/umu-launcher/releases?per_page=8";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteRelease {
    pub tag_name: String,
    pub name: String,
    pub kind: String, // "ge-proton" | "umu"
    pub download_url: String,
    pub asset_name: String,
    pub size_bytes: u64,
    pub published_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunnerBootstrapStatus {
    pub has_umu: bool,
    pub umu_path: Option<String>,
    pub has_proton: bool,
    pub default_proton: Option<Runner>,
    pub needs_bootstrap: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadProgressEvent {
    pub runner_name: String,
    pub kind: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub percent: f64,
    pub stage: String, // "downloading" | "extracting" | "completed" | "error"
    pub message: String,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    name: Option<String>,
    published_at: Option<String>,
    prerelease: bool,
    draft: bool,
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

fn github_client() -> Result<Client, String> {
    Client::builder()
        .user_agent("ExeForge/0.1.0 (Linux Tauri App)")
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Gagal membuat HTTP client: {}", e))
}

/// Fetches available GE-Proton and UMU-Launcher releases from GitHub.
pub async fn fetch_available_releases(kind: &str) -> Result<Vec<RemoteRelease>, String> {
    let client = github_client()?;
    let url = match kind {
        "ge-proton" => GE_PROTON_RELEASES_URL,
        "umu" => UMU_RELEASES_URL,
        other => return Err(format!("Jenis runner tidak dikenal: {}", other)),
    };

    let resp = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| format!("Gagal menghubungi GitHub API: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!(
            "GitHub API mengembalikan status {}",
            resp.status()
        ));
    }

    let releases: Vec<GitHubRelease> = resp
        .json()
        .await
        .map_err(|e| format!("Gagal membaca JSON rilis GitHub: {}", e))?;

    let mut items = Vec::new();
    for rel in releases {
        if rel.draft || rel.prerelease {
            continue;
        }
        let chosen = match kind {
            "ge-proton" => rel.assets.iter().find(|a| {
                a.name.ends_with(".tar.gz")
                    && !a.name.contains("aarch64")
                    && !a.name.contains("arm64")
            }),
            "umu" => rel
                .assets
                .iter()
                .find(|a| a.name.ends_with("-zipapp.tar"))
                .or_else(|| {
                    rel.assets
                        .iter()
                        .find(|a| a.name.ends_with(".tar.gz") || a.name.ends_with(".tar"))
                }),
            _ => None,
        };

        if let Some(asset) = chosen {
            items.push(RemoteRelease {
                tag_name: rel.tag_name.clone(),
                name: rel.name.unwrap_or_else(|| rel.tag_name.clone()),
                kind: kind.to_string(),
                download_url: asset.browser_download_url.clone(),
                asset_name: asset.name.clone(),
                size_bytes: asset.size,
                published_at: rel.published_at.unwrap_or_default(),
            });
        }
    }

    Ok(items)
}

/// Marks whether a runner is managed inside ExeForge's own `runners_dir` (and thus removable).
pub fn annotate_runner_managed(runner: &mut Runner, paths: &AppPaths) {
    runner.is_managed = Path::new(&runner.install_path).starts_with(&paths.runners_dir);
}

/// Marks `is_managed` across a slice of runners.
pub fn annotate_managed_runners(runners: &mut [Runner], paths: &AppPaths) {
    for r in runners.iter_mut() {
        annotate_runner_managed(r, paths);
    }
}

/// Checks local & system paths for `umu-run` and installed GE-Proton runners.
/// Also discovers pre-existing Steam compatibility tools if none are registered yet.
pub fn check_bootstrap_status(db: &Database, paths: &AppPaths) -> Result<RunnerBootstrapStatus, String> {
    discover_local_runners(db, paths)?;

    let umu_path = resolve_umu_binary(db, paths).map(|p| p.to_string_lossy().to_string());
    let mut default_proton = db.get_default_runner("ge-proton")?;
    if let Some(ref mut r) = default_proton {
        annotate_runner_managed(r, paths);
    }

    let has_umu = umu_path.is_some();
    let has_proton = default_proton
        .as_ref()
        .is_some_and(|r| Path::new(&r.install_path).exists());

    Ok(RunnerBootstrapStatus {
        has_umu,
        umu_path,
        has_proton,
        default_proton,
        needs_bootstrap: !has_umu || !has_proton,
    })
}

/// Scans `~/.local/share/exeforge/runners`, `~/.local/share/Steam/compatibilitytools.d`,
/// and `/usr/share/steam/compatibilitytools.d` to prune missing runners and register
/// any valid GE-Proton or UMU installations not yet in SQLite.
pub fn discover_local_runners(db: &Database, paths: &AppPaths) -> Result<(), String> {
    let mut removed_kinds: Vec<String> = Vec::new();
    for r in db.list_runners()? {
        if !Path::new(&r.install_path).exists() {
            let _ = db.delete_runner(&r.id);
            if !removed_kinds.contains(&r.kind) {
                removed_kinds.push(r.kind);
            }
        }
    }

    if !removed_kinds.is_empty() {
        let remaining = db.list_runners()?;
        for kind in removed_kinds {
            let kind_runners: Vec<&Runner> =
                remaining.iter().filter(|r| r.kind == kind).collect();
            if !kind_runners.is_empty() && !kind_runners.iter().any(|r| r.is_default) {
                let _ = db.set_default_runner(&kind_runners[0].id);
            }
        }
    }

    let mut existing = db.list_runners()?;
    let mut seen_canonical: HashSet<PathBuf> = existing
        .iter()
        .map(|r| {
            let p = PathBuf::from(&r.install_path);
            fs::canonicalize(&p).unwrap_or(p)
        })
        .collect();

    // Scan ExeForge runners directory for GE-Proton* and umu-run
    if paths.runners_dir.exists() {
        if let Ok(entries) = fs::read_dir(&paths.runners_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() && path.join("proton").exists() {
                    let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                    let name = entry.file_name().to_string_lossy().to_string();
                    if !existing.iter().any(|r| r.id == name)
                        && seen_canonical.insert(canonical)
                    {
                        let has_default_proton = db.get_default_runner("ge-proton")?.is_some();
                        let runner = Runner {
                            id: name.clone(),
                            name,
                            kind: "ge-proton".to_string(),
                            install_path: path.to_string_lossy().to_string(),
                            is_default: !has_default_proton,
                            is_managed: true,
                        };
                        if db.upsert_runner(&runner).is_ok() {
                            existing.push(runner);
                        }
                    }
                }
            }
        }

        if let Some(umu_bin) = find_umu_in_dir(&paths.runners_dir) {
            if !existing.iter().any(|r| r.kind == "umu") {
                let runner = Runner {
                    id: "umu-local".to_string(),
                    name: "UMU-Launcher (Local)".to_string(),
                    kind: "umu".to_string(),
                    install_path: umu_bin.to_string_lossy().to_string(),
                    is_default: true,
                    is_managed: true,
                };
                if db.upsert_runner(&runner).is_ok() {
                    existing.push(runner);
                }
            }
        }
    }

    // Also inspect user, Flatpak & system Steam compatibilitytools.d and Steam Proton installs
    let mut compat_dirs: Vec<(PathBuf, bool)> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        compat_dirs.push((home.join(".local/share/Steam/compatibilitytools.d"), false));
        compat_dirs.push((home.join(".steam/root/compatibilitytools.d"), false));
        compat_dirs.push((
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/compatibilitytools.d"),
            false,
        ));
        compat_dirs.push((home.join(".local/share/Steam/steamapps/common"), true));
    }
    compat_dirs.push((PathBuf::from("/usr/share/steam/compatibilitytools.d"), false));

    for (steam_compat, proton_prefix_only) in compat_dirs {
        if !steam_compat.exists() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(steam_compat) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() && path.join("proton").exists() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if proton_prefix_only && !name.starts_with("Proton") {
                        continue;
                    }
                    let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                    let install_path = path.to_string_lossy().to_string();
                    if existing
                        .iter()
                        .any(|r| r.id == name || r.install_path == install_path)
                        || !seen_canonical.insert(canonical)
                    {
                        continue;
                    }
                    let has_default_proton = db.get_default_runner("ge-proton")?.is_some();
                    let runner = Runner {
                        id: name.clone(),
                        name,
                        kind: "ge-proton".to_string(),
                        install_path,
                        is_default: !has_default_proton,
                        is_managed: false,
                    };
                    if db.upsert_runner(&runner).is_ok() {
                        existing.push(runner);
                    }
                }
            }
        }
    }

    Ok(())
}

/// Resolves the `umu-run` executable path (DB managed first, then local runner dir, then system PATH).
pub fn resolve_umu_binary(db: &Database, paths: &AppPaths) -> Option<PathBuf> {
    if let Ok(Some(umu)) = db.get_default_runner("umu") {
        let p = PathBuf::from(&umu.install_path);
        if p.is_file() {
            return Some(p);
        }
        if p.is_dir() {
            if let Some(found) = find_umu_in_dir(&p) {
                return Some(found);
            }
        }
    }

    if let Some(found) = find_umu_in_dir(&paths.runners_dir) {
        return Some(found);
    }

    find_executable_in_path("umu-run").or_else(|| {
        dirs::home_dir()
            .map(|h| h.join(".local/bin/umu-run"))
            .filter(|p| p.is_file())
    })
}

pub fn find_executable_in_path(bin_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(bin_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_umu_in_dir(dir: &Path) -> Option<PathBuf> {
    for entry in WalkDir::new(dir).max_depth(4).into_iter().flatten() {
        if entry.file_type().is_file() && entry.file_name() == "umu-run" {
            return Some(entry.into_path());
        }
    }
    None
}

fn emit_progress(app: Option<&AppHandle>, payload: DownloadProgressEvent) {
    if let Some(handle) = app {
        let _ = handle.emit("download-progress", payload);
    }
}

/// Downloads and extracts a GE-Proton or UMU-Launcher release archive with live progress events.
pub async fn download_and_install_release(
    app: Option<&AppHandle>,
    db: &Database,
    paths: &AppPaths,
    release: RemoteRelease,
) -> Result<Runner, String> {
    paths.ensure_dirs()?;
    let client = github_client()?;

    emit_progress(
        app,
        DownloadProgressEvent {
            runner_name: release.tag_name.clone(),
            kind: release.kind.clone(),
            downloaded: 0,
            total: Some(release.size_bytes),
            percent: 0.0,
            stage: "downloading".to_string(),
            message: format!("Mengunduh {}...", release.asset_name),
        },
    );

    let archive_path = paths.runners_dir.join(format!("{}.tmp", release.asset_name));
    let emit_error = |err_msg: String, downloaded: u64, total: Option<u64>| -> String {
        let _ = fs::remove_file(&archive_path);
        emit_progress(
            app,
            DownloadProgressEvent {
                runner_name: release.tag_name.clone(),
                kind: release.kind.clone(),
                downloaded,
                total,
                percent: 0.0,
                stage: "error".to_string(),
                message: err_msg.clone(),
            },
        );
        err_msg
    };

    let resp = match client.get(&release.download_url).send().await {
        Ok(r) => r,
        Err(e) => return Err(emit_error(format!("Gagal memulai unduhan: {}", e), 0, Some(release.size_bytes))),
    };

    if !resp.status().is_success() {
        return Err(emit_error(
            format!("Gagal mengunduh aset (HTTP {})", resp.status()),
            0,
            Some(release.size_bytes),
        ));
    }

    let total = resp.content_length().or(Some(release.size_bytes));
    let mut out_file = match File::create(&archive_path) {
        Ok(f) => f,
        Err(e) => {
            return Err(emit_error(
                format!("Gagal membuat file sementara: {}", e),
                0,
                total,
            ))
        }
    };

    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut last_percent_bucket: u64 = 0;

    while let Some(chunk_res) = stream.next().await {
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                return Err(emit_error(
                    format!("Error saat mengunduh: {}", e),
                    downloaded,
                    total,
                ))
            }
        };
        if let Err(e) = out_file.write_all(&chunk) {
            drop(out_file);
            return Err(emit_error(
                format!("Gagal menulis file sementara: {}", e),
                downloaded,
                total,
            ));
        }
        downloaded += chunk.len() as u64;

        let pct = total
            .filter(|&t| t > 0)
            .map(|t| ((downloaded as f64 / t as f64) * 100.0).min(100.0))
            .unwrap_or(0.0);

        let bucket = pct as u64;
        if bucket > last_percent_bucket || downloaded == total.unwrap_or(0) {
            last_percent_bucket = bucket;
            emit_progress(
                app,
                DownloadProgressEvent {
                    runner_name: release.tag_name.clone(),
                    kind: release.kind.clone(),
                    downloaded,
                    total,
                    percent: pct,
                    stage: "downloading".to_string(),
                    message: format!("Mengunduh {} ({:.1}%)", release.tag_name, pct),
                },
            );
        }
    }
    drop(out_file);

    emit_progress(
        app,
        DownloadProgressEvent {
            runner_name: release.tag_name.clone(),
            kind: release.kind.clone(),
            downloaded,
            total,
            percent: 100.0,
            stage: "extracting".to_string(),
            message: format!("Mengekstrak {}...", release.asset_name),
        },
    );

    let archive_clone = archive_path.clone();
    let asset_name = release.asset_name.clone();
    let kind_clone = release.kind.clone();
    let tag_clone = release.tag_name.clone();
    let runners_dir = paths.runners_dir.clone();

    let installed_path = match tokio::task::spawn_blocking(move || -> Result<PathBuf, String> {
        let extract_target = if kind_clone == "umu" {
            runners_dir.join("umu-launcher")
        } else {
            runners_dir.clone()
        };
        fs::create_dir_all(&extract_target).map_err(|e| e.to_string())?;

        extract_tar_archive(&archive_clone, &extract_target, &asset_name)?;
        let _ = fs::remove_file(&archive_clone);

        if kind_clone == "umu" {
            let umu_bin = find_umu_in_dir(&extract_target).ok_or_else(|| {
                "Arsip umu-launcher berhasil diekstrak tetapi binary 'umu-run' tidak ditemukan."
                    .to_string()
            })?;
            make_executable(&umu_bin)?;
            Ok(umu_bin)
        } else {
            // Find extracted GE-Proton directory containing the `proton` script
            let direct = extract_target.join(&tag_clone);
            if direct.join("proton").exists() {
                make_executable(&direct.join("proton"))?;
                return Ok(direct);
            }
            for entry in fs::read_dir(&extract_target).map_err(|e| e.to_string())? {
                let p = entry.map_err(|e| e.to_string())?.path();
                if p.is_dir()
                    && p.join("proton").exists()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.contains(&tag_clone) || n.starts_with("GE-Proton"))
                {
                    make_executable(&p.join("proton"))?;
                    return Ok(p);
                }
            }
            Err("Folder GE-Proton yang valid tidak ditemukan setelah ekstraksi.".to_string())
        }
    })
    .await
    {
        Ok(Ok(path)) => path,
        Ok(Err(err)) => return Err(emit_error(err, downloaded, total)),
        Err(e) => return Err(emit_error(format!("Task ekstraksi gagal: {}", e), downloaded, total)),
    };

    let is_first_of_kind = db.get_default_runner(&release.kind)?.is_none();
    let runner_id = if release.kind == "umu" {
        format!("umu-{}", release.tag_name)
    } else {
        release.tag_name.clone()
    };

    let runner = Runner {
        id: runner_id,
        name: release.tag_name.clone(),
        kind: release.kind.clone(),
        install_path: installed_path.to_string_lossy().to_string(),
        is_default: is_first_of_kind || release.kind == "umu",
        is_managed: true,
    };

    db.upsert_runner(&runner)?;

    emit_progress(
        app,
        DownloadProgressEvent {
            runner_name: release.tag_name.clone(),
            kind: release.kind,
            downloaded,
            total,
            percent: 100.0,
            stage: "completed".to_string(),
            message: format!("{} siap digunakan.", release.tag_name),
        },
    );

    Ok(runner)
}

/// Extracts `.tar.gz` or `.tar` safely (rejecting path traversal components).
fn extract_tar_archive(archive_path: &Path, dest_dir: &Path, asset_name: &str) -> Result<(), String> {
    let file = File::open(archive_path).map_err(|e| format!("Gagal membuka arsip: {}", e))?;
    if asset_name.ends_with(".tar.gz") || asset_name.ends_with(".tgz") {
        let gz = GzDecoder::new(file);
        let mut archive = Archive::new(gz);
        unpack_safe(&mut archive, dest_dir)
    } else {
        let mut archive = Archive::new(file);
        unpack_safe(&mut archive, dest_dir)
    }
}

fn unpack_safe<R: std::io::Read>(archive: &mut Archive<R>, dest_dir: &Path) -> Result<(), String> {
    for entry_res in archive
        .entries()
        .map_err(|e| format!("Gagal membaca entri arsip tar: {}", e))?
    {
        let mut entry = entry_res.map_err(|e| format!("Entri tar rusak: {}", e))?;
        let rel_path = entry
            .path()
            .map_err(|e| format!("Path tar tidak valid: {}", e))?
            .into_owned();
        if rel_path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir))
        {
            return Err(format!(
                "Path arsip tidak aman ditolak: {}",
                rel_path.display()
            ));
        }
        entry
            .unpack_in(dest_dir)
            .map_err(|e| format!("Gagal mengekstrak '{}': {}", rel_path.display(), e))?;
    }
    Ok(())
}

fn make_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path)
            .map_err(|e| e.to_string())?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Automatically downloads latest UMU-Launcher and/or GE-Proton when missing.
pub async fn bootstrap_missing_runners(
    app: Option<&AppHandle>,
    db: &Database,
    paths: &AppPaths,
) -> Result<RunnerBootstrapStatus, String> {
    let status = check_bootstrap_status(db, paths)?;

    if !status.has_umu {
        let releases = fetch_available_releases("umu").await?;
        if let Some(latest) = releases.into_iter().next() {
            download_and_install_release(app, db, paths, latest).await?;
        } else {
            return Err("Tidak ada rilis UMU-Launcher yang tersedia di GitHub.".to_string());
        }
    }

    if !status.has_proton {
        let releases = fetch_available_releases("ge-proton").await?;
        if let Some(latest) = releases.into_iter().next() {
            download_and_install_release(app, db, paths, latest).await?;
        } else {
            return Err("Tidak ada rilis GE-Proton yang tersedia di GitHub.".to_string());
        }
    }

    check_bootstrap_status(db, paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_discover_local_runners_prunes_stale_and_promotes_default() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_dir(tmp.path());
        paths.ensure_dirs().unwrap();
        let db = Database::open_in_memory().unwrap();

        let valid_proton = paths.runners_dir.join("GE-Proton9-27");
        fs::create_dir_all(&valid_proton).unwrap();
        File::create(valid_proton.join("proton")).unwrap();

        db.upsert_runner(&Runner {
            id: "GE-Proton-Missing".to_string(),
            name: "GE-Proton-Missing".to_string(),
            kind: "ge-proton".to_string(),
            install_path: tmp.path().join("does-not-exist").to_string_lossy().to_string(),
            is_default: true,
            is_managed: true,
        })
        .unwrap();

        db.upsert_runner(&Runner {
            id: "GE-Proton9-27".to_string(),
            name: "GE-Proton9-27".to_string(),
            kind: "ge-proton".to_string(),
            install_path: valid_proton.to_string_lossy().to_string(),
            is_default: false,
            is_managed: true,
        })
        .unwrap();

        discover_local_runners(&db, &paths).unwrap();

        let runners = db.list_runners().unwrap();
        assert!(runners.iter().all(|r| r.id != "GE-Proton-Missing"));
        let kept = runners
            .iter()
            .find(|r| r.id == "GE-Proton9-27")
            .expect("valid runner kept");
        assert!(kept.is_default);
    }
}
