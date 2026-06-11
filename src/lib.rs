pub mod converter;

use axum::{
    extract::{Multipart, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
    body::Body,
};
use converter::{encode_to_base64, process_image, ConversionOptions, OutputFormat};
use image::ImageReader;
use serde::{Deserialize, Serialize};
use std::io::Cursor;

#[derive(Debug, Deserialize, Default)]
pub struct ConvertRequest {
    pub source: Option<ImageSource>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    #[serde(default = "default_format")]
    pub format: OutputFormat,
    #[serde(default = "default_quality")]
    pub quality: u8,
}

#[derive(Debug, Deserialize)]
pub struct ImageSource {
    pub url: String,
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

pub fn create_app() -> Router {
    Router::new()
        .route("/health", axum::routing::get(health_handler))
        .route("/convert", post(convert_handler))
        .layer(axum::extract::DefaultBodyLimit::disable())
        .with_state(reqwest::Client::new())
}

async fn health_handler() -> impl IntoResponse {
    (StatusCode::OK, "OK")
}

enum ConvertInput {
    Json(ConvertRequest),
    Multipart(Multipart),
}

#[axum::async_trait]
impl<S> axum::extract::FromRequest<S> for ConvertInput
where
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request(req: axum::http::Request<Body>, state: &S) -> Result<Self, Self::Rejection> {
        let content_type = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");

        if content_type.to_lowercase().contains("application/json") {
            let Json(req_data) = Json::<ConvertRequest>::from_request(req, state)
                .await
                .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid JSON: {}", e)).into_response())?;
            Ok(ConvertInput::Json(req_data))
        } else if content_type.to_lowercase().contains("multipart/form-data") {
            let multipart = Multipart::from_request(req, state)
                .await
                .map_err(|e| {
                    tracing::error!("Multipart extraction failed: {}", e);
                    e.into_response()
                })?;
            Ok(ConvertInput::Multipart(multipart))
        } else {
            Err((StatusCode::UNSUPPORTED_MEDIA_TYPE, "Unsupported Content-Type").into_response())
        }
    }
}

async fn convert_handler(
    State(client): State<reqwest::Client>,
    input: ConvertInput,
) -> Response {
    match input {
        ConvertInput::Json(req) => {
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
        }
        ConvertInput::Multipart(multipart) => {
            match handle_multipart(multipart).await {
                Ok(resp) => resp.into_response(),
                Err(e) => e.into_response(),
            }
        }
    }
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
