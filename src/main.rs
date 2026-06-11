mod converter;

use axum::{
    extract::{Multipart, State, FromRequest},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use converter::{encode_to_base64, process_image, ConversionOptions, OutputFormat};
use image::ImageReader;
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::net::SocketAddr;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[derive(Debug, Deserialize)]
struct ConvertRequest {
    source: Option<ImageSource>,
    width: Option<u32>,
    height: Option<u32>,
    #[serde(default = "default_format")]
    format: OutputFormat,
    #[serde(default = "default_quality")]
    quality: u8,
}

#[derive(Debug, Deserialize)]
struct ImageSource {
    url: String,
}

fn default_format() -> OutputFormat {
    OutputFormat::Jpeg
}

fn default_quality() -> u8 {
    80
}

#[derive(Debug, Serialize)]
struct ConvertResponse {
    format: String,
    width: u32,
    height: u32,
    file_size: usize,
    file_size_mb: String,
    data: String,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "image_converter=debug,tower_http=debug".into()))
        .with(tracing_subscriber::fmt::layer())
        .init();

    let app = Router::new()
        .route("/health", axum::routing::get(health_handler))
        .route("/convert", post(convert_handler))
        .with_state(reqwest::Client::new());

    let addr = SocketAddr::from(([0, 0, 0, 0], 8080));
    tracing::info!("listening on {}", addr);
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}

async fn health_handler() -> impl IntoResponse {
    (StatusCode::OK, "OK")
}

async fn convert_handler(
    State(client): State<reqwest::Client>,
    content_type: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let ct = content_type.get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    if ct.contains("application/json") {
        let bytes = match ax_body_to_bytes(body).await {
            Ok(b) => b,
            Err(e) => return e.into_response(),
        };
        let req: ConvertRequest = match serde_json::from_slice(&bytes) {
            Ok(r) => r,
            Err(e) => return (StatusCode::BAD_REQUEST, format!("Invalid JSON: {}", e)).into_response(),
        };
        
        if let Some(source) = req.source {
            let fetch_start = std::time::Instant::now();
            let img_bytes = match client.get(&source.url).send().await {
                Ok(resp) => match resp.bytes().await {
                    Ok(b) => b,
                    Err(e) => return (StatusCode::BAD_GATEWAY, format!("Failed to read image bytes: {}", e)).into_response(),
                },
                Err(e) => return (StatusCode::BAD_GATEWAY, format!("Failed to fetch image: {}", e)).into_response(),
            };
            tracing::debug!("Image fetched in {:?}", fetch_start.elapsed());

            match process_and_respond(img_bytes.to_vec(), req.width, req.height, req.format, req.quality).await {
                Ok(resp) => resp.into_response(),
                Err(e) => e.into_response(),
            }
        } else {
            (StatusCode::BAD_REQUEST, "Missing source URL in JSON request").into_response()
        }
    } else if ct.contains("multipart/form-data") {
        let req = axum::http::Request::builder()
            .header(header::CONTENT_TYPE, ct)
            .body(body)
            .unwrap();
        let multipart = match Multipart::from_request(req, &()).await {
            Ok(m) => m,
            Err(e) => return e.into_response(),
        };
        match handle_multipart(multipart).await {
            Ok(resp) => resp.into_response(),
            Err(e) => e.into_response(),
        }
    } else {
        (StatusCode::UNSUPPORTED_MEDIA_TYPE, "Unsupported Content-Type").into_response()
    }
}

async fn ax_body_to_bytes(body: axum::body::Body) -> Result<Vec<u8>, (StatusCode, String)> {
    axum::body::to_bytes(body, 10 * 1024 * 1024)
        .await
        .map(|b| b.to_vec())
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to read body: {}", e)))
}

async fn handle_multipart(mut multipart: Multipart) -> Result<Response, (StatusCode, String)> {
    let mut file_bytes = None;
    let mut width = None;
    let mut height = None;
    let mut format = OutputFormat::Jpeg;
    let mut quality = 80;

    while let Some(field) = multipart.next_field().await.map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))? {
        let name = field.name().unwrap_or("").to_string();
        if name == "file" {
            file_bytes = Some(field.bytes().await.map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?.to_vec());
        } else {
            let text = field.text().await.map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
            match name.as_str() {
                "width" => width = text.parse().ok(),
                "height" => height = text.parse().ok(),
                "format" => if let Ok(f) = serde_json::from_str::<OutputFormat>(&format!("\"{}\"", text.to_lowercase())) {
                    format = f;
                },
                "quality" => quality = text.parse().unwrap_or(80),
                _ => {}
            }
        }
    }

    if let Some(bytes) = file_bytes {
        process_and_respond(bytes, width, height, format, quality).await
    } else {
        Err((StatusCode::BAD_REQUEST, "Missing file in multipart request".into()))
    }
}

async fn process_and_respond(
    bytes: Vec<u8>,
    width: Option<u32>,
    height: Option<u32>,
    format: OutputFormat,
    quality: u8,
) -> Result<Response, (StatusCode, String)> {
    let process_start = std::time::Instant::now();
    let result = tokio::task::spawn_blocking(move || {
        let decode_start = std::time::Instant::now();
        let img = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| format!("Failed to guess image format: {}", e))?
            .decode()
            .map_err(|e| format!("Failed to decode image: {}", e))?;
        tracing::debug!("Image decoded in {:?}", decode_start.elapsed());

        process_image(img, ConversionOptions { width, height, format, quality })
            .map_err(|e| format!("Failed to process image: {}", e))
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Runtime error: {}", e)))?
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    
    tracing::debug!("Image processed in {:?}", process_start.elapsed());

    let (out_bytes, out_width, out_height) = result;
    let file_size = out_bytes.len();
    let file_size_mb = format!("{:.2} MB", file_size as f64 / (1024.0 * 1024.0));
    let base64_data = encode_to_base64(&out_bytes, format);

    Ok(Json(ConvertResponse {
        format: format.mime_type().to_string(),
        width: out_width,
        height: out_height,
        file_size,
        file_size_mb,
        data: base64_data,
    }).into_response())
}
