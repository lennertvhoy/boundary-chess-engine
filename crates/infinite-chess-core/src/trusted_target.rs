//! ICE-031B trusted-target protocol and the ICE-031C frozen holdout corpus.
//!
//! This module deliberately keeps the target path separate from [`crate::search`].
//! The target generator, legality filter, move application, and exhaustive
//! material reference search below are independently authored for a small,
//! explicitly bounded `InfiniteResearch` protocol. They do not consume fixture
//! candidate labels and they do not claim to solve Infinite Chess.
//!
//! Since ICE-031C the holdout corpus itself is a frozen, independently owned
//! data artifact loaded and SHA-256-pinned by [`crate::holdout_corpus`]; this
//! module only supplies the bounded reference protocol.
//!
//! The production side is invoked only after the reference root domain has been
//! generated. Every comparison reports the canonical root domains and every
//! all-root score carries a status. An incomplete or mismatched comparison never
//! becomes a metric by fallback.

use crate::coord::{
    AnalysisWindow, Coord, KING_DELTAS, add_coord, coord, coord_in_window, format_coord,
};
use crate::evaluation::EvaluationMode;
use crate::move_cap::MoveCapPolicy;
use crate::piece::{Color, Piece, PieceType, PlacedPiece, opposite};
use crate::position::{CandidateMove, MoveKey, Position};
use crate::search::{SearchConfig, search};
use serde::Serialize;

pub const TRUSTED_TARGET_PROTOCOL_ID: &str = "ice031b_trusted_target_v1";
pub const TRUSTED_TARGET_PROVENANCE: &str = "synthetic positions authored in trusted_target.rs; targets are recomputed by the independent reference path; no fixture candidate labels, community data, or external engine output are used";
pub const TRUSTED_TARGET_AUTHORITY: &str = "exact finite-horizon material minimax over the declared bounded legal domain only; not a full-board optimum, mate proof, or strength claim";
pub const TRUSTED_TARGET_RULES: &str = "InfiniteResearch restricted protocol: standard king, queen, rook, bishop, knight, and non-promotion pawn movement; no castling, en passant, promotion, or symbolic-event representatives";
pub const TRUSTED_TARGET_DOMAIN: &str = "all independently reference-legal root moves whose destinations lie in the one fixed AnalysisWindow; the same canonical domain must be returned by both production treatments";
pub const TRUSTED_TARGET_STOP_CONDITIONS: &str = "fixed main-search depth, fixed move cap at every main-search non-leaf node, fixed capture-only quiescence depth, fixed shared work budget, no iterative deepening, and fail-closed on unsupported rules, cap hits, budget exhaustion, or domain mismatch";
pub const TRUSTED_TARGET_WORK_UNITS: &str = "one main reference/search node plus one capture-only quiescence node; both components consume the same per-run total work budget";
pub const EXCLUDED_HORIZON_FIXTURE_IDS: [&str; 4] = [
    "horizon-bounded-tail-capture",
    "horizon-deep-capture",
    "horizon-line-intersection",
    "horizon-off-ray-check",
];

#[derive(Clone, Debug)]
pub struct TrustedHoldoutConfig {
    pub depth: u32,
    pub window_radius: i64,
    pub move_cap: usize,
    pub work_budget: u64,
    pub quiescence_enabled: bool,
    pub q_depth: u32,
}

impl Default for TrustedHoldoutConfig {
    fn default() -> Self {
        Self {
            depth: 2,
            window_radius: 4,
            move_cap: 200,
            work_budget: 20_000,
            quiescence_enabled: true,
            q_depth: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldoutStratum {
    ConfirmatorySynthetic,
    InvarianceNegativeControl,
    ProtocolNegativeControl,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldoutExpectation {
    NeutralControl,
    HarmfulTopologyHypothesis,
    MaterialDecisiveControl,
    NegativeControl,
    UnknownProtocolProbe,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HoldoutTransform {
    Identity,
    Translation { dx: i64, dy: i64 },
    ReflectionX,
    ReflectionY,
    ColorSwap,
}

#[derive(Clone, Debug)]
pub struct SyntheticHoldoutCase {
    pub case_id: String,
    pub base_case_id: String,
    pub transform: HoldoutTransform,
    pub stratum: HoldoutStratum,
    pub expectation: HoldoutExpectation,
    pub position: Position,
    pub side_to_move: Color,
    pub window_center: Coord,
}

#[derive(Clone, Debug, Serialize)]
pub struct TargetBlocker {
    pub code: String,
    pub detail: String,
}

impl TargetBlocker {
    fn new(code: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: detail.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisStatus {
    Exact,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RootScoreStatus {
    Exact,
    Bounded,
    Unknown,
}

#[derive(Clone, Debug, Serialize)]
pub struct RootScoreRow {
    pub move_key: MoveKey,
    pub score: Option<i32>,
    pub score_status: RootScoreStatus,
    pub blocker: Option<TargetBlocker>,
    pub rank: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AllRootScoreTable {
    pub score_basis: &'static str,
    pub status: AnalysisStatus,
    pub complete: bool,
    pub root_domain: Vec<MoveKey>,
    pub scores: Vec<RootScoreRow>,
    pub rank_status: AnalysisStatus,
    pub rank_blocker: Option<TargetBlocker>,
    pub main_work_units: u64,
    pub quiescence_work_units: u64,
    pub work_units: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct TrustedTargetReport {
    pub status: AnalysisStatus,
    pub root_domain: Vec<MoveKey>,
    pub tied_best: Option<Vec<MoveKey>>,
    pub table: AllRootScoreTable,
    pub blocker: Option<TargetBlocker>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProductionRootRun {
    pub evaluation_mode: EvaluationMode,
    pub root_domain: Vec<MoveKey>,
    pub table: AllRootScoreTable,
    pub best_move_key: Option<MoveKey>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RootDomainComparison {
    pub reference_domain: Vec<MoveKey>,
    pub control_domain: Vec<MoveKey>,
    pub topology_domain: Vec<MoveKey>,
    pub reference_equals_control: bool,
    pub reference_equals_topology: bool,
    pub control_equals_topology: bool,
    pub status: AnalysisStatus,
    pub blocker: Option<TargetBlocker>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricStatus {
    Available,
    Unavailable,
    Unknown,
}

#[derive(Clone, Debug, Serialize)]
pub struct MetricOutcome {
    pub status: MetricStatus,
    pub value: Option<f64>,
    pub eligible_cases: usize,
    pub total_cases: usize,
    pub scope: String,
    pub blocker: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CaseMetrics {
    pub topology_recall_at_1: MetricOutcome,
    pub topology_recall_at_3: MetricOutcome,
    pub topology_recall_at_5: MetricOutcome,
    pub control_recall_at_1: MetricOutcome,
    pub control_recall_at_3: MetricOutcome,
    pub control_recall_at_5: MetricOutcome,
    pub topology_rank_correlation: MetricOutcome,
    pub control_rank_correlation: MetricOutcome,
    pub topology_top1_in_target: Option<bool>,
    pub control_top1_in_target: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TrustedTargetProtocolReport {
    pub id: &'static str,
    pub provenance: &'static str,
    pub target_authority: &'static str,
    pub variant: &'static str,
    pub rules: &'static str,
    pub root_domain_contract: &'static str,
    pub depth: u32,
    pub window_radius: i64,
    pub move_cap: usize,
    pub quiescence_enabled: bool,
    pub quiescence_depth: u32,
    pub main_move_ordering_enabled: bool,
    pub transposition_table_enabled: bool,
    pub symbolic_events_enabled: bool,
    pub work_budget_units: u64,
    pub work_unit_definition: &'static str,
    pub stop_conditions: &'static str,
    pub metric_rule: &'static str,
    pub excluded_exploratory_stratum: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct HoldoutCaseReport {
    pub case_id: String,
    pub base_case_id: String,
    pub transform: HoldoutTransform,
    pub stratum: HoldoutStratum,
    pub expectation: HoldoutExpectation,
    pub expectation_is_not_target_authority: bool,
    pub side_to_move: Color,
    pub window: AnalysisWindow,
    pub position_compact: String,
    pub target: TrustedTargetReport,
    pub domains: RootDomainComparison,
    pub control: ProductionRootRun,
    pub topology: ProductionRootRun,
    pub metrics: CaseMetrics,
}

#[derive(Clone, Debug, Serialize)]
pub struct HoldoutSummary {
    pub total_cases: usize,
    pub confirmatory_case_count: usize,
    pub invariance_negative_control_count: usize,
    pub protocol_negative_case_count: usize,
    pub transformed_case_count: usize,
    pub material_decisive_confirmatory_cases: usize,
    pub exact_target_cases: usize,
    pub unknown_target_cases: usize,
    pub domain_aligned_cases: usize,
    pub primary_metric_scope: &'static str,
    pub topology_recall_at_1: MetricOutcome,
    pub topology_recall_at_3: MetricOutcome,
    pub topology_recall_at_5: MetricOutcome,
    pub control_recall_at_1: MetricOutcome,
    pub control_recall_at_3: MetricOutcome,
    pub control_recall_at_5: MetricOutcome,
    pub topology_rank_correlation: MetricOutcome,
    pub control_rank_correlation: MetricOutcome,
    pub excluded_horizon_fixture_count: usize,
    pub excluded_horizon_fixture_ids: [&'static str; 4],
    pub excluded_horizon_reason: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct TrustedHoldoutReport {
    pub protocol: TrustedTargetProtocolReport,
    pub authority: crate::holdout_corpus::CorpusAuthority,
    pub cases: Vec<HoldoutCaseReport>,
    pub summary: HoldoutSummary,
}

/// Return the frozen, independently owned ICE-031C holdout corpus. The corpus
/// is a pinned data artifact (see [`crate::holdout_corpus`]); no expected move
/// labels are stored in these cases, and all target labels come from
/// [`reference_target`]. Fails closed when the embedded corpus bytes no longer
/// match the frozen authority pin.
pub fn synthetic_holdout_cases() -> anyhow::Result<Vec<SyntheticHoldoutCase>> {
    crate::holdout_corpus::frozen_corpus_cases()
}

/// Run ICE-031B's frozen protocol over the frozen ICE-031C holdout corpus.
pub fn evaluate_trusted_holdout(
    config: &TrustedHoldoutConfig,
) -> anyhow::Result<TrustedHoldoutReport> {
    validate_config(config)?;
    let authority = crate::holdout_corpus::corpus_authority()?;
    let mut cases = Vec::new();
    for case in synthetic_holdout_cases()? {
        let window = crate::coord::window_around(case.window_center, config.window_radius)?;
        cases.push(evaluate_case(&case, window, config)?);
    }

    let confirmatory: Vec<_> = cases
        .iter()
        .filter(|case| case.stratum == HoldoutStratum::ConfirmatorySynthetic)
        .collect();
    let exact_target_cases = cases
        .iter()
        .filter(|case| case.target.status == AnalysisStatus::Exact)
        .count();
    let unknown_target_cases = cases.len() - exact_target_cases;
    let domain_aligned_cases = cases
        .iter()
        .filter(|case| case.domains.status == AnalysisStatus::Exact)
        .count();
    let transformed_case_count = cases
        .iter()
        .filter(|case| !matches!(case.transform, HoldoutTransform::Identity))
        .count();

    let summary = HoldoutSummary {
        total_cases: cases.len(),
        confirmatory_case_count: confirmatory.len(),
        invariance_negative_control_count: cases
            .iter()
            .filter(|case| case.stratum == HoldoutStratum::InvarianceNegativeControl)
            .count(),
        protocol_negative_case_count: cases
            .iter()
            .filter(|case| case.stratum == HoldoutStratum::ProtocolNegativeControl)
            .count(),
        transformed_case_count,
        material_decisive_confirmatory_cases: confirmatory
            .iter()
            .filter(|case| case.expectation == HoldoutExpectation::MaterialDecisiveControl)
            .count(),
        exact_target_cases,
        unknown_target_cases,
        domain_aligned_cases,
        primary_metric_scope: "confirmatory_synthetic only; protocol negative controls and the four existing horizon fixtures are excluded",
        topology_recall_at_1: aggregate_metric(&confirmatory, |m| &m.topology_recall_at_1),
        topology_recall_at_3: aggregate_metric(&confirmatory, |m| &m.topology_recall_at_3),
        topology_recall_at_5: aggregate_metric(&confirmatory, |m| &m.topology_recall_at_5),
        control_recall_at_1: aggregate_metric(&confirmatory, |m| &m.control_recall_at_1),
        control_recall_at_3: aggregate_metric(&confirmatory, |m| &m.control_recall_at_3),
        control_recall_at_5: aggregate_metric(&confirmatory, |m| &m.control_recall_at_5),
        topology_rank_correlation: aggregate_metric(&confirmatory, |m| {
            &m.topology_rank_correlation
        }),
        control_rank_correlation: aggregate_metric(&confirmatory, |m| &m.control_rank_correlation),
        excluded_horizon_fixture_count: EXCLUDED_HORIZON_FIXTURE_IDS.len(),
        excluded_horizon_fixture_ids: EXCLUDED_HORIZON_FIXTURE_IDS,
        excluded_horizon_reason: "ICE-031A horizon fixtures contain exploratory event expectations and are not independently authored trusted targets",
    };

    Ok(TrustedHoldoutReport {
        protocol: TrustedTargetProtocolReport {
            id: TRUSTED_TARGET_PROTOCOL_ID,
            provenance: TRUSTED_TARGET_PROVENANCE,
            target_authority: TRUSTED_TARGET_AUTHORITY,
            variant: "InfiniteResearch",
            rules: TRUSTED_TARGET_RULES,
            root_domain_contract: TRUSTED_TARGET_DOMAIN,
            depth: config.depth,
            window_radius: config.window_radius,
            move_cap: config.move_cap,
            quiescence_enabled: config.quiescence_enabled,
            quiescence_depth: config.q_depth,
            main_move_ordering_enabled: false,
            transposition_table_enabled: false,
            symbolic_events_enabled: false,
            work_budget_units: config.work_budget,
            work_unit_definition: TRUSTED_TARGET_WORK_UNITS,
            stop_conditions: TRUSTED_TARGET_STOP_CONDITIONS,
            metric_rule: "recall and rank correlation are emitted only for exact target tables, aligned root domains, complete production all-root tables, and the declared primary population; target-constant rank vectors are unavailable",
            excluded_exploratory_stratum: "four src/fixtures/horizon-*.json fixtures remain ICE-031A exploratory only, are hash-frozen as excluded stratum in the ICE-031C authority manifest, and are never loaded as target labels",
        },
        authority,
        cases,
        summary,
    })
}

fn validate_config(config: &TrustedHoldoutConfig) -> anyhow::Result<()> {
    anyhow::ensure!(config.depth > 0, "ICE-031B depth must be positive");
    anyhow::ensure!(
        config.window_radius >= 0,
        "ICE-031B window radius must be non-negative"
    );
    anyhow::ensure!(config.move_cap > 0, "ICE-031B move cap must be positive");
    anyhow::ensure!(
        config.work_budget > 0,
        "ICE-031B work budget must be positive"
    );
    if config.quiescence_enabled {
        anyhow::ensure!(
            config.q_depth > 0,
            "ICE-031B quiescence depth must be positive when enabled"
        );
    }
    Ok(())
}

fn evaluate_case(
    case: &SyntheticHoldoutCase,
    window: AnalysisWindow,
    config: &TrustedHoldoutConfig,
) -> anyhow::Result<HoldoutCaseReport> {
    let target = reference_target(&case.position, case.side_to_move, window, config);
    let control = production_root_run(
        &case.position,
        case.side_to_move,
        window,
        config,
        EvaluationMode::CombinedWithoutTopology,
    )?;
    let topology = production_root_run(
        &case.position,
        case.side_to_move,
        window,
        config,
        EvaluationMode::Combined,
    )?;
    let domains = compare_domains(
        &target.root_domain,
        &control.root_domain,
        &topology.root_domain,
    );
    let metrics = case_metrics(&target, &domains, &control, &topology);

    Ok(HoldoutCaseReport {
        case_id: case.case_id.clone(),
        base_case_id: case.base_case_id.clone(),
        transform: case.transform.clone(),
        stratum: case.stratum,
        expectation: case.expectation,
        expectation_is_not_target_authority: true,
        side_to_move: case.side_to_move,
        window,
        position_compact: case.position.to_compact_icn(),
        target,
        domains,
        control,
        topology,
        metrics,
    })
}

fn compare_domains(
    reference_domain: &[MoveKey],
    control_domain: &[MoveKey],
    topology_domain: &[MoveKey],
) -> RootDomainComparison {
    let reference_equals_control = reference_domain == control_domain;
    let reference_equals_topology = reference_domain == topology_domain;
    let control_equals_topology = control_domain == topology_domain;
    let blocker = if reference_equals_control && reference_equals_topology {
        None
    } else {
        Some(TargetBlocker::new(
            "root_domain_mismatch",
            format!(
                "reference/control/topology root domains differ: reference={} control={} topology={}",
                reference_domain.len(),
                control_domain.len(),
                topology_domain.len()
            ),
        ))
    };
    RootDomainComparison {
        reference_domain: reference_domain.to_vec(),
        control_domain: control_domain.to_vec(),
        topology_domain: topology_domain.to_vec(),
        reference_equals_control,
        reference_equals_topology,
        control_equals_topology,
        status: if blocker.is_none() {
            AnalysisStatus::Exact
        } else {
            AnalysisStatus::Unknown
        },
        blocker,
    }
}

fn case_metrics(
    target: &TrustedTargetReport,
    domains: &RootDomainComparison,
    control: &ProductionRootRun,
    topology: &ProductionRootRun,
) -> CaseMetrics {
    let target_ready = target.status == AnalysisStatus::Exact
        && target.table.complete
        && domains.status == AnalysisStatus::Exact;
    let topology_metrics = if target_ready {
        production_metrics(target, topology)
    } else {
        unknown_metrics("target or root-domain authority is incomplete")
    };
    let control_metrics = if target_ready {
        production_metrics(target, control)
    } else {
        unknown_metrics("target or root-domain authority is incomplete")
    };

    CaseMetrics {
        topology_recall_at_1: topology_metrics.0,
        topology_recall_at_3: topology_metrics.1,
        topology_recall_at_5: topology_metrics.2,
        control_recall_at_1: control_metrics.0,
        control_recall_at_3: control_metrics.1,
        control_recall_at_5: control_metrics.2,
        topology_rank_correlation: topology_metrics.3,
        control_rank_correlation: control_metrics.3,
        topology_top1_in_target: top1_in_target(target, domains, topology),
        control_top1_in_target: top1_in_target(target, domains, control),
    }
}

type ProductionMetrics = (MetricOutcome, MetricOutcome, MetricOutcome, MetricOutcome);

fn production_metrics(
    target: &TrustedTargetReport,
    production: &ProductionRootRun,
) -> ProductionMetrics {
    if !production.table.complete {
        let blocker = production
            .table
            .rank_blocker
            .as_ref()
            .map(|reason| reason.detail.clone())
            .unwrap_or_else(|| "production all-root table is incomplete".to_string());
        return (
            unknown_metric(&blocker),
            unknown_metric(&blocker),
            unknown_metric(&blocker),
            unknown_metric(&blocker),
        );
    }
    let recall = |k| recall_metric(target, production, k);
    (
        recall(1),
        recall(3),
        recall(5),
        rank_correlation_metric(target, production),
    )
}

fn unknown_metrics(blocker: &str) -> ProductionMetrics {
    (
        unknown_metric(blocker),
        unknown_metric(blocker),
        unknown_metric(blocker),
        unknown_metric(blocker),
    )
}

fn recall_metric(
    target: &TrustedTargetReport,
    production: &ProductionRootRun,
    k: usize,
) -> MetricOutcome {
    let Some(tied_best) = &target.tied_best else {
        return unknown_metric("trusted target has no exact tied-best set");
    };
    if tied_best.is_empty() {
        return unavailable_metric(
            "trusted target root domain is empty; recall has no selected move",
        );
    }
    let ranked = ranked_keys(&production.table);
    let top_k: std::collections::BTreeSet<_> = ranked.into_iter().take(k).collect();
    let hits = tied_best.iter().filter(|key| top_k.contains(key)).count();
    available_metric(
        round_metric(hits as f64 / tied_best.len() as f64),
        format!("complete bounded reference target; k={k}; target tied-best set recall"),
    )
}

fn rank_correlation_metric(
    target: &TrustedTargetReport,
    production: &ProductionRootRun,
) -> MetricOutcome {
    let target_scores = exact_score_vector(&target.table);
    let production_scores = exact_score_vector(&production.table);
    let (Some(target_scores), Some(production_scores)) = (target_scores, production_scores) else {
        return unknown_metric(
            "rank correlation requires exact all-root scores for target and production",
        );
    };
    if target_scores.len() < 2 {
        return unavailable_metric("rank correlation requires at least two root moves");
    }
    if all_equal(&target_scores) {
        return unavailable_metric(
            "target scores are constant; target rank correlation is undefined",
        );
    }
    if all_equal(&production_scores) {
        return unavailable_metric("production scores are constant; rank correlation is undefined");
    }
    let target_ranks = average_ranks_descending(&target_scores);
    let production_ranks = average_ranks_descending(&production_scores);
    let Some(correlation) = pearson(&target_ranks, &production_ranks) else {
        return unavailable_metric("rank vectors have zero variance; correlation is undefined");
    };
    available_metric(
        round_metric(correlation),
        "exact bounded reference scores versus exact configured production scores".to_string(),
    )
}

fn top1_in_target(
    target: &TrustedTargetReport,
    domains: &RootDomainComparison,
    production: &ProductionRootRun,
) -> Option<bool> {
    if target.status != AnalysisStatus::Exact
        || !target.table.complete
        || domains.status != AnalysisStatus::Exact
        || !production.table.complete
    {
        return None;
    }
    let target_best = target.tied_best.as_ref()?;
    let best = production.best_move_key?;
    Some(target_best.contains(&best))
}

fn aggregate_metric<F>(cases: &[&HoldoutCaseReport], getter: F) -> MetricOutcome
where
    F: Fn(&CaseMetrics) -> &MetricOutcome,
{
    if cases.is_empty() {
        return unavailable_metric("primary metric population is empty");
    }
    let outcomes: Vec<_> = cases.iter().map(|case| getter(&case.metrics)).collect();
    if let Some(unknown) = outcomes
        .iter()
        .find(|metric| metric.status == MetricStatus::Unknown)
    {
        return MetricOutcome {
            status: MetricStatus::Unknown,
            value: None,
            eligible_cases: 0,
            total_cases: cases.len(),
            scope: "complete confirmatory synthetic population".to_string(),
            blocker: unknown.blocker.clone().or_else(|| {
                Some(
                    "at least one confirmatory case lacks complete target or production authority"
                        .to_string(),
                )
            }),
        };
    }
    let available: Vec<_> = outcomes
        .iter()
        .filter(|metric| metric.status == MetricStatus::Available)
        .collect();
    if available.is_empty() {
        let blocker = outcomes
            .first()
            .and_then(|metric| metric.blocker.clone())
            .unwrap_or_else(|| "no confirmatory case supports this metric".to_string());
        return unavailable_metric(&blocker);
    }
    let value = available
        .iter()
        .filter_map(|metric| metric.value)
        .sum::<f64>()
        / available.len() as f64;
    let excluded = cases.len() - available.len();
    MetricOutcome {
        status: MetricStatus::Available,
        value: Some(round_metric(value)),
        eligible_cases: available.len(),
        total_cases: cases.len(),
        scope: if excluded == 0 {
            "complete confirmatory synthetic population".to_string()
        } else {
            format!(
                "complete confirmatory cases supporting the metric; {excluded} case(s) excluded with an explicit unavailable reason"
            )
        },
        blocker: (excluded > 0)
            .then(|| "some cases were metric-ineligible; inspect per-case blocker".to_string()),
    }
}

fn available_metric(value: f64, scope: impl Into<String>) -> MetricOutcome {
    MetricOutcome {
        status: MetricStatus::Available,
        value: Some(value),
        eligible_cases: 1,
        total_cases: 1,
        scope: scope.into(),
        blocker: None,
    }
}

fn unavailable_metric(blocker: &str) -> MetricOutcome {
    MetricOutcome {
        status: MetricStatus::Unavailable,
        value: None,
        eligible_cases: 0,
        total_cases: 1,
        scope: "metric authority not satisfied".to_string(),
        blocker: Some(blocker.to_string()),
    }
}

fn unknown_metric(blocker: &str) -> MetricOutcome {
    MetricOutcome {
        status: MetricStatus::Unknown,
        value: None,
        eligible_cases: 0,
        total_cases: 1,
        scope: "target or comparison completeness is unknown".to_string(),
        blocker: Some(blocker.to_string()),
    }
}

fn round_metric(value: f64) -> f64 {
    (value * 1_000_000_000_000.0).round() / 1_000_000_000_000.0
}

fn ranked_keys(table: &AllRootScoreTable) -> Vec<MoveKey> {
    let mut rows: Vec<_> = table
        .scores
        .iter()
        .filter_map(|row| row.score.map(|score| (row.move_key, score)))
        .collect();
    rows.sort_by(|(left_key, left_score), (right_key, right_score)| {
        right_score
            .cmp(left_score)
            .then_with(|| left_key.cmp(right_key))
    });
    rows.into_iter().map(|(key, _)| key).collect()
}

fn exact_score_vector(table: &AllRootScoreTable) -> Option<Vec<i32>> {
    table
        .scores
        .iter()
        .map(|row| (row.score_status == RootScoreStatus::Exact).then_some(row.score?))
        .collect()
}

fn all_equal(values: &[i32]) -> bool {
    values
        .first()
        .is_none_or(|first| values.iter().all(|value| value == first))
}

fn average_ranks_descending(values: &[i32]) -> Vec<f64> {
    let mut indexed: Vec<_> = values.iter().copied().enumerate().collect();
    indexed.sort_by(|(left_index, left), (right_index, right)| {
        right.cmp(left).then_with(|| left_index.cmp(right_index))
    });
    let mut ranks = vec![0.0; values.len()];
    let mut start = 0usize;
    while start < indexed.len() {
        let mut end = start + 1;
        while end < indexed.len() && indexed[end].1 == indexed[start].1 {
            end += 1;
        }
        let average = (start + 1 + end) as f64 / 2.0;
        for (index, _) in &indexed[start..end] {
            ranks[*index] = average;
        }
        start = end;
    }
    ranks
}

fn pearson(left: &[f64], right: &[f64]) -> Option<f64> {
    if left.len() != right.len() || left.is_empty() {
        return None;
    }
    let left_mean = left.iter().sum::<f64>() / left.len() as f64;
    let right_mean = right.iter().sum::<f64>() / right.len() as f64;
    let mut numerator = 0.0;
    let mut left_sum = 0.0;
    let mut right_sum = 0.0;
    for (left_value, right_value) in left.iter().zip(right) {
        let left_delta = left_value - left_mean;
        let right_delta = right_value - right_mean;
        numerator += left_delta * right_delta;
        left_sum += left_delta * left_delta;
        right_sum += right_delta * right_delta;
    }
    let denominator = (left_sum * right_sum).sqrt();
    (denominator > 0.0).then_some(numerator / denominator)
}

fn production_root_run(
    position: &Position,
    side_to_move: Color,
    window: AnalysisWindow,
    config: &TrustedHoldoutConfig,
    evaluation_mode: EvaluationMode,
) -> anyhow::Result<ProductionRootRun> {
    // The probe only establishes the shared root domain. Keep it outside the
    // scored budget and disable quiescence so probing cannot consume work.
    let probe_config =
        production_config(window, 0, config.move_cap, evaluation_mode, None, false, 0);
    let probe = search(position, side_to_move, probe_config)?;
    let root_domain = probe.root_candidate_keys;
    let mut rows = Vec::with_capacity(root_domain.len());
    let mut main_work_units = 0u64;
    let mut quiescence_work_units = 0u64;
    let mut work_units = 0u64;
    let root_cap_blocker = (root_domain.len() > config.move_cap).then(|| {
        TargetBlocker::new(
            "move_cap_hit",
            format!(
                "production root domain has {} moves but the shared move cap is {}",
                root_domain.len(),
                config.move_cap
            ),
        )
    });

    if let Some(blocker) = root_cap_blocker {
        rows.extend(root_domain.iter().copied().map(|move_key| RootScoreRow {
            move_key,
            score: None,
            score_status: RootScoreStatus::Unknown,
            blocker: Some(blocker.clone()),
            rank: None,
        }));
    } else {
        let mut index = 0usize;
        while index < root_domain.len() {
            let move_key = root_domain[index];
            if work_units >= config.work_budget {
                let blocker = TargetBlocker::new(
                    "work_budget_exhausted",
                    format!(
                        "shared production all-root work budget {} exhausted after {} units",
                        config.work_budget, work_units
                    ),
                );
                rows.extend(
                    root_domain[index..]
                        .iter()
                        .copied()
                        .map(|key| RootScoreRow {
                            move_key: key,
                            score: None,
                            score_status: RootScoreStatus::Unknown,
                            blocker: Some(blocker.clone()),
                            rank: None,
                        }),
                );
                break;
            }

            let candidate = candidate_from_key(move_key);
            let applied = position.apply_candidate_move(&candidate, side_to_move);
            if !applied.semilegal {
                rows.push(RootScoreRow {
                    move_key,
                    score: None,
                    score_status: RootScoreStatus::Unknown,
                    blocker: Some(TargetBlocker::new(
                        "production_domain_application_failed",
                        applied.warnings.join("; "),
                    )),
                    rank: None,
                });
                index += 1;
                continue;
            }

            // One unit represents dispatching/evaluating this root move. The
            // child search receives only the remaining shared budget.
            main_work_units += 1;
            work_units += 1;
            let child_budget = config.work_budget.saturating_sub(work_units);
            let child_config = production_config(
                window,
                config.depth.saturating_sub(1),
                config.move_cap,
                evaluation_mode,
                Some(child_budget),
                config.quiescence_enabled,
                config.q_depth,
            );
            let child = search(&applied.position, opposite(side_to_move), child_config)?;
            main_work_units = main_work_units.saturating_add(child.nodes_searched);
            quiescence_work_units = quiescence_work_units.saturating_add(child.q_nodes);
            work_units = main_work_units.saturating_add(quiescence_work_units);
            let (score, score_status, blocker) = if child.budget_exhausted || !child.completed {
                (
                    None,
                    RootScoreStatus::Unknown,
                    Some(TargetBlocker::new(
                        "work_budget_exhausted",
                        format!(
                            "root {} did not complete under shared budget {} (used {} units)",
                            move_key.display(),
                            config.work_budget,
                            work_units
                        ),
                    )),
                )
            } else if child.evaluation_errors > 0 {
                (
                    None,
                    RootScoreStatus::Unknown,
                    Some(TargetBlocker::new(
                        "evaluation_error",
                        format!(
                            "root {} encountered {} leaf-evaluation error(s); its score is not authoritative",
                            move_key.display(),
                            child.evaluation_errors
                        ),
                    )),
                )
            } else if child.move_cap_hit {
                (
                    Some(-child.score),
                    RootScoreStatus::Bounded,
                    Some(TargetBlocker::new(
                        "move_cap_hit",
                        format!(
                            "root {} uses a child search truncated by the shared move cap {}; score is not exact",
                            move_key.display(),
                            config.move_cap
                        ),
                    )),
                )
            } else {
                (Some(-child.score), RootScoreStatus::Exact, None)
            };
            rows.push(RootScoreRow {
                move_key,
                score,
                score_status,
                blocker,
                rank: None,
            });
            index += 1;
            if child.budget_exhausted || !child.completed {
                let blocker = rows
                    .last()
                    .and_then(|row| row.blocker.clone())
                    .unwrap_or_else(|| {
                        TargetBlocker::new("work_budget_exhausted", "child search incomplete")
                    });
                rows.extend(
                    root_domain[index..]
                        .iter()
                        .copied()
                        .map(|key| RootScoreRow {
                            move_key: key,
                            score: None,
                            score_status: RootScoreStatus::Unknown,
                            blocker: Some(blocker.clone()),
                            rank: None,
                        }),
                );
                break;
            }
        }
    }

    let table = finalize_table(
        "exact score of the configured production heuristic when complete; otherwise bounded or UNKNOWN",
        root_domain,
        rows,
        main_work_units,
        quiescence_work_units,
        work_units,
    );
    let best_move_key = (table.rank_status == AnalysisStatus::Exact)
        .then(|| {
            table
                .scores
                .iter()
                .find(|row| row.rank == Some(1))
                .map(|row| row.move_key)
        })
        .flatten();
    Ok(ProductionRootRun {
        evaluation_mode,
        root_domain: table.root_domain.clone(),
        table,
        best_move_key,
    })
}

fn production_config(
    window: AnalysisWindow,
    depth: u32,
    move_cap: usize,
    evaluation_mode: EvaluationMode,
    node_budget: Option<u64>,
    enable_quiescence: bool,
    q_depth: u32,
) -> SearchConfig {
    SearchConfig {
        analysis_window: window,
        depth,
        move_cap_policy: MoveCapPolicy::Fixed(move_cap),
        evaluation_mode,
        iterative_deepening: false,
        max_depth: depth,
        node_budget,
        enable_move_ordering: false,
        enable_tt: false,
        enable_quiescence,
        q_depth,
        enable_eval_cache: false,
        fast_eval_ply_threshold: None,
        learned_evaluator: None,
        enable_symbolic_events: false,
    }
}

fn reference_target(
    position: &Position,
    side_to_move: Color,
    window: AnalysisWindow,
    config: &TrustedHoldoutConfig,
) -> TrustedTargetReport {
    let root_domain = match validate_reference_position(position) {
        Ok(()) => reference_legal_moves(position, side_to_move, window),
        Err(reason) => {
            return unknown_target(Vec::new(), reason);
        }
    };
    if root_domain.len() > config.move_cap {
        return unknown_target(
            root_domain.clone(),
            TargetBlocker::new(
                "move_cap_hit",
                format!(
                    "reference root domain has {} moves but the shared move cap is {}",
                    root_domain.len(),
                    config.move_cap
                ),
            ),
        );
    }

    let mut budget = ReferenceBudget {
        used: 0,
        main: 0,
        quiescence: 0,
        limit: config.work_budget,
    };
    let reference_config = ReferenceSearchConfig {
        window,
        move_cap: config.move_cap,
        quiescence_enabled: config.quiescence_enabled,
        q_depth: config.q_depth,
    };
    let root_consumed = budget.consume_main();
    if let Err(reason) = root_consumed {
        return unknown_target(root_domain, reason);
    }
    let mut rows = Vec::with_capacity(root_domain.len());
    let mut blocker = None;
    for (index, move_key) in root_domain.iter().copied().enumerate() {
        if blocker.is_some() {
            rows.push(unknown_row(move_key, blocker.clone().unwrap()));
            continue;
        }
        let candidate = candidate_from_key(move_key);
        let Some(applied) = apply_reference_move(position, &candidate, side_to_move) else {
            let reason = TargetBlocker::new(
                "reference_domain_application_failed",
                format!(
                    "independent reference could not apply root {}",
                    move_key.display()
                ),
            );
            blocker = Some(reason.clone());
            rows.push(unknown_row(move_key, reason));
            continue;
        };
        match reference_minimax(
            &applied,
            opposite(side_to_move),
            config.depth.saturating_sub(1),
            &reference_config,
            &mut budget,
        ) {
            Ok(score) => rows.push(RootScoreRow {
                move_key,
                score: Some(-score),
                score_status: RootScoreStatus::Exact,
                blocker: None,
                rank: None,
            }),
            Err(reason) => {
                blocker = Some(reason.clone());
                rows.push(unknown_row(move_key, reason.clone()));
                for remaining in root_domain.iter().copied().skip(index + 1) {
                    rows.push(unknown_row(remaining, reason.clone()));
                }
            }
        }
    }

    let table = finalize_table(
        "exact independent exhaustive material-minimax score within the declared bounded protocol",
        root_domain.clone(),
        rows,
        budget.main,
        budget.quiescence,
        budget.used,
    );
    let tied_best = if table.complete {
        let best_score = table.scores.iter().filter_map(|row| row.score).max();
        Some(
            table
                .scores
                .iter()
                .filter(|row| row.score == best_score)
                .map(|row| row.move_key)
                .collect(),
        )
    } else {
        None
    };
    let status = if table.complete {
        AnalysisStatus::Exact
    } else {
        AnalysisStatus::Unknown
    };
    TrustedTargetReport {
        status,
        root_domain,
        tied_best,
        table,
        blocker,
    }
}

fn unknown_target(root_domain: Vec<MoveKey>, reason: TargetBlocker) -> TrustedTargetReport {
    let rows = root_domain
        .iter()
        .copied()
        .map(|move_key| unknown_row(move_key, reason.clone()))
        .collect();
    let mut table = finalize_table(
        "independent reference target; no exact score is authorized for this case",
        root_domain.clone(),
        rows,
        0,
        0,
        0,
    );
    table.status = AnalysisStatus::Unknown;
    table.complete = false;
    table.rank_status = AnalysisStatus::Unknown;
    table.rank_blocker = Some(reason.clone());
    TrustedTargetReport {
        status: AnalysisStatus::Unknown,
        root_domain,
        tied_best: None,
        table,
        blocker: Some(reason),
    }
}

fn reference_minimax(
    position: &Position,
    side_to_move: Color,
    depth: u32,
    config: &ReferenceSearchConfig,
    budget: &mut ReferenceBudget,
) -> Result<i32, TargetBlocker> {
    budget.consume_main()?;
    validate_reference_position(position)?;
    let moves = reference_legal_moves(position, side_to_move, config.window);
    if depth == 0 {
        if !config.quiescence_enabled {
            return Ok(reference_terminal_score(position, side_to_move, &moves));
        }
        return reference_quiescence(
            position,
            side_to_move,
            config.q_depth,
            config.window,
            budget,
        );
    }
    if moves.len() > config.move_cap {
        return Err(TargetBlocker::new(
            "move_cap_hit",
            format!(
                "reference node for {} has {} legal moves above cap {}",
                side_to_move,
                moves.len(),
                config.move_cap
            ),
        ));
    }
    if moves.is_empty() {
        return Ok(reference_terminal_score(position, side_to_move, &moves));
    }
    let mut best = i32::MIN;
    for move_key in moves {
        let candidate = candidate_from_key(move_key);
        let Some(applied) = apply_reference_move(position, &candidate, side_to_move) else {
            return Err(TargetBlocker::new(
                "reference_move_application_failed",
                format!(
                    "independent reference could not apply {}",
                    move_key.display()
                ),
            ));
        };
        let child = reference_minimax(&applied, opposite(side_to_move), depth - 1, config, budget)?;
        best = best.max(-child);
    }
    Ok(best)
}

#[derive(Clone, Copy, Debug)]
struct ReferenceSearchConfig {
    window: AnalysisWindow,
    move_cap: usize,
    quiescence_enabled: bool,
    q_depth: u32,
}

fn reference_quiescence(
    position: &Position,
    side_to_move: Color,
    depth: u32,
    window: AnalysisWindow,
    budget: &mut ReferenceBudget,
) -> Result<i32, TargetBlocker> {
    budget.consume_quiescence()?;
    validate_reference_position(position)?;
    let in_check = reference_in_check(position, side_to_move);
    let moves = reference_legal_moves(position, side_to_move, window)
        .into_iter()
        .filter(|move_key| in_check || position.get(move_key.to).is_some())
        .collect::<Vec<_>>();

    if moves.is_empty() {
        return Ok(if in_check {
            -REFERENCE_TRAPPED_KING_BONUS
        } else {
            reference_material_score(position, side_to_move)
        });
    }

    if !in_check {
        let stand_pat = reference_material_score(position, side_to_move);
        if depth == 0 {
            return Ok(stand_pat);
        }
    }

    // A checked side cannot stand pat. At the protocol's q-depth boundary,
    // inspect one bounded layer of legal evasions and then use material only;
    // this keeps the reference finite without assigning an illegal static
    // score to a position where the side to move must act.
    if in_check && depth == 0 {
        let mut best = i32::MIN + 1;
        for move_key in moves {
            budget.consume_quiescence()?;
            let candidate = candidate_from_key(move_key);
            let Some(applied) = apply_reference_move(position, &candidate, side_to_move) else {
                return Err(TargetBlocker::new(
                    "reference_quiescence_move_application_failed",
                    format!(
                        "independent reference could not apply {}",
                        move_key.display()
                    ),
                ));
            };
            validate_reference_position(&applied)?;
            let score = -reference_material_score(&applied, opposite(side_to_move));
            best = best.max(score);
        }
        return Ok(best);
    }

    let mut best = if in_check {
        i32::MIN + 1
    } else {
        reference_material_score(position, side_to_move)
    };
    for move_key in moves {
        let candidate = candidate_from_key(move_key);
        let Some(applied) = apply_reference_move(position, &candidate, side_to_move) else {
            return Err(TargetBlocker::new(
                "reference_quiescence_move_application_failed",
                format!(
                    "independent reference could not apply {}",
                    move_key.display()
                ),
            ));
        };
        validate_reference_position(&applied)?;
        let child =
            reference_quiescence(&applied, opposite(side_to_move), depth - 1, window, budget)?;
        best = best.max(-child);
    }
    Ok(best)
}

const REFERENCE_TRAPPED_KING_BONUS: i32 = 1_000;

fn reference_terminal_score(position: &Position, side: Color, moves: &[MoveKey]) -> i32 {
    if moves.is_empty() && reference_in_check(position, side) {
        -REFERENCE_TRAPPED_KING_BONUS
    } else {
        reference_material_score(position, side)
    }
}

#[derive(Clone, Copy, Debug)]
struct ReferenceBudget {
    used: u64,
    main: u64,
    quiescence: u64,
    limit: u64,
}

impl ReferenceBudget {
    fn consume_main(&mut self) -> Result<(), TargetBlocker> {
        self.consume("main")?;
        self.main += 1;
        Ok(())
    }

    fn consume_quiescence(&mut self) -> Result<(), TargetBlocker> {
        self.consume("quiescence")?;
        self.quiescence += 1;
        Ok(())
    }

    fn consume(&mut self, component: &str) -> Result<(), TargetBlocker> {
        if self.used >= self.limit {
            return Err(TargetBlocker::new(
                "work_budget_exhausted",
                format!(
                    "independent reference {component} work budget {} exhausted at {} total units",
                    self.limit, self.used,
                ),
            ));
        }
        self.used += 1;
        Ok(())
    }
}

fn finalize_table(
    score_basis: &'static str,
    mut root_domain: Vec<MoveKey>,
    mut scores: Vec<RootScoreRow>,
    main_work_units: u64,
    quiescence_work_units: u64,
    work_units: u64,
) -> AllRootScoreTable {
    let root_domain_was_unique = {
        let mut sorted = root_domain.clone();
        sorted.sort_unstable();
        sorted.windows(2).all(|pair| pair[0] != pair[1])
    };
    root_domain.sort_unstable();
    root_domain.dedup();
    let root_keys: std::collections::BTreeSet<_> = root_domain.iter().copied().collect();
    scores.sort_by_key(|row| row.move_key);
    let score_keys: std::collections::BTreeSet<_> = scores.iter().map(|row| row.move_key).collect();
    let scores_are_unique = scores.len() == score_keys.len();
    let keys_match = score_keys == root_keys;
    let domain_blocker = if !root_domain_was_unique {
        Some(TargetBlocker::new(
            "root_domain_duplicate",
            "root domain contained duplicate canonical move keys",
        ))
    } else if !scores_are_unique {
        Some(TargetBlocker::new(
            "root_score_duplicate",
            "all-root score table contained duplicate canonical move keys",
        ))
    } else if !keys_match {
        Some(TargetBlocker::new(
            "root_score_domain_mismatch",
            format!(
                "all-root score keys do not exactly match the canonical root domain: domain={} scores={}",
                root_domain.len(),
                score_keys.len()
            ),
        ))
    } else {
        None
    };
    let complete = domain_blocker.is_none()
        && scores.len() == root_domain.len()
        && scores
            .iter()
            .all(|row| row.score_status == RootScoreStatus::Exact && row.score.is_some());
    let (rank_status, rank_blocker) = if complete {
        let mut ranked: Vec<_> = scores
            .iter()
            .map(|row| (row.move_key, row.score.expect("complete rows have scores")))
            .collect();
        ranked.sort_by(|(left_key, left_score), (right_key, right_score)| {
            right_score
                .cmp(left_score)
                .then_with(|| left_key.cmp(right_key))
        });
        for (index, (key, _)) in ranked.iter().enumerate() {
            if let Some(row) = scores.iter_mut().find(|row| row.move_key == *key) {
                row.rank = Some(index + 1);
            }
        }
        (AnalysisStatus::Exact, None)
    } else {
        let blocker = domain_blocker.or_else(|| {
            scores
                .iter()
                .find_map(|row| row.blocker.clone())
                .or_else(|| {
                    Some(TargetBlocker::new(
                        "all_root_scores_incomplete",
                        "at least one root score is not exact, so all-root ranks are unavailable",
                    ))
                })
        });
        for row in &mut scores {
            row.rank = None;
        }
        (AnalysisStatus::Unknown, blocker)
    };
    AllRootScoreTable {
        score_basis,
        status: if complete {
            AnalysisStatus::Exact
        } else {
            AnalysisStatus::Unknown
        },
        complete,
        root_domain,
        scores,
        rank_status,
        rank_blocker,
        main_work_units,
        quiescence_work_units,
        work_units,
    }
}

fn unknown_row(move_key: MoveKey, reason: TargetBlocker) -> RootScoreRow {
    RootScoreRow {
        move_key,
        score: None,
        score_status: RootScoreStatus::Unknown,
        blocker: Some(reason),
        rank: None,
    }
}

fn validate_reference_position(position: &Position) -> Result<(), TargetBlocker> {
    let white_kings = position
        .pieces_by_color(Color::White)
        .into_iter()
        .filter(|piece| piece.piece_type == PieceType::King)
        .count();
    let black_kings = position
        .pieces_by_color(Color::Black)
        .into_iter()
        .filter(|piece| piece.piece_type == PieceType::King)
        .count();
    if white_kings != 1 || black_kings != 1 {
        return Err(TargetBlocker::new(
            "invalid_king_count",
            format!(
                "the bounded reference requires exactly one king for each color (white={white_kings}, black={black_kings})"
            ),
        ));
    }
    for piece in position.all_pieces() {
        if piece.piece_type == PieceType::Pawn
            && ((piece.color == Color::White && piece.coord.y >= 7)
                || (piece.color == Color::Black && piece.coord.y <= 2))
        {
            return Err(TargetBlocker::new(
                "unsupported_promotion_rule",
                format!(
                    "pawn at {} may enter a promotion-sensitive rank; promotion is outside the frozen reference protocol",
                    format_coord(piece.coord)
                ),
            ));
        }
    }
    Ok(())
}

fn reference_legal_moves(position: &Position, side: Color, window: AnalysisWindow) -> Vec<MoveKey> {
    let mut legal = Vec::new();
    for candidate in reference_pseudo_moves(position, side, window) {
        if let Some(applied) = apply_reference_move(position, &candidate, side)
            && !reference_in_check(&applied, side)
        {
            legal.push(candidate.canonical_key());
        }
    }
    legal.sort_unstable();
    legal.dedup();
    legal
}

fn reference_pseudo_moves(
    position: &Position,
    side: Color,
    window: AnalysisWindow,
) -> Vec<CandidateMove> {
    let mut moves = Vec::new();
    for placed in position.pieces_by_color(side) {
        match placed.piece_type {
            PieceType::King => {
                for delta in KING_DELTAS {
                    push_reference_destination(
                        position,
                        side,
                        placed.coord,
                        add_coord(placed.coord, delta),
                        &mut moves,
                        window,
                    );
                }
            }
            PieceType::Knight => {
                for (dx, dy) in KNIGHT_DELTAS_REFERENCE {
                    push_reference_destination(
                        position,
                        side,
                        placed.coord,
                        coord(placed.coord.x + dx, placed.coord.y + dy),
                        &mut moves,
                        window,
                    );
                }
            }
            PieceType::Pawn => {
                reference_pawn_moves(position, side, placed.coord, &mut moves, window)
            }
            PieceType::Rook | PieceType::Bishop | PieceType::Queen => {
                for direction in reference_slider_directions(placed.piece_type) {
                    let mut cursor = add_coord(placed.coord, *direction);
                    while coord_in_window(cursor, window) {
                        if let Some(occupant) = position.get(cursor) {
                            if occupant.color != side && occupant.piece_type != PieceType::King {
                                moves.push(reference_candidate(placed.coord, cursor));
                            }
                            break;
                        }
                        moves.push(reference_candidate(placed.coord, cursor));
                        cursor = add_coord(cursor, *direction);
                    }
                }
            }
        }
    }
    moves.sort_by_key(CandidateMove::canonical_key);
    moves.dedup_by_key(|candidate| candidate.canonical_key());
    moves
}

fn push_reference_destination(
    position: &Position,
    side: Color,
    from: Coord,
    to: Coord,
    moves: &mut Vec<CandidateMove>,
    window: AnalysisWindow,
) {
    if !coord_in_window(to, window) {
        return;
    }
    if position
        .get(to)
        .is_some_and(|occupant| occupant.color == side || occupant.piece_type == PieceType::King)
    {
        return;
    }
    moves.push(reference_candidate(from, to));
}

fn reference_pawn_moves(
    position: &Position,
    side: Color,
    from: Coord,
    moves: &mut Vec<CandidateMove>,
    window: AnalysisWindow,
) {
    let forward = if side == Color::White { 1 } else { -1 };
    let start_rank = if side == Color::White { 2 } else { 7 };
    let one = coord(from.x, from.y + forward);
    if coord_in_window(one, window) && !position.has(one) {
        moves.push(reference_candidate(from, one));
        let two = coord(from.x, from.y + 2 * forward);
        if from.y == start_rank && coord_in_window(two, window) && !position.has(two) {
            moves.push(reference_candidate(from, two));
        }
    }
    for dx in [-1, 1] {
        let to = coord(from.x + dx, from.y + forward);
        if coord_in_window(to, window)
            && position.get(to).is_some_and(|occupant| {
                occupant.color != side && occupant.piece_type != PieceType::King
            })
        {
            moves.push(reference_candidate(from, to));
        }
    }
}

fn apply_reference_move(
    position: &Position,
    move_: &CandidateMove,
    side: Color,
) -> Option<Position> {
    if move_.promotion.is_some() {
        return None;
    }
    let moving = position.get(move_.from)?;
    if moving.color != side {
        return None;
    }
    let destination = position.get(move_.to);
    if destination
        .is_some_and(|occupant| occupant.color == side || occupant.piece_type == PieceType::King)
    {
        return None;
    }
    if !reference_basic_movement(position, move_.from, move_.to, moving, destination) {
        return None;
    }
    let mut next = position.clone();
    next.remove(move_.from);
    next.remove(move_.to);
    next.set(
        move_.to,
        Piece {
            piece_type: moving.piece_type,
            color: moving.color,
        },
    );
    Some(next)
}

fn reference_basic_movement(
    position: &Position,
    from: Coord,
    to: Coord,
    moving: Piece,
    destination: Option<Piece>,
) -> bool {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    if dx == 0 && dy == 0 {
        return false;
    }
    match moving.piece_type {
        PieceType::King => dx.abs().max(dy.abs()) == 1,
        PieceType::Knight => (dx.abs() == 1 && dy.abs() == 2) || (dx.abs() == 2 && dy.abs() == 1),
        PieceType::Pawn => {
            let forward = if moving.color == Color::White { 1 } else { -1 };
            let start_rank = if moving.color == Color::White { 2 } else { 7 };
            (dx == 0 && dy == forward && destination.is_none())
                || (dx == 0
                    && dy == 2 * forward
                    && from.y == start_rank
                    && destination.is_none()
                    && !position.has(coord(from.x, from.y + forward)))
                || (dx.abs() == 1
                    && dy == forward
                    && destination.is_some_and(|occupant| occupant.color != moving.color))
        }
        PieceType::Rook | PieceType::Bishop | PieceType::Queen => {
            let rook_aligned = dx == 0 || dy == 0;
            let bishop_aligned = dx.abs() == dy.abs();
            let aligned = match moving.piece_type {
                PieceType::Rook => rook_aligned,
                PieceType::Bishop => bishop_aligned,
                PieceType::Queen => rook_aligned || bishop_aligned,
                _ => false,
            };
            if !aligned {
                return false;
            }
            let divisor = gcd_reference(dx, dy);
            let step = coord(dx / divisor, dy / divisor);
            let mut cursor = add_coord(from, step);
            while cursor != to {
                if position.has(cursor) {
                    return false;
                }
                cursor = add_coord(cursor, step);
            }
            true
        }
    }
}

fn reference_in_check(position: &Position, side: Color) -> bool {
    let Ok(king) = position.find_king(side) else {
        return true;
    };
    position
        .pieces_by_color(opposite(side))
        .iter()
        .any(|attacker| reference_piece_attacks(position, attacker, king.coord))
}

fn reference_piece_attacks(position: &Position, attacker: &PlacedPiece, target: Coord) -> bool {
    let dx = target.x - attacker.coord.x;
    let dy = target.y - attacker.coord.y;
    match attacker.piece_type {
        PieceType::King => dx.abs().max(dy.abs()) == 1,
        PieceType::Knight => (dx.abs() == 1 && dy.abs() == 2) || (dx.abs() == 2 && dy.abs() == 1),
        PieceType::Pawn => {
            let forward = if attacker.color == Color::White {
                1
            } else {
                -1
            };
            dx.abs() == 1 && dy == forward
        }
        PieceType::Rook | PieceType::Bishop | PieceType::Queen => {
            let rook_aligned = dx == 0 || dy == 0;
            let bishop_aligned = dx.abs() == dy.abs();
            let aligned = match attacker.piece_type {
                PieceType::Rook => rook_aligned,
                PieceType::Bishop => bishop_aligned,
                PieceType::Queen => rook_aligned || bishop_aligned,
                _ => false,
            };
            if !aligned {
                return false;
            }
            let divisor = gcd_reference(dx, dy);
            let step = coord(dx / divisor, dy / divisor);
            let mut cursor = add_coord(attacker.coord, step);
            while cursor != target {
                if position.has(cursor) {
                    return false;
                }
                cursor = add_coord(cursor, step);
            }
            true
        }
    }
}

fn reference_material_score(position: &Position, side: Color) -> i32 {
    position
        .all_pieces()
        .into_iter()
        .map(|piece| {
            let value = reference_piece_value(piece.piece_type);
            if piece.color == side { value } else { -value }
        })
        .sum()
}

fn reference_piece_value(piece_type: PieceType) -> i32 {
    match piece_type {
        PieceType::Pawn => 100,
        PieceType::Knight => 320,
        PieceType::Bishop => 330,
        PieceType::Rook => 500,
        PieceType::Queen => 900,
        PieceType::King => 20_000,
    }
}

fn reference_candidate(from: Coord, to: Coord) -> CandidateMove {
    CandidateMove {
        id: None,
        from,
        to,
        promotion: None,
        note: None,
    }
}

fn candidate_from_key(key: MoveKey) -> CandidateMove {
    CandidateMove {
        id: None,
        from: key.from,
        to: key.to,
        promotion: key.promotion,
        note: None,
    }
}

fn gcd_reference(left: i64, right: i64) -> i64 {
    let mut a = left.abs();
    let mut b = right.abs();
    while b != 0 {
        let next = a % b;
        a = b;
        b = next;
    }
    a
}

const KNIGHT_DELTAS_REFERENCE: [(i64, i64); 8] = [
    (-2, -1),
    (-2, 1),
    (-1, -2),
    (-1, 2),
    (1, -2),
    (1, 2),
    (2, -1),
    (2, 1),
];

const ROOK_DIRECTIONS_REFERENCE: [Coord; 4] = [
    Coord { x: -1, y: 0 },
    Coord { x: 1, y: 0 },
    Coord { x: 0, y: -1 },
    Coord { x: 0, y: 1 },
];

const BISHOP_DIRECTIONS_REFERENCE: [Coord; 4] = [
    Coord { x: -1, y: -1 },
    Coord { x: -1, y: 1 },
    Coord { x: 1, y: -1 },
    Coord { x: 1, y: 1 },
];

fn reference_slider_directions(piece_type: PieceType) -> &'static [Coord] {
    match piece_type {
        PieceType::Rook => &ROOK_DIRECTIONS_REFERENCE,
        PieceType::Bishop => &BISHOP_DIRECTIONS_REFERENCE,
        PieceType::Queen => {
            // Static storage keeps generation deterministic without allocating
            // or borrowing a production move-ordering table.
            &QUEEN_DIRECTIONS_REFERENCE
        }
        _ => &[],
    }
}

const QUEEN_DIRECTIONS_REFERENCE: [Coord; 8] = [
    Coord { x: -1, y: 0 },
    Coord { x: 1, y: 0 },
    Coord { x: 0, y: -1 },
    Coord { x: 0, y: 1 },
    Coord { x: -1, y: -1 },
    Coord { x: -1, y: 1 },
    Coord { x: 1, y: -1 },
    Coord { x: 1, y: 1 },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn default_case_config() -> TrustedHoldoutConfig {
        TrustedHoldoutConfig {
            depth: 1,
            window_radius: 4,
            move_cap: 200,
            work_budget: 10_000,
            quiescence_enabled: true,
            q_depth: 1,
        }
    }

    #[test]
    fn holdout_contains_debiased_transformations_and_separate_negative_controls() {
        let cases = synthetic_holdout_cases().unwrap();
        assert_eq!(cases.len(), 31);
        assert_eq!(
            cases
                .iter()
                .filter(|case| case.stratum == HoldoutStratum::ConfirmatorySynthetic)
                .count(),
            5
        );
        assert_eq!(
            cases
                .iter()
                .filter(|case| case.stratum == HoldoutStratum::InvarianceNegativeControl)
                .count(),
            24
        );
        assert_eq!(
            cases
                .iter()
                .filter(|case| case.stratum == HoldoutStratum::ProtocolNegativeControl)
                .count(),
            2
        );
        assert!(
            cases
                .iter()
                .filter(|case| !matches!(case.transform, HoldoutTransform::Identity))
                .all(|case| {
                    case.stratum == HoldoutStratum::InvarianceNegativeControl
                        && case.expectation == HoldoutExpectation::NegativeControl
                })
        );
        assert!(
            cases
                .iter()
                .any(|case| { matches!(case.transform, HoldoutTransform::Translation { .. }) })
        );
        assert!(
            cases
                .iter()
                .any(|case| case.transform == HoldoutTransform::ReflectionX)
        );
        assert!(
            cases
                .iter()
                .any(|case| case.transform == HoldoutTransform::ReflectionY)
        );
        assert!(
            cases
                .iter()
                .any(|case| case.transform == HoldoutTransform::ColorSwap)
        );
        assert!(
            cases
                .iter()
                .any(|case| case.expectation == HoldoutExpectation::NeutralControl)
        );
        assert!(
            cases
                .iter()
                .any(|case| case.expectation == HoldoutExpectation::HarmfulTopologyHypothesis)
        );
        assert_eq!(
            cases
                .iter()
                .filter(|case| case.stratum == HoldoutStratum::ConfirmatorySynthetic
                    && case.expectation == HoldoutExpectation::MaterialDecisiveControl)
                .count(),
            3
        );
    }

    #[test]
    fn material_decisive_bases_have_exact_non_constant_targets() {
        let config = default_case_config();
        for case_id in [
            "clean-material-capture--identity",
            "clean-material-capture-black--identity",
            "pawn-capture-tactic--identity",
        ] {
            let case = synthetic_holdout_cases()
                .unwrap()
                .into_iter()
                .find(|case| case.case_id == case_id)
                .unwrap();
            let window =
                crate::coord::window_around(case.window_center, config.window_radius).unwrap();
            let target = reference_target(&case.position, case.side_to_move, window, &config);
            assert_eq!(target.status, AnalysisStatus::Exact, "case={case_id}");
            assert!(target.table.complete, "case={case_id}");
            let scores: Vec<i32> = target
                .table
                .scores
                .iter()
                .map(|row| row.score.unwrap())
                .collect();
            let first = scores[0];
            assert!(
                scores.iter().any(|score| *score != first),
                "case={case_id} target scores must not be constant: {scores:?}"
            );
            let tied_best = target.tied_best.as_ref().unwrap();
            assert!(
                tied_best.len() < target.root_domain.len(),
                "case={case_id} must have a strict tied-best subset, not an all-tie target"
            );
        }
    }

    #[test]
    fn clean_material_capture_target_prefers_the_rook_capture() {
        let case = synthetic_holdout_cases()
            .unwrap()
            .into_iter()
            .find(|case| case.case_id == "clean-material-capture--identity")
            .unwrap();
        let config = default_case_config();
        let window = crate::coord::window_around(case.window_center, config.window_radius).unwrap();
        let target = reference_target(&case.position, case.side_to_move, window, &config);
        let best = target.tied_best.as_ref().unwrap();
        assert!(!best.is_empty());
        for move_key in best {
            assert_eq!(
                move_key.to,
                coord(2, 3),
                "every tied-best move must capture the rook on (2,3)"
            );
        }
        // Both the knight (3,1) and the diagonally adjacent king (3,2) reach
        // the undefended rook, so the exact tied-best set must contain both.
        assert!(best.contains(&crate::position::MoveKey {
            from: coord(3, 1),
            to: coord(2, 3),
            promotion: None,
        }));
        assert!(best.contains(&crate::position::MoveKey {
            from: coord(3, 2),
            to: coord(2, 3),
            promotion: None,
        }));
    }

    #[test]
    fn clean_material_capture_depth2_tied_best_matches_independent_review() {
        // At the frozen depth-2 protocol the exact tied-best set has three
        // members: both immediate rook captures AND the quiet knight check
        // N(3,1)->(1,2), which forces a black evasion and wins the rook with
        // the king in quiescence. Confirmed by the independent ICE-031C
        // adversarial review's from-scratch reimplementation.
        let case = synthetic_holdout_cases()
            .unwrap()
            .into_iter()
            .find(|case| case.case_id == "clean-material-capture--identity")
            .unwrap();
        let config = TrustedHoldoutConfig {
            depth: 2,
            ..default_case_config()
        };
        let window = crate::coord::window_around(case.window_center, config.window_radius).unwrap();
        let target = reference_target(&case.position, case.side_to_move, window, &config);
        assert_eq!(target.status, AnalysisStatus::Exact);
        let mut best = target.tied_best.as_ref().unwrap().clone();
        best.sort_unstable();
        let mut expected = vec![
            crate::position::MoveKey {
                from: coord(3, 1),
                to: coord(1, 2),
                promotion: None,
            },
            crate::position::MoveKey {
                from: coord(3, 1),
                to: coord(2, 3),
                promotion: None,
            },
            crate::position::MoveKey {
                from: coord(3, 2),
                to: coord(2, 3),
                promotion: None,
            },
        ];
        expected.sort_unstable();
        assert_eq!(best, expected);
    }

    #[test]
    fn independent_reference_has_exact_tied_target_for_neutral_case() {
        let case = synthetic_holdout_cases()
            .unwrap()
            .into_iter()
            .find(|case| case.case_id == "neutral-material-tie--identity")
            .unwrap();
        let config = default_case_config();
        let window = crate::coord::window_around(case.window_center, config.window_radius).unwrap();
        let target = reference_target(&case.position, case.side_to_move, window, &config);
        assert_eq!(target.status, AnalysisStatus::Exact);
        assert!(target.table.complete);
        assert!(!target.tied_best.as_ref().unwrap().is_empty());
        assert_eq!(
            target.tied_best.as_ref().unwrap().len(),
            target.root_domain.len(),
            "two-king neutral control must preserve an exact all-tied target"
        );
        assert!(
            target
                .table
                .scores
                .iter()
                .all(|row| row.score_status == RootScoreStatus::Exact && row.rank.is_some())
        );
    }

    #[test]
    fn target_rank_correlation_is_explicitly_unavailable_for_constant_scores() {
        let case = synthetic_holdout_cases()
            .unwrap()
            .into_iter()
            .find(|case| case.case_id == "neutral-material-tie--identity")
            .unwrap();
        let config = default_case_config();
        let window = crate::coord::window_around(case.window_center, config.window_radius).unwrap();
        let target = reference_target(&case.position, case.side_to_move, window, &config);
        let production = production_root_run(
            &case.position,
            case.side_to_move,
            window,
            &config,
            EvaluationMode::CombinedWithoutTopology,
        )
        .unwrap();
        let metric = rank_correlation_metric(&target, &production);
        assert_eq!(metric.status, MetricStatus::Unavailable);
        assert!(
            metric
                .blocker
                .as_deref()
                .unwrap()
                .contains("target scores are constant")
        );
    }

    #[test]
    fn unsupported_reference_cases_are_unknown_not_silent_success() {
        let config = default_case_config();
        for id in [
            "protocol-negative-missing-king",
            "protocol-negative-promotion-boundary",
        ] {
            let case = synthetic_holdout_cases()
                .unwrap()
                .into_iter()
                .find(|case| case.case_id == id)
                .unwrap();
            let window =
                crate::coord::window_around(case.window_center, config.window_radius).unwrap();
            let target = reference_target(&case.position, case.side_to_move, window, &config);
            assert_eq!(target.status, AnalysisStatus::Unknown, "case={id}");
            assert!(
                !target.table.complete,
                "case={id} must not have a complete table"
            );
            assert_eq!(target.table.status, AnalysisStatus::Unknown, "case={id}");
            assert_eq!(
                target.table.rank_status,
                AnalysisStatus::Unknown,
                "case={id}"
            );
            assert!(
                target.tied_best.is_none(),
                "case={id} must not expose a target set"
            );
            assert!(target.blocker.is_some(), "case={id} needs an exact blocker");
        }
    }

    #[test]
    fn translation_and_reflection_do_not_change_reference_target_shape() {
        let cases = synthetic_holdout_cases().unwrap();
        let identity = cases
            .iter()
            .find(|case| case.case_id == "neutral-material-tie--identity")
            .unwrap();
        let translated = cases
            .iter()
            .find(|case| case.case_id == "neutral-material-tie--translate_17_-13")
            .unwrap();
        let reflected = cases
            .iter()
            .find(|case| case.case_id == "neutral-material-tie--reflect_x")
            .unwrap();
        let config = default_case_config();
        let target_for = |case: &SyntheticHoldoutCase| {
            let window =
                crate::coord::window_around(case.window_center, config.window_radius).unwrap();
            reference_target(&case.position, case.side_to_move, window, &config)
        };
        let identity_target = target_for(identity);
        assert_eq!(identity_target.status, AnalysisStatus::Exact);
        assert_eq!(
            target_for(translated).root_domain.len(),
            identity_target.root_domain.len()
        );
        assert_eq!(
            target_for(reflected).root_domain.len(),
            identity_target.root_domain.len()
        );
    }

    #[test]
    fn holdout_reports_main_and_quiescence_units_under_one_budget() {
        let config = default_case_config();
        let report = evaluate_trusted_holdout(&config).unwrap();
        assert!(report.protocol.quiescence_enabled);
        assert_eq!(report.protocol.quiescence_depth, 1);
        for case in &report.cases {
            for table in [
                &case.target.table,
                &case.control.table,
                &case.topology.table,
            ] {
                assert_eq!(
                    table.work_units,
                    table.main_work_units + table.quiescence_work_units,
                    "work-unit components must reconcile for {}",
                    case.case_id
                );
                assert!(
                    table.work_units <= config.work_budget,
                    "work budget must be a hard total cap for {}",
                    case.case_id
                );
            }
        }
    }
}
