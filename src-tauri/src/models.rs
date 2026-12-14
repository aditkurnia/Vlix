use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MediaCategory {
    Movie,
    Series,
    Anime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpisodeItem {
    pub id: String,
    pub season_number: u32,
    pub episode_number: u32,
    pub title: String,
    pub synopsis: Option<String>,
    pub video_path: String,
    pub subtitle_path: Option<String>,
    pub duration_seconds: f64,
    pub progress_seconds: f64,
    pub completed: bool,
    pub last_watched_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: String,
    pub external_id: String,
    pub category: MediaCategory,
    pub title: String,
    pub original_title: Option<String>,
    pub synopsis: String,
    pub rating: Option<f64>,
    pub year: Option<String>,
    pub genres: Vec<String>,
    pub studio: Option<String>,
    pub total_episodes: Option<u32>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub poster_local: Option<String>,
    pub backdrop_local: Option<String>,
    pub episodes: Vec<EpisodeItem>,
    pub added_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub tmdb_api_key: String,
    pub omdb_api_key: String,
    pub github_repo: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            tmdb_api_key: String::new(),
            omdb_api_key: String::new(),
            github_repo: "aditkurnia/Vlix".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LibraryDatabase {
    pub items: Vec<MediaItem>,
    pub settings: AppSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetadataSearchResult {
    pub external_id: String,
    pub source: String, // "tmdb" | "omdb" | "jikan"
    pub category: MediaCategory,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<String>,
    pub rating: Option<f64>,
    pub synopsis: String,
    pub genres: Vec<String>,
    pub studio: Option<String>,
    pub total_episodes: Option<u32>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddMediaRequest {
    pub metadata: MetadataSearchResult,
    pub video_path: String,
    pub subtitle_path: Option<String>,
    pub season_number: u32,
    pub episode_number: u32,
    pub episode_title: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub has_update: bool,
    pub current_version: String,
    pub latest_version: String,
    pub release_notes: String,
    pub apk_download_url: Option<String>,
    pub apk_file_name: Option<String>,
    pub apk_size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadProgressEvent {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
}
