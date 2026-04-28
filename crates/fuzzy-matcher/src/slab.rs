//! Scratch buffers reused across match invocations.
//!
//! Mirrors `util.Slab` from upstream fzf. The matcher carves slices
//! out of `i16` and `i32` backing storage to avoid per-call allocation.
//! Callers are expected to keep one [`Slab`] per worker thread.

#[derive(Debug, Clone, Default)]
pub struct Slab {
    pub i16: Vec<i16>,
    pub i32: Vec<i32>,
}

impl Slab {
    pub fn new(size16: usize, size32: usize) -> Self {
        Self {
            i16: vec![0; size16],
            i32: vec![0; size32],
        }
    }
}
