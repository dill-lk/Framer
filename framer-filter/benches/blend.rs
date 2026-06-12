//! Benchmark: SIMD vs scalar alpha-blend, to prove the SIMD speedup.
//!
//! Run with `cargo bench -p framer-filter`.

use criterion::{black_box, criterion_group, criterion_main, Criterion, Throughput};
use framer_filter::simd::{active_kernel, alpha_blend, blend_scalar};

fn bench_blend(c: &mut Criterion) {
    // A 1080p luma plane's worth of bytes.
    let n = 1920 * 1080;
    let a = vec![123u8; n];
    let b = vec![57u8; n];
    let mut dst = vec![0u8; n];

    eprintln!("active SIMD kernel: {}", active_kernel());

    let mut group = c.benchmark_group("alpha_blend_1080p");
    group.throughput(Throughput::Bytes(n as u64));

    group.bench_function("dispatch (best available)", |bn| {
        bn.iter(|| alpha_blend(black_box(&mut dst), black_box(&a), black_box(&b), 128))
    });

    group.bench_function("scalar (reference)", |bn| {
        bn.iter(|| blend_scalar(black_box(&mut dst), black_box(&a), black_box(&b), 128))
    });

    group.finish();
}

criterion_group!(benches, bench_blend);
criterion_main!(benches);
