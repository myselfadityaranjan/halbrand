use criterion::{black_box, criterion_group, criterion_main, Criterion, Throughput};
use halbrand_estel::{compute_frontier, SolverConfig};
use halbrand_gil::{extract_view, ExtractOptions, ViewKind};
use halbrand_ithil::{replay_trial, ReplayConfig};
use halbrand_silvertine::{synthetic_event_stream, synthetic_frontier_panel};

fn bench_ithil_replay_and_gil_extract(c: &mut Criterion) {
    let stream_10k = synthetic_event_stream("bench-10k", 10_000);
    let cutoff = 150_000;
    let cfg = ReplayConfig::at_cutoff(cutoff);
    let opts = ExtractOptions::default();

    let mut group = c.benchmark_group("silvertine_replay_extract");
    group.throughput(Throughput::Elements(10_000));

    group.bench_function("ithil_replay_10k_events", |b| {
        b.iter(|| {
            replay_trial(
                black_box("bench-10k"),
                black_box(&stream_10k),
                black_box(&cfg),
            )
            .unwrap()
        })
    });

    let replayed = replay_trial("bench-10k", &stream_10k, &cfg).unwrap();
    group.bench_function("gil_extract_order_v1_10k_events", |b| {
        b.iter(|| extract_view(black_box(&replayed), ViewKind::OrderV1, black_box(&opts)).unwrap())
    });
    group.finish();
}

fn bench_estel_frontier(c: &mut Criterion) {
    let (g12, o12) = synthetic_frontier_panel(12);
    let (g18, o18) = synthetic_frontier_panel(18);
    let mut group = c.benchmark_group("silvertine_estel_frontier");

    group.bench_function("exact_enumeration_width_12", |b| {
        b.iter(|| {
            compute_frontier(black_box(&g12), black_box(&o12), SolverConfig::lab_strict()).unwrap()
        })
    });

    group.bench_function("exact_branch_and_bound_width_18", |b| {
        b.iter(|| {
            compute_frontier(black_box(&g18), black_box(&o18), SolverConfig::default()).unwrap()
        })
    });
    group.finish();
}

criterion_group!(
    benches,
    bench_ithil_replay_and_gil_extract,
    bench_estel_frontier
);
criterion_main!(benches);
