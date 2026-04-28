//! Scratch buffers reused across match invocations.
//!
//! Mirrors `util.Slab` from upstream fzf. Holds named per-purpose
//! buffers that V2 (and other matchers) borrow each call without
//! reallocating. Callers keep one [`Slab`] per worker thread.

#[derive(Debug, Clone, Default)]
pub struct Slab {
    /// Generic `i16` storage. Kept for API compatibility; not used by
    /// V2 anymore but reserved for future matchers that want to carve
    /// up a single backing slab.
    pub i16: Vec<i16>,
    /// Generic `i32` storage; same story as `i16`.
    pub i32: Vec<i32>,
    /// V2 phase-2 row buffers. Sized to the *windowed* input length
    /// (`max_idx - min_idx`).
    pub(crate) h0: Vec<i16>,
    pub(crate) c0: Vec<i16>,
    pub(crate) b: Vec<i16>,
    /// V2 phase-2 first-occurrence indices. Sized to the pattern length.
    pub(crate) f: Vec<i32>,
    /// V2 windowed input runes. Sized to the windowed input length.
    pub(crate) t: Vec<u32>,
    /// V2 phase-3 score matrix. Sized to `width * pattern_len`.
    pub(crate) h: Vec<i16>,
    pub(crate) c: Vec<i16>,
}

impl Slab {
    pub fn new(size16: usize, size32: usize) -> Self {
        Self {
            i16: vec![0; size16],
            i32: vec![0; size32],
            h0: Vec::new(),
            c0: Vec::new(),
            b: Vec::new(),
            f: Vec::new(),
            t: Vec::new(),
            h: Vec::new(),
            c: Vec::new(),
        }
    }

    /// Ensure the V2 buffers can hold the given windowed length and
    /// pattern length. `width` is the H/C matrix width — for the
    /// initial Phase 2 pass pass `width = 0` (those matrices are
    /// allocated separately at Phase 3).
    pub(crate) fn ensure_v2(&mut self, n: usize, m: usize, width_times_m: usize) {
        ensure_len(&mut self.h0, n);
        ensure_len(&mut self.c0, n);
        ensure_len(&mut self.b, n);
        ensure_len(&mut self.f, m);
        ensure_len(&mut self.t, n);
        ensure_len(&mut self.h, width_times_m);
        ensure_len(&mut self.c, width_times_m);
    }
}

fn ensure_len<T: Default + Clone>(v: &mut Vec<T>, len: usize) {
    if v.len() < len {
        v.resize(len, T::default());
    }
    // We always zero the prefix we're about to use so callers don't
    // see stale data from a previous call.
    for slot in &mut v[..len] {
        *slot = T::default();
    }
}
