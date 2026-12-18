use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use axum::body::Bytes;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

use crate::compression::{accepts_gzip, append_vary_accept_encoding, gzip_bytes};

/// Pre-compressed binary payload together with its deterministic strong `ETag`.
#[derive(Clone, Debug)]
pub struct CachedBinaryPayload {
    pub raw: Bytes,
    pub gzip: Bytes,
    pub etag: String,
}

impl CachedBinaryPayload {
    /// Builds a [`CachedBinaryPayload`] from raw bytes by computing its `ETag` and
    /// pre-compressing with gzip when compression reduces byte size.
    pub fn from_raw(raw: impl Into<Bytes>) -> std::io::Result<Self> {
        let raw = raw.into();
        let etag = compute_etag(&raw);
        let compressed = gzip_bytes(&raw)?;
        let gzip = if compressed.len() < raw.len() {
            Bytes::from(compressed)
        } else {
            Bytes::new()
        };
        Ok(Self { raw, gzip, etag })
    }

    fn byte_len(&self) -> usize {
        self.raw.len().saturating_add(self.gzip.len())
    }
}

/// Computes a deterministic quoted `ETag` from `Sha256` hex prefix (`"xxxxxxxxxxxxxxxxxxxxxxxx"`).
pub fn compute_etag(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let hex_digest = hex::encode(hasher.finalize());
    let prefix = hex_digest.get(..24).unwrap_or(&hex_digest);
    format!("\"{prefix}\"")
}

struct CacheEntry {
    payload: Arc<CachedBinaryPayload>,
    byte_len: usize,
}

#[derive(Default)]
struct CacheInner {
    entries: HashMap<String, CacheEntry>,
    order: VecDeque<String>,
    total_bytes: usize,
}

/// Thread-safe bounded byte-budget LRU cache for binary payloads.
#[derive(Debug)]
pub struct BinaryPayloadCache {
    max_entries: usize,
    max_bytes: usize,
    inner: Mutex<CacheInner>,
}

impl std::fmt::Debug for CacheInner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CacheInner")
            .field("len", &self.entries.len())
            .field("total_bytes", &self.total_bytes)
            .finish()
    }
}

impl BinaryPayloadCache {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            max_entries,
            max_bytes,
            inner: Mutex::new(CacheInner::default()),
        }
    }

    fn lock_inner(&self) -> MutexGuard<'_, CacheInner> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub fn get(&self, key: &str) -> Option<Arc<CachedBinaryPayload>> {
        let mut guard = self.lock_inner();
        let payload = guard
            .entries
            .get(key)
            .map(|entry| Arc::clone(&entry.payload))?;
        if let Some(pos) = guard.order.iter().position(|k| k == key) {
            if let Some(promoted) = guard.order.remove(pos) {
                guard.order.push_back(promoted);
            }
        }
        Some(payload)
    }

    pub fn insert(&self, key: String, payload: CachedBinaryPayload) -> Arc<CachedBinaryPayload> {
        let entry_bytes = payload.byte_len();
        let arc = Arc::new(payload);
        let mut guard = self.lock_inner();

        if let Some(old) = guard.entries.remove(&key) {
            guard.total_bytes = guard.total_bytes.saturating_sub(old.byte_len);
            guard.order.retain(|k| k != &key);
        }

        if self.max_entries == 0 || entry_bytes > self.max_bytes {
            return arc;
        }

        while guard.entries.len() >= self.max_entries
            || guard.total_bytes.saturating_add(entry_bytes) > self.max_bytes
        {
            let Some(evict_key) = guard.order.pop_front() else {
                break;
            };
            if let Some(removed) = guard.entries.remove(&evict_key) {
                guard.total_bytes = guard.total_bytes.saturating_sub(removed.byte_len);
            }
        }

        guard.order.push_back(key.clone());
        guard.entries.insert(
            key,
            CacheEntry {
                payload: Arc::clone(&arc),
                byte_len: entry_bytes,
            },
        );
        guard.total_bytes = guard.total_bytes.saturating_add(entry_bytes);
        arc
    }

    pub fn clear(&self) {
        let mut guard = self.lock_inner();
        guard.entries.clear();
        guard.order.clear();
        guard.total_bytes = 0;
    }

    /// Removes all cached entries whose keys satisfy `predicate`.
    pub fn remove_where(&self, mut predicate: impl FnMut(&str) -> bool) {
        let mut guard = self.lock_inner();
        let keys_to_remove: Vec<String> = guard
            .entries
            .keys()
            .filter(|k| predicate(k.as_str()))
            .cloned()
            .collect();
        for key in &keys_to_remove {
            if let Some(removed) = guard.entries.remove(key) {
                guard.total_bytes = guard.total_bytes.saturating_sub(removed.byte_len);
            }
        }
        if !keys_to_remove.is_empty() {
            let inner = &mut *guard;
            inner.order.retain(|k| inner.entries.contains_key(k));
        }
    }

    pub fn len(&self) -> usize {
        self.lock_inner().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn total_bytes(&self) -> usize {
        self.lock_inner().total_bytes
    }
}

fn if_none_match_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers.get_all(header::IF_NONE_MATCH).iter().any(|val| {
        val.to_str()
            .map(|raw| {
                raw.split(',').any(|candidate| {
                    let token = candidate.trim();
                    token == "*"
                        || token == etag
                        || token
                            .strip_prefix("W/")
                            .is_some_and(|weak| weak.trim() == etag)
                })
            })
            .unwrap_or(false)
    })
}

fn cache_control_header(immutable: bool) -> HeaderValue {
    if immutable {
        HeaderValue::from_static("public, max-age=31536000, immutable")
    } else {
        HeaderValue::from_static("no-cache")
    }
}

/// Builds an HTTP response from a [`CachedBinaryPayload`], handling `If-None-Match` (304)
/// and pre-compressed `gzip` content negotiation.
pub fn binary_payload_response(
    req_headers: &HeaderMap,
    payload: &CachedBinaryPayload,
    immutable: bool,
) -> Response {
    let mut headers = HeaderMap::new();
    if let Ok(etag_val) = HeaderValue::from_str(&payload.etag) {
        headers.insert(header::ETAG, etag_val);
    }
    append_vary_accept_encoding(&mut headers);
    headers.insert(header::CACHE_CONTROL, cache_control_header(immutable));

    if if_none_match_matches(req_headers, &payload.etag) {
        return (StatusCode::NOT_MODIFIED, headers).into_response();
    }

    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );

    if accepts_gzip(req_headers) && !payload.gzip.is_empty() {
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        return (StatusCode::OK, headers, payload.gzip.clone()).into_response();
    }

    (StatusCode::OK, headers, payload.raw.clone()).into_response()
}
