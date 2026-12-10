use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::commands::files::save_image_bytes;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkGame {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkImage {
    pub id: i64,
    pub url: String,
    pub thumb: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkOptions {
    pub cover: Vec<ArtworkImage>,
    pub banner: Vec<ArtworkImage>,
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    data: Vec<ArtworkGame>,
}

#[derive(Debug, Deserialize)]
struct AssetResponse {
    #[serde(default)]
    data: Vec<ArtworkImage>,
}

fn api_error(status: reqwest::StatusCode) -> String {
    match status.as_u16() {
        401 | 403 => "SteamGridDB rejected the API key. Check it in Settings.".into(),
        404 => "Nothing was found for that game.".into(),
        429 => "SteamGridDB rate limit reached. Try again in a minute.".into(),
        other => format!("SteamGridDB returned an error ({other})."),
    }
}

fn client(key: &str) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Could not prepare the artwork request: {e}"))
        .and_then(|client| {
            if key.trim().is_empty() {
                Err("Add a SteamGridDB API key in Settings first.".into())
            } else {
                Ok(client)
            }
        })
}

#[tauri::command]
pub async fn search_artwork(name: String, api_key: String) -> Result<Vec<ArtworkGame>, String> {
    let client = client(&api_key)?;
    let url = format!(
        "https://www.steamgriddb.com/api/v2/search/autocomplete/{}",
        urlencoding(&name)
    );
    let response = client
        .get(url)
        .bearer_auth(api_key.trim())
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("Could not reach SteamGridDB: {e}"))?;
    if !response.status().is_success() {
        return Err(api_error(response.status()));
    }
    let parsed: SearchResponse = response
        .json()
        .await
        .map_err(|e| format!("Could not read the artwork results: {e}"))?;
    Ok(parsed.data)
}

#[tauri::command]
pub async fn artwork_for_game(id: i64, api_key: String) -> Result<ArtworkOptions, String> {
    let client = client(&api_key)?;

    let cover = fetch_assets(
        &client,
        &api_key,
        "grids",
        format!(
            "https://www.steamgriddb.com/api/v2/grids/{id}?mimes=image/png,image/jpeg&types=static"
        ),
    )
    .await?;
    let banner = fetch_assets(
        &client,
        &api_key,
        "heroes",
        format!("https://www.steamgriddb.com/api/v2/heroes/{id}?mimes=image/png,image/jpeg&types=static"),
    )
    .await?;

    Ok(ArtworkOptions { cover, banner })
}

async fn fetch_assets(
    client: &reqwest::Client,
    api_key: &str,
    endpoint: &str,
    url: String,
) -> Result<Vec<ArtworkImage>, String> {
    let response = client
        .get(url)
        .bearer_auth(api_key.trim())
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("Could not reach SteamGridDB: {e}"))?;
    if !response.status().is_success() {
        return Err(api_error(response.status()));
    }
    let parsed: AssetResponse = response
        .json()
        .await
        .map_err(|e| format!("Could not read {endpoint}: {e}"))?;
    Ok(parsed.data)
}

#[tauri::command]
pub async fn download_artwork(
    url: String,
    kind: String,
    api_key: String,
    app: AppHandle,
) -> Result<String, String> {
    let client = client(&api_key)?;
    let response = client
        .get(&url)
        .bearer_auth(api_key.trim())
        .send()
        .await
        .map_err(|e| format!("Could not download the image: {e}"))?;
    if !response.status().is_success() {
        return Err(api_error(response.status()));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("Could not read the downloaded image: {e}"))?;
    let extension = url
        .split('?')
        .next()
        .and_then(|part| part.rsplit('.').next())
        .filter(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp"
            )
        })
        .unwrap_or("png");
    let extension = if extension.eq_ignore_ascii_case("jpeg") {
        "jpg"
    } else {
        extension
    };
    save_image_bytes(&app, &kind, &bytes, extension)
}

fn urlencoding(input: &str) -> String {
    let mut out = String::new();
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
