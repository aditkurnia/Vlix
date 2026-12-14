pub mod metadata;
pub mod models;
pub mod storage;
pub mod streamer;
pub mod updater;

use chrono::Utc;
use metadata::MetadataClient;
use models::{
    AddMediaRequest, AppSettings, EpisodeItem, LibraryDatabase, MediaCategory, MediaItem,
    MetadataSearchResult, UpdateInfo,
};
use std::sync::Arc;
use storage::JsonStorage;
use tauri::{AppHandle, Manager, State};
use uuid::Uuid;

pub struct AppState {
    pub storage: Arc<JsonStorage>,
    pub metadata: Arc<MetadataClient>,
    pub media_server_port: u16,
}

#[tauri::command]
fn get_media_server_port(state: State<'_, AppState>) -> u16 {
    state.media_server_port
}

#[tauri::command]
async fn get_library(state: State<'_, AppState>) -> Result<LibraryDatabase, String> {
    Ok(state.storage.get_library().await)
}

#[tauri::command]
async fn save_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    state
        .storage
        .save_settings(settings)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn search_metadata(
    state: State<'_, AppState>,
    query: String,
    category: MediaCategory,
) -> Result<Vec<MetadataSearchResult>, String> {
    let settings = state.storage.get_settings().await;
    state
        .metadata
        .search(&query, &category, &settings)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn add_local_media(
    state: State<'_, AppState>,
    req: AddMediaRequest,
) -> Result<MediaItem, String> {
    let meta = req.metadata;
    let stem = format!("{}_{}", meta.source, meta.external_id);

    let poster_local = match &meta.poster_url {
        Some(url) => state
            .metadata
            .cache_image(url, &state.storage.cache_dir().join("posters"), &stem)
            .await
            .ok()
            .map(|p| p.to_string_lossy().to_string()),
        None => None,
    };

    let backdrop_local = match &meta.backdrop_url {
        Some(url) => state
            .metadata
            .cache_image(url, &state.storage.cache_dir().join("backdrops"), &stem)
            .await
            .ok()
            .map(|p| p.to_string_lossy().to_string()),
        None => None,
    };

    let media_item = MediaItem {
        id: Uuid::new_v4().to_string(),
        external_id: meta.external_id,
        category: meta.category.clone(),
        title: meta.title.clone(),
        original_title: meta.original_title,
        synopsis: meta.synopsis,
        rating: meta.rating,
        year: meta.year,
        genres: meta.genres,
        studio: meta.studio,
        total_episodes: meta.total_episodes,
        poster_url: meta.poster_url,
        backdrop_url: meta.backdrop_url,
        poster_local,
        backdrop_local,
        episodes: vec![],
        added_at: Utc::now().to_rfc3339(),
    };

    let ep_title = req.episode_title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| {
        if meta.category == MediaCategory::Movie {
            meta.title
        } else {
            format!("Episode {}", req.episode_number)
        }
    });

    let episode = EpisodeItem {
        id: Uuid::new_v4().to_string(),
        season_number: req.season_number.max(1),
        episode_number: req.episode_number.max(1),
        title: ep_title,
        synopsis: None,
        video_path: req.video_path,
        subtitle_path: req.subtitle_path.filter(|s| !s.trim().is_empty()),
        duration_seconds: 0.0,
        progress_seconds: 0.0,
        completed: false,
        last_watched_at: None,
    };

    state
        .storage
        .upsert_media_with_episode(media_item, episode)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn update_playback_progress(
    state: State<'_, AppState>,
    media_id: String,
    episode_id: String,
    progress_seconds: f64,
    duration_seconds: f64,
) -> Result<(), String> {
    state
        .storage
        .update_playback_progress(&media_id, &episode_id, progress_seconds, duration_seconds)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_media(state: State<'_, AppState>, media_id: String) -> Result<(), String> {
    state
        .storage
        .delete_media(&media_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn check_for_updates(state: State<'_, AppState>, app: AppHandle) -> Result<UpdateInfo, String> {
    let settings = state.storage.get_settings().await;
    let current_version = app.package_info().version.to_string();
    updater::check_github_update(&settings.github_repo, &current_version)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn download_update_apk(
    state: State<'_, AppState>,
    app: AppHandle,
    download_url: String,
    file_name: String,
) -> Result<String, String> {
    let updates_dir = state.storage.cache_dir().join("updates");
    let path = updater::download_apk_with_progress(&app, &download_url, &updates_dir, &file_name)
        .await
        .map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .expect("Failed to resolve app data directory");

            let storage = Arc::new(
                JsonStorage::init(app_data_dir).expect("Failed to initialize JSON storage"),
            );
            let metadata = Arc::new(MetadataClient::new());

            let port = tauri::async_runtime::block_on(async {
                streamer::start_local_media_server().await
            });

            app.manage(AppState {
                storage,
                metadata,
                media_server_port: port,
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_media_server_port,
            get_library,
            save_settings,
            search_metadata,
            add_local_media,
            update_playback_progress,
            delete_media,
            check_for_updates,
            download_update_apk,
        ])
        .run(tauri::generate_context!())
        .expect("error while running KatsuoFlix");
}
