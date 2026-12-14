use crate::models::{DownloadProgressEvent, UpdateInfo};
use futures_util::StreamExt;
use reqwest::Client;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter};
use thiserror::Error;
use tokio::fs::File;
use tokio::io::AsyncWriteExt;

#[derive(Debug, Error)]
pub enum UpdaterError {
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("No APK asset found in release")]
    NoApkAsset,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

fn parse_semver(version: &str) -> (u64, u64, u64) {
    let clean = version.trim().trim_start_matches('v');
    let mut parts = clean.split('.').map(|s| s.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub async fn check_github_update(
    github_repo: &str,
    current_version: &str,
) -> Result<UpdateInfo, UpdaterError> {
    let url = format!(
        "https://api.github.com/repos/{}/releases/latest",
        github_repo.trim()
    );
    let client = Client::builder()
        .user_agent("KatsuoFlix-Updater/0.1.0")
        .build()?;

    let release: GithubRelease = client.get(&url).send().await?.error_for_status()?.json().await?;
    let latest_clean = release.tag_name.trim_start_matches('v').to_string();
    let has_update = parse_semver(&latest_clean) > parse_semver(current_version);

    let apk_asset = release
        .assets
        .into_iter()
        .find(|a| a.name.to_lowercase().ends_with(".apk"));

    Ok(UpdateInfo {
        has_update,
        current_version: current_version.to_string(),
        latest_version: latest_clean,
        release_notes: release.body.unwrap_or_default(),
        apk_download_url: apk_asset.as_ref().map(|a| a.browser_download_url.clone()),
        apk_file_name: apk_asset.as_ref().map(|a| a.name.clone()),
        apk_size_bytes: apk_asset.map(|a| a.size),
    })
}

pub async fn download_apk_with_progress(
    app: &AppHandle,
    download_url: &str,
    updates_dir: &Path,
    file_name: &str,
) -> Result<PathBuf, UpdaterError> {
    if download_url.is_empty() {
        return Err(UpdaterError::NoApkAsset);
    }

    let client = Client::builder()
        .user_agent("KatsuoFlix-Updater/0.1.0")
        .build()?;

    let resp = client.get(download_url).send().await?.error_for_status()?;
    let total_bytes = resp.content_length().unwrap_or(0);

    tokio::fs::create_dir_all(updates_dir).await?;
    let target_path = updates_dir.join(file_name);
    let mut file = File::create(&target_path).await?;
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res?;
        file.write_all(&chunk).await?;
        downloaded += chunk.len() as u64;

        let percent = if total_bytes > 0 {
            (downloaded as f64 / total_bytes as f64) * 100.0
        } else {
            0.0
        };

        let _ = app.emit(
            "update-download-progress",
            DownloadProgressEvent {
                downloaded_bytes: downloaded,
                total_bytes,
                percent,
            },
        );
    }

    file.flush().await?;
    Ok(target_path)
}
