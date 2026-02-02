use axum::{
    body::Body,
    extract::{Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Router,
};
use serde::Serialize;
use std::collections::HashMap;

use crate::image::{generate_filename, render_svg, validate_png, SharedImageState};

#[derive(Serialize)]
struct DisplayResponse {
    image_url: String,
    filename: String,
    refresh_rate: u32,
}

pub fn create_router(state: SharedImageState) -> Router {
    Router::new()
        .route("/api/display", get(get_display))
        .route("/image", get(get_image))
        .route("/image", post(post_image))
        .route("/svg", post(post_svg))
        .with_state(state)
}

/// GET /api/display - TRMNL device polling endpoint
async fn get_display(
    State(state): State<SharedImageState>,
    headers: HeaderMap,
) -> Response {
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("localhost:8080");

    let state_read = state.read();

    if state_read.png_data.is_empty() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "No image set",
        ).into_response();
    }

    // Always use http - could check X-Forwarded-Proto for HTTPS in production
    let scheme = "http";

    let response = DisplayResponse {
        image_url: format!("{}://{}/image", scheme, host),
        filename: state_read.filename.clone(),
        refresh_rate: 60,
    };

    println!("GET /api/display -> filename={}", response.filename);

    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json")],
        serde_json::to_string(&response).unwrap(),
    ).into_response()
}

/// GET /image - Serve current PNG image
async fn get_image(State(state): State<SharedImageState>) -> Response {
    let state_read = state.read();

    if state_read.png_data.is_empty() {
        println!("GET /image -> 404 (no image)");
        return (StatusCode::NOT_FOUND, "No image set").into_response();
    }

    println!("GET /image -> {} bytes", state_read.png_data.len());

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/png")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from(state_read.png_data.clone()))
        .unwrap()
}

/// POST /image - Set image from PNG data or URL
async fn post_image(
    State(state): State<SharedImageState>,
    Query(query): Query<HashMap<String, String>>,
    body: axum::body::Bytes,
) -> Response {
    let png_data = if let Some(url) = query.get("url") {
        // Fetch PNG from URL
        println!("POST /image?url={}", url);
        match fetch_image_from_url(url).await {
            Ok(data) => data,
            Err(e) => {
                eprintln!("Failed to fetch image from URL: {}", e);
                return (StatusCode::BAD_REQUEST, format!("Failed to fetch: {}", e)).into_response();
            }
        }
    } else {
        // Use request body as PNG data
        println!("POST /image (upload, {} bytes)", body.len());
        body.to_vec()
    };

    // Validate PNG
    let png_data = match validate_png(&png_data) {
        Ok(data) => data,
        Err(e) => {
            eprintln!("Invalid PNG: {}", e);
            return (StatusCode::BAD_REQUEST, e).into_response();
        }
    };

    let filename = generate_filename(&png_data);
    let size = png_data.len();

    // Store image
    {
        let mut state_write = state.write();
        state_write.png_data = png_data;
        state_write.filename = filename.clone();
    }

    println!("Image updated: {} ({} bytes)", filename, size);
    (StatusCode::OK, "OK").into_response()
}

/// POST /svg - Set image from SVG input
async fn post_svg(
    State(state): State<SharedImageState>,
    body: axum::body::Bytes,
) -> Response {
    println!("POST /svg ({} bytes)", body.len());

    // Render SVG to PNG
    let png_data = match render_svg(&body) {
        Ok(data) => data,
        Err(e) => {
            eprintln!("SVG render failed: {}", e);
            return (StatusCode::BAD_REQUEST, e).into_response();
        }
    };

    let filename = generate_filename(&png_data);
    let size = png_data.len();

    // Store image
    {
        let mut state_write = state.write();
        state_write.png_data = png_data;
        state_write.filename = filename.clone();
    }

    println!("Image updated from SVG: {} ({} bytes)", filename, size);
    (StatusCode::OK, "OK").into_response()
}

/// Fetch image from URL using reqwest
async fn fetch_image_from_url(url: &str) -> Result<Vec<u8>, String> {
    let response = reqwest::get(url)
        .await
        .map_err(|e| format!("HTTP request failed: {}", e))?;

    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }

    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("Failed to read response: {}", e))?;

    Ok(bytes.to_vec())
}
