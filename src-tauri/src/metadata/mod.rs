pub mod desktop_entry;

use std::fs;
use std::path::Path;
use std::time::Duration;

use chrono::Utc;
use reqwest::Client;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct SgdbSearchResponse {
    success: bool,
    data: Vec<SgdbGame>,
}

#[derive(Debug, Deserialize)]
struct SgdbGame {
    id: u64,
    #[allow(dead_code)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct SgdbGridsResponse {
    success: bool,
    data: Vec<SgdbGrid>,
}

#[derive(Debug, Deserialize)]
struct SgdbGrid {
    url: String,
    mime: Option<String>,
}

/// Fetches a 600x900 (or fallback) game cover art image from SteamGridDB API v2
/// and caches it locally under `~/.local/share/exeforge/covers/`.
pub async fn fetch_steamgriddb_cover(
    game_name: &str,
    api_key: &str,
    covers_dir: &Path,
    game_id: &str,
) -> Result<Option<String>, String> {
    let key = api_key.trim();
    if key.is_empty() || game_name.trim().is_empty() {
        return Ok(None);
    }

    let client = Client::builder()
        .user_agent("ExeForge/0.1.0")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;

    let encoded = urlencoding::encode(game_name.trim());
    let search_url = format!(
        "https://www.steamgriddb.com/api/v2/search/autocomplete/{}",
        encoded
    );

    let search_resp = client
        .get(&search_url)
        .bearer_auth(key)
        .send()
        .await
        .map_err(|e| format!("Gagal menghubungi SteamGridDB: {}", e))?;

    if !search_resp.status().is_success() {
        return Err(format!(
            "SteamGridDB search error: HTTP {}",
            search_resp.status()
        ));
    }

    let search_json: SgdbSearchResponse = search_resp
        .json()
        .await
        .map_err(|e| format!("Gagal mem-parse hasil SteamGridDB: {}", e))?;

    if !search_json.success || search_json.data.is_empty() {
        return Ok(None);
    }

    let sgdb_id = search_json.data[0].id;
    let preferred_url = format!(
        "https://www.steamgriddb.com/api/v2/grids/game/{}?dimensions=600x900,342x482&types=static",
        sgdb_id
    );

    let mut grids = fetch_grids_list(&client, key, &preferred_url).await?;
    if grids.is_empty() {
        let fallback_url = format!(
            "https://www.steamgriddb.com/api/v2/grids/game/{}?types=static",
            sgdb_id
        );
        grids = fetch_grids_list(&client, key, &fallback_url).await?;
    }

    let Some(grid) = grids.into_iter().next() else {
        return Ok(None);
    };

    let img_resp = client
        .get(&grid.url)
        .send()
        .await
        .map_err(|e| format!("Gagal mengunduh cover art: {}", e))?;

    if !img_resp.status().is_success() {
        return Ok(None);
    }

    let ext = infer_image_ext(&grid.url, grid.mime.as_deref());
    let bytes = img_resp
        .bytes()
        .await
        .map_err(|e| format!("Gagal membaca bytes gambar cover: {}", e))?;

    fs::create_dir_all(covers_dir).map_err(|e| e.to_string())?;
    remove_old_covers(covers_dir, game_id);
    let dest = covers_dir.join(format!(
        "{}-{}.{}",
        game_id,
        Utc::now().timestamp_millis(),
        ext
    ));
    fs::write(&dest, &bytes).map_err(|e| format!("Gagal menyimpan cover art: {}", e))?;

    Ok(Some(dest.to_string_lossy().to_string()))
}

/// Removes previous cached cover files for `game_id` inside `covers_dir` (cache-busting safety).
pub fn remove_old_covers(covers_dir: &Path, game_id: &str) {
    let prefix_hyphen = format!("{}-", game_id);
    let prefix_dot = format!("{}.", game_id);
    if let Ok(entries) = fs::read_dir(covers_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    if name.starts_with(&prefix_hyphen) || name.starts_with(&prefix_dot) {
                        let _ = fs::remove_file(p);
                    }
                }
            }
        }
    }
}

async fn fetch_grids_list(client: &Client, api_key: &str, url: &str) -> Result<Vec<SgdbGrid>, String> {
    let resp = client
        .get(url)
        .bearer_auth(api_key)
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Ok(Vec::new());
    }

    let parsed: SgdbGridsResponse = resp.json().await.map_err(|e| e.to_string())?;
    if parsed.success {
        Ok(parsed.data)
    } else {
        Ok(Vec::new())
    }
}

fn infer_image_ext(url: &str, mime: Option<&str>) -> &'static str {
    if let Some(m) = mime {
        if m.contains("jpeg") || m.contains("jpg") {
            return "jpg";
        }
        if m.contains("webp") {
            return "webp";
        }
        if m.contains("png") {
            return "png";
        }
    }
    let lower = url.to_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "jpg"
    } else if lower.ends_with(".webp") {
        "webp"
    } else {
        "png"
    }
}
