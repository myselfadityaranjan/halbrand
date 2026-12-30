use criterion::{black_box, criterion_group, criterion_main, Criterion, Throughput};
use halbrand_estel::{compute_frontier, Limits, SolverConfig};
use halbrand_gil::{extract_view, ExtractOptions, ViewKind};
use halbrand_ithil::{replay_trial, ReplayConfig};
use halbrand_silvertine::{synthetic_event_stream, synthetic_frontier_table};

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
    let mut group = c.benchmark_group("silvertine_estel_frontier");
    group.sample_size(10);
    for groups in [12, 50, 175, 500] {
        let table = synthetic_frontier_table(groups, 2);
        group.bench_function(format!("whole_curve_{groups}_groups"), |b| {
            b.iter(|| {
                compute_frontier(
                    black_box(&table),
                    &SolverConfig::default(),
                    Limits::default(),
                )
                .unwrap()
            })
        });
    }
    group.finish();
}

criterion_group!(
    benches,
    bench_ithil_replay_and_gil_extract,
    bench_estel_frontier
);
criterion_main!(benches);
