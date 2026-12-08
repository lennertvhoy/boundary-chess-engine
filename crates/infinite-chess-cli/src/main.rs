use anyhow::Context;
use clap::{Parser, Subcommand};
use infinite_chess_core::{
    BenchmarkFixture, BoardCompatibilityMode, CandidateContainmentAnalysis, Color,
    ContainmentWeights, DatasetGenerator, EngineProfile, EscapeCertificateConfig, EvaluationMode,
    FEATURE_COUNT, IcnExportOptions, LearnedEvaluator, MatchConfig, MatchResult, MoveGenOptions,
    MoveKey, MoveLegality, Position, SearchConfig, SearchResult, StabilityGrade,
    TrustedHoldoutConfig, bounded_perft, build_analysis_trace, classical_perft,
    classify_move_legality, compute_escape_certificate, evaluate_position,
    evaluate_trusted_holdout, export_fixture_to_icn, export_game_state_to_icn, extract_features,
    format_coord, is_boundary_square, legal_moves, legal_moves_for_side, load_fixture,
    load_fixture_dir, parse_icn_to_position, play_match, pseudo_legal_moves_for_side,
    rank_containment_moves, search, stability_report_for_fixture, trace_to_json, trace_to_jsonl,
    verify_escape_certificate, window_around,
};
use serde::Serialize;
use std::cmp::Ordering;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "infinite-chess-cli")]
#[command(about = "BoundaryChessEngine Rust topology lab CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Analyze {
        fixture: PathBuf,
        #[arg(long)]
        trace_out: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    Benchmark {
        #[arg(long, default_value = "src/fixtures")]
        fixtures_dir: PathBuf,
        #[arg(long)]
        trace_dir: Option<PathBuf>,
        #[arg(long)]
        jsonl_out: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    Stability {
        #[arg(long, default_value = "src/fixtures")]
        fixtures_dir: PathBuf,
        #[arg(long, default_value = "4,6,8,10", value_delimiter = ',')]
        windows: Vec<i64>,
        #[arg(long)]
        json: bool,
    },
    Search {
        fixture: PathBuf,
        #[arg(long, default_value = "2")]
        depth: u32,
        #[arg(long)]
        max_depth: Option<u32>,
        #[arg(long)]
        node_budget: Option<u64>,
        #[arg(long, default_value = "8")]
        window: i64,
        #[arg(long, default_value = "50")]
        move_cap: usize,
        #[arg(long, default_value = "combined")]
        mode: EvalModeArg,
        #[arg(long, default_value = "on")]
        move_ordering: OnOffArg,
        #[arg(long, default_value = "on")]
        tt: OnOffArg,
        #[arg(long, default_value = "on")]
        quiescence: OnOffArg,
        #[arg(long)]
        root_move_cap: Option<usize>,
        #[arg(long, default_value = "off")]
        adaptive_move_cap: OnOffArg,
        #[arg(long)]
        quiet_move_cap: Option<usize>,
        #[arg(long, default_value = "off")]
        eval_cache: OnOffArg,
        #[arg(long)]
        fast_eval_ply_threshold: Option<u32>,
        #[arg(long)]
        learned_eval_model: Option<PathBuf>,
        /// ICE-030: materialize symbolic critical-event moves from slider
        /// rays truncated by the window and report coverage.
        #[arg(long, default_value = "off")]
        symbolic_events: OnOffArg,
        #[arg(long)]
        json: bool,
    },
    Compare {
        fixture: PathBuf,
        #[arg(long, default_value = "2")]
        depth: u32,
        #[arg(long, default_value = "3")]
        max_depth: u32,
        #[arg(long)]
        node_budget: Option<u64>,
        #[arg(long, default_value = "8")]
        window: i64,
        #[arg(long, default_value = "50")]
        move_cap: usize,
        #[arg(long, default_value = "off")]
        symbolic_events: OnOffArg,
        #[arg(long)]
        json: bool,
    },
    Gauntlet {
        #[arg(long, default_value = "src/fixtures")]
        fixtures_dir: PathBuf,
        #[arg(long, default_value = "2")]
        depth: u32,
        #[arg(long, default_value = "8")]
        window: i64,
        #[arg(long, default_value = "50")]
        move_cap: usize,
        #[arg(long, default_value = "off")]
        symbolic_events: OnOffArg,
        #[arg(long)]
        json: bool,
    },
    Adjudicate {
        #[arg(long, default_value = "src/fixtures")]
        fixtures_dir: PathBuf,
        #[arg(long, default_value = "2")]
        depth: u32,
        #[arg(long, default_value = "8")]
        window: i64,
        #[arg(long, default_value = "50")]
        move_cap: usize,
        #[arg(long, default_value = "off")]
        symbolic_events: OnOffArg,
        #[arg(long)]
        previous_baseline: Option<PathBuf>,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Run the ICE-031 exploratory 2x2 topology-evaluation/symbolic-event
    /// factorial. Oracle-dependent efficacy metrics remain explicitly
    /// unavailable until independently verified targets exist.
    Ablate {
        #[arg(long, default_value = "src/fixtures")]
        fixtures_dir: PathBuf,
        #[arg(long)]
        category: Option<String>,
        #[arg(long, default_value = "2")]
        depth: u32,
        #[arg(long, default_value = "8")]
        window: i64,
        #[arg(long, default_value = "200")]
        move_cap: usize,
        /// Permit exploratory output even when the move cap invalidates an
        /// equal-domain comparison. Closure evidence should leave this off.
        #[arg(long)]
        allow_cap_hits: bool,
        #[arg(long)]
        json: bool,
    },
    /// Run the ICE-031B independently targeted synthetic holdout. The target
    /// is exact only within the emitted bounded protocol; incomplete cases stay
    /// UNKNOWN rather than becoming proxy metrics.
    TrustedHoldout {
        #[arg(long, default_value = "2")]
        depth: u32,
        #[arg(long, default_value = "4")]
        window: i64,
        #[arg(long, default_value = "200")]
        move_cap: usize,
        #[arg(long, default_value = "20000")]
        work_budget: u64,
        #[arg(long, default_value = "on")]
        quiescence: OnOffArg,
        #[arg(long, default_value = "1")]
        q_depth: u32,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    Match {
        #[arg(long)]
        fixture: PathBuf,
        #[arg(long)]
        white: String,
        #[arg(long)]
        black: String,
        #[arg(long, default_value = "4")]
        window: i64,
        #[arg(long, default_value = "10")]
        max_plies: u32,
        #[arg(long, default_value = "10000")]
        node_budget: u64,
        #[arg(long, default_value = "50")]
        move_cap: usize,
        #[arg(long)]
        learned_eval_model: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    Ladder {
        #[arg(long, default_value = "src/fixtures")]
        fixtures_dir: PathBuf,
        #[arg(long, default_value = "4")]
        window: i64,
        #[arg(long, default_value = "5")]
        max_plies: u32,
        #[arg(long, default_value = "10000")]
        node_budget: u64,
        #[arg(long, default_value = "50")]
        move_cap: usize,
        #[arg(long)]
        include_slow: bool,
        #[arg(long)]
        symmetric: bool,
        #[arg(long)]
        learned_eval_model: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    Sweep {
        #[arg(long, default_value = "src/fixtures")]
        fixtures_dir: PathBuf,
        #[arg(long, default_value = "8")]
        window: i64,
        #[arg(long, default_value = "20")]
        max_plies: u32,
        #[arg(long, default_value = "50000")]
        node_budget: u64,
        #[arg(
            long,
            default_value = "combined_depth2,combined_depth2_q",
            value_delimiter = ','
        )]
        profiles: Vec<String>,
        #[arg(long, default_value = "50,100,200,400", value_delimiter = ',')]
        move_caps: Vec<usize>,
        #[arg(long)]
        json: bool,
    },
    ExportIcn {
        fixture: PathBuf,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        state_aware: bool,
    },
    HydrochessLegalAlign {
        #[arg(long, default_value = "src/fixtures/perft")]
        fixtures_dir: PathBuf,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        markdown: bool,
    },
    FeaturesExport {
        #[arg(long, default_value = "src/fixtures")]
        fixtures_dir: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    DatasetGenerate {
        #[arg(long, default_value = "src/fixtures")]
        fixtures_dir: PathBuf,
        #[arg(long, default_value = "runs/dataset")]
        output_dir: PathBuf,
        #[arg(long, default_value = "1,2", value_delimiter = ',')]
        depths: Vec<u32>,
        #[arg(long, default_value = "8")]
        window_radius: i64,
        #[arg(long, default_value = "200")]
        move_cap: usize,
        #[arg(long)]
        include_selfplay: bool,
        #[arg(long, default_value = "10")]
        selfplay_plies: u32,
        #[arg(long, default_value = "0.8")]
        train_fraction: f64,
        #[arg(long, default_value = "42")]
        seed: u64,
        #[arg(long)]
        json: bool,
    },
    EvalCompare {
        fixture: PathBuf,
        #[arg(long)]
        model: PathBuf,
        #[arg(long, default_value = "8")]
        window: i64,
        #[arg(long)]
        json: bool,
    },
    TrainEvaluator {
        #[arg(long)]
        train: PathBuf,
        #[arg(long)]
        val: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "linear")]
        model_type: String,
        #[arg(long, default_value = "0.0")]
        l2: f64,
        #[arg(long, default_value = "42")]
        seed: u32,
        #[arg(long)]
        json: bool,
    },
    ImportIcn {
        input: String,
        #[arg(long)]
        json: bool,
    },
    LegalMoves {
        fixture: PathBuf,
        #[arg(long, default_value = "8")]
        window: i64,
        #[arg(long)]
        json: bool,
    },
    Perft {
        fixture: PathBuf,
        #[arg(long, default_value = "1")]
        depth: u32,
        #[arg(long, default_value = "8")]
        window: i64,
        #[arg(long)]
        json: bool,
    },
    PerftSuite {
        #[arg(long, default_value = "src/fixtures/perft")]
        fixtures_dir: PathBuf,
        #[arg(long, default_value = "3")]
        depth: u32,
        #[arg(long)]
        json: bool,
    },
    Rejections {
        fixture: PathBuf,
        #[arg(long, default_value = "8")]
        window: i64,
        #[arg(long)]
        json: bool,
    },
    EscapeCert {
        fixture: PathBuf,
        #[arg(long, default_value = "black")]
        defender: String,
        #[arg(long, default_value = "3")]
        margin: i64,
        #[arg(long, default_value = "100000")]
        node_budget: usize,
        #[arg(long)]
        json: bool,
        /// Skip the independent verifier pass on the produced certificate.
        #[arg(long)]
        no_verify: bool,
    },
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum EvalModeArg {
    Material,
    Topology,
    Exchange,
    CombinedWithoutTopology,
    Combined,
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum OnOffArg {
    On,
    Off,
}

impl OnOffArg {
    fn is_on(self) -> bool {
        matches!(self, OnOffArg::On)
    }
}

#[derive(Debug, Serialize)]
struct FixtureSummary {
    fixture_id: String,
    name: String,
    category: String,
    candidate_count: usize,
    best_topology: Option<String>,
    best_material_delta: Option<String>,
    best_mobility_delta: Option<String>,
    best_safe_square_delta: Option<String>,
    best_combined_baseline: Option<String>,
    topology_score: Option<i32>,
    baseline_score: Option<i32>,
    agrees_with_combined_baseline: bool,
    boundary_leaks_before: usize,
    duration_ms: u128,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Analyze {
            fixture,
            trace_out,
            json,
        } => analyze_command(&fixture, trace_out.as_deref(), json),
        Commands::Benchmark {
            fixtures_dir,
            trace_dir,
            jsonl_out,
            json,
        } => benchmark_command(
            &fixtures_dir,
            trace_dir.as_deref(),
            jsonl_out.as_deref(),
            json,
        ),
        Commands::Stability {
            fixtures_dir,
            windows,
            json,
        } => stability_command(&fixtures_dir, &windows, json),
        Commands::Search {
            fixture,
            depth,
            max_depth,
            node_budget,
            window,
            move_cap,
            mode,
            move_ordering,
            tt,
            quiescence,
            root_move_cap,
            adaptive_move_cap,
            quiet_move_cap,
            eval_cache,
            fast_eval_ply_threshold,
            learned_eval_model,
            symbolic_events,
            json,
        } => search_command(
            &fixture,
            depth,
            max_depth,
            node_budget,
            window,
            move_cap,
            mode,
            move_ordering,
            tt,
            quiescence,
            root_move_cap,
            adaptive_move_cap,
            quiet_move_cap,
            eval_cache,
            fast_eval_ply_threshold,
            learned_eval_model,
            symbolic_events,
            json,
        ),
        Commands::Compare {
            fixture,
            depth,
            max_depth,
            node_budget,
            window,
            move_cap,
            symbolic_events,
            json,
        } => compare_command(
            &fixture,
            depth,
            max_depth,
            node_budget,
            window,
            move_cap,
            symbolic_events,
            json,
        ),
        Commands::Gauntlet {
            fixtures_dir,
            depth,
            window,
            move_cap,
            symbolic_events,
            json,
        } => gauntlet_command(
            &fixtures_dir,
            depth,
            window,
            move_cap,
            symbolic_events,
            json,
        ),
        Commands::Adjudicate {
            fixtures_dir,
            depth,
            window,
            move_cap,
            previous_baseline,
            output,
            symbolic_events,
            json,
        } => adjudicate_command(
            &fixtures_dir,
            depth,
            window,
            move_cap,
            previous_baseline.as_deref(),
            output.as_deref(),
            symbolic_events,
            json,
        ),
        Commands::Ablate {
            fixtures_dir,
            category,
            depth,
            window,
            move_cap,
            allow_cap_hits,
            json,
        } => ablate_command(
            &fixtures_dir,
            category.as_deref(),
            depth,
            window,
            move_cap,
            allow_cap_hits,
            json,
        ),
        Commands::TrustedHoldout {
            depth,
            window,
            move_cap,
            work_budget,
            quiescence,
            q_depth,
            output,
            json,
        } => trusted_holdout_command(
            TrustedHoldoutConfig {
                depth,
                window_radius: window,
                move_cap,
                work_budget,
                quiescence_enabled: quiescence.is_on(),
                q_depth,
            },
            output.as_deref(),
            json,
        ),
        Commands::Match {
            fixture,
            white,
            black,
            window,
            max_plies,
            node_budget,
            move_cap,
            learned_eval_model,
            json,
        } => match_command(
            &fixture,
            &white,
            &black,
            window,
            max_plies,
            node_budget,
            move_cap,
            learned_eval_model,
            json,
        ),
        Commands::Ladder {
            fixtures_dir,
            window,
            max_plies,
            node_budget,
            move_cap,
            include_slow,
            symmetric,
            learned_eval_model,
            json,
        } => ladder_command(
            &fixtures_dir,
            window,
            max_plies,
            node_budget,
            move_cap,
            include_slow,
            symmetric,
            learned_eval_model,
            json,
        ),
        Commands::Sweep {
            fixtures_dir,
            window,
            max_plies,
            node_budget,
            profiles,
            move_caps,
            json,
        } => sweep_command(
            &fixtures_dir,
            window,
            max_plies,
            node_budget,
            &profiles,
            &move_caps,
            json,
        ),
        Commands::ExportIcn {
            fixture,
            json,
            state_aware,
        } => export_icn_command(&fixture, json, state_aware),
        Commands::HydrochessLegalAlign {
            fixtures_dir,
            json,
            markdown,
        } => hydrochess_legal_align_command(&fixtures_dir, json, markdown),
        Commands::FeaturesExport {
            fixtures_dir,
            output,
            json,
        } => features_export_command(&fixtures_dir, output.as_deref(), json),
        Commands::DatasetGenerate {
            fixtures_dir,
            output_dir,
            depths,
            window_radius,
            move_cap,
            include_selfplay,
            selfplay_plies,
            train_fraction,
            seed,
            json,
        } => dataset_generate_command(
            &fixtures_dir,
            &output_dir,
            &depths,
            window_radius,
            move_cap,
            include_selfplay,
            selfplay_plies,
            train_fraction,
            seed,
            json,
        ),
        Commands::EvalCompare {
            fixture,
            model,
            window,
            json,
        } => eval_compare_command(&fixture, &model, window, json),
        Commands::TrainEvaluator {
            train,
            val,
            out,
            model_type,
            l2,
            seed,
            json,
        } => train_evaluator_command(&train, &val, &out, &model_type, l2, seed, json),
        Commands::ImportIcn { input, json } => import_icn_command(input, json),
        Commands::LegalMoves {
            fixture,
            window,
            json,
        } => legal_moves_command(&fixture, window, json),
        Commands::Perft {
            fixture,
            depth,
            window,
            json,
        } => perft_command(&fixture, depth, window, json),
        Commands::PerftSuite {
            fixtures_dir,
            depth,
            json,
        } => perft_suite_command(&fixtures_dir, depth, json),
        Commands::Rejections {
            fixture,
            window,
            json,
        } => rejections_command(&fixture, window, json),
        Commands::EscapeCert {
            fixture,
            defender,
            margin,
            node_budget,
            json,
            no_verify,
        } => escape_cert_command(&fixture, &defender, margin, node_budget, json, no_verify),
    }
}

fn analyze_command(
    fixture_path: &Path,
    trace_out: Option<&Path>,
    json: bool,
) -> anyhow::Result<()> {
    let fixture = load_fixture(fixture_path)
        .with_context(|| format!("failed to load fixture {}", fixture_path.display()))?;
    let started = Instant::now();
    let result = rank_containment_moves(
        &fixture.position,
        fixture.side_to_analyze,
        fixture.analysis_window,
        &fixture.candidate_moves,
        ContainmentWeights::default(),
    )?;
    let elapsed = started.elapsed();
    let trace = build_analysis_trace(&fixture, &result)?;

    if let Some(trace_out) = trace_out {
        write_text(trace_out, &trace_to_json(&trace)?)?;
    }

    if json {
        println!("{}", trace_to_json(&trace)?);
        return Ok(());
    }

    let defender_king = fixture.position.find_king(result.defender)?;
    println!("Fixture: {}", fixture.name);
    println!("Category: {}", fixture.category);
    println!("Side to analyze: {}", result.side_to_analyze);
    println!(
        "Defender king: {} at {}",
        result.defender,
        format_coord(defender_king.coord)
    );
    println!(
        "Analysis window: x={}..{}, y={}..{}",
        result.window.min_x, result.window.max_x, result.window.min_y, result.window.max_y
    );
    println!(
        "Safe-square count before: {}",
        result.before.safety.safe_square_count
    );
    println!(
        "Escape components before: {}; king-reachable={}; king-region={}; escape-ports={}; boundary-leaks={}",
        result.before.components.len(),
        result.before.king_reachable_component_ids.len(),
        result.before.king_reachable_safe_count,
        result.before.king_escape_port_count,
        result.before.king_reachable_boundary_count
    );
    println!("Rust analysis time: {:.2?}", elapsed);
    println!();
    println!("Candidate moves:");

    for candidate in &result.candidates {
        print_candidate(candidate);
    }

    if let Some(expected) = &fixture.expected
        && let Some(qualitative) = &expected.qualitative
    {
        println!();
        println!("Expected qualitative behavior: {qualitative}");
    }

    if let Some(trace_out) = trace_out {
        println!();
        println!("Trace written: {}", trace_out.display());
    }
    Ok(())
}

fn benchmark_command(
    fixtures_dir: &Path,
    trace_dir: Option<&Path>,
    jsonl_out: Option<&Path>,
    json: bool,
) -> anyhow::Result<()> {
    let fixtures = load_fixture_dir(fixtures_dir)
        .with_context(|| format!("failed to load fixture dir {}", fixtures_dir.display()))?;
    if let Some(trace_dir) = trace_dir {
        fs::create_dir_all(trace_dir)?;
    }
    if let Some(jsonl_out) = jsonl_out {
        if let Some(parent) = jsonl_out.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(jsonl_out, "")?;
    }

    let total_started = Instant::now();
    let mut summaries = Vec::new();
    for fixture in &fixtures {
        let started = Instant::now();
        let result = rank_containment_moves(
            &fixture.position,
            fixture.side_to_analyze,
            fixture.analysis_window,
            &fixture.candidate_moves,
            ContainmentWeights::default(),
        )?;
        let trace = build_analysis_trace(fixture, &result)?;
        if let Some(trace_dir) = trace_dir {
            let file = trace_dir.join(format!("{}.json", trace.fixture_id));
            write_text(&file, &trace_to_json(&trace)?)?;
        }
        if let Some(jsonl_out) = jsonl_out {
            let mut file = fs::OpenOptions::new().append(true).open(jsonl_out)?;
            writeln!(file, "{}", trace_to_jsonl(&trace)?)?;
        }
        summaries.push(summarize_fixture(
            fixture,
            &result,
            started.elapsed().as_millis(),
        ));
    }
    let elapsed = total_started.elapsed();

    if json {
        println!("{}", serde_json::to_string_pretty(&summaries)?);
        return Ok(());
    }

    println!("Fixtures analyzed: {}", summaries.len());
    println!("Total Rust benchmark time: {:.2?}", elapsed);
    println!("Topology vs baselines:");
    for summary in &summaries {
        println!(
            "- {}: topology={} score={} | combined={} score={} | material={} mobility={} safe-count={} | boundary-before={} | {}ms",
            summary.fixture_id,
            summary.best_topology.as_deref().unwrap_or("(none)"),
            score_text(summary.topology_score),
            summary
                .best_combined_baseline
                .as_deref()
                .unwrap_or("(none)"),
            score_text(summary.baseline_score),
            summary.best_material_delta.as_deref().unwrap_or("(none)"),
            summary.best_mobility_delta.as_deref().unwrap_or("(none)"),
            summary
                .best_safe_square_delta
                .as_deref()
                .unwrap_or("(none)"),
            summary.boundary_leaks_before,
            summary.duration_ms
        );
    }
    println!(
        "Agreement with combined baseline: {}/{}",
        summaries
            .iter()
            .filter(|summary| summary.agrees_with_combined_baseline)
            .count(),
        summaries.len()
    );
    if let Some(trace_dir) = trace_dir {
        println!("Trace directory: {}", trace_dir.display());
    }
    if let Some(jsonl_out) = jsonl_out {
        println!("JSONL trace file: {}", jsonl_out.display());
    }
    Ok(())
}

fn stability_command(fixtures_dir: &Path, windows: &[i64], json: bool) -> anyhow::Result<()> {
    let fixtures = load_fixture_dir(fixtures_dir)
        .with_context(|| format!("failed to load fixture dir {}", fixtures_dir.display()))?;

    let mut reports = Vec::with_capacity(fixtures.len());
    for fixture in &fixtures {
        reports.push(stability_report_for_fixture(fixture, windows)?);
    }

    if json {
        println!("{}", serde_json::to_string_pretty(&reports)?);
        return Ok(());
    }

    println!("Multi-window stability analysis");
    println!(
        "Radii: {}",
        windows
            .iter()
            .map(|radius| radius.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!("Fixtures analyzed: {}", reports.len());
    println!();

    for report in &reports {
        println!(
            "{} | {} | grade={}",
            report.fixture_id,
            report.fixture_name,
            grade_text(report.grade)
        );
        println!(
            "  top-move consistent: {} | score variance: {} | boundary leak persistent: {}",
            report.top_move_consistent, report.score_variance, report.boundary_leak_persistent
        );
        for window in &report.windows {
            println!(
                "  r={:>2} | top={:<30} | score={:>5} | safe={:>3} | ports={:>2} | boundary={:>2}",
                window.radius,
                window.top_move,
                score_text(window.containment_score),
                window.king_reachable_safe,
                window.king_escape_port_count,
                window.king_reachable_boundary_count,
            );
        }
    }

    println!();
    let strongest = reports
        .iter()
        .filter(|report| matches!(report.grade, StabilityGrade::Stable))
        .min_by_key(|report| report.score_variance);
    let weakest = reports
        .iter()
        .filter(|report| matches!(report.grade, StabilityGrade::Unstable))
        .max_by_key(|report| report.score_variance);
    println!("Strongest topology cases (most Stable):");
    if let Some(report) = strongest {
        println!(
            "- {} ({}), score variance {}",
            report.fixture_id, report.fixture_name, report.score_variance
        );
    } else {
        println!("- none");
    }
    println!("Weakest topology cases (most Unstable):");
    if let Some(report) = weakest {
        println!(
            "- {} ({}), score variance {}",
            report.fixture_id, report.fixture_name, report.score_variance
        );
    } else {
        println!("- none");
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn search_command(
    fixture_path: &Path,
    depth: u32,
    max_depth: Option<u32>,
    node_budget: Option<u64>,
    window_radius: i64,
    move_cap: usize,
    mode: EvalModeArg,
    move_ordering: OnOffArg,
    tt: OnOffArg,
    quiescence: OnOffArg,
    root_move_cap: Option<usize>,
    adaptive_move_cap: OnOffArg,
    quiet_move_cap: Option<usize>,
    eval_cache: OnOffArg,
    fast_eval_ply_threshold: Option<u32>,
    learned_eval_model: Option<PathBuf>,
    symbolic_events: OnOffArg,
    json: bool,
) -> anyhow::Result<()> {
    let fixture = load_fixture(fixture_path)
        .with_context(|| format!("failed to load fixture {}", fixture_path.display()))?;
    let (mut config, window) = make_search_config(&fixture, depth, window_radius, move_cap, mode)?;
    if adaptive_move_cap.is_on() {
        config.move_cap_policy = infinite_chess_core::MoveCapPolicy::Adaptive {
            root_cap: root_move_cap.unwrap_or(move_cap),
            interior_cap: move_cap,
            quiet_cap: quiet_move_cap,
            protect_captures: true,
            protect_checks: true,
            protect_pv: true,
        };
    }
    if let Some(max) = max_depth {
        config.iterative_deepening = true;
        config.max_depth = max;
        config.depth = max;
    }
    config.node_budget = node_budget;
    config.enable_move_ordering = move_ordering.is_on();
    config.enable_tt = tt.is_on();
    config.enable_quiescence = quiescence.is_on();
    config.enable_eval_cache = eval_cache.is_on();
    config.enable_symbolic_events = symbolic_events.is_on();
    config.fast_eval_ply_threshold = fast_eval_ply_threshold;
    config.learned_evaluator = learned_eval_model
        .as_deref()
        .map(load_learned_evaluator)
        .transpose()?;
    let result = search(&fixture.position, fixture.side_to_analyze, config)
        .with_context(|| "search failed")?;

    if json {
        let output = SearchCommandOutput {
            fixture_id: fixture_id(&fixture),
            fixture_name: fixture.name,
            depth,
            window,
            result,
        };
        println!("{}", serde_json::to_string_pretty(&output)?);
        return Ok(());
    }

    println!("Fixture: {}", fixture.name);
    println!("Depth: {}", depth);
    println!(
        "Window: x={}..{}, y={}..{}",
        window.min_x, window.max_x, window.min_y, window.max_y
    );
    println!("Nodes searched: {}", result.nodes_searched);
    println!("Search completed: {}", result.completed);
    println!("Budget exhausted: {}", result.budget_exhausted);
    println!("Alpha-beta cutoffs: {}", result.cutoffs);
    println!("Quiescence nodes: {}", result.q_nodes);
    println!("Move cap policy: {}", result.cap_policy);
    println!(
        "Root moves: {} generated, {} searched",
        result.root_move_count, result.root_moves_searched
    );
    println!("Move cap hit: {}", result.move_cap_hit);
    if let Some(rank) = result.selected_move_rank {
        println!("Selected move rank: {}", rank);
    }
    println!(
        "Best move: {}",
        result
            .best_move
            .as_ref()
            .map(|m| m.label())
            .unwrap_or_else(|| "(none)".to_string())
    );
    println!("Score: {}", result.score);
    println!(
        "Principal variation: {}",
        result
            .principal_variation
            .iter()
            .map(|m| m.label())
            .collect::<Vec<_>>()
            .join(" ")
    );
    if result.eval_calls > 0 {
        println!(
            "Eval cache: hits={} misses={} calls={}",
            result.eval_cache_hits, result.eval_cache_misses, result.eval_calls
        );
    }
    if !result.warnings.is_empty() {
        println!("Warnings:");
        for warning in &result.warnings {
            println!("  - {}", warning);
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
struct SearchCommandOutput {
    fixture_id: String,
    fixture_name: String,
    depth: u32,
    window: infinite_chess_core::AnalysisWindow,
    result: SearchResult,
}

#[allow(clippy::too_many_arguments)]
fn compare_command(
    fixture_path: &Path,
    depth: u32,
    max_depth: u32,
    node_budget: Option<u64>,
    window_radius: i64,
    move_cap: usize,
    symbolic_events: OnOffArg,
    json: bool,
) -> anyhow::Result<()> {
    let fixture = load_fixture(fixture_path)
        .with_context(|| format!("failed to load fixture {}", fixture_path.display()))?;

    let (base_config, window) = make_search_config(
        &fixture,
        depth,
        window_radius,
        move_cap,
        EvalModeArg::Combined,
    )?;
    let mut base_config = base_config;
    base_config.enable_symbolic_events = symbolic_events.is_on();
    let started = Instant::now();
    let baseline = search(&fixture.position, fixture.side_to_analyze, base_config)
        .with_context(|| "baseline search failed")?;
    let base_time = started.elapsed();

    let (mut id_config, _) = make_search_config(
        &fixture,
        max_depth,
        window_radius,
        move_cap,
        EvalModeArg::Combined,
    )?;
    id_config.iterative_deepening = true;
    id_config.max_depth = max_depth;
    id_config.node_budget = node_budget;
    id_config.enable_symbolic_events = symbolic_events.is_on();
    let started = Instant::now();
    let improved = search(&fixture.position, fixture.side_to_analyze, id_config)
        .with_context(|| "iterative deepening search failed")?;
    let id_time = started.elapsed();

    let report = CompareReport {
        fixture_id: fixture_id(&fixture),
        fixture_name: fixture.name.clone(),
        window,
        baseline: CompareRun {
            depth,
            nodes: baseline.nodes_searched,
            cutoffs: baseline.cutoffs,
            tt_hits: baseline.tt_hits,
            time_ms: base_time.as_millis(),
            best_move: baseline.best_move.as_ref().map(|m| m.label()),
            score: baseline.score,
        },
        iterative: CompareRun {
            depth: max_depth,
            nodes: improved.nodes_searched,
            cutoffs: improved.cutoffs,
            tt_hits: improved.tt_hits,
            time_ms: id_time.as_millis(),
            best_move: improved.best_move.as_ref().map(|m| m.label()),
            score: improved.score,
        },
    };

    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }

    println!("Compare: {} ({})", report.fixture_id, report.fixture_name);
    println!(
        "  baseline  d={} nodes={} cutoffs={} tt_hits={} time={}ms best={} score={}",
        report.baseline.depth,
        report.baseline.nodes,
        report.baseline.cutoffs,
        report.baseline.tt_hits,
        report.baseline.time_ms,
        report.baseline.best_move.as_deref().unwrap_or("(none)"),
        report.baseline.score,
    );
    println!(
        "  iterative d={} nodes={} cutoffs={} tt_hits={} time={}ms best={} score={}",
        report.iterative.depth,
        report.iterative.nodes,
        report.iterative.cutoffs,
        report.iterative.tt_hits,
        report.iterative.time_ms,
        report.iterative.best_move.as_deref().unwrap_or("(none)"),
        report.iterative.score,
    );
    Ok(())
}

#[derive(Debug, Serialize)]
struct CompareReport {
    fixture_id: String,
    fixture_name: String,
    window: infinite_chess_core::AnalysisWindow,
    baseline: CompareRun,
    iterative: CompareRun,
}

#[derive(Debug, Serialize)]
struct CompareRun {
    depth: u32,
    nodes: u64,
    cutoffs: u64,
    tt_hits: u64,
    time_ms: u128,
    best_move: Option<String>,
    score: i32,
}

fn gauntlet_command(
    fixtures_dir: &Path,
    depth: u32,
    window_radius: i64,
    move_cap: usize,
    symbolic_events: OnOffArg,
    json: bool,
) -> anyhow::Result<()> {
    let fixtures = load_fixture_dir(fixtures_dir)
        .with_context(|| format!("failed to load fixture dir {}", fixtures_dir.display()))?;

    let mut rows = Vec::new();
    for fixture in &fixtures {
        let row = gauntlet_row_for_fixture(
            fixture,
            depth,
            window_radius,
            move_cap,
            symbolic_events.is_on(),
        )
        .unwrap_or_else(|error| GauntletRow {
            fixture_id: fixture_id(fixture),
            fixture_name: fixture.name.clone(),
            topology_best: None,
            search_best: None,
            agreement: false,
            topology_score: None,
            search_score: None,
            score_delta: None,
            high_risk_topology: false,
            move_cap_hit: false,
            stability_grade: None,
            verdict: "error".to_string(),
            error: Some(format!("{error:#}")),
        });
        rows.push(row);
    }

    if json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }

    println!(
        "Falsifier gauntlet: depth={} window_radius={} move_cap={}",
        depth, window_radius, move_cap
    );
    println!("Fixtures analyzed: {}", rows.len());
    println!();
    for row in &rows {
        println!(
            "{} | {} | verdict={}",
            row.fixture_id, row.fixture_name, row.verdict
        );
        println!(
            "  topology best: {} | search best: {} | agreement: {}",
            row.topology_best.as_deref().unwrap_or("(none)"),
            row.search_best.as_deref().unwrap_or("(none)"),
            row.agreement
        );
        println!(
            "  topology score: {} | search score: {} | delta: {}",
            score_text(row.topology_score),
            score_text(row.search_score),
            row.score_delta
                .map(|d| d.to_string())
                .unwrap_or_else(|| "-".to_string())
        );
        println!(
            "  high-risk topology: {} | move cap hit: {} | stability: {}",
            row.high_risk_topology,
            row.move_cap_hit,
            row.stability_grade.as_deref().unwrap_or("-")
        );
        if let Some(error) = &row.error {
            println!("  error: {}", error);
        }
    }

    let supports = rows
        .iter()
        .filter(|r| r.verdict == "supports_topology")
        .count();
    let contradicts = rows
        .iter()
        .filter(|r| r.verdict == "contradicts_topology")
        .count();
    let inconclusive = rows.iter().filter(|r| r.verdict == "inconclusive").count();
    let bounded_unknown = rows
        .iter()
        .filter(|r| r.verdict == "bounded_unknown")
        .count();
    let errors = rows.iter().filter(|r| r.verdict == "error").count();
    println!();
    println!(
        "Verdicts: supports={} contradicts={} inconclusive={} bounded_unknown={} errors={}",
        supports, contradicts, inconclusive, bounded_unknown, errors
    );
    println!(
        "A 'contradicts' verdict means search disagreed with one-ply topology and the topology move carried material/tactical risk."
    );

    Ok(())
}

#[derive(Debug, Serialize)]
struct GauntletRow {
    fixture_id: String,
    fixture_name: String,
    topology_best: Option<String>,
    search_best: Option<String>,
    agreement: bool,
    topology_score: Option<i32>,
    search_score: Option<i32>,
    score_delta: Option<i32>,
    high_risk_topology: bool,
    move_cap_hit: bool,
    stability_grade: Option<String>,
    verdict: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Debug, Serialize)]
struct AdjudicationRow {
    fixture_id: String,
    fixture_name: String,
    fixture_category: String,
    previous_search_best_move: Option<String>,
    current_legal_filtered_search_best_move: Option<String>,
    topology_best_move: Option<String>,
    /// Canonical key ("from>to[=promo]") of the topology best move.
    topology_best_move_key: Option<String>,
    /// Canonical key ("from>to[=promo]") of the search best move.
    search_best_move_key: Option<String>,
    /// Rank of the search best move within the topology ordering
    /// (1 = top). `None` when the move is absent from the candidate set.
    topology_rank_of_search_best: Option<usize>,
    best_move_changed_since_prelegal_search: bool,
    topology_search_agreement: bool,
    root_move_count_pseudo: usize,
    root_move_count_legal: usize,
    illegal_filtered_count: usize,
    root_window_edge_coverage_count: usize,
    q_pseudo_moves_generated: usize,
    q_legal_moves_searched: usize,
    q_illegal_filtered_count: usize,
    q_window_edge_coverage_count: usize,
    move_cap_hit: bool,
    bounded: bool,
    warnings: Vec<String>,
    adjudication_label: String,
}

fn classify_adjudication(
    category: &str,
    agreement: bool,
    best_changed: bool,
    illegal_filtered: usize,
    root_window_edge_coverage: usize,
    q_window_edge_coverage: usize,
    move_cap_hit: bool,
) -> &'static str {
    if move_cap_hit {
        return "inconclusive_move_cap";
    }
    if agreement && best_changed && illegal_filtered > 0 {
        return "resolved_by_legality_filter";
    }
    if agreement {
        if root_window_edge_coverage > 0 || q_window_edge_coverage > 0 {
            return "inconclusive_window_edge_coverage";
        }
        return "topology_supported_after_legal_filter";
    }
    if root_window_edge_coverage > 0 || q_window_edge_coverage > 0 {
        return "still_disagrees_window_edge_coverage";
    }
    if category == "search-falsifier" {
        return "search_falsifier_confirmed";
    }
    "still_disagrees_clean"
}

fn gauntlet_row_for_fixture(
    fixture: &BenchmarkFixture,
    depth: u32,
    window_radius: i64,
    move_cap: usize,
    symbolic_events: bool,
) -> anyhow::Result<GauntletRow> {
    // Shared comparison configuration: both topology ranking and search run
    // inside the same defender-king-centered window with identical settings.
    let (config, shared_window) = make_search_config(
        fixture,
        depth,
        window_radius,
        move_cap,
        EvalModeArg::Combined,
    )?;
    let mut config = config;
    config.enable_symbolic_events = symbolic_events;
    let topology_result = rank_containment_moves(
        &fixture.position,
        fixture.side_to_analyze,
        shared_window,
        &fixture.candidate_moves,
        ContainmentWeights::default(),
    )?;
    let topology_best = topology_result.candidates.first().cloned();

    let search_result = search(&fixture.position, fixture.side_to_analyze, config.clone())?;

    let stability = stability_report_for_fixture(fixture, &[4, 6, 8, 10]).ok();

    let topology_best_label = topology_best.as_ref().map(|c| c.move_.label());
    let search_best_label = search_result.best_move.as_ref().map(|m| m.label());
    let agreement = topology_best.is_some()
        && topology_best.as_ref().map(|c| c.move_.canonical_key())
            == search_result.best_move.as_ref().map(|m| m.canonical_key());

    let high_risk_topology = topology_best
        .as_ref()
        .map(|c| {
            matches!(
                c.tactical_risk.level,
                infinite_chess_core::TacticalRiskLevel::High
                    | infinite_chess_core::TacticalRiskLevel::Medium
            )
        })
        .unwrap_or(false);

    let topology_score = topology_best.as_ref().and_then(|c| c.containment_score);
    let search_score = Some(search_result.score);
    let score_delta = if let (Some(top), Some(sch)) = (topology_score, search_score) {
        Some(sch - top)
    } else {
        None
    };

    let topology_reply_score = topology_best.as_ref().and_then(|candidate| {
        search_reply_score(
            &fixture.position,
            &candidate.move_,
            fixture.side_to_analyze,
            config,
        )
        .ok()
    });

    // Threshold in centipawns: if the topology best move, after the opponent's
    // best reply, is this much worse than the search-selected move, call it a
    // contradiction.
    const CONTRADICTION_THRESHOLD: i32 = 400;
    let topology_refuted =
        if let (Some(reply_score), Some(sch_score)) = (topology_reply_score, search_score) {
            reply_score < sch_score - CONTRADICTION_THRESHOLD
        } else {
            false
        };

    let verdict = if search_result.move_cap_hit {
        "bounded_unknown".to_string()
    } else if agreement {
        "supports_topology".to_string()
    } else if topology_refuted || high_risk_topology {
        "contradicts_topology".to_string()
    } else {
        "inconclusive".to_string()
    };

    Ok(GauntletRow {
        fixture_id: fixture_id(fixture),
        fixture_name: fixture.name.clone(),
        topology_best: topology_best_label,
        search_best: search_best_label,
        agreement,
        topology_score,
        search_score,
        score_delta,
        high_risk_topology,
        move_cap_hit: search_result.move_cap_hit,
        stability_grade: stability.map(|r| grade_text(r.grade).to_string()),
        verdict,
        error: None,
    })
}

#[allow(clippy::too_many_arguments)]
fn adjudicate_command(
    fixtures_dir: &Path,
    depth: u32,
    window_radius: i64,
    move_cap: usize,
    previous_baseline: Option<&Path>,
    output: Option<&Path>,
    symbolic_events: OnOffArg,
    json: bool,
) -> anyhow::Result<()> {
    let fixtures = load_fixture_dir(fixtures_dir)
        .with_context(|| format!("failed to load fixture dir {}", fixtures_dir.display()))?;

    let previous_map: std::collections::HashMap<String, String> = previous_baseline
        .map(load_previous_search_baseline)
        .transpose()?
        .unwrap_or_default();

    let mut rows = Vec::new();
    for fixture in &fixtures {
        let row = adjudicate_row_for_fixture(
            fixture,
            depth,
            window_radius,
            move_cap,
            &previous_map,
            symbolic_events.is_on(),
        )
        .unwrap_or_else(|error| AdjudicationRow {
            fixture_id: fixture_id(fixture),
            fixture_name: fixture.name.clone(),
            fixture_category: fixture.category.clone(),
            previous_search_best_move: previous_map.get(&fixture_id(fixture)).cloned(),
            current_legal_filtered_search_best_move: None,
            topology_best_move: None,
            topology_best_move_key: None,
            search_best_move_key: None,
            topology_rank_of_search_best: None,
            best_move_changed_since_prelegal_search: false,
            topology_search_agreement: false,
            root_move_count_pseudo: 0,
            root_move_count_legal: 0,
            illegal_filtered_count: 0,
            root_window_edge_coverage_count: 0,
            q_pseudo_moves_generated: 0,
            q_legal_moves_searched: 0,
            q_illegal_filtered_count: 0,
            q_window_edge_coverage_count: 0,
            move_cap_hit: false,
            bounded: false,
            warnings: vec![format!("{error:#}")],
            adjudication_label: "fixture_needs_redesign".to_string(),
        });
        rows.push(row);
    }

    if json || output.is_some() {
        let payload = serde_json::to_string_pretty(&rows)?;
        if let Some(path) = output {
            fs::write(path, payload)?;
        } else {
            println!("{}", payload);
        }
        return Ok(());
    }

    println!(
        "Legal-filtered adjudication: depth={} window_radius={} move_cap={}",
        depth, window_radius, move_cap
    );
    println!("Fixtures analyzed: {}", rows.len());
    for row in &rows {
        println!(
            "{} | {} | label={}",
            row.fixture_id, row.fixture_name, row.adjudication_label
        );
        println!(
            "  prev: {} | current: {} | topology: {} | agreement: {}",
            row.previous_search_best_move.as_deref().unwrap_or("-"),
            row.current_legal_filtered_search_best_move
                .as_deref()
                .unwrap_or("-"),
            row.topology_best_move.as_deref().unwrap_or("-"),
            row.topology_search_agreement
        );
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum AblationStratum {
    OriginalCorpus,
    ConstructedHorizon,
}

#[derive(Debug, Serialize)]
struct AblationConfig {
    depth: u32,
    window_radius: i64,
    move_cap: usize,
    quiescence: bool,
    q_depth: u32,
    move_ordering: bool,
    transposition_table: bool,
}

#[derive(Debug, Serialize)]
struct MetricAuthority {
    metric: &'static str,
    status: &'static str,
    reason: &'static str,
}

#[derive(Clone, Debug, Serialize)]
struct AblationRow {
    fixture_id: String,
    fixture_name: String,
    fixture_category: String,
    stratum: AblationStratum,
    topology_evaluation: bool,
    symbolic_events: bool,
    evaluation_mode: EvaluationMode,
    best_move_key: Option<MoveKey>,
    best_move_is_expected_event: Option<bool>,
    score: i32,
    nodes_searched: u64,
    q_nodes: u64,
    work_units: u64,
    cutoffs: u64,
    move_cap_hit: bool,
    root_move_count: usize,
    root_moves_searched: usize,
    root_candidate_keys: Vec<MoveKey>,
    expected_event_moves: usize,
    expected_event_moves_in_domain: usize,
    symbolic_coverage: Option<infinite_chess_core::SymbolicCoverageReport>,
}

#[derive(Debug, Serialize)]
struct PairedEffect {
    stratum: AblationStratum,
    factor: &'static str,
    fixed_other_factor: bool,
    fixtures_compared: usize,
    best_move_changes: usize,
    candidate_domain_changes: usize,
    work_units_off: u64,
    work_units_on: u64,
    expected_event_moves_in_domain_off: usize,
    expected_event_moves_in_domain_on: usize,
}

#[derive(Debug, Serialize)]
struct AblationSummary {
    fixture_count: usize,
    original_fixture_count: usize,
    constructed_horizon_fixture_count: usize,
    treatment_rows: usize,
    expected_event_moves: usize,
    cap_hit_rows: usize,
    paired_effects: Vec<PairedEffect>,
}

#[derive(Debug, Serialize)]
struct AblationReport {
    protocol: &'static str,
    authority: &'static str,
    side_to_move_assumption: &'static str,
    symbolic_domain_contract: &'static str,
    quiescence_limit: &'static str,
    config: AblationConfig,
    metric_authority: Vec<MetricAuthority>,
    summary: AblationSummary,
    rows: Vec<AblationRow>,
}

fn ablation_stratum(fixture: &BenchmarkFixture) -> AblationStratum {
    if fixture.category == "horizon-stress" {
        AblationStratum::ConstructedHorizon
    } else {
        AblationStratum::OriginalCorpus
    }
}

fn expected_event_move_keys(fixture: &BenchmarkFixture) -> Vec<MoveKey> {
    fixture
        .expected
        .as_ref()
        .and_then(|expected| expected.symbolic_events.as_ref())
        .map(|expected| {
            expected
                .beyond_window_event_moves
                .iter()
                .map(|move_| MoveKey::new(move_.from, move_.to, None))
                .collect()
        })
        .unwrap_or_default()
}

fn paired_effects(rows: &[AblationRow]) -> Vec<PairedEffect> {
    let mut effects = Vec::new();
    for stratum in [
        AblationStratum::OriginalCorpus,
        AblationStratum::ConstructedHorizon,
    ] {
        for symbolic_events in [false, true] {
            effects.push(pair_effect(
                rows,
                stratum,
                "topology_evaluation",
                symbolic_events,
            ));
        }
        for topology_evaluation in [false, true] {
            effects.push(pair_effect(
                rows,
                stratum,
                "symbolic_events",
                topology_evaluation,
            ));
        }
    }
    effects
}

fn pair_effect(
    rows: &[AblationRow],
    stratum: AblationStratum,
    factor: &'static str,
    fixed_other_factor: bool,
) -> PairedEffect {
    let mut off_rows = std::collections::HashMap::new();
    let mut on_rows = std::collections::HashMap::new();
    for row in rows.iter().filter(|row| row.stratum == stratum) {
        let (factor_on, other_factor) = if factor == "topology_evaluation" {
            (row.topology_evaluation, row.symbolic_events)
        } else {
            (row.symbolic_events, row.topology_evaluation)
        };
        if other_factor != fixed_other_factor {
            continue;
        }
        if factor_on {
            on_rows.insert(row.fixture_id.as_str(), row);
        } else {
            off_rows.insert(row.fixture_id.as_str(), row);
        }
    }

    let mut effect = PairedEffect {
        stratum,
        factor,
        fixed_other_factor,
        fixtures_compared: 0,
        best_move_changes: 0,
        candidate_domain_changes: 0,
        work_units_off: 0,
        work_units_on: 0,
        expected_event_moves_in_domain_off: 0,
        expected_event_moves_in_domain_on: 0,
    };
    for (fixture_id, off) in off_rows {
        let Some(on) = on_rows.get(fixture_id) else {
            continue;
        };
        effect.fixtures_compared += 1;
        effect.best_move_changes += usize::from(off.best_move_key != on.best_move_key);
        effect.candidate_domain_changes +=
            usize::from(off.root_candidate_keys != on.root_candidate_keys);
        effect.work_units_off += off.work_units;
        effect.work_units_on += on.work_units;
        effect.expected_event_moves_in_domain_off += off.expected_event_moves_in_domain;
        effect.expected_event_moves_in_domain_on += on.expected_event_moves_in_domain;
    }
    effect
}

#[allow(clippy::too_many_arguments)]
fn ablate_command(
    fixtures_dir: &Path,
    category: Option<&str>,
    depth: u32,
    window_radius: i64,
    move_cap: usize,
    allow_cap_hits: bool,
    json: bool,
) -> anyhow::Result<()> {
    let fixtures = load_fixture_dir(fixtures_dir)
        .with_context(|| format!("failed to load fixture dir {}", fixtures_dir.display()))?;
    let fixtures: Vec<_> = fixtures
        .into_iter()
        .filter(|fixture| category.is_none_or(|category| fixture.category == category))
        .collect();
    anyhow::ensure!(!fixtures.is_empty(), "ablation selected no fixtures");

    let mut rows = Vec::with_capacity(fixtures.len() * 4);
    for fixture in &fixtures {
        fixture.verify_expected_symbolic_events().map_err(|error| {
            anyhow::anyhow!(
                "fixture {} failed expected symbolic-event verification: {error}",
                fixture_id(fixture)
            )
        })?;
        let expected_events = expected_event_move_keys(fixture);
        for symbolic_events in [false, true] {
            let mut shared_domain: Option<Vec<MoveKey>> = None;
            for topology_evaluation in [false, true] {
                let mode = if topology_evaluation {
                    EvalModeArg::Combined
                } else {
                    EvalModeArg::CombinedWithoutTopology
                };
                let (mut config, _) =
                    make_search_config(fixture, depth, window_radius, move_cap, mode)?;
                config.enable_symbolic_events = symbolic_events;
                let result = search(&fixture.position, fixture.side_to_analyze, config)
                    .with_context(|| {
                        format!("ablation search failed for {}", fixture_id(fixture))
                    })?;

                if let Some(keys) = &shared_domain {
                    anyhow::ensure!(
                        keys == &result.root_candidate_keys,
                        "topology evaluation changed the root candidate domain for {} with symbolic_events={symbolic_events}",
                        fixture_id(fixture)
                    );
                } else {
                    shared_domain = Some(result.root_candidate_keys.clone());
                }

                let best_move_key = result.best_move.as_ref().map(|move_| move_.canonical_key());
                let expected_event_moves_in_domain = expected_events
                    .iter()
                    .filter(|key| result.root_candidate_keys.binary_search(key).is_ok())
                    .count();
                rows.push(AblationRow {
                    fixture_id: fixture_id(fixture),
                    fixture_name: fixture.name.clone(),
                    fixture_category: fixture.category.clone(),
                    stratum: ablation_stratum(fixture),
                    topology_evaluation,
                    symbolic_events,
                    evaluation_mode: if topology_evaluation {
                        EvaluationMode::Combined
                    } else {
                        EvaluationMode::CombinedWithoutTopology
                    },
                    best_move_key,
                    best_move_is_expected_event: (!expected_events.is_empty())
                        .then(|| best_move_key.is_some_and(|key| expected_events.contains(&key))),
                    score: result.score,
                    nodes_searched: result.nodes_searched,
                    q_nodes: result.q_nodes,
                    work_units: result.nodes_searched + result.q_nodes,
                    cutoffs: result.cutoffs,
                    move_cap_hit: result.move_cap_hit,
                    root_move_count: result.root_move_count,
                    root_moves_searched: result.root_moves_searched,
                    root_candidate_keys: result.root_candidate_keys,
                    expected_event_moves: expected_events.len(),
                    expected_event_moves_in_domain,
                    symbolic_coverage: result.symbolic_coverage,
                });
            }
        }
    }

    let cap_hit_rows = rows.iter().filter(|row| row.move_cap_hit).count();
    anyhow::ensure!(
        allow_cap_hits || cap_hit_rows == 0,
        "{cap_hit_rows} ablation treatment row(s) hit the move cap; increase --move-cap or use --allow-cap-hits for exploratory output"
    );
    let original_fixture_count = fixtures
        .iter()
        .filter(|fixture| ablation_stratum(fixture) == AblationStratum::OriginalCorpus)
        .count();
    let constructed_horizon_fixture_count = fixtures.len() - original_fixture_count;
    let expected_event_moves = fixtures
        .iter()
        .map(expected_event_move_keys)
        .map(|v| v.len())
        .sum();
    let report = AblationReport {
        protocol: "ice031_exploratory_factorial_v1",
        authority: "exploratory mechanism and operational evidence only; not playing-strength evidence",
        side_to_move_assumption: "fixture sideToAnalyze is treated as side to move; topology fixtures do not independently certify that interpretation",
        symbolic_domain_contract: "symbolic-events on intentionally expands the root candidate domain; topology-evaluation pairs must retain byte-equal sorted canonical root domains",
        quiescence_limit: "symbolic event captures (and legal event evasions while in check) are consumed by quiescence when enabled; the shared node budget applies",
        config: AblationConfig {
            depth,
            window_radius,
            move_cap,
            quiescence: true,
            q_depth: 2,
            move_ordering: true,
            transposition_table: true,
        },
        metric_authority: vec![
            MetricAuthority {
                metric: "expected_symbolic_event_domain_recall",
                status: "available_mechanism_only",
                reason: "fixture annotations verify event materialization, not move quality",
            },
            MetricAuthority {
                metric: "paired_best_move_and_work_unit_changes",
                status: "available_operational_only",
                reason: "paired cells share explicit configuration but have no trusted result target",
            },
            MetricAuthority {
                metric: "oracle_move_recall_at_k",
                status: "unavailable",
                reason: "the corpus has no independently verified best-move oracle",
            },
            MetricAuthority {
                metric: "rank_correlation",
                status: "unavailable",
                reason: "the corpus has no trusted full ranking and search exposes no exact all-root score table",
            },
            MetricAuthority {
                metric: "nodes_or_time_to_same_trusted_result",
                status: "unavailable",
                reason: "there is no trusted target; deterministic work units are reported without relabeling them",
            },
            MetricAuthority {
                metric: "solve_rate",
                status: "unavailable",
                reason: "fixtures carry no verified solve or proof target",
            },
        ],
        summary: AblationSummary {
            fixture_count: fixtures.len(),
            original_fixture_count,
            constructed_horizon_fixture_count,
            treatment_rows: rows.len(),
            expected_event_moves,
            cap_hit_rows,
            paired_effects: paired_effects(&rows),
        },
        rows,
    };

    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "ICE-031 exploratory ablation: fixtures={} rows={} cap_hits={}",
            report.summary.fixture_count,
            report.summary.treatment_rows,
            report.summary.cap_hit_rows
        );
        println!("Authority: {}", report.authority);
        for effect in &report.summary.paired_effects {
            println!(
                "{:?} {} (other={}): compared={} best_changes={} domain_changes={} work_off={} work_on={}",
                effect.stratum,
                effect.factor,
                effect.fixed_other_factor,
                effect.fixtures_compared,
                effect.best_move_changes,
                effect.candidate_domain_changes,
                effect.work_units_off,
                effect.work_units_on,
            );
        }
    }
    Ok(())
}

fn trusted_holdout_command(
    config: TrustedHoldoutConfig,
    output: Option<&Path>,
    json: bool,
) -> anyhow::Result<()> {
    let report = evaluate_trusted_holdout(&config)?;
    let payload = serde_json::to_string_pretty(&report)?;
    if let Some(output) = output {
        write_text(output, &payload)?;
    }
    if json {
        println!("{payload}");
        return Ok(());
    }

    println!(
        "ICE-031B trusted holdout: {} cases ({} confirmatory [{} material-decisive], {} invariance-negative, {} protocol-negative)",
        report.summary.total_cases,
        report.summary.confirmatory_case_count,
        report.summary.material_decisive_confirmatory_cases,
        report.summary.invariance_negative_control_count,
        report.summary.protocol_negative_case_count,
    );
    println!(
        "Corpus authority: {} (sha256 {}, pin verified: {})",
        report.authority.corpus_id, report.authority.corpus_sha256, report.authority.pin_verified,
    );
    println!("Target authority: {}", report.protocol.target_authority);
    println!(
        "Exact targets: {} | unknown targets: {} | aligned domains: {}",
        report.summary.exact_target_cases,
        report.summary.unknown_target_cases,
        report.summary.domain_aligned_cases,
    );
    println!(
        "Topology recall@1: {} | rank correlation: {}",
        metric_text(&report.summary.topology_recall_at_1),
        metric_text(&report.summary.topology_rank_correlation),
    );
    if let Some(output) = output {
        println!("JSON report written: {}", output.display());
    }
    Ok(())
}

fn metric_text(metric: &infinite_chess_core::MetricOutcome) -> String {
    match metric.value {
        Some(value) => format!("{:?} ({value})", metric.status),
        None => format!(
            "{:?} ({})",
            metric.status,
            metric.blocker.as_deref().unwrap_or("no value")
        ),
    }
}

fn load_previous_search_baseline(
    path: &Path,
) -> anyhow::Result<std::collections::HashMap<String, String>> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("failed to read previous baseline {}", path.display()))?;
    let rows: Vec<serde_json::Value> = serde_json::from_str(&text)?;
    let mut map = std::collections::HashMap::new();
    let mut skipped = 0usize;
    let total = rows.len();
    for row in rows {
        if let (Some(fid), Some(best)) = (
            row.get("fixture_id").and_then(|v| v.as_str()),
            row.get("search_best").and_then(|v| v.as_str()),
        ) {
            map.insert(fid.to_string(), best.to_string());
        } else {
            skipped += 1;
        }
    }
    if skipped > 0 {
        eprintln!(
            "warning: baseline {} has {skipped}/{total} rows missing fixture_id or search_best; they were ignored",
            path.display()
        );
    }
    Ok(map)
}

fn adjudicate_row_for_fixture(
    fixture: &BenchmarkFixture,
    depth: u32,
    window_radius: i64,
    move_cap: usize,
    previous_map: &std::collections::HashMap<String, String>,
    symbolic_events: bool,
) -> anyhow::Result<AdjudicationRow> {
    // Shared comparison configuration: topology ranking and search must use
    // the same window (defender-king-centered at the requested radius), the
    // same depth, cap, and evaluator. Mixing windows or candidate domains
    // invalidated ICE-026; this function is the repaired contract.
    let (config, shared_window) = make_search_config(
        fixture,
        depth,
        window_radius,
        move_cap,
        EvalModeArg::Combined,
    )?;
    let mut config = config;
    config.enable_symbolic_events = symbolic_events;

    let topology_result = rank_containment_moves(
        &fixture.position,
        fixture.side_to_analyze,
        shared_window,
        &fixture.candidate_moves,
        ContainmentWeights::default(),
    )?;
    let topology_best = topology_result.candidates.first().cloned();
    let topology_best_label = topology_best.as_ref().map(|c| c.move_.label());
    let topology_best_key = topology_best.as_ref().map(|c| c.move_.canonical_key());

    let search_result = search(&fixture.position, fixture.side_to_analyze, config)?;
    let search_best_label = search_result.best_move.as_ref().map(|m| m.label());
    let search_best_key = search_result.best_move.as_ref().map(|m| m.canonical_key());
    let agreement = topology_best_key.is_some() && topology_best_key == search_best_key;

    // Oracle-move recall signal: where does search's best move sit in the
    // topology ordering? 1 = exact agreement; None = not in candidate set.
    let topology_rank_of_search_best = search_best_key.and_then(|search_key| {
        topology_result
            .candidates
            .iter()
            .position(|candidate| candidate.move_.canonical_key() == search_key)
            .map(|index| index + 1)
    });

    let previous_search_best = previous_map.get(&fixture_id(fixture)).cloned();
    let best_changed = previous_search_best
        .as_ref()
        .map(|prev| Some(prev.as_str()) != search_best_label.as_deref())
        .unwrap_or(false);

    let label = classify_adjudication(
        &fixture.category,
        agreement,
        best_changed,
        search_result.illegal_filtered_count,
        search_result.root_window_edge_coverage_count,
        search_result.q_window_edge_coverage_count,
        search_result.move_cap_hit,
    )
    .to_string();

    Ok(AdjudicationRow {
        fixture_id: fixture_id(fixture),
        fixture_name: fixture.name.clone(),
        fixture_category: fixture.category.clone(),
        previous_search_best_move: previous_search_best,
        current_legal_filtered_search_best_move: search_best_label,
        topology_best_move: topology_best_label,
        topology_best_move_key: topology_best_key.map(|key| key.display()),
        search_best_move_key: search_best_key.map(|key| key.display()),
        topology_rank_of_search_best,
        best_move_changed_since_prelegal_search: best_changed,
        topology_search_agreement: agreement,
        root_move_count_pseudo: search_result.root_move_count_pseudo,
        root_move_count_legal: search_result.root_move_count_legal,
        illegal_filtered_count: search_result.illegal_filtered_count,
        root_window_edge_coverage_count: search_result.root_window_edge_coverage_count,
        q_pseudo_moves_generated: search_result.q_pseudo_moves_generated,
        q_legal_moves_searched: search_result.q_legal_moves_searched,
        q_illegal_filtered_count: search_result.q_illegal_filtered_count,
        q_window_edge_coverage_count: search_result.q_window_edge_coverage_count,
        move_cap_hit: search_result.move_cap_hit,
        bounded: search_result.bounded,
        warnings: search_result.warnings,
        adjudication_label: label,
    })
}

/// Evaluate `move_` from `side`'s perspective after the opponent's best reply.
///
/// Applies the move, then runs a bounded search for the opponent with one fewer
/// ply. The returned score is positive when `side` is still ahead after the
/// reply.
fn search_reply_score(
    position: &Position,
    move_: &infinite_chess_core::CandidateMove,
    side: Color,
    config: SearchConfig,
) -> anyhow::Result<i32> {
    let applied = position.apply_candidate_move(move_, side);
    if !applied.semilegal {
        anyhow::bail!("topology candidate was not semilegal");
    }
    let reply_depth = config.depth.saturating_sub(1).max(1);
    let reply_config = SearchConfig {
        depth: reply_depth,
        ..config
    };
    let reply_result = search(
        &applied.position,
        infinite_chess_core::opposite(side),
        reply_config,
    )?;
    // Convert from opponent-perspective score to side-perspective score.
    Ok(-reply_result.score)
}

#[allow(clippy::too_many_arguments)]
fn match_command(
    fixture_path: &Path,
    white: &str,
    black: &str,
    window_radius: i64,
    max_plies: u32,
    node_budget: u64,
    move_cap: usize,
    learned_eval_model: Option<PathBuf>,
    json: bool,
) -> anyhow::Result<()> {
    let fixture = load_fixture(fixture_path)
        .with_context(|| format!("failed to load fixture {}", fixture_path.display()))?;
    let white_profile = parse_profile(white)?;
    let black_profile = parse_profile(black)?;
    let learned_evaluator = learned_eval_model
        .as_deref()
        .map(load_learned_evaluator)
        .transpose()?;
    let defender = infinite_chess_core::opposite(fixture.side_to_analyze);
    let king = fixture.position.find_king(defender)?;
    let window = window_around(king.coord, window_radius)?;
    let config = MatchConfig {
        white: white_profile,
        black: black_profile,
        side_to_move: fixture.side_to_analyze,
        max_plies,
        window,
        move_cap,
        node_budget,
        learned_evaluator,
    };

    let result = play_match(
        &fixture_id(&fixture),
        &fixture.name,
        &fixture.position,
        &config,
    )
    .with_context(|| "match failed")?;

    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
        return Ok(());
    }

    println!(
        "Match: {} vs {} on {}",
        result.white_profile, result.black_profile, result.fixture_name
    );
    println!("Result: {:?}", result.category);
    println!("Plies played: {}", result.moves.len());
    println!("Total nodes: {}", result.total_nodes);
    println!("Total quiescence nodes: {}", result.total_q_nodes);
    println!("Total work units: {}", result.total_work_units);
    println!("Total time: {}ms", result.total_time_ms);
    println!("Stop reason: {}", result.stop_reason);
    println!(
        "Budget hit: {} | Move cap hit: {}",
        result.budget_hit, result.move_cap_hit
    );
    if !result.warnings.is_empty() {
        println!("Warnings:");
        for warning in &result.warnings {
            println!("  - {}", warning);
        }
    }
    println!("Moves:");
    for turn in &result.moves {
        println!(
            "  ply {} {}: {} score={} nodes={} qnodes={} time={}ms",
            turn.ply,
            turn.side,
            turn.best_move
                .as_ref()
                .map(|m| m.label())
                .unwrap_or_else(|| "(none)".to_string()),
            turn.score,
            turn.nodes_searched,
            turn.q_nodes,
            turn.elapsed_ms
        );
    }
    Ok(())
}

#[derive(Debug, Serialize)]
struct LadderRow {
    white_profile: String,
    black_profile: String,
    fixture_id: String,
    fixture_name: String,
    category: String,
    move_count: usize,
    total_nodes: u64,
    total_q_nodes: u64,
    total_work_units: u64,
    total_time_ms: u128,
    avg_ms_per_move: f64,
    stop_reason: String,
    warnings: Vec<String>,
    budget_hit: bool,
    move_cap_hit: bool,
}

impl From<MatchResult> for LadderRow {
    fn from(result: MatchResult) -> Self {
        let avg = if result.moves.is_empty() {
            0.0
        } else {
            result.total_time_ms as f64 / result.moves.len() as f64
        };
        Self {
            white_profile: result.white_profile,
            black_profile: result.black_profile,
            fixture_id: result.fixture_id,
            fixture_name: result.fixture_name,
            category: format!("{:?}", result.category),
            move_count: result.moves.len(),
            total_nodes: result.total_nodes,
            total_q_nodes: result.total_q_nodes,
            total_work_units: result.total_work_units,
            total_time_ms: result.total_time_ms,
            avg_ms_per_move: avg,
            stop_reason: result.stop_reason,
            warnings: result.warnings,
            budget_hit: result.budget_hit,
            move_cap_hit: result.move_cap_hit,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn ladder_command(
    fixtures_dir: &Path,
    window_radius: i64,
    max_plies: u32,
    node_budget: u64,
    move_cap: usize,
    include_slow: bool,
    symmetric: bool,
    learned_eval_model: Option<PathBuf>,
    json: bool,
) -> anyhow::Result<()> {
    let fixtures = load_fixture_dir(fixtures_dir)
        .with_context(|| format!("failed to load fixture dir {}", fixtures_dir.display()))?;

    let learned_evaluator = learned_eval_model
        .as_deref()
        .map(load_learned_evaluator)
        .transpose()?;

    let mut profiles = vec![
        EngineProfile::MaterialOnlyDepth1,
        EngineProfile::TopologyDepth1,
        EngineProfile::CombinedDepth2,
        EngineProfile::CombinedDepth2Q,
    ];
    if learned_evaluator.is_some() {
        profiles.push(EngineProfile::LearnedDepth1);
        profiles.push(EngineProfile::LearnedDepth2);
        profiles.push(EngineProfile::LearnedDepth2Q);
    }
    if include_slow {
        profiles.push(EngineProfile::IterativeDepth3Budgeted);
        if learned_evaluator.is_some() {
            profiles.push(EngineProfile::LearnedIterativeDepth3Budgeted);
        }
        eprintln!(
            "Slow tier enabled: window radius {}, node budget {}, profile {}",
            window_radius,
            node_budget,
            EngineProfile::IterativeDepth3Budgeted.name()
        );
    }

    let mut pairings = Vec::new();
    for (i, white) in profiles.iter().enumerate() {
        for black in profiles.iter().skip(i) {
            pairings.push((*white, *black));
            if symmetric && white != black {
                pairings.push((*black, *white));
            }
        }
    }

    let mut rows = Vec::new();
    for fixture in &fixtures {
        let defender = infinite_chess_core::opposite(fixture.side_to_analyze);
        let king = fixture.position.find_king(defender)?;
        let window = window_around(king.coord, window_radius)?;
        for (white, black) in &pairings {
            let match_config = MatchConfig {
                white: *white,
                black: *black,
                side_to_move: fixture.side_to_analyze,
                max_plies,
                window,
                move_cap,
                node_budget,
                learned_evaluator: learned_evaluator.clone(),
            };
            let result = play_match(
                &fixture_id(fixture),
                &fixture.name,
                &fixture.position,
                &match_config,
            )
            .unwrap_or_else(|error| MatchResult {
                fixture_id: fixture_id(fixture),
                fixture_name: fixture.name.clone(),
                white_profile: white.name().to_string(),
                black_profile: black.name().to_string(),
                category: infinite_chess_core::MatchResultCategory::BoundedUnknown,
                moves: vec![],
                total_nodes: 0,
                total_q_nodes: 0,
                total_work_units: 0,
                total_time_ms: 0,
                stop_reason: "match_error".to_string(),
                warnings: vec![format!("{:#}", error)],
                budget_hit: false,
                move_cap_hit: false,
            });
            rows.push(LadderRow::from(result));
        }
    }

    if json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }

    println!(
        "Ladder: {} fixtures, {} pairings",
        fixtures.len(),
        pairings.len()
    );
    if include_slow {
        println!("Slow tier active: iterative_depth3_budgeted included.");
    }
    if symmetric {
        println!("Symmetric mode: reverse pairings included.");
    }
    println!();
    println!(
        "{:<45} {:<30} {:<25} {:>5} {:>10} {:>10} {:>10} {:>10} {:>12} {:<20}",
        "matchup",
        "fixture",
        "category",
        "plies",
        "nodes",
        "qnodes",
        "work_units",
        "time_ms",
        "avg_ms",
        "stop_reason"
    );
    for row in &rows {
        println!(
            "{:<45} {:<30} {:<25} {:>5} {:>10} {:>10} {:>10} {:>10} {:>12.2} {:<20}",
            format!("{} vs {}", row.white_profile, row.black_profile),
            row.fixture_id,
            row.category,
            row.move_count,
            row.total_nodes,
            row.total_q_nodes,
            row.total_work_units,
            row.total_time_ms,
            row.avg_ms_per_move,
            row.stop_reason
        );
    }

    Ok(())
}

#[derive(Debug, Serialize)]
struct SweepRow {
    fixture_id: String,
    fixture_name: String,
    profile: String,
    move_cap: usize,
    best_move: Option<String>,
    score: i32,
    nodes_searched: u64,
    q_nodes: u64,
    move_cap_hit: bool,
    root_move_count: usize,
    root_moves_searched: usize,
    selected_move_rank: Option<usize>,
    cap_policy: String,
    time_ms: u128,
}

fn sweep_command(
    fixtures_dir: &Path,
    window_radius: i64,
    _max_plies: u32,
    node_budget: u64,
    profiles: &[String],
    move_caps: &[usize],
    json: bool,
) -> anyhow::Result<()> {
    let fixtures = load_fixture_dir(fixtures_dir)
        .with_context(|| format!("failed to load fixture dir {}", fixtures_dir.display()))?;

    let hard_fixture_ids: std::collections::HashSet<&str> = [
        "example-containment",
        "component-split",
        "rook-sac-cage",
        "search-falsifier-justified-sac",
        "search-falsifier-quiet-better-after-reply",
        "material-vs-containment-tradeoff",
        "mobility-region-tension",
        "search-falsifier-boundary-leak-flip",
        "search-falsifier-knight-cage-loses-piece",
        "search-falsifier-material-first",
    ]
    .iter()
    .copied()
    .collect();

    let selected_fixtures: Vec<_> = fixtures
        .iter()
        .filter(|f| hard_fixture_ids.contains(fixture_id(f).as_str()))
        .collect();

    let parsed_profiles: Vec<_> = profiles
        .iter()
        .map(|name| parse_profile(name))
        .collect::<anyhow::Result<Vec<_>>>()?;

    let mut rows = Vec::new();
    for fixture in &selected_fixtures {
        let defender = infinite_chess_core::opposite(fixture.side_to_analyze);
        let king = fixture.position.find_king(defender)?;
        let window = window_around(king.coord, window_radius)?;
        for profile in &parsed_profiles {
            for cap in move_caps {
                let mut search_config =
                    profile.to_search_config(window, *cap, Some(node_budget), None)?;
                search_config.max_depth = search_config.depth;
                let started = Instant::now();
                let search_result =
                    search(&fixture.position, fixture.side_to_analyze, search_config)?;
                let elapsed = started.elapsed();
                rows.push(SweepRow {
                    fixture_id: fixture_id(fixture),
                    fixture_name: fixture.name.clone(),
                    profile: profile.name().to_string(),
                    move_cap: *cap,
                    best_move: search_result.best_move.as_ref().map(|m| m.label()),
                    score: search_result.score,
                    nodes_searched: search_result.nodes_searched,
                    q_nodes: search_result.q_nodes,
                    move_cap_hit: search_result.move_cap_hit,
                    root_move_count: search_result.root_move_count,
                    root_moves_searched: search_result.root_moves_searched,
                    selected_move_rank: search_result.selected_move_rank,
                    cap_policy: search_result.cap_policy,
                    time_ms: elapsed.as_millis(),
                });
            }
        }
    }

    if json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }

    println!(
        "Move-cap sweep: {} fixtures, {} profiles, {} caps",
        selected_fixtures.len(),
        parsed_profiles.len(),
        move_caps.len()
    );
    println!(
        "{:<35} {:<30} {:>8} {:>12} {:>8} {:>8} {:>8} {:>10} {:>10}",
        "fixture", "profile", "cap", "best_move", "score", "nodes", "qnodes", "cap_hit", "rank"
    );
    for row in &rows {
        println!(
            "{:<35} {:<30} {:>8} {:>12} {:>8} {:>8} {:>8} {:>10} {:>10}",
            row.fixture_id,
            row.profile,
            row.move_cap,
            row.best_move.as_deref().unwrap_or("(none)"),
            row.score,
            row.nodes_searched,
            row.q_nodes,
            row.move_cap_hit,
            row.selected_move_rank
                .map(|r| r.to_string())
                .unwrap_or_else(|| "-".to_string())
        );
    }

    Ok(())
}

fn parse_profile(name: &str) -> anyhow::Result<EngineProfile> {
    match name {
        "material_only_depth1" => Ok(EngineProfile::MaterialOnlyDepth1),
        "topology_depth1" => Ok(EngineProfile::TopologyDepth1),
        "combined_depth2" => Ok(EngineProfile::CombinedDepth2),
        "combined_depth2_q" => Ok(EngineProfile::CombinedDepth2Q),
        "combined_depth2_no_tt" => Ok(EngineProfile::CombinedDepth2NoTt),
        "combined_depth2_no_ordering" => Ok(EngineProfile::CombinedDepth2NoOrdering),
        "iterative_depth3_budgeted" => Ok(EngineProfile::IterativeDepth3Budgeted),
        "learned_depth1" => Ok(EngineProfile::LearnedDepth1),
        "learned_depth2" => Ok(EngineProfile::LearnedDepth2),
        "learned_depth2_q" => Ok(EngineProfile::LearnedDepth2Q),
        "learned_iterative_depth3_budgeted" => Ok(EngineProfile::LearnedIterativeDepth3Budgeted),
        _ => anyhow::bail!("unknown engine profile: {}", name),
    }
}

fn load_learned_evaluator(path: &Path) -> anyhow::Result<Arc<LearnedEvaluator>> {
    Ok(Arc::new(LearnedEvaluator::from_file(path)?))
}

fn make_search_config(
    fixture: &BenchmarkFixture,
    depth: u32,
    window_radius: i64,
    move_cap: usize,
    mode: EvalModeArg,
) -> anyhow::Result<(SearchConfig, infinite_chess_core::AnalysisWindow)> {
    let defender = infinite_chess_core::opposite(fixture.side_to_analyze);
    let king = fixture.position.find_king(defender)?;
    let window = window_around(king.coord, window_radius)?;
    let evaluation_mode = match mode {
        EvalModeArg::Material => EvaluationMode::MaterialOnly,
        EvalModeArg::Topology => EvaluationMode::TopologyOnly,
        EvalModeArg::Exchange => EvaluationMode::ExchangeOnly,
        EvalModeArg::CombinedWithoutTopology => EvaluationMode::CombinedWithoutTopology,
        EvalModeArg::Combined => EvaluationMode::Combined,
    };
    Ok((
        SearchConfig {
            analysis_window: window,
            depth,
            move_cap_policy: infinite_chess_core::MoveCapPolicy::Fixed(move_cap),
            evaluation_mode,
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
        },
        window,
    ))
}

fn fixture_id(fixture: &BenchmarkFixture) -> String {
    fixture
        .source_path
        .as_ref()
        .and_then(|path| path.file_stem())
        .and_then(|stem| stem.to_str())
        .unwrap_or(&fixture.name)
        .to_string()
}

fn grade_text(grade: StabilityGrade) -> &'static str {
    match grade {
        StabilityGrade::Stable => "Stable",
        StabilityGrade::Moderate => "Moderate",
        StabilityGrade::Unstable => "Unstable",
    }
}

fn print_candidate(candidate: &CandidateContainmentAnalysis) {
    println!(
        "- {} {}>{}",
        candidate.move_.id.as_deref().unwrap_or("(unnamed)"),
        format_coord(candidate.move_.from),
        format_coord(candidate.move_.to),
    );
    println!("  semilegal: {}", candidate.semilegal);
    println!(
        "  safe-square count after: {}",
        candidate.after.safety.safe_square_count
    );
    println!(
        "  escape components after: {}; king-reachable={}; king-region={}; escape-ports={}; boundary-leaks={}",
        candidate.after.components.len(),
        candidate.after.king_reachable_component_ids.len(),
        candidate.after.king_reachable_safe_count,
        candidate.after.king_escape_port_count,
        candidate.after.king_reachable_boundary_count
    );
    println!(
        "  deltas: safe={}, king-region={}, ports={}, boundary={}, reachable-components={}",
        candidate.deltas.safe_squares,
        candidate.deltas.king_reachable_safe,
        candidate.deltas.king_escape_ports,
        candidate.deltas.reachable_boundary,
        candidate.deltas.reachable_components
    );
    println!(
        "  baselines: material-delta={}, local-mobility-delta={}, naive-safe-delta={}, combined-after={}",
        candidate.baseline.deltas.material_delta,
        candidate.baseline.deltas.local_king_mobility_delta,
        candidate.baseline.deltas.naive_safe_square_delta,
        candidate.baseline.after.score
    );
    println!(
        "  containment score: {}",
        score_text(candidate.containment_score)
    );
    for line in &candidate.explanation {
        println!("  trace: {line}");
    }
}

fn summarize_fixture(
    fixture: &BenchmarkFixture,
    result: &infinite_chess_core::RankedContainmentResult,
    duration_ms: u128,
) -> FixtureSummary {
    let best_topology = result.candidates.first();
    let best_material_delta = top_by(&result.candidates, |candidate| {
        candidate.baseline.deltas.material_delta
    });
    let best_mobility_delta = top_by(&result.candidates, |candidate| {
        candidate.baseline.deltas.local_king_mobility_delta
    });
    let best_safe_square_delta = top_by(&result.candidates, |candidate| {
        candidate.baseline.deltas.naive_safe_square_delta
    });
    let best_combined_baseline = top_by(&result.candidates, |candidate| {
        candidate.baseline.after.score
    });
    let topology_id = best_topology.map(|candidate| candidate.move_.label());
    let baseline_id = best_combined_baseline.map(|candidate| candidate.move_.label());
    FixtureSummary {
        fixture_id: fixture
            .source_path
            .as_ref()
            .and_then(|path| path.file_stem())
            .and_then(|stem| stem.to_str())
            .unwrap_or(&fixture.name)
            .to_string(),
        name: fixture.name.clone(),
        category: fixture.category.clone(),
        candidate_count: result.candidates.len(),
        best_topology: topology_id.clone(),
        best_material_delta: best_material_delta.map(|candidate| candidate.move_.label()),
        best_mobility_delta: best_mobility_delta.map(|candidate| candidate.move_.label()),
        best_safe_square_delta: best_safe_square_delta.map(|candidate| candidate.move_.label()),
        best_combined_baseline: baseline_id.clone(),
        topology_score: best_topology.and_then(|candidate| candidate.containment_score),
        baseline_score: best_combined_baseline.map(|candidate| candidate.baseline.after.score),
        agrees_with_combined_baseline: topology_id == baseline_id,
        boundary_leaks_before: result.before.king_reachable_boundary_count,
        duration_ms,
    }
}

fn top_by<F>(
    candidates: &[CandidateContainmentAnalysis],
    mut value: F,
) -> Option<&CandidateContainmentAnalysis>
where
    F: FnMut(&CandidateContainmentAnalysis) -> i32,
{
    candidates.iter().max_by(|left, right| {
        let ordering = value(left).cmp(&value(right));
        if ordering == Ordering::Equal {
            right
                .containment_score
                .unwrap_or(i32::MIN)
                .cmp(&left.containment_score.unwrap_or(i32::MIN))
        } else {
            ordering
        }
    })
}

fn write_text(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text)?;
    Ok(())
}

fn score_text(score: Option<i32>) -> String {
    score
        .map(|score| score.to_string())
        .unwrap_or_else(|| "-Infinity".to_string())
}

#[derive(Debug, Serialize)]
struct ExportIcnOutput {
    fixture_id: String,
    fixture_name: String,
    icn: String,
    warnings: Vec<String>,
    piece_count: usize,
    side_to_move: Color,
    compat_mode: String,
    state_aware: bool,
}

fn export_icn_command(fixture_path: &Path, json: bool, state_aware: bool) -> anyhow::Result<()> {
    let fixture = load_fixture(fixture_path)
        .with_context(|| format!("failed to load fixture {}", fixture_path.display()))?;
    let export = if state_aware {
        export_game_state_to_icn(
            &fixture.to_game_state(),
            &IcnExportOptions::game_state_aware(),
        )?
    } else {
        export_fixture_to_icn(&fixture, &IcnExportOptions::conservative())?
    };

    if json {
        let output = ExportIcnOutput {
            fixture_id: fixture_id(&fixture),
            fixture_name: fixture.name,
            icn: export.icn,
            warnings: export.warnings,
            piece_count: export.piece_count,
            side_to_move: export.side_to_move,
            compat_mode: format!("{:?}", fixture.compat_mode),
            state_aware,
        };
        println!("{}", serde_json::to_string_pretty(&output)?);
        return Ok(());
    }

    println!("Fixture: {}", fixture.name);
    println!("Side to move: {}", export.side_to_move);
    println!("Compatibility mode: {:?}", fixture.compat_mode);
    println!("State aware: {}", state_aware);
    println!("Pieces: {}", export.piece_count);
    println!("ICN: {}", export.icn);
    if !export.warnings.is_empty() {
        println!("Warnings:");
        for warning in &export.warnings {
            println!("  - {}", warning);
        }
    }
    Ok(())
}

fn hydrochess_legal_align_command(
    fixtures_dir: &Path,
    json: bool,
    markdown: bool,
) -> anyhow::Result<()> {
    let mut args = vec![
        "scripts/hydrochess_legal_align.mjs".to_string(),
        "--batch".to_string(),
        fixtures_dir.to_string_lossy().to_string(),
    ];
    if json {
        args.push("--json".to_string());
    }
    if markdown {
        args.push("--markdown".to_string());
    }

    let output = Command::new("node")
        .args(&args)
        .output()
        .with_context(|| "failed to execute node scripts/hydrochess_legal_align.mjs")?;

    if !output.stdout.is_empty() {
        print!("{}", String::from_utf8_lossy(&output.stdout));
    }
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }

    if !output.status.success() {
        anyhow::bail!(
            "hydrochess-legal-align script exited with code {}",
            output.status
        );
    }

    Ok(())
}

#[derive(Debug, Serialize)]
struct FeaturesExportRecord {
    fixture_id: String,
    fixture_name: String,
    side_to_move: Color,
    compat_mode: String,
    features: infinite_chess_core::FeatureVector,
}

fn features_export_command(
    fixtures_dir: &Path,
    output: Option<&Path>,
    json: bool,
) -> anyhow::Result<()> {
    let fixtures = load_fixture_dir(fixtures_dir)
        .with_context(|| format!("failed to load fixture dir {}", fixtures_dir.display()))?;

    let mut records = Vec::new();
    for fixture in &fixtures {
        let state = fixture.to_game_state();
        let features = extract_features(
            &fixture.position,
            fixture.side_to_analyze,
            fixture.analysis_window,
            Some(&state),
        )
        .with_context(|| format!("feature extraction failed for {}", fixture.name))?;
        records.push(FeaturesExportRecord {
            fixture_id: fixture_id(fixture),
            fixture_name: fixture.name.clone(),
            side_to_move: fixture.side_to_analyze,
            compat_mode: format!("{:?}", fixture.compat_mode),
            features,
        });
    }

    if let Some(output) = output {
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = fs::File::create(output)?;
        let mut writer = std::io::BufWriter::new(file);
        for record in &records {
            writeln!(writer, "{}", serde_json::to_string(record)?)?;
        }
        writer.flush()?;
    }

    if json {
        println!("{}", serde_json::to_string_pretty(&records)?);
        return Ok(());
    }

    println!("Features exported: {} fixtures", records.len());
    println!("Feature vector length: {}", FEATURE_COUNT);
    for record in &records {
        println!(
            "- {} | {} | {}",
            record.fixture_id, record.compat_mode, record.side_to_move
        );
    }
    if let Some(output) = output {
        println!("JSONL written: {}", output.display());
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn dataset_generate_command(
    fixtures_dir: &Path,
    output_dir: &Path,
    depths: &[u32],
    window_radius: i64,
    move_cap: usize,
    include_selfplay: bool,
    selfplay_plies: u32,
    train_fraction: f64,
    seed: u64,
    json: bool,
) -> anyhow::Result<()> {
    let generator = DatasetGenerator {
        fixtures_dir: fixtures_dir.to_path_buf(),
        output_dir: output_dir.to_path_buf(),
        depths: depths.to_vec(),
        window_radius,
        move_cap,
        include_selfplay,
        selfplay_plies,
        train_fraction,
        seed,
    };

    let manifest = generator
        .generate()
        .with_context(|| "dataset generation failed")?;

    if json {
        println!("{}", serde_json::to_string_pretty(&manifest)?);
        return Ok(());
    }

    println!("Dataset generated");
    println!("  Fixtures: {}", manifest.fixture_count);
    println!("  Total rows: {}", manifest.row_count);
    println!("  Train rows: {}", manifest.train_count);
    println!("  Val rows: {}", manifest.val_count);
    println!("  Train path: {}", manifest.train_path.display());
    println!("  Val path: {}", manifest.val_path.display());
    println!("  Manifest: {}", manifest.manifest_path.display());
    if !manifest.warnings.is_empty() {
        println!("  Warnings:");
        for warning in &manifest.warnings {
            println!("    - {}", warning);
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
struct EvalCompareRecord {
    fixture_id: String,
    fixture_name: String,
    side_to_move: Color,
    compat_mode: String,
    hand_crafted_score: i32,
    material_only_score: i32,
    learned_score: f64,
    model_info: infinite_chess_core::LearnedModelInfo,
    warnings: Vec<String>,
}

fn eval_compare_command(
    fixture_path: &Path,
    model_path: &Path,
    window_radius: i64,
    json: bool,
) -> anyhow::Result<()> {
    let fixture = load_fixture(fixture_path)
        .with_context(|| format!("failed to load fixture {}", fixture_path.display()))?;

    let window = if window_radius == fixture.analysis_window.radius() {
        fixture.analysis_window
    } else {
        let defender = infinite_chess_core::opposite(fixture.side_to_analyze);
        let king = fixture
            .position
            .find_king(defender)
            .with_context(|| "no defender king for window")?;
        window_around(king.coord, window_radius)?
    };

    let state = fixture.to_game_state();
    let features = extract_features(
        &fixture.position,
        fixture.side_to_analyze,
        window,
        Some(&state),
    )
    .with_context(|| "feature extraction failed")?;

    let evaluator = LearnedEvaluator::from_file(model_path)
        .with_context(|| "failed to load learned evaluator model")?;

    let hand_crafted = evaluate_position(
        &fixture.position,
        fixture.side_to_analyze,
        window,
        EvaluationMode::Combined,
    )
    .map(|score| score.total)
    .unwrap_or(0);
    let material_only = evaluate_position(
        &fixture.position,
        fixture.side_to_analyze,
        window,
        EvaluationMode::MaterialOnly,
    )
    .map(|score| score.total)
    .unwrap_or(0);
    let learned = evaluator.score(&features);

    let mut warnings =
        vec!["Scores are bounded research evidence, not engine-strength claims.".to_string()];
    if fixture.compat_mode == BoardCompatibilityMode::InfiniteResearch {
        warnings
            .push("InfiniteResearch mode uses window-bounded pseudo-legal features.".to_string());
    }

    let record = EvalCompareRecord {
        fixture_id: fixture_id(&fixture),
        fixture_name: fixture.name,
        side_to_move: fixture.side_to_analyze,
        compat_mode: format!("{:?}", fixture.compat_mode),
        hand_crafted_score: hand_crafted,
        material_only_score: material_only,
        learned_score: learned,
        model_info: evaluator.model_info(),
        warnings,
    };

    if json {
        println!("{}", serde_json::to_string_pretty(&record)?);
        return Ok(());
    }

    println!(
        "Eval compare: {} ({})",
        record.fixture_id, record.fixture_name
    );
    println!("  Hand-crafted (combined): {}", record.hand_crafted_score);
    println!("  Material-only:           {}", record.material_only_score);
    println!("  Learned:                 {:.2}", record.learned_score);
    println!(
        "  Model: {} feature_count={}",
        record.model_info.model_type, record.model_info.feature_count
    );
    for warning in &record.warnings {
        println!("  Warning: {}", warning);
    }
    Ok(())
}

fn train_evaluator_command(
    train: &Path,
    val: &Path,
    out: &Path,
    model_type: &str,
    l2: f64,
    seed: u32,
    json: bool,
) -> anyhow::Result<()> {
    let args = vec![
        "scripts/train_evaluator.py".to_string(),
        "--train".to_string(),
        train.to_string_lossy().to_string(),
        "--val".to_string(),
        val.to_string_lossy().to_string(),
        "--out".to_string(),
        out.to_string_lossy().to_string(),
        "--model-type".to_string(),
        model_type.to_string(),
        "--l2".to_string(),
        l2.to_string(),
        "--seed".to_string(),
        seed.to_string(),
    ];

    let output = Command::new("python3")
        .args(&args)
        .output()
        .with_context(|| "failed to execute python3 scripts/train_evaluator.py")?;

    if !output.stdout.is_empty() {
        print!("{}", String::from_utf8_lossy(&output.stdout));
    }
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }

    if !output.status.success() {
        anyhow::bail!("train-evaluator script exited with code {}", output.status);
    }

    if json {
        println!(
            "{{\"status\":\"ok\",\"out\":\"{}\"}}",
            out.to_string_lossy()
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
        );
    }

    Ok(())
}

#[derive(Debug, Serialize)]
struct ImportIcnOutput {
    icn: String,
    piece_count: usize,
    side_to_move: Color,
    pieces: Vec<IcnPieceDescription>,
}

#[derive(Debug, Serialize)]
struct LegalMovesOutput {
    fixture_id: String,
    fixture_name: String,
    side_to_move: Color,
    compat_mode: String,
    window: Option<infinite_chess_core::AnalysisWindow>,
    move_count: usize,
    moves: Vec<MoveDescription>,
}

#[derive(Debug, Serialize)]
struct MoveDescription {
    from: String,
    to: String,
    promotion: Option<String>,
    key: String,
}

#[derive(Debug, Serialize)]
struct IcnPieceDescription {
    piece: String,
    color: String,
    coord: String,
}

fn import_icn_command(input: String, json: bool) -> anyhow::Result<()> {
    let icn = if std::path::Path::new(&input).is_file() {
        fs::read_to_string(&input)?
    } else {
        input
    };
    let (position, side_to_move) = parse_icn_to_position(&icn)?;
    let pieces = position
        .all_pieces()
        .into_iter()
        .map(|piece| IcnPieceDescription {
            piece: piece.piece_type.to_string(),
            color: piece.color.to_string(),
            coord: format_coord(piece.coord),
        })
        .collect::<Vec<_>>();

    if json {
        let output = ImportIcnOutput {
            icn: icn.clone(),
            piece_count: pieces.len(),
            side_to_move,
            pieces,
        };
        println!("{}", serde_json::to_string_pretty(&output)?);
        return Ok(());
    }

    println!("ICN: {}", icn);
    println!("Side to move: {}", side_to_move);
    println!("Pieces: {}", pieces.len());
    for piece in &pieces {
        println!("  {} {} at {}", piece.color, piece.piece, piece.coord);
    }
    Ok(())
}

fn legal_moves_command(fixture_path: &Path, window_radius: i64, json: bool) -> anyhow::Result<()> {
    let fixture = load_fixture(fixture_path)
        .with_context(|| format!("failed to load fixture {}", fixture_path.display()))?;

    let (moves, window, compat_mode) = match fixture.compat_mode {
        BoardCompatibilityMode::FiniteStandard => {
            let state = fixture.to_game_state();
            let moves = legal_moves(&state)
                .with_context(|| "full legal move generation failed for finite-standard fixture")?;
            (moves, None, "finiteStandard".to_string())
        }
        BoardCompatibilityMode::InfiniteResearch => {
            // Match the search command's window convention: center on the defender king
            // (the side whose king we are trying to contain/evaluate against).
            let defender = infinite_chess_core::opposite(fixture.side_to_analyze);
            let window = window_around(
                fixture
                    .position
                    .find_king(defender)
                    .map(|king| king.coord)?,
                window_radius,
            )?;
            let moves = legal_moves_for_side(
                &fixture.position,
                fixture.side_to_analyze,
                MoveGenOptions::new(window),
            );
            (moves, Some(window), "infiniteResearch".to_string())
        }
    };

    if json {
        let output = LegalMovesOutput {
            fixture_id: fixture_id(&fixture),
            fixture_name: fixture.name.clone(),
            side_to_move: fixture.side_to_analyze,
            compat_mode,
            window,
            move_count: moves.len(),
            moves: moves
                .iter()
                .map(|move_| MoveDescription {
                    from: format_coord(move_.from),
                    to: format_coord(move_.to),
                    promotion: move_.promotion.map(|p| p.to_string()),
                    key: move_.canonical_key().display(),
                })
                .collect(),
        };
        println!("{}", serde_json::to_string_pretty(&output)?);
        return Ok(());
    }

    println!("Fixture: {}", fixture.name);
    println!("Side to move: {}", fixture.side_to_analyze);
    println!("Compatibility mode: {}", compat_mode);
    if let Some(window) = window {
        println!(
            "Window: x={}..{}, y={}..{}",
            window.min_x, window.max_x, window.min_y, window.max_y
        );
    }
    println!("Legal moves: {}", moves.len());
    for move_ in &moves {
        let promotion = move_
            .promotion
            .map(|p| format!("={}", p))
            .unwrap_or_default();
        println!(
            "  {}>{}{} {}",
            format_coord(move_.from),
            format_coord(move_.to),
            promotion,
            move_.note.clone().unwrap_or_default()
        );
    }
    Ok(())
}

#[derive(Debug, Serialize)]
struct PerftCommandOutput {
    fixture_id: String,
    fixture_name: String,
    side_to_move: Color,
    compat_mode: String,
    depth: u32,
    window: Option<infinite_chess_core::AnalysisWindow>,
    nodes: u64,
    captures: u64,
    checks: u64,
    pseudo_legal_candidates: u64,
    illegal_filtered: u64,
    window_edge_coverage_count: u64,
    legal_nodes: u64,
    expected_nodes: Option<u64>,
    pass: bool,
    warnings: Vec<String>,
    notes: String,
}

fn perft_command(
    fixture_path: &Path,
    depth: u32,
    window_radius: i64,
    json: bool,
) -> anyhow::Result<()> {
    let fixture = load_fixture(fixture_path)
        .with_context(|| format!("failed to load fixture {}", fixture_path.display()))?;
    let output = run_perft_for_fixture(&fixture, depth, window_radius)?;

    if json {
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        println!("Fixture: {}", output.fixture_name);
        println!("Side to move: {}", output.side_to_move);
        println!("Compatibility mode: {}", output.compat_mode);
        println!("Depth: {}", output.depth);
        if let Some(window) = output.window {
            println!(
                "Window: x={}..{}, y={}..{}",
                window.min_x, window.max_x, window.min_y, window.max_y
            );
        }
        if let Some(expected) = output.expected_nodes {
            println!("Expected nodes: {}", expected);
        }
        println!("Actual nodes: {}", output.nodes);
        println!("Captures: {}", output.captures);
        println!("Checks: {}", output.checks);
        println!(
            "Pseudo-legal candidates: {}",
            output.pseudo_legal_candidates
        );
        println!("Illegal filtered: {}", output.illegal_filtered);
        println!(
            "Window-edge coverage candidates: {}",
            output.window_edge_coverage_count
        );
        println!("Legal nodes: {}", output.legal_nodes);
        println!("Result: {}", if output.pass { "PASS" } else { "FAIL" });
        if !output.warnings.is_empty() {
            println!("Warnings:");
            for warning in &output.warnings {
                println!("  - {}", warning);
            }
        }
        if !output.notes.is_empty() {
            println!("Note: {}", output.notes);
        }
    }

    anyhow::ensure!(
        output.pass,
        "perft expectation failed for {}: expected {:?}, actual {}",
        output.fixture_id,
        output.expected_nodes,
        output.nodes
    );
    Ok(())
}

fn expected_perft_nodes(fixture: &BenchmarkFixture, depth: u32) -> Option<u64> {
    fixture
        .expected
        .as_ref()
        .and_then(|expected| expected.perft_nodes)
        .filter(|_| {
            fixture
                .expected
                .as_ref()
                .and_then(|expected| expected.perft_depth)
                == Some(depth)
        })
}

fn run_perft_for_fixture(
    fixture: &BenchmarkFixture,
    depth: u32,
    window_radius: i64,
) -> anyhow::Result<PerftCommandOutput> {
    let side_to_move = fixture.side_to_analyze;
    let expected_nodes = expected_perft_nodes(fixture, depth);

    match fixture.compat_mode {
        BoardCompatibilityMode::FiniteStandard => {
            let state = fixture.to_game_state();
            let result =
                classical_perft(&state, depth).with_context(|| "classical_perft failed")?;
            let pass = expected_nodes.is_none_or(|expected| expected == result.nodes);
            let notes = if expected_nodes.is_none() {
                "No verified node count for this depth; result is a structural/smoke measurement."
                    .to_string()
            } else {
                String::new()
            };
            Ok(PerftCommandOutput {
                fixture_id: fixture_id(fixture),
                fixture_name: fixture.name.clone(),
                side_to_move,
                compat_mode: "finiteStandard".to_string(),
                depth,
                window: None,
                nodes: result.nodes,
                captures: result.captures,
                checks: result.checks,
                pseudo_legal_candidates: result.pseudo_legal_candidates,
                illegal_filtered: result.illegal_filtered,
                window_edge_coverage_count: result.window_edge_coverage_count,
                legal_nodes: result.legal_nodes,
                expected_nodes,
                pass,
                warnings: result.warnings,
                notes,
            })
        }
        BoardCompatibilityMode::InfiniteResearch => {
            let window = if window_radius == fixture.analysis_window.radius() {
                fixture.analysis_window
            } else {
                let center = fixture.analysis_window.center();
                window_around(center, window_radius)?
            };
            let result = bounded_perft(&fixture.position, side_to_move, window, depth)
                .with_context(|| "bounded_perft failed")?;
            Ok(PerftCommandOutput {
                fixture_id: fixture_id(fixture),
                fixture_name: fixture.name.clone(),
                side_to_move,
                compat_mode: "infiniteResearch".to_string(),
                depth,
                window: Some(window),
                nodes: result.nodes,
                captures: result.captures,
                checks: result.checks,
                pseudo_legal_candidates: result.pseudo_legal_candidates,
                illegal_filtered: result.illegal_filtered,
                window_edge_coverage_count: result.window_edge_coverage_count,
                legal_nodes: result.legal_nodes,
                expected_nodes,
                pass: true,
                warnings: result.warnings,
                notes: "Window-bounded perft; not comparable to Classical perft counts."
                    .to_string(),
            })
        }
    }
}

#[derive(Debug, Serialize)]
struct PerftSuiteOutput {
    fixtures_dir: String,
    rows: Vec<PerftCommandOutput>,
    passed: usize,
    failed: usize,
    smoke: usize,
}

fn perft_suite_command(fixtures_dir: &Path, depth: u32, json: bool) -> anyhow::Result<()> {
    let fixtures = load_fixture_dir(fixtures_dir)
        .with_context(|| format!("failed to load fixture dir {}", fixtures_dir.display()))?;
    let mut rows = Vec::new();
    for fixture in &fixtures {
        let perft_depth = fixture
            .expected
            .as_ref()
            .and_then(|expected| expected.perft_depth)
            .unwrap_or(depth);
        let row =
            match run_perft_for_fixture(fixture, perft_depth, fixture.analysis_window.radius()) {
                Ok(row) => row,
                Err(error) => PerftCommandOutput {
                    fixture_id: fixture_id(fixture),
                    fixture_name: fixture.name.clone(),
                    side_to_move: fixture.side_to_analyze,
                    compat_mode: format!("{:?}", fixture.compat_mode),
                    depth: perft_depth,
                    window: None,
                    nodes: 0,
                    captures: 0,
                    checks: 0,
                    pseudo_legal_candidates: 0,
                    illegal_filtered: 0,
                    window_edge_coverage_count: 0,
                    legal_nodes: 0,
                    expected_nodes: expected_perft_nodes(fixture, perft_depth),
                    pass: false,
                    warnings: vec![format!("{error:#}")],
                    notes: "Perft execution failed; this row is not a measurement.".to_string(),
                },
            };
        rows.push(row);
    }

    let passed = rows
        .iter()
        .filter(|r| r.pass && r.expected_nodes.is_some())
        .count();
    let failed = rows.iter().filter(|r| !r.pass).count();
    let smoke = rows
        .iter()
        .filter(|r| r.pass && r.expected_nodes.is_none())
        .count();

    if json {
        let output = PerftSuiteOutput {
            fixtures_dir: fixtures_dir.display().to_string(),
            rows,
            passed,
            failed,
            smoke,
        };
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        println!(
            "Perft suite: {} fixtures from {}",
            rows.len(),
            fixtures_dir.display()
        );
        for row in &rows {
            println!(
                "{} | {} | mode={} | depth={} | expected={} | actual={} | {} | {}",
                row.fixture_id,
                row.fixture_name,
                row.compat_mode,
                row.depth,
                row.expected_nodes
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "smoke".to_string()),
                row.nodes,
                if row.pass { "PASS" } else { "FAIL" },
                row.notes
            );
        }
        println!();
        println!(
            "Verified: passed={} failed={} smoke={}",
            passed, failed, smoke
        );
    }
    anyhow::ensure!(failed == 0, "perft suite failed: {failed} row(s)");
    Ok(())
}

#[derive(Debug, Serialize)]
struct RejectionsOutput {
    fixture_id: String,
    fixture_name: String,
    side_to_move: Color,
    window: infinite_chess_core::AnalysisWindow,
    entries: Vec<RejectionsEntry>,
    summary: RejectionsSummary,
}

#[derive(Debug, Serialize)]
struct RejectionsEntry {
    from: String,
    to: String,
    promotion: Option<String>,
    classification: String,
    reason: String,
    searched: bool,
    window_edge_coverage: bool,
}

#[derive(Debug, Serialize)]
struct RejectionsSummary {
    total: usize,
    legal: usize,
    window_edge_coverage: usize,
    illegal_filtered: usize,
    illegal_piece_rule: usize,
    illegal_own_king_exposed: usize,
    outside_candidate_window: usize,
    searched: usize,
}

fn rejections_command(fixture_path: &Path, window_radius: i64, json: bool) -> anyhow::Result<()> {
    let fixture = load_fixture(fixture_path)
        .with_context(|| format!("failed to load fixture {}", fixture_path.display()))?;

    if fixture.compat_mode != BoardCompatibilityMode::InfiniteResearch {
        anyhow::bail!(
            "Rejections report currently supports window-bounded InfiniteResearch fixtures; got {:?}",
            fixture.compat_mode
        );
    }

    let window = if window_radius == fixture.analysis_window.radius() {
        fixture.analysis_window
    } else {
        window_around(fixture.analysis_window.center(), window_radius)?
    };

    let pseudo_legal_moves = pseudo_legal_moves_for_side(
        &fixture.position,
        fixture.side_to_analyze,
        MoveGenOptions::new(window),
    );

    let mut entries = Vec::with_capacity(pseudo_legal_moves.len());
    let mut summary = RejectionsSummary {
        total: pseudo_legal_moves.len(),
        legal: 0,
        window_edge_coverage: 0,
        illegal_filtered: 0,
        illegal_piece_rule: 0,
        illegal_own_king_exposed: 0,
        outside_candidate_window: 0,
        searched: 0,
    };

    for move_ in pseudo_legal_moves {
        let classification = classify_move_legality(
            &fixture.position,
            fixture.side_to_analyze,
            &move_,
            MoveGenOptions::new(window),
        );
        let searched = classification == MoveLegality::Legal;
        let window_edge_coverage = searched && is_boundary_square(move_.to, window);

        match classification {
            MoveLegality::Legal => summary.legal += 1,
            MoveLegality::IllegalPieceRule => {
                summary.illegal_filtered += 1;
                summary.illegal_piece_rule += 1;
            }
            MoveLegality::IllegalOwnKingExposed => {
                summary.illegal_filtered += 1;
                summary.illegal_own_king_exposed += 1;
            }
            MoveLegality::OutsideCandidateWindow => {
                summary.outside_candidate_window += 1;
            }
        }
        if window_edge_coverage {
            summary.window_edge_coverage += 1;
        }
        if searched {
            summary.searched += 1;
        }

        entries.push(RejectionsEntry {
            from: format_coord(move_.from),
            to: format_coord(move_.to),
            promotion: move_.promotion.map(|p| p.to_string()),
            classification: format!("{classification:?}"),
            reason: legality_reason(classification).to_string(),
            searched,
            window_edge_coverage,
        });
    }

    let output = RejectionsOutput {
        fixture_id: fixture_id(&fixture),
        fixture_name: fixture.name,
        side_to_move: fixture.side_to_analyze,
        window,
        entries,
        summary,
    };

    if json {
        println!("{}", serde_json::to_string_pretty(&output)?);
        return Ok(());
    }

    println!(
        "Rejections report: {} ({})",
        output.fixture_id, output.fixture_name
    );
    println!("Side to move: {}", output.side_to_move);
    println!(
        "Window: x={}..{}, y={}..{}",
        output.window.min_x, output.window.max_x, output.window.min_y, output.window.max_y
    );
    println!(
        "Total: {} | legal: {} | window-edge coverage candidates: {} | illegal filtered: {} (piece-rule={}, own-king-exposed={}) | outside candidate window: {}",
        output.summary.total,
        output.summary.legal,
        output.summary.window_edge_coverage,
        output.summary.illegal_filtered,
        output.summary.illegal_piece_rule,
        output.summary.illegal_own_king_exposed,
        output.summary.outside_candidate_window,
    );
    println!("Entries:");
    for entry in &output.entries {
        println!(
            "  {}>{}{}: {} — {} | searched={} window_edge_coverage={}",
            entry.from,
            entry.to,
            entry
                .promotion
                .as_deref()
                .map(|p| format!("={}", p))
                .unwrap_or_default(),
            entry.classification,
            entry.reason,
            entry.searched,
            entry.window_edge_coverage,
        );
    }
    Ok(())
}

fn legality_reason(classification: MoveLegality) -> &'static str {
    match classification {
        MoveLegality::IllegalPieceRule => {
            "Violates piece-movement or capture rule (e.g. royal capture)."
        }
        MoveLegality::IllegalOwnKingExposed => "Leaves the side's own king in check.",
        MoveLegality::OutsideCandidateWindow => {
            "Destination outside the configured candidate window (generation policy, not a legality verdict)."
        }
        MoveLegality::Legal => {
            "Legal against the complete position; edge-touching destinations additionally carry incomplete candidate coverage."
        }
    }
}

fn escape_cert_command(
    fixture_path: &Path,
    defender_str: &str,
    margin: i64,
    node_budget: usize,
    json: bool,
    no_verify: bool,
) -> anyhow::Result<()> {
    let fixture = load_fixture(fixture_path)
        .with_context(|| format!("failed to load fixture {}", fixture_path.display()))?;
    let defender: Color = defender_str.parse().with_context(|| {
        format!("invalid defender color '{defender_str}', expected white|black")
    })?;
    let config = EscapeCertificateConfig {
        margin,
        node_budget,
    };
    let started = Instant::now();
    let cert = compute_escape_certificate(&fixture.position, defender, config)?;
    let elapsed = started.elapsed();

    // Independent verification pass: the producer and the verifier use
    // distinct code paths, so a certificate that fails here is a defect.
    let verification = if no_verify {
        None
    } else {
        Some(
            match verify_escape_certificate(&cert, &fixture.position, defender) {
                Ok(outcome) => serde_json::json!({
                    "valid": outcome.valid,
                    "details": outcome.details,
                }),
                Err(error) => serde_json::json!({
                    "valid": false,
                    "details": [],
                    "error": error.message,
                }),
            },
        )
    };

    if json {
        let output = serde_json::json!({
            "fixture": fixture_id(&fixture),
            "defender": defender.to_string(),
            "certificate": cert,
            "verification": verification,
            "elapsed_us": elapsed.as_micros(),
        });
        println!("{}", serde_json::to_string_pretty(&output)?);
        return Ok(());
    }

    println!(
        "Escape certificate: {} ({})",
        fixture_id(&fixture),
        fixture.name
    );
    println!("Defender: {defender}");
    if let Some(verification) = &verification {
        println!(
            "Verification: {} ({} check(s))",
            if verification["valid"].as_bool().unwrap_or(false) {
                "VALID"
            } else {
                "INVALID"
            },
            verification["details"]
                .as_array()
                .map(Vec::len)
                .unwrap_or(0)
        );
        if let Some(error) = verification["error"].as_str() {
            println!("Verification error: {error}");
        }
    }
    match &cert {
        infinite_chess_core::EscapeCertificate::FiniteStaticComponent {
            component_size,
            boundary_squares,
            critical_region,
            ..
        } => {
            println!("Outcome: FINITE STATIC COMPONENT");
            println!("Component size: {component_size} squares");
            println!("Boundary squares: {} squares", boundary_squares.len());
            println!(
                "Critical region: x={}..{}, y={}..{}",
                critical_region.min_x,
                critical_region.max_x,
                critical_region.min_y,
                critical_region.max_y
            );
        }
        infinite_chess_core::EscapeCertificate::InfiniteStaticRayEscape {
            escape_path,
            exit_square,
            critical_region,
            ..
        } => {
            println!("Outcome: INFINITE STATIC RAY ESCAPE");
            println!("Escape path length: {} steps", escape_path.len());
            println!("Exit square: {},{}", exit_square.x, exit_square.y);
            println!(
                "Critical region: x={}..{}, y={}..{}",
                critical_region.min_x,
                critical_region.max_x,
                critical_region.min_y,
                critical_region.max_y
            );
        }
        infinite_chess_core::EscapeCertificate::Unknown {
            reason,
            visited,
            budget,
            critical_region,
            ..
        } => {
            let reason_str = match reason {
                infinite_chess_core::UnknownReason::BudgetExhausted => "budget exhausted",
                infinite_chess_core::UnknownReason::BoundaryReachUncertified => {
                    "boundary reach uncertified"
                }
            };
            println!("Outcome: UNKNOWN ({reason_str})");
            println!("Visited: {visited} / budget {budget}");
            println!(
                "Critical region: x={}..{}, y={}..{}",
                critical_region.min_x,
                critical_region.max_x,
                critical_region.min_y,
                critical_region.max_y
            );
        }
    }
    println!("Elapsed: {:.2} ms", elapsed.as_secs_f64() * 1000.0);
    Ok(())
}
