# Blazing Fast Image Converter API in Rust

This project provides a high-performance, low-memory API for converting and resizing images. It supports both image URLs and direct file uploads.

## Features
- **Blazing Fast**: Built with Rust, Axum, and Tokio for high concurrency and performance.
- **Low Memory**: Efficient image processing with minimal cloning and streaming support.
- **Flexible Input**: Convert images via URL or direct multipart upload.
- **Customizable**: Control output format, dimensions, and quality.
- **Structured Output**: Returns metadata along with the base64 encoded image.

## Getting Started

### Prerequisites
- Rust (2024 edition)

### Running the Server
```bash
cargo run --release
```
The server will start on `http://0.0.0.0:8080`.

## API Usage

See [API.md](API.md) for detailed endpoint specifications.

### Quick Example (JSON / URL)
```bash
curl -X POST http://localhost:8080/convert \
  -H "Content-Type: application/json" \
  -d '{
    "source": { "url": "https://example.com/image.jpg" },
    "width": 500,
    "format": "webp"
  }'
```

### Quick Example (Multipart / Upload)
```bash
curl -X POST http://localhost:8080/convert \
  -F "file=@image.png" \
  -F "width=300" \
  -F "format=jpeg" \
  -F "quality=90"
```

## Performance Optimizations
- **Async I/O**: Non-blocking network requests and response handling.
- **Blocking Tasks**: CPU-bound image processing is moved to a dedicated thread pool using `tokio::task::spawn_blocking`.
- **Memory Management**: Uses efficient buffers and avoids full image loads into memory where possible (depending on the format).
