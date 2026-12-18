use std::io::Write;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use flate2::write::GzEncoder;
use flate2::Compression;

const MAX_COMPRESS_BODY_BYTES: usize = 256 * 1024 * 1024;
const MIN_GZIP_BYTES: usize = 1024;

const INCOMPRESSIBLE_CONTENT_TYPE_PREFIXES: &[&str] = &[
    "model/gltf-binary",
    "application/zip",
    "image/png",
    "image/jpeg",
    "image/webp",
    "application/gzip",
];

/// Gzip-compresses a byte slice using fast compression.
pub fn gzip_bytes(raw: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(raw)?;
    encoder.finish()
}

/// Returns `true` if `Accept-Encoding` advertises support for `gzip` (case-insensitive)
/// without an explicit `q=0` weight.
pub fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers.get_all(header::ACCEPT_ENCODING).iter().any(|val| {
        val.to_str()
            .map(|raw| {
                raw.split(',').any(|part| {
                    let mut segments = part.split(';');
                    let encoding = segments.next().unwrap_or("").trim();
                    if !encoding.eq_ignore_ascii_case("gzip") {
                        return false;
                    }
                    !segments.any(|param| {
                        let p = param.trim();
                        p.strip_prefix("q=")
                            .or_else(|| p.strip_prefix("Q="))
                            .and_then(|q| q.trim().parse::<f32>().ok())
                            .is_some_and(|q| q <= 0.0)
                    })
                })
            })
            .unwrap_or(false)
    })
}

/// Appends `Accept-Encoding` to the `Vary` header if not already present (and not `*`).
pub(crate) fn append_vary_accept_encoding(headers: &mut HeaderMap) {
    let existing: Vec<&str> = headers
        .get_all(header::VARY)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect();
    let already_present = existing.iter().any(|val| {
        val.split(',').any(|token| {
            let trimmed = token.trim();
            trimmed == "*" || trimmed.eq_ignore_ascii_case("accept-encoding")
        })
    });
    if already_present {
        return;
    }
    if existing.is_empty() {
        headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    } else {
        let merged = format!("{}, Accept-Encoding", existing.join(", "));
        if let Ok(val) = HeaderValue::from_str(&merged) {
            headers.insert(header::VARY, val);
        }
    }
}

fn is_incompressible_content_type(headers: &HeaderMap) -> bool {
    let Some(ct) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let normalized = ct.trim().to_ascii_lowercase();
    INCOMPRESSIBLE_CONTENT_TYPE_PREFIXES
        .iter()
        .any(|prefix| normalized.starts_with(prefix))
}

/// Axum middleware that gzip-compresses eligible `200 OK` responses when the client sends
/// `Accept-Encoding: gzip`.
pub async fn gzip_response_middleware(req: Request, next: Next) -> Response {
    if !accepts_gzip(req.headers()) {
        return next.run(req).await;
    }

    let response = next.run(req).await;

    if response.status() != StatusCode::OK {
        return response;
    }
    if response.headers().contains_key(header::CONTENT_ENCODING) {
        return response;
    }
    if response.headers().contains_key(header::UPGRADE) {
        return response;
    }
    if is_incompressible_content_type(response.headers()) {
        return response;
    }

    let (mut parts, body) = response.into_parts();
    let Ok(raw) = axum::body::to_bytes(body, MAX_COMPRESS_BODY_BYTES).await else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "failed to collect response body for compression",
        )
            .into_response();
    };

    if raw.len() < MIN_GZIP_BYTES {
        return Response::from_parts(parts, Body::from(raw));
    }

    let raw_for_compress = raw.clone();
    let compressed_res = tokio::task::spawn_blocking(move || gzip_bytes(&raw_for_compress)).await;
    if let Ok(Ok(compressed)) = compressed_res {
        if compressed.len() < raw.len() {
            parts
                .headers
                .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            append_vary_accept_encoding(&mut parts.headers);
            parts.headers.remove(header::CONTENT_LENGTH);
            if let Ok(len_val) = HeaderValue::from_str(&compressed.len().to_string()) {
                parts.headers.insert(header::CONTENT_LENGTH, len_val);
            }
            return Response::from_parts(parts, Body::from(compressed));
        }
    }

    Response::from_parts(parts, Body::from(raw))
}
