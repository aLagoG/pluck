//! Rune/byte-aware text wrapper.
//!
//! Mirrors `util.Chars` from upstream fzf. The original packs both
//! `[]byte` (ASCII fast path) and `[]rune` (UTF-8 fallback) into one
//! struct via an unsafe slice cast. We keep the same observable API
//! but store the two representations as a small enum so the safety
//! story is straightforward.
//!
//! The ASCII fast path matters: most lines fzf processes are ASCII,
//! and the matcher gets to use `memchr` directly on raw bytes instead
//! of decoding each rune.
//!
//! `Chars<'a>` is lifetime-parameterised so the byte storage can
//! *borrow* from a caller-owned buffer when the input is ASCII —
//! avoids one allocation per matched line on huge `--filter` runs.

use std::borrow::Cow;

#[derive(Debug, Clone)]
enum Storage<'a> {
    /// Pure-ASCII input. The matcher can index byte-for-byte. Borrowed
    /// when constructed from `from_bytes` / `from_str`; owned when
    /// constructed from `from_bytes_owned`.
    Bytes(Cow<'a, [u8]>),
    /// Contains non-ASCII; each element is one Unicode scalar.
    /// Always owned — UTF-8 decoding requires building the rune list.
    Runes(Vec<char>),
}

#[derive(Debug, Clone)]
pub struct Chars<'a> {
    storage: Storage<'a>,
    /// Optional caller-attached identifier (mirrors upstream `Index`).
    /// Used by higher layers (item lists) to remember the original
    /// source line; the matcher itself never reads it.
    pub index: i32,
    trim_length: Option<u16>,
}

impl<'a> Chars<'a> {
    /// Build from raw bytes, choosing the ASCII fast path when
    /// possible. Borrows from `bytes` for the lifetime `'a` — no
    /// allocation when the input is pure ASCII.
    pub fn from_bytes(bytes: &'a [u8]) -> Self {
        match Self::first_non_ascii(bytes) {
            None => Self {
                storage: Storage::Bytes(Cow::Borrowed(bytes)),
                index: 0,
                trim_length: None,
            },
            Some(boundary) => {
                // Decode the rest as UTF-8. Upstream is strict about
                // requiring valid UTF-8 here too.
                let mut runes: Vec<char> = bytes[..boundary].iter().map(|&b| b as char).collect();
                runes.extend(std::str::from_utf8(&bytes[boundary..]).unwrap_or("").chars());
                Self {
                    storage: Storage::Runes(runes),
                    index: 0,
                    trim_length: None,
                }
            }
        }
    }

    pub fn from_str(s: &'a str) -> Self {
        Self::from_bytes(s.as_bytes())
    }
}

impl Chars<'static> {
    /// Build from owned bytes — no borrow, the resulting `Chars` is
    /// `'static` and self-contained.
    pub fn from_bytes_owned(bytes: Vec<u8>) -> Self {
        match Self::first_non_ascii(&bytes) {
            None => Self {
                storage: Storage::Bytes(Cow::Owned(bytes)),
                index: 0,
                trim_length: None,
            },
            Some(boundary) => {
                let mut runes: Vec<char> = bytes[..boundary].iter().map(|&b| b as char).collect();
                runes.extend(std::str::from_utf8(&bytes[boundary..]).unwrap_or("").chars());
                Self {
                    storage: Storage::Runes(runes),
                    index: 0,
                    trim_length: None,
                }
            }
        }
    }

    pub fn from_runes(runes: Vec<char>) -> Self {
        Self {
            storage: Storage::Runes(runes),
            index: 0,
            trim_length: None,
        }
    }
}

impl<'a> Chars<'a> {

    fn first_non_ascii(bytes: &[u8]) -> Option<usize> {
        bytes.iter().position(|b| *b >= 0x80)
    }

    /// True if the storage is the ASCII byte fast path.
    pub fn is_bytes(&self) -> bool {
        matches!(self.storage, Storage::Bytes(_))
    }

    /// Raw byte view. Only meaningful when [`is_bytes`] is true.
    pub fn bytes(&self) -> Option<&[u8]> {
        match &self.storage {
            Storage::Bytes(b) => Some(b),
            Storage::Runes(_) => None,
        }
    }

    /// Number of runes in the text.
    pub fn len(&self) -> usize {
        match &self.storage {
            Storage::Bytes(b) => b.len(),
            Storage::Runes(r) => r.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Retrieve the rune at `i`. Panics if out of bounds — same as
    /// upstream's `Get`, which indexes the underlying slice directly.
    pub fn get(&self, i: usize) -> char {
        match &self.storage {
            Storage::Bytes(b) => b[i] as char,
            Storage::Runes(r) => r[i],
        }
    }

    /// Copy runes starting at `from` into `dest` (length-limited by `dest`).
    pub fn copy_runes(&self, dest: &mut [char], from: usize) {
        match &self.storage {
            Storage::Bytes(b) => {
                for (slot, byte) in dest.iter_mut().zip(b[from..].iter()) {
                    *slot = *byte as char;
                }
            }
            Storage::Runes(r) => {
                for (slot, c) in dest.iter_mut().zip(r[from..].iter()) {
                    *slot = *c;
                }
            }
        }
    }

    pub fn to_runes(&self) -> Vec<char> {
        match &self.storage {
            Storage::Bytes(b) => b.iter().map(|&x| x as char).collect(),
            Storage::Runes(r) => r.clone(),
        }
    }

    pub fn to_string(&self) -> String {
        match &self.storage {
            Storage::Bytes(b) => {
                // ASCII; safe to interpret directly.
                String::from_utf8_lossy(b).into_owned()
            }
            Storage::Runes(r) => r.iter().collect(),
        }
    }

    /// Number of leading whitespace characters.
    pub fn leading_whitespaces(&self) -> usize {
        let mut n = 0;
        let len = self.len();
        while n < len && self.get(n).is_whitespace() {
            n += 1;
        }
        n
    }

    /// Number of trailing whitespace characters.
    pub fn trailing_whitespaces(&self) -> usize {
        let len = self.len();
        let mut n = 0;
        while n < len {
            if !self.get(len - 1 - n).is_whitespace() {
                break;
            }
            n += 1;
        }
        n
    }

    /// Length after trimming leading/trailing whitespace, cached on
    /// first access (mirrors upstream's lazy `trimLength`).
    pub fn trim_length(&mut self) -> u16 {
        if let Some(v) = self.trim_length {
            return v;
        }
        let len = self.len();
        // Find last non-space index.
        let mut i: isize = len as isize - 1;
        while i >= 0 && self.get(i as usize).is_whitespace() {
            i -= 1;
        }
        if i < 0 {
            self.trim_length = Some(0);
            return 0;
        }
        let mut j = 0usize;
        while j < len && self.get(j).is_whitespace() {
            j += 1;
        }
        let v = (i as usize - j + 1) as u16;
        self.trim_length = Some(v);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_fast_path() {
        let c = Chars::from_str("hello");
        assert!(c.is_bytes());
        assert_eq!(c.len(), 5);
        assert_eq!(c.get(0), 'h');
        assert_eq!(c.to_string(), "hello");
    }

    #[test]
    fn unicode_falls_back_to_runes() {
        let c = Chars::from_str("Só Danço");
        assert!(!c.is_bytes());
        assert_eq!(c.len(), 8);
        assert_eq!(c.get(0), 'S');
        assert_eq!(c.get(1), 'ó');
    }

    #[test]
    fn ascii_to_string_roundtrips() {
        let c = Chars::from_str("hello");
        assert_eq!(c.to_string(), "hello");
        let c = Chars::from_str("");
        assert_eq!(c.to_string(), "");
        assert!(c.is_empty());
    }

    #[test]
    fn unicode_to_string_roundtrips() {
        let c = Chars::from_str("Café");
        assert!(!c.is_bytes());
        assert_eq!(c.to_string(), "Café");
        assert_eq!(c.len(), 4);
        assert_eq!(c.get(3), 'é');
    }

    #[test]
    fn ascii_prefix_with_unicode_suffix_indexes_correctly() {
        // Boundary at byte 5 ("hello") then "ó" (2 bytes UTF-8).
        let c = Chars::from_str("helloó");
        assert!(!c.is_bytes());
        assert_eq!(c.len(), 6);
        for (i, expected) in [(0, 'h'), (1, 'e'), (4, 'o'), (5, 'ó')].iter() {
            assert_eq!(c.get(*i), *expected, "index {i}");
        }
    }

    #[test]
    fn copy_runes_into_dest_for_both_storages() {
        let c = Chars::from_str("abcdef");
        let mut buf = ['_'; 4];
        c.copy_runes(&mut buf, 2);
        assert_eq!(buf, ['c', 'd', 'e', 'f']);

        let c = Chars::from_str("aébcd");
        let mut buf = ['_'; 3];
        c.copy_runes(&mut buf, 1);
        assert_eq!(buf, ['é', 'b', 'c']);
    }

    #[test]
    fn to_runes_for_both_storages() {
        assert_eq!(Chars::from_str("abc").to_runes(), vec!['a', 'b', 'c']);
        assert_eq!(Chars::from_str("aé").to_runes(), vec!['a', 'é']);
    }

    #[test]
    fn whitespace_helpers() {
        let mut c = Chars::from_str("  hello  ");
        assert_eq!(c.leading_whitespaces(), 2);
        assert_eq!(c.trailing_whitespaces(), 2);
        assert_eq!(c.trim_length(), 5);
        // cached
        assert_eq!(c.trim_length(), 5);
    }
}
