use crate::baseline::BaselineScore;
use crate::containment_score::{
    CandidateContainmentAnalysis, ContainmentDeltas, RankedContainmentResult, ScoreBreakdown,
};
use crate::coord::{AnalysisWindow, Coord};
use crate::escape_topology::EscapeTopology;
use crate::fixture::BenchmarkFixture;
use crate::piece::{Color, PieceType};
use crate::position::CandidateMove;
use crate::rays::{AttackRay, attack_rays_in_window};
use crate::tactical::TacticalRisk;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const TRACE_SCHEMA_VERSION: &str = "infinite-chess.trace.v1";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AnalysisTrace {
    pub schema_version: String,
    pub fixture_id: String,
    pub fixture_name: String,
    pub source_fixture_path: Option<PathBuf>,
    pub analyzed_at: DateTime<Utc>,
    pub side_to_analyze: Color,
    pub defender_side: Color,
    pub defender_king: Coord,
    pub analysis_window: AnalysisWindow,
    pub position: TracePosition,
    pub baseline_before: BaselineScore,
    pub topology_before: TopologyTrace,
    pub attack_rays_before: Vec<AttackRay>,
    pub candidates: Vec<CandidateTrace>,
    pub warnings: Vec<String>,
    pub unknowns: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TracePosition {
    pub pieces: Vec<TracePiece>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TracePiece {
    pub piece_type: PieceType,
    pub color: Color,
    pub coord: Coord,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TopologyTrace {
    pub safe_square_count: usize,
    pub components: usize,
    pub king_reachable_components: usize,
    pub king_reachable_safe_count: usize,
    pub king_escape_port_count: usize,
    pub king_reachable_boundary_count: usize,
    pub component_samples: Vec<ComponentTrace>,
    pub safe_squares: Vec<Coord>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ComponentTrace {
    pub id: usize,
    pub size: usize,
    pub touches_boundary: bool,
    pub boundary_square_count: usize,
    pub sample_squares: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CandidateTrace {
    pub id: String,
    #[serde(rename = "move")]
    pub move_: CandidateMove,
    pub semilegal: bool,
    pub rejection_reason: Option<String>,
    pub baseline_after: BaselineScore,
    pub topology_after: TopologyTrace,
    pub attack_rays_after: Vec<AttackRay>,
    pub deltas: ContainmentDeltas,
    pub baseline_deltas: crate::baseline::BaselineDeltas,
    pub tactical_risk: TacticalRisk,
    pub score_breakdown: ScoreBreakdown,
    pub containment_score: Option<i32>,
    pub explanation_trace: Vec<String>,
}

pub fn build_analysis_trace(
    fixture: &BenchmarkFixture,
    result: &RankedContainmentResult,
) -> anyhow::Result<AnalysisTrace> {
    let defender_king = fixture.position.find_king(result.defender)?;
    let baseline_before = result
        .candidates
        .first()
        .map(|candidate| candidate.baseline.before.clone())
        .unwrap_or_else(|| {
            crate::baseline::baseline_score(crate::baseline::BaselineMetrics {
                material_balance: 0,
                local_king_mobility: 0,
                naive_safe_square_count: result.before.safety.safe_square_count,
            })
        });

    Ok(AnalysisTrace {
        schema_version: TRACE_SCHEMA_VERSION.to_string(),
        fixture_id: fixture_id(fixture),
        fixture_name: fixture.name.clone(),
        source_fixture_path: fixture.source_path.clone(),
        analyzed_at: Utc::now(),
        side_to_analyze: result.side_to_analyze,
        defender_side: result.defender,
        defender_king: defender_king.coord,
        analysis_window: result.window,
        position: TracePosition::from_fixture(fixture),
        baseline_before,
        topology_before: TopologyTrace::from_topology(&result.before, true),
        attack_rays_before: attack_rays_in_window(
            &fixture.position,
            result.side_to_analyze,
            result.window,
        ),
        candidates: result
            .candidates
            .iter()
            .map(|candidate| CandidateTrace::from_analysis(fixture, candidate, result))
            .collect::<anyhow::Result<Vec<_>>>()?,
        warnings: trace_warnings(result),
        unknowns: vec![
            "Finite analysis windows can miss infinite-board escape resources.".to_string(),
            "Candidate validation is semilegal and does not include full check legality."
                .to_string(),
            "Tactical safety v0 is a set of risk flags, not a proof of tactical truth.".to_string(),
            "Engine strength versus humans, HydroChess, or other engines is unmeasured."
                .to_string(),
        ],
    })
}

pub fn trace_to_json(trace: &AnalysisTrace) -> anyhow::Result<String> {
    Ok(serde_json::to_string_pretty(trace)?)
}

pub fn trace_to_jsonl(trace: &AnalysisTrace) -> anyhow::Result<String> {
    Ok(serde_json::to_string(trace)?)
}

fn trace_warnings(result: &RankedContainmentResult) -> Vec<String> {
    let mut warnings = Vec::new();
    if result.before.king_reachable_boundary_count > 0 {
        warnings.push(format!(
            "VERIFIED: defender king region touches {} boundary squares before analysis; no finite-window closure claim is justified.",
            result.before.king_reachable_boundary_count
        ));
    }
    for candidate in &result.candidates {
        if !candidate.semilegal {
            warnings.push(format!(
                "VERIFIED: candidate {} is rejected as semilegal: {}",
                candidate.move_.label(),
                candidate.warnings.join(" ")
            ));
        }
    }
    warnings
}

fn fixture_id(fixture: &BenchmarkFixture) -> String {
    fixture
        .source_path
        .as_ref()
        .and_then(|path| path.file_stem())
        .and_then(|stem| stem.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| {
            fixture
                .name
                .to_ascii_lowercase()
                .chars()
                .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
                .collect::<String>()
                .split('-')
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("-")
        })
}

impl TracePosition {
    fn from_fixture(fixture: &BenchmarkFixture) -> Self {
        let mut pieces = fixture
            .position
            .all_pieces()
            .into_iter()
            .map(|piece| TracePiece {
                piece_type: piece.piece_type,
                color: piece.color,
                coord: piece.coord,
            })
            .collect::<Vec<_>>();
        pieces.sort_by_key(|piece| (piece.coord, piece.color, piece.piece_type));
        Self { pieces }
    }
}

impl TopologyTrace {
    fn from_topology(topology: &EscapeTopology, include_squares: bool) -> Self {
        let mut safe_squares = if include_squares {
            topology
                .safety
                .safe_squares
                .values()
                .map(|safe| safe.coord)
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        safe_squares.sort();
        Self {
            safe_square_count: topology.safety.safe_square_count,
            components: topology.components.len(),
            king_reachable_components: topology.king_reachable_component_ids.len(),
            king_reachable_safe_count: topology.king_reachable_safe_count,
            king_escape_port_count: topology.king_escape_port_count,
            king_reachable_boundary_count: topology.king_reachable_boundary_count,
            component_samples: topology
                .components
                .iter()
                .map(|component| ComponentTrace {
                    id: component.id,
                    size: component.size,
                    touches_boundary: component.touches_boundary,
                    boundary_square_count: component.boundary_square_count,
                    sample_squares: component.sample_squares.clone(),
                })
                .collect(),
            safe_squares,
        }
    }
}

impl CandidateTrace {
    fn from_analysis(
        fixture: &BenchmarkFixture,
        candidate: &CandidateContainmentAnalysis,
        result: &RankedContainmentResult,
    ) -> anyhow::Result<Self> {
        let applied = fixture
            .position
            .apply_candidate_move(&candidate.move_, result.side_to_analyze);
        Ok(Self {
            id: candidate.move_.label(),
            move_: candidate.move_.clone(),
            semilegal: candidate.semilegal,
            rejection_reason: (!candidate.semilegal).then(|| candidate.warnings.join(" ")),
            baseline_after: candidate.baseline.after.clone(),
            topology_after: TopologyTrace::from_topology(&candidate.after, true),
            attack_rays_after: attack_rays_in_window(
                &applied.position,
                result.side_to_analyze,
                result.window,
            ),
            deltas: candidate.deltas,
            baseline_deltas: candidate.baseline.deltas.clone(),
            tactical_risk: candidate.tactical_risk.clone(),
            score_breakdown: candidate.score_breakdown.clone(),
            containment_score: candidate.containment_score,
            explanation_trace: candidate.explanation.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::containment_score::{ContainmentWeights, rank_containment_moves};
    use crate::fixture::load_fixture;

    #[test]
    fn serializes_versioned_trace() {
        let fixture = load_fixture(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../src/fixtures/example-containment.json"
        ))
        .unwrap();
        let result = rank_containment_moves(
            &fixture.position,
            fixture.side_to_analyze,
            fixture.analysis_window,
            &fixture.candidate_moves,
            ContainmentWeights::default(),
        )
        .unwrap();
        let trace = build_analysis_trace(&fixture, &result).unwrap();
        let json = trace_to_json(&trace).unwrap();
        assert!(json.contains(TRACE_SCHEMA_VERSION));
        assert!(json.contains("close-north-gate"));
    }
}
