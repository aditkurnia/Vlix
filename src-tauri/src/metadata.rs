use crate::models::{AppSettings, MediaCategory, MetadataSearchResult};
use reqwest::Client;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use thiserror::Error;
use tokio::fs;

#[derive(Debug, Error)]
pub enum MetadataError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("API key missing: {0}")]
    MissingApiKey(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub struct MetadataClient {
    http: Client,
}

impl MetadataClient {
    pub fn new() -> Self {
        let http = Client::builder()
            .user_agent("KatsuoFlix/0.1.0 (Android; Rust)")
            .build()
            .unwrap_or_else(|_| Client::new());
        Self { http }
    }

    pub async fn search(
        &self,
        query: &str,
        category: &MediaCategory,
        settings: &AppSettings,
    ) -> Result<Vec<MetadataSearchResult>, MetadataError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(vec![]);
        }

        match category {
            MediaCategory::Anime => self.search_jikan(trimmed).await,
            MediaCategory::Movie | MediaCategory::Series => {
                if !settings.tmdb_api_key.trim().is_empty() {
                    self.search_tmdb(trimmed, category, settings.tmdb_api_key.trim())
                        .await
                } else if !settings.omdb_api_key.trim().is_empty() {
                    self.search_omdb(trimmed, category, settings.omdb_api_key.trim())
                        .await
                } else {
                    match category {
                        MediaCategory::Series => self.search_tvmaze(trimmed).await,
                        MediaCategory::Movie => self.search_itunes_movie(trimmed).await,
                        MediaCategory::Anime => self.search_jikan(trimmed).await,
                    }
                }
            }
        }
    }

    /// Jikan API v4 (MyAnimeList unofficial REST API - no API key required)
    async fn search_jikan(&self, query: &str) -> Result<Vec<MetadataSearchResult>, MetadataError> {
        let url = format!(
            "https://api.jikan.moe/v4/anime?q={}&limit=10&sfw=false",
            urlencoding::encode(query)
        );
        let resp: JikanSearchResponse = self.http.get(&url).send().await?.json().await?;

        let results = resp
            .data
            .into_iter()
            .map(|a| {
                let poster_url = a
                    .images
                    .as_ref()
                    .and_then(|imgs| imgs.jpg.as_ref())
                    .and_then(|jpg| jpg.large_image_url.clone().or(jpg.image_url.clone()));

                let genres = a.genres.into_iter().map(|g| g.name).collect();
                let studio = a.studios.into_iter().next().map(|s| s.name);
                let year = a.year.map(|y| y.to_string()).or_else(|| {
                    a.aired
                        .and_then(|air| air.from)
                        .and_then(|f| f.get(..4).map(|s| s.to_string()))
                });

                MetadataSearchResult {
                    external_id: a.mal_id.to_string(),
                    source: "jikan".to_string(),
                    category: MediaCategory::Anime,
                    title: a.title,
                    original_title: a.title_japanese,
                    year,
                    rating: a.score,
                    synopsis: a
                        .synopsis
                        .unwrap_or_else(|| "Sinopsis tidak tersedia.".to_string()),
                    genres,
                    studio,
                    total_episodes: a.episodes,
                    poster_url: poster_url.clone(),
                    backdrop_url: poster_url,
                }
            })
            .collect();

        Ok(results)
    }

    /// TMDb API v3 search + enrichment
    async fn search_tmdb(
        &self,
        query: &str,
        category: &MediaCategory,
        api_key: &str,
    ) -> Result<Vec<MetadataSearchResult>, MetadataError> {
        let endpoint = match category {
            MediaCategory::Movie => "movie",
            MediaCategory::Series | MediaCategory::Anime => "tv",
        };
        let url = format!(
            "https://api.themoviedb.org/3/search/{}?api_key={}&query={}&language=id-ID",
            endpoint,
            urlencoding::encode(api_key),
            urlencoding::encode(query)
        );

        let resp: TmdbSearchResponse = self.http.get(&url).send().await?.json().await?;
        let mut results = Vec::new();

        for item in resp.results.into_iter().take(8) {
            let detail_url = format!(
                "https://api.themoviedb.org/3/{}/{}?api_key={}&language=en-US",
                endpoint,
                item.id,
                urlencoding::encode(api_key)
            );

            let detail = self
                .http
                .get(&detail_url)
                .send()
                .await
                .ok()
                .and_then(|r| if r.status().is_success() { Some(r) } else { None });

            let detail_json = match detail {
                Some(r) => r.json::<TmdbDetailResponse>().await.ok(),
                None => None,
            };

            let title = item
                .title
                .clone()
                .or(item.name.clone())
                .unwrap_or_else(|| "Untitled".to_string());
            let original_title = item.original_title.or(item.original_name);
            let date_str = item.release_date.or(item.first_air_date);
            let year = date_str.and_then(|d| d.get(..4).map(|s| s.to_string()));

            let poster_url = item
                .poster_path
                .map(|p| format!("https://image.tmdb.org/t/p/w500{}", p));
            let backdrop_url = item
                .backdrop_path
                .map(|b| format!("https://image.tmdb.org/t/p/w1280{}", b));

            let (genres, studio, total_episodes, fallback_overview) = match detail_json {
                Some(d) => (
                    d.genres.into_iter().map(|g| g.name).collect(),
                    d.production_companies.into_iter().next().map(|c| c.name),
                    d.number_of_episodes,
                    d.overview,
                ),
                None => (vec![], None, None, None),
            };

            let synopsis = if !item.overview.trim().is_empty() {
                item.overview
            } else {
                fallback_overview.unwrap_or_else(|| "Sinopsis tidak tersedia.".to_string())
            };

            results.push(MetadataSearchResult {
                external_id: item.id.to_string(),
                source: "tmdb".to_string(),
                category: category.clone(),
                title,
                original_title,
                year,
                rating: item.vote_average,
                synopsis,
                genres,
                studio,
                total_episodes,
                poster_url,
                backdrop_url,
            });
        }

        Ok(results)
    }

    /// OMDb API fallback
    async fn search_omdb(
        &self,
        query: &str,
        category: &MediaCategory,
        api_key: &str,
    ) -> Result<Vec<MetadataSearchResult>, MetadataError> {
        let kind = match category {
            MediaCategory::Movie => "movie",
            MediaCategory::Series | MediaCategory::Anime => "series",
        };
        let url = format!(
            "https://www.omdbapi.com/?apikey={}&s={}&type={}",
            urlencoding::encode(api_key),
            urlencoding::encode(query),
            kind
        );

        let resp: OmdbSearchResponse = self.http.get(&url).send().await?.json().await?;
        let mut results = Vec::new();

        for item in resp.search.unwrap_or_default().into_iter().take(6) {
            let detail_url = format!(
                "https://www.omdbapi.com/?apikey={}&i={}&plot=short",
                urlencoding::encode(api_key),
                urlencoding::encode(&item.imdb_id)
            );
            let detail = match self.http.get(&detail_url).send().await {
                Ok(r) => r.json::<OmdbDetailResponse>().await.ok(),
                Err(_) => None,
            };

            let (synopsis, rating, genres, studio) = match detail {
                Some(d) => (
                    d.plot.unwrap_or_else(|| "Sinopsis tidak tersedia.".to_string()),
                    d.imdb_rating.and_then(|r| r.parse::<f64>().ok()),
                    d.genre
                        .map(|g| g.split(',').map(|s| s.trim().to_string()).collect())
                        .unwrap_or_default(),
                    d.production,
                ),
                None => ("Sinopsis tidak tersedia.".to_string(), None, vec![], None),
            };

            let poster = if item.poster == "N/A" {
                None
            } else {
                Some(item.poster)
            };

            results.push(MetadataSearchResult {
                external_id: item.imdb_id,
                source: "omdb".to_string(),
                category: category.clone(),
                title: item.title,
                original_title: None,
                year: Some(item.year),
                rating,
                synopsis,
                genres,
                studio,
                total_episodes: None,
                poster_url: poster.clone(),
                backdrop_url: poster,
            });
        }

        Ok(results)
    }

    /// TVMaze API (Series - free, no API key required)
    async fn search_tvmaze(&self, query: &str) -> Result<Vec<MetadataSearchResult>, MetadataError> {
        let url = format!(
            "https://api.tvmaze.com/search/shows?q={}",
            urlencoding::encode(query)
        );
        let resp: Vec<TvMazeSearchEntry> = self.http.get(&url).send().await?.json().await?;

        let results = resp
            .into_iter()
            .take(10)
            .map(|entry| {
                let s = entry.show;
                let year = s
                    .premiered
                    .and_then(|d| d.get(..4).map(|y| y.to_string()));
                let poster_url = s
                    .image
                    .as_ref()
                    .and_then(|img| img.original.clone().or(img.medium.clone()));
                let studio = s
                    .network
                    .map(|n| n.name)
                    .or_else(|| s.web_channel.map(|w| w.name));
                let synopsis = s
                    .summary
                    .map(|html| strip_html_tags(&html))
                    .filter(|txt| !txt.is_empty())
                    .unwrap_or_else(|| "Sinopsis tidak tersedia.".to_string());

                MetadataSearchResult {
                    external_id: s.id.to_string(),
                    source: "tvmaze".to_string(),
                    category: MediaCategory::Series,
                    title: s.name,
                    original_title: None,
                    year,
                    rating: s.rating.and_then(|r| r.average),
                    synopsis,
                    genres: s.genres,
                    studio,
                    total_episodes: None,
                    poster_url: poster_url.clone(),
                    backdrop_url: poster_url,
                }
            })
            .collect();

        Ok(results)
    }

    /// iTunes Search API (Movies - free, no API key required)
    async fn search_itunes_movie(
        &self,
        query: &str,
    ) -> Result<Vec<MetadataSearchResult>, MetadataError> {
        let url = format!(
            "https://itunes.apple.com/search?term={}&media=movie&entity=movie&limit=10",
            urlencoding::encode(query)
        );
        let resp: ItunesSearchResponse = self.http.get(&url).send().await?.json().await?;

        let results = resp
            .results
            .into_iter()
            .map(|m| {
                let year = m
                    .release_date
                    .and_then(|d| d.get(..4).map(|y| y.to_string()));
                let poster_url = m
                    .artwork_url_100
                    .map(|u| u.replace("100x100bb", "600x600bb"));
                let genres = m
                    .primary_genre_name
                    .map(|g| vec![g])
                    .unwrap_or_default();
                let synopsis = m
                    .long_description
                    .or(m.short_description)
                    .unwrap_or_else(|| "Sinopsis tidak tersedia.".to_string());

                MetadataSearchResult {
                    external_id: m.track_id.to_string(),
                    source: "itunes".to_string(),
                    category: MediaCategory::Movie,
                    title: m.track_name,
                    original_title: None,
                    year,
                    rating: None,
                    synopsis,
                    genres,
                    studio: m.artist_name,
                    total_episodes: Some(1),
                    poster_url: poster_url.clone(),
                    backdrop_url: poster_url,
                }
            })
            .collect();

        Ok(results)
    }

    /// Download and cache poster/backdrop locally for 100% offline viewing.
    pub async fn cache_image(
        &self,
        url: &str,
        dir: &Path,
        file_stem: &str,
    ) -> Result<PathBuf, MetadataError> {
        let resp = self.http.get(url).send().await?;
        let bytes = resp.bytes().await?;
        let path = dir.join(format!("{}.jpg", file_stem));
        fs::write(&path, &bytes).await?;
        Ok(path)
    }
}

// --- API Deserialization Structs ---

#[derive(Deserialize)]
struct JikanSearchResponse {
    data: Vec<JikanAnime>,
}

#[derive(Deserialize)]
struct JikanAnime {
    mal_id: u64,
    title: String,
    title_japanese: Option<String>,
    synopsis: Option<String>,
    score: Option<f64>,
    episodes: Option<u32>,
    year: Option<u32>,
    aired: Option<JikanAired>,
    images: Option<JikanImages>,
    #[serde(default)]
    genres: Vec<JikanNamed>,
    #[serde(default)]
    studios: Vec<JikanNamed>,
}

#[derive(Deserialize)]
struct JikanAired {
    from: Option<String>,
}

#[derive(Deserialize)]
struct JikanImages {
    jpg: Option<JikanImageUrls>,
}

#[derive(Deserialize)]
struct JikanImageUrls {
    image_url: Option<String>,
    large_image_url: Option<String>,
}

#[derive(Deserialize)]
struct JikanNamed {
    name: String,
}

#[derive(Deserialize)]
struct TmdbSearchResponse {
    #[serde(default)]
    results: Vec<TmdbSearchItem>,
}

#[derive(Deserialize)]
struct TmdbSearchItem {
    id: u64,
    title: Option<String>,
    name: Option<String>,
    original_title: Option<String>,
    original_name: Option<String>,
    #[serde(default)]
    overview: String,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    vote_average: Option<f64>,
    release_date: Option<String>,
    first_air_date: Option<String>,
}

#[derive(Deserialize)]
struct TmdbDetailResponse {
    #[serde(default)]
    genres: Vec<TmdbNamed>,
    #[serde(default)]
    production_companies: Vec<TmdbNamed>,
    number_of_episodes: Option<u32>,
    overview: Option<String>,
}

#[derive(Deserialize)]
struct TmdbNamed {
    name: String,
}

#[derive(Deserialize)]
struct OmdbSearchResponse {
    #[serde(rename = "Search")]
    search: Option<Vec<OmdbSearchItem>>,
}

#[derive(Deserialize)]
struct OmdbSearchItem {
    #[serde(rename = "Title")]
    title: String,
    #[serde(rename = "Year")]
    year: String,
    #[serde(rename = "imdbID")]
    imdb_id: String,
    #[serde(rename = "Poster")]
    poster: String,
}

#[derive(Deserialize)]
struct OmdbDetailResponse {
    #[serde(rename = "Plot")]
    plot: Option<String>,
    #[serde(rename = "imdbRating")]
    imdb_rating: Option<String>,
    #[serde(rename = "Genre")]
    genre: Option<String>,
    #[serde(rename = "Production")]
    production: Option<String>,
}

#[derive(Deserialize)]
struct TvMazeSearchEntry {
    show: TvMazeShow,
}

#[derive(Deserialize)]
struct TvMazeShow {
    id: u64,
    name: String,
    #[serde(default)]
    genres: Vec<String>,
    premiered: Option<String>,
    rating: Option<TvMazeRating>,
    network: Option<TvMazeNamed>,
    #[serde(rename = "webChannel")]
    web_channel: Option<TvMazeNamed>,
    image: Option<TvMazeImage>,
    summary: Option<String>,
}

#[derive(Deserialize)]
struct TvMazeRating {
    average: Option<f64>,
}

#[derive(Deserialize)]
struct TvMazeNamed {
    name: String,
}

#[derive(Deserialize)]
struct TvMazeImage {
    medium: Option<String>,
    original: Option<String>,
}

#[derive(Deserialize)]
struct ItunesSearchResponse {
    #[serde(default)]
    results: Vec<ItunesMovie>,
}

#[derive(Deserialize)]
struct ItunesMovie {
    #[serde(rename = "trackId")]
    track_id: u64,
    #[serde(rename = "trackName")]
    track_name: String,
    #[serde(rename = "artistName")]
    artist_name: Option<String>,
    #[serde(rename = "artworkUrl100")]
    artwork_url_100: Option<String>,
    #[serde(rename = "releaseDate")]
    release_date: Option<String>,
    #[serde(rename = "primaryGenreName")]
    primary_genre_name: Option<String>,
    #[serde(rename = "longDescription")]
    long_description: Option<String>,
    #[serde(rename = "shortDescription")]
    short_description: Option<String>,
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.trim().to_string()
}
