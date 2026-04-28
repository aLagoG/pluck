//! Per-chunk match-result bitmap cache.
//!
//! When the user is typing in the TUI, the new query is almost always
//! a refinement of the previous one — adding a character can only
//! shrink the result set. Caching a bitmap of which items survived a
//! given query lets the next, longer query skip every item that was
//! already filtered out.
//!
//! Layout, mirroring `src/cache.go` in upstream fzf:
//! - Inputs are conceptually grouped into 1024-item chunks.
//! - For each (chunk_index, query_key) we store a `ChunkBitmap` —
//!   one bit per item in the chunk indicating "passed the filter".
//! - Lookups try the exact key first, then progressively shorter
//!   prefixes / suffixes (a previous query whose key is a substring
//!   of the current key produced a bitmap that's a strict superset
//!   of the new result, so it's safe to use it as a starting point).
//!
//! The cache is `Send + Sync` (internal `Mutex`) so it can be shared
//! across rayon workers in `Matcher::scan_par_with_cache`.

use std::collections::HashMap;
use std::sync::Mutex;

/// Items per chunk. Matches upstream's `chunkSize`.
pub const CHUNK_SIZE: usize = 1024;
/// Number of `u64` words needed for a `CHUNK_SIZE`-bit bitmap.
pub const CHUNK_BIT_WORDS: usize = CHUNK_SIZE.div_ceil(64);
/// Don't cache bitmaps for queries that left more than half the chunk
/// matching — the membership test costs more than re-checking those
/// items would. Mirrors upstream's `queryCacheMax = chunkSize / 2`.
pub const QUERY_CACHE_MAX: usize = CHUNK_SIZE / 2;

/// 1024-bit bitmap, one bit per slot in a chunk.
#[derive(Debug, Clone, Copy)]
pub struct ChunkBitmap(pub [u64; CHUNK_BIT_WORDS]);

impl Default for ChunkBitmap {
    fn default() -> Self {
        Self([0u64; CHUNK_BIT_WORDS])
    }
}

impl ChunkBitmap {
    pub fn set(&mut self, idx: usize) {
        debug_assert!(idx < CHUNK_SIZE);
        self.0[idx / 64] |= 1u64 << (idx % 64);
    }

    pub fn get(&self, idx: usize) -> bool {
        debug_assert!(idx < CHUNK_SIZE);
        self.0[idx / 64] & (1u64 << (idx % 64)) != 0
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|&w| w == 0)
    }
}

/// Per-chunk, per-query cache.
#[derive(Debug, Default)]
pub struct ChunkCache {
    inner: Mutex<HashMap<usize, HashMap<String, ChunkBitmap>>>,
}

impl ChunkCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop every cached entry. Call this when the input list itself
    /// changes (chunk indices would no longer line up with their
    /// stored data).
    pub fn clear(&self) {
        self.inner.lock().unwrap().clear();
    }

    /// Drop cached entries for one chunk only. Useful when an
    /// individual chunk gets rewritten.
    pub fn retire(&self, chunk_idx: usize) {
        self.inner.lock().unwrap().remove(&chunk_idx);
    }

    /// Stash a bitmap for `(chunk_idx, key)`. No-op for empty keys
    /// (matching everything isn't worth caching), partial chunks (size
    /// less than [`CHUNK_SIZE`]), or queries that left too many items
    /// matching to be worth indexing.
    pub fn add(
        &self,
        chunk_idx: usize,
        chunk_size: usize,
        key: &str,
        bitmap: ChunkBitmap,
        match_count: usize,
    ) {
        if key.is_empty() || chunk_size != CHUNK_SIZE || match_count > QUERY_CACHE_MAX {
            return;
        }
        let mut guard = self.inner.lock().unwrap();
        guard
            .entry(chunk_idx)
            .or_default()
            .insert(key.to_string(), bitmap);
    }

    /// Look up the exact bitmap for `(chunk_idx, key)`, if any.
    pub fn lookup(&self, chunk_idx: usize, key: &str) -> Option<ChunkBitmap> {
        if key.is_empty() {
            return None;
        }
        let guard = self.inner.lock().unwrap();
        guard.get(&chunk_idx).and_then(|m| m.get(key)).copied()
    }

    /// Find a previously cached bitmap whose key is a *substring* of
    /// `key` — that bitmap is a superset of any bitmap for `key`, so
    /// scanning only those items is correct.
    pub fn search_superset(&self, chunk_idx: usize, key: &str) -> Option<ChunkBitmap> {
        if key.is_empty() {
            return None;
        }
        let guard = self.inner.lock().unwrap();
        let m = guard.get(&chunk_idx)?;
        // Longest-first: try shorter and shorter substrings until we
        // run out. Both prefix and suffix variants are tried so that
        // backspace ("foob" → "foo") and append ("foo" → "foob") both
        // benefit. (Upstream walks idx 1..len; we mirror that.)
        let bytes = key.as_bytes();
        for idx in 1..key.len() {
            let prefix = &key[..key.len() - idx];
            let suffix_off = bytes.len() - (key.len() - idx);
            let suffix = std::str::from_utf8(&bytes[idx.min(bytes.len())..]).unwrap_or("");
            let _ = suffix_off; // keep names clear; not used directly
            for substr in [prefix, suffix] {
                if let Some(bm) = m.get(substr) {
                    return Some(*bm);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmap_set_get() {
        let mut bm = ChunkBitmap::default();
        assert!(!bm.get(0));
        bm.set(0);
        bm.set(63);
        bm.set(1023);
        assert!(bm.get(0));
        assert!(bm.get(63));
        assert!(bm.get(1023));
        assert!(!bm.get(1));
        assert!(!bm.get(64));
    }

    #[test]
    fn bitmap_is_empty() {
        let bm = ChunkBitmap::default();
        assert!(bm.is_empty());
        let mut bm = ChunkBitmap::default();
        bm.set(500);
        assert!(!bm.is_empty());
    }

    #[test]
    fn add_lookup_exact() {
        let cache = ChunkCache::new();
        let mut bm = ChunkBitmap::default();
        bm.set(7);
        cache.add(0, CHUNK_SIZE, "foo", bm, 1);
        let got = cache.lookup(0, "foo").unwrap();
        assert!(got.get(7));
    }

    #[test]
    fn add_skips_empty_or_partial_or_too_full() {
        let cache = ChunkCache::new();
        let bm = ChunkBitmap::default();
        cache.add(0, CHUNK_SIZE, "", bm, 0);
        assert!(cache.lookup(0, "").is_none());
        cache.add(1, CHUNK_SIZE - 1, "x", bm, 1);
        assert!(cache.lookup(1, "x").is_none());
        cache.add(2, CHUNK_SIZE, "y", bm, QUERY_CACHE_MAX + 1);
        assert!(cache.lookup(2, "y").is_none());
    }

    #[test]
    fn search_superset_finds_prefix_or_suffix() {
        let cache = ChunkCache::new();
        let mut bm = ChunkBitmap::default();
        bm.set(0);
        cache.add(0, CHUNK_SIZE, "foo", bm, 1);
        // Refining "foo" → "foob" should find the cached "foo".
        assert!(cache.search_superset(0, "foob").is_some());
        // Backspace "foob" → "oob" should find the cached "foo" via suffix? No,
        // "foo" is neither a prefix nor suffix of "oob"; expect None.
        assert!(cache.search_superset(0, "oob").is_none());
        // "ofoo" — "foo" is the suffix; expect Some.
        assert!(cache.search_superset(0, "ofoo").is_some());
    }

    #[test]
    fn clear_and_retire() {
        let cache = ChunkCache::new();
        let bm = ChunkBitmap::default();
        cache.add(0, CHUNK_SIZE, "foo", bm, 1);
        cache.add(1, CHUNK_SIZE, "bar", bm, 1);
        cache.retire(0);
        assert!(cache.lookup(0, "foo").is_none());
        assert!(cache.lookup(1, "bar").is_some());
        cache.clear();
        assert!(cache.lookup(1, "bar").is_none());
    }
}
