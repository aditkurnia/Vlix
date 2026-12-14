use axum::{
    body::Body,
    extract::Query,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use serde::Deserialize;
use std::path::PathBuf;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
use tokio::net::TcpListener;
use tokio_util::io::ReaderStream;

#[derive(Deserialize)]
struct PathQuery {
    path: String,
}

/// Starts a lightweight localhost HTTP server for range-streaming local video files,
/// converting `.srt` subtitles to `.vtt` on the fly, and serving cached images.
pub async fn start_local_media_server() -> u16 {
    let app = Router::new()
        .route("/video", get(stream_video))
        .route("/subtitle", get(serve_subtitle))
        .route("/image", get(serve_image));

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Failed to bind local media server");
    let port = listener.local_addr().unwrap().port();

    tokio::spawn(async move {
        axum::serve(listener, app)
            .await
            .expect("Local media server crashed");
    });

    port
}

async fn stream_video(Query(q): Query<PathQuery>, headers: HeaderMap) -> Response {
    let path = PathBuf::from(&q.path);
    let mut file = match File::open(&path).await {
        Ok(f) => f,
        Err(_) => return (StatusCode::NOT_FOUND, "Video file not found").into_response(),
    };

    let metadata = match file.metadata().await {
        Ok(m) => m,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, "Metadata error").into_response(),
    };
    let file_size = metadata.len();

    let mime = match path.extension().and_then(|e| e.to_str()) {
        Some("mkv") => "video/x-matroska",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        _ => mime_guess::from_path(&path)
            .first_raw()
            .unwrap_or("video/mp4"),
    };

    if let Some(range_header) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        if let Some((start, end)) = parse_range(range_header, file_size) {
            let chunk_size = end - start + 1;
            if file.seek(SeekFrom::Start(start)).await.is_err() {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
            let limited = file.take(chunk_size);
            let stream = ReaderStream::new(limited);
            let body = Body::from_stream(stream);

            return Response::builder()
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_TYPE, mime)
                .header(header::ACCEPT_RANGES, "bytes")
                .header(header::CONTENT_LENGTH, chunk_size.to_string())
                .header(
                    header::CONTENT_RANGE,
                    format!("bytes {}-{}/{}", start, end, file_size),
                )
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                .body(body)
                .unwrap();
        }
    }

    let stream = ReaderStream::new(file);
    let body = Body::from_stream(stream);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, file_size.to_string())
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(body)
        .unwrap()
}

fn parse_range(range_str: &str, file_size: u64) -> Option<(u64, u64)> {
    let range = range_str.strip_prefix("bytes=")?;
    let mut parts = range.split('-');
    let start_str = parts.next()?.trim();
    let end_str = parts.next()?.trim();

    let start: u64 = if start_str.is_empty() {
        0
    } else {
        start_str.parse().ok()?
    };

    let end: u64 = if end_str.is_empty() {
        (start + 4 * 1024 * 1024).min(file_size.saturating_sub(1))
    } else {
        end_str.parse::<u64>().ok()?.min(file_size.saturating_sub(1))
    };

    if start <= end && end < file_size {
        Some((start, end))
    } else {
        None
    }
}

async fn serve_subtitle(Query(q): Query<PathQuery>) -> Response {
    let path = PathBuf::from(&q.path);
    let raw = match tokio::fs::read_to_string(&path).await {
        Ok(s) => s,
        Err(_) => return (StatusCode::NOT_FOUND, "Subtitle not found").into_response(),
    };

    let vtt = if path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("srt"))
        .unwrap_or(false)
    {
        convert_srt_to_vtt(&raw)
    } else {
        raw
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/vtt; charset=utf-8")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(Body::from(vtt))
        .unwrap()
}

fn convert_srt_to_vtt(srt: &str) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for line in srt.replace("\r\n", "\n").lines() {
        if line.contains("-->") {
            out.push_str(&line.replace(',', "."));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

async fn serve_image(Query(q): Query<PathQuery>) -> Response {
    let path = PathBuf::from(&q.path);
    let bytes = match tokio::fs::read(&path).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::NOT_FOUND, "Image not found").into_response(),
    };
    let mime = mime_guess::from_path(&path)
        .first_raw()
        .unwrap_or("image/jpeg");

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "public, max-age=31536000")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(Body::from(bytes))
        .unwrap()
}
