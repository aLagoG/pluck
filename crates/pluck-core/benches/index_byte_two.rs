//! Mirrors fzf's `BenchmarkIndexByteTwo_{10,100,1000}` and
//! `BenchmarkLastIndexByteTwo_*`. Compares the SIMD-backed
//! `memchr::memchr2` (what we actually use) against a naive byte
//! loop, so regressions in either are visible.
//!
//! Run with `cargo bench --bench index_byte_two`.

use criterion::{black_box, criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};

fn make_haystack(size: usize, needle_pos: usize) -> Vec<u8> {
    let mut data = vec![0u8; size];
    for i in 0..size {
        data[i] = b'a' + (i % 20) as u8;
    }
    if needle_pos < size {
        data[needle_pos] = b'Z';
    }
    data
}

#[inline(never)]
fn naive_index_byte_two(haystack: &[u8], b1: u8, b2: u8) -> Option<usize> {
    haystack.iter().position(|&b| b == b1 || b == b2)
}

#[inline(never)]
fn naive_last_index_byte_two(haystack: &[u8], b1: u8, b2: u8) -> Option<usize> {
    haystack.iter().rposition(|&b| b == b1 || b == b2)
}

fn bench_index_byte_two(c: &mut Criterion) {
    let mut group = c.benchmark_group("index_byte_two");
    for &(size, pos) in &[(10usize, 8usize), (100, 80), (1000, 800)] {
        let data = make_haystack(size, pos);
        group.throughput(Throughput::Bytes(size as u64));
        group.bench_with_input(BenchmarkId::new("memchr2", size), &data, |b, data| {
            b.iter(|| memchr::memchr2(b'Z', b'z', black_box(data)));
        });
        group.bench_with_input(BenchmarkId::new("naive", size), &data, |b, data| {
            b.iter(|| naive_index_byte_two(black_box(data), b'Z', b'z'));
        });
    }
    group.finish();
}

fn bench_last_index_byte_two(c: &mut Criterion) {
    let mut group = c.benchmark_group("last_index_byte_two");
    for &(size, pos) in &[(10usize, 2usize), (100, 20), (1000, 200)] {
        let data = make_haystack(size, pos);
        group.throughput(Throughput::Bytes(size as u64));
        group.bench_with_input(BenchmarkId::new("memchr2", size), &data, |b, data| {
            b.iter(|| memchr::memrchr2(b'Z', b'z', black_box(data)));
        });
        group.bench_with_input(BenchmarkId::new("naive", size), &data, |b, data| {
            b.iter(|| naive_last_index_byte_two(black_box(data), b'Z', b'z'));
        });
    }
    group.finish();
}

criterion_group!(benches, bench_index_byte_two, bench_last_index_byte_two);
criterion_main!(benches);
