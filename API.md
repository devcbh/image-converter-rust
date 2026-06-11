# Image Converter API Documentation

A blazing fast, low-memory Rust API for image conversion and resizing.

## Endpoints

### `GET /health`

Returns the health status of the API.

#### Response
- Status Code: `200 OK`
- Body: `OK`

### `POST /convert`

Converts an image from a URL or an uploaded file to a specified format, dimension, and quality.

#### Request Body (JSON)

If using a URL:
```json
{
  "source": {
    "url": "https://example.com/image.jpg"
  },
  "width": 800,
  "height": 600,
  "format": "webp",
  "quality": 80
}
```

If uploading a file (Multipart Form Data):
- `file`: The image file.
- `width`: Integer (optional)
- `height`: Integer (optional)
- `format`: String (e.g., "png", "jpeg", "webp", "gif")
- `quality`: Integer (1-100, optional, default 80)

#### Response

Returns a JSON object containing the base64 encoded image and metadata.

```json
{
  "format": "webp",
  "width": 800,
  "height": 600,
  "file_size": 12345,
  "file_size_mb": "0.01 MB",
  "data": "data:image/webp;base64,..."
}
```

## Supported Formats
- JPEG
- PNG
- WebP
- GIF
- BMP
- TIFF

## Performance Notes
- Uses `axum` and `tokio` for high concurrency.
- Image processing powered by `fast_image_resize` and `webp` crates for maximum performance.
- CPU-intensive tasks are offloaded to `spawn_blocking`.
- **CRITICAL**: For production, always run the API in **release mode** (`cargo run --release`). 
  - In debug mode, processing a large image (e.g., 3417x3313) can take ~4 seconds.
  - In release mode, the same operation takes ~0.2 seconds (20x faster).
  - If you see "Image processed in 2s" or more, you are likely running in debug mode.
- Low memory footprint by minimizing redundant copies.
- JSON and Multipart support for flexibility.
