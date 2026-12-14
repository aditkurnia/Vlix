use crate::models::{AppSettings, EpisodeItem, LibraryDatabase, MediaItem};
use chrono::Utc;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use thiserror::Error;
use tokio::sync::RwLock;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Media item not found: {0}")]
    NotFound(String),
}

pub struct JsonStorage {
    db_path: PathBuf,
    cache_dir: PathBuf,
    state: Arc<RwLock<LibraryDatabase>>,
}

impl JsonStorage {
    /// Initialize JSON storage inside the app's internal data directory.
    pub fn init(app_data_dir: PathBuf) -> Result<Self, StorageError> {
        fs::create_dir_all(&app_data_dir)?;
        let cache_dir = app_data_dir.join("cache");
        fs::create_dir_all(cache_dir.join("posters"))?;
        fs::create_dir_all(cache_dir.join("backdrops"))?;
        fs::create_dir_all(cache_dir.join("updates"))?;

        let db_path = app_data_dir.join("library.json");
        let db = if db_path.exists() {
            let raw = fs::read_to_string(&db_path)?;
            serde_json::from_str::<LibraryDatabase>(&raw).unwrap_or_default()
        } else {
            let default_db = LibraryDatabase::default();
            Self::write_atomic(&db_path, &default_db)?;
            default_db
        };

        Ok(Self {
            db_path,
            cache_dir,
            state: Arc::new(RwLock::new(db)),
        })
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    fn write_atomic(path: &Path, db: &LibraryDatabase) -> Result<(), StorageError> {
        let tmp_path = path.with_extension("json.tmp");
        let json = serde_json::to_string_pretty(db)?;
        fs::write(&tmp_path, json)?;
        fs::rename(&tmp_path, path)?;
        Ok(())
    }

    pub async fn get_library(&self) -> LibraryDatabase {
        self.state.read().await.clone()
    }

    pub async fn get_settings(&self) -> AppSettings {
        self.state.read().await.settings.clone()
    }

    pub async fn save_settings(&self, settings: AppSettings) -> Result<AppSettings, StorageError> {
        let mut db = self.state.write().await;
        db.settings = settings.clone();
        Self::write_atomic(&self.db_path, &db)?;
        Ok(settings)
    }

    /// Add a new media item or attach an episode to an existing media item with matching external_id + category.
    pub async fn upsert_media_with_episode(
        &self,
        new_item: MediaItem,
        episode: EpisodeItem,
    ) -> Result<MediaItem, StorageError> {
        let mut db = self.state.write().await;
        if let Some(existing) = db.items.iter_mut().find(|item| {
            item.external_id == new_item.external_id && item.category == new_item.category
        }) {
            if let Some(ep) = existing.episodes.iter_mut().find(|e| {
                e.season_number == episode.season_number
                    && e.episode_number == episode.episode_number
            }) {
                ep.video_path = episode.video_path;
                ep.subtitle_path = episode.subtitle_path;
                ep.title = episode.title;
            } else {
                existing.episodes.push(episode);
                existing.episodes.sort_by_key(|e| (e.season_number, e.episode_number));
            }
            let updated = existing.clone();
            Self::write_atomic(&self.db_path, &db)?;
            return Ok(updated);
        }

        let mut item = new_item;
        item.episodes.push(episode);
        db.items.insert(0, item.clone());
        Self::write_atomic(&self.db_path, &db)?;
        Ok(item)
    }

    pub async fn update_playback_progress(
        &self,
        media_id: &str,
        episode_id: &str,
        progress_seconds: f64,
        duration_seconds: f64,
    ) -> Result<(), StorageError> {
        let mut db = self.state.write().await;
        let item = db
            .items
            .iter_mut()
            .find(|i| i.id == media_id)
            .ok_or_else(|| StorageError::NotFound(media_id.to_string()))?;

        let ep = item
            .episodes
            .iter_mut()
            .find(|e| e.id == episode_id)
            .ok_or_else(|| StorageError::NotFound(episode_id.to_string()))?;

        ep.progress_seconds = progress_seconds;
        if duration_seconds > 0.0 {
            ep.duration_seconds = duration_seconds;
            ep.completed = (progress_seconds / duration_seconds) >= 0.92;
        }
        ep.last_watched_at = Some(Utc::now().to_rfc3339());

        Self::write_atomic(&self.db_path, &db)?;
        Ok(())
    }

    pub async fn delete_media(&self, media_id: &str) -> Result<(), StorageError> {
        let mut db = self.state.write().await;
        let original_len = db.items.len();
        db.items.retain(|i| i.id != media_id);
        if db.items.len() == original_len {
            return Err(StorageError::NotFound(media_id.to_string()));
        }
        Self::write_atomic(&self.db_path, &db)?;
        Ok(())
    }
}
