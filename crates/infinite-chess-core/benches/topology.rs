use criterion::{Criterion, black_box, criterion_group, criterion_main};
use infinite_chess_core::{
    Color, ContainmentWeights, EvaluationMode, MoveGenOptions, Piece, PieceType, Position,
    SearchConfig, compute_escape_topology, coord, load_fixture, load_fixture_dir, opposite,
    pseudo_legal_moves_for_side, rank_containment_moves, search, window_around,
};
use std::path::PathBuf;
use std::time::Duration;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src/fixtures")
}

fn bench_fixture_analysis(c: &mut Criterion) {
    let fixture = load_fixture(fixtures_dir().join("example-containment.json")).unwrap();
    c.bench_function("fixture_analysis/example-containment", |b| {
        b.iter(|| {
            rank_containment_moves(
                black_box(&fixture.position),
                fixture.side_to_analyze,
                fixture.analysis_window,
                black_box(&fixture.candidate_moves),
                ContainmentWeights::default(),
            )
            .unwrap()
        })
    });
}

fn bench_all_fixtures(c: &mut Criterion) {
    let fixtures = load_fixture_dir(fixtures_dir()).unwrap();
    c.bench_function("all_fixtures/batch", |b| {
        b.iter(|| {
            for fixture in &fixtures {
                rank_containment_moves(
                    black_box(&fixture.position),
                    fixture.side_to_analyze,
                    fixture.analysis_window,
                    black_box(&fixture.candidate_moves),
                    ContainmentWeights::default(),
                )
                .unwrap();
            }
        })
    });
}

fn bench_window_scaling(c: &mut Criterion) {
    let fixture = load_fixture(fixtures_dir().join("example-containment.json")).unwrap();
    let defender = opposite(fixture.side_to_analyze);
    let king = fixture.position.find_king(defender).unwrap();
    let mut group = c.benchmark_group("window_scaling/example-containment");
    for radius in 3..=10 {
        let window = window_around(king.coord, radius).unwrap();
        group.bench_with_input(format!("radius_{radius}"), &radius, |b, _| {
            b.iter(|| {
                compute_escape_topology(black_box(&fixture.position), defender, window).unwrap()
            })
        });
    }
    group.finish();
}

fn bench_candidate_scaling(c: &mut Criterion) {
    let fixture = load_fixture(fixtures_dir().join("example-containment.json")).unwrap();
    let options = MoveGenOptions::new(fixture.analysis_window);
    let generated =
        pseudo_legal_moves_for_side(&fixture.position, fixture.side_to_analyze, options);
    // Sample a few representative counts so the full bench run fits in the CI timeout while
    // still showing linear scaling.
    let counts: Vec<usize> = [1, 5, 10]
        .into_iter()
        .filter(|c| c <= &generated.len())
        .collect();
    let mut group = c.benchmark_group("candidate_scaling/example-containment");
    for count in counts {
        let candidates = &generated[..count];
        group.bench_with_input(format!("candidates_{count}"), &count, |b, _| {
            b.iter(|| {
                rank_containment_moves(
                    black_box(&fixture.position),
                    fixture.side_to_analyze,
                    fixture.analysis_window,
                    black_box(candidates),
                    ContainmentWeights::default(),
                )
                .unwrap()
            })
        });
    }
    group.finish();
}

fn bench_search_depth_scaling(c: &mut Criterion) {
    let containment = load_fixture(fixtures_dir().join("example-containment.json")).unwrap();
    let falsifier =
        load_fixture(fixtures_dir().join("search-falsifier-knight-cage-loses-piece.json")).unwrap();

    let mut group = c.benchmark_group("search_depth_scaling");
    for (name, fixture) in [
        ("example-containment", &containment),
        ("knight-cage", &falsifier),
    ] {
        let defender = opposite(fixture.side_to_analyze);
        let king = fixture.position.find_king(defender).unwrap();
        let window = window_around(king.coord, 6).unwrap();
        for depth in [1u32, 2] {
            let config = SearchConfig {
                analysis_window: window,
                depth,
                move_cap_policy: infinite_chess_core::MoveCapPolicy::Fixed(100),
                evaluation_mode: EvaluationMode::Combined,
                iterative_deepening: false,
                max_depth: depth,
                node_budget: None,
                enable_move_ordering: true,
                enable_tt: true,
                enable_quiescence: true,
                q_depth: 2,
                enable_eval_cache: false,
                fast_eval_ply_threshold: None,
                learned_evaluator: None,
                enable_symbolic_events: false,
            };
            group.bench_with_input(format!("{name}/depth_{depth}"), &config, |b, config| {
                b.iter(|| {
                    search(
                        black_box(&fixture.position),
                        fixture.side_to_analyze,
                        config.clone(),
                    )
                    .unwrap()
                })
            });
        }
    }
    group.finish();
}

fn bench_search_stack(c: &mut Criterion) {
    // Small position so depth-3 iterative deepening fits in the CI timeout.
    let position = Position::new([
        (
            coord(0, 0),
            Piece {
                piece_type: PieceType::King,
                color: Color::Black,
            },
        ),
        (
            coord(10, 10),
            Piece {
                piece_type: PieceType::King,
                color: Color::White,
            },
        ),
        (
            coord(1, 0),
            Piece {
                piece_type: PieceType::Rook,
                color: Color::White,
            },
        ),
        (
            coord(2, 0),
            Piece {
                piece_type: PieceType::Pawn,
                color: Color::Black,
            },
        ),
    ]);
    let window = window_around(coord(0, 0), 4).unwrap();
    let side = Color::White;

    let base_config = SearchConfig {
        analysis_window: window,
        depth: 2,
        move_cap_policy: infinite_chess_core::MoveCapPolicy::Fixed(100),
        evaluation_mode: EvaluationMode::MaterialOnly,
        iterative_deepening: false,
        max_depth: 2,
        node_budget: None,
        enable_move_ordering: true,
        enable_tt: true,
        enable_quiescence: true,
        q_depth: 2,
        enable_eval_cache: false,
        fast_eval_ply_threshold: None,
        learned_evaluator: None,
        enable_symbolic_events: false,
    };

    let mut id_config = base_config.clone();
    id_config.iterative_deepening = true;
    id_config.max_depth = 3;
    id_config.depth = 3;

    let mut group = c.benchmark_group("search_stack/small_material");
    group.bench_function("fixed_depth_2", |b| {
        b.iter(|| search(black_box(&position), side, base_config.clone()).unwrap())
    });
    group.bench_function("iterative_depth_3", |b| {
        b.iter(|| search(black_box(&position), side, id_config.clone()).unwrap())
    });
    group.bench_function("id_no_ordering", |b| {
        b.iter(|| {
            let mut cfg = id_config.clone();
            cfg.enable_move_ordering = false;
            search(black_box(&position), side, cfg).unwrap()
        })
    });
    group.bench_function("id_no_tt", |b| {
        b.iter(|| {
            let mut cfg = id_config.clone();
            cfg.enable_tt = false;
            search(black_box(&position), side, cfg).unwrap()
        })
    });
    group.finish();
}

fn bench_generated_move_count(c: &mut Criterion) {
    let fixtures = load_fixture_dir(fixtures_dir()).unwrap();
    let fixture_options: Vec<_> = fixtures
        .iter()
        .map(|f| {
            let options = MoveGenOptions::new(f.analysis_window);
            (f, options)
        })
        .collect();

    c.bench_function("generated_move_count/pseudo_legal_total", |b| {
        b.iter(|| {
            let total: usize = fixture_options
                .iter()
                .map(|(fixture, options)| {
                    black_box(
                        pseudo_legal_moves_for_side(
                            &fixture.position,
                            fixture.side_to_analyze,
                            *options,
                        )
                        .len(),
                    )
                })
                .sum();
            black_box(total)
        })
    });

    // Per-fixture move counts are useful for capacity planning. We avoid a separate slow
    // benchmark group and instead print them once during setup so they appear in the log.
    for (fixture, options) in &fixture_options {
        let count =
            pseudo_legal_moves_for_side(&fixture.position, fixture.side_to_analyze, *options).len();
        eprintln!(
            "generated_move_count/per_fixture: {} = {}",
            fixture.name, count
        );
    }
}

criterion_group! {
    name = benches;
    config = Criterion::default()
        .warm_up_time(Duration::from_secs(2))
        .measurement_time(Duration::from_secs(3));
    targets = bench_fixture_analysis,
        bench_all_fixtures,
        bench_window_scaling,
        bench_candidate_scaling,
        bench_search_depth_scaling,
        bench_search_stack,
        bench_generated_move_count
}
criterion_main!(benches);
