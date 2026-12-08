use crate::baseline::{CandidateBaselineAnalysis, analyze_candidate_baseline};
use crate::coord::{AnalysisWindow, format_coord};
use crate::escape_topology::{EscapeTopology, compute_escape_topology};
use crate::piece::{Color, format_piece, opposite, piece_value};
use crate::position::{CandidateMove, Position};
use crate::rays::{AttackOptions, is_square_attacked_by};
use crate::tactical::{TacticalRisk, TacticalRiskLevel, assess_tactical_risk};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ContainmentWeights {
    pub safe_squares: i32,
    pub king_reachable_safe: i32,
    pub king_escape_ports: i32,
    pub reachable_boundary: i32,
    pub split_bonus: i32,
    pub stabilization_bonus: i32,
    pub check_bonus: i32,
}

impl Default for ContainmentWeights {
    fn default() -> Self {
        Self {
            safe_squares: 1,
            king_reachable_safe: 2,
            king_escape_ports: 5,
            reachable_boundary: 3,
            split_bonus: 6,
            stabilization_bonus: 3,
            check_bonus: 4,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ContainmentDeltas {
    pub safe_squares: i32,
    pub king_reachable_safe: i32,
    pub king_escape_ports: i32,
    pub reachable_boundary: i32,
    pub reachable_components: i32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ScoreBreakdown {
    pub safe_squares: i32,
    pub king_reachable_safe: i32,
    pub king_escape_ports: i32,
    pub reachable_boundary: i32,
    pub split_bonus: i32,
    pub stabilization_bonus: i32,
    pub check_bonus: i32,
    pub move_risk_penalty: i32,
    pub tactical_risk_level: TacticalRiskLevel,
    pub tactical_risk_penalty: i32,
    pub tactical_risk_reasons: Vec<String>,
    pub total: Option<i32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CandidateContainmentAnalysis {
    pub move_: CandidateMove,
    pub semilegal: bool,
    pub warnings: Vec<String>,
    pub before: EscapeTopology,
    pub after: EscapeTopology,
    pub deltas: ContainmentDeltas,
    pub baseline: CandidateBaselineAnalysis,
    pub checking_move: bool,
    pub tactical_risk: TacticalRisk,
    pub score_breakdown: ScoreBreakdown,
    pub containment_score: Option<i32>,
    pub explanation: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RankedContainmentResult {
    pub side_to_analyze: Color,
    pub defender: Color,
    pub window: AnalysisWindow,
    pub before: EscapeTopology,
    pub candidates: Vec<CandidateContainmentAnalysis>,
}

pub fn topology_deltas(before: &EscapeTopology, after: &EscapeTopology) -> ContainmentDeltas {
    ContainmentDeltas {
        safe_squares: before.safety.safe_square_count as i32
            - after.safety.safe_square_count as i32,
        king_reachable_safe: before.king_reachable_safe_count as i32
            - after.king_reachable_safe_count as i32,
        king_escape_ports: before.king_escape_port_count as i32
            - after.king_escape_port_count as i32,
        reachable_boundary: before.king_reachable_boundary_count as i32
            - after.king_reachable_boundary_count as i32,
        reachable_components: before.king_reachable_component_ids.len() as i32
            - after.king_reachable_component_ids.len() as i32,
    }
}

pub fn score_deltas(
    deltas: ContainmentDeltas,
    move_risk_penalty: i32,
    tactical_risk: &TacticalRisk,
    checking_move: bool,
    semilegal: bool,
    weights: ContainmentWeights,
) -> ScoreBreakdown {
    if !semilegal {
        return ScoreBreakdown {
            safe_squares: 0,
            king_reachable_safe: 0,
            king_escape_ports: 0,
            reachable_boundary: 0,
            split_bonus: 0,
            stabilization_bonus: 0,
            check_bonus: 0,
            move_risk_penalty: 0,
            tactical_risk_level: TacticalRiskLevel::None,
            tactical_risk_penalty: 0,
            tactical_risk_reasons: Vec::new(),
            total: None,
        };
    }

    let split_bonus = if deltas.king_reachable_safe > 0 && deltas.reachable_components < 0 {
        deltas.reachable_components.abs() * weights.split_bonus
    } else {
        0
    };
    let stabilization_bonus = if deltas.safe_squares >= 0
        && deltas.king_reachable_safe >= 0
        && deltas.reachable_boundary > 0
    {
        weights.stabilization_bonus
    } else {
        0
    };
    let check_bonus = if checking_move {
        weights.check_bonus
    } else {
        0
    };
    let safe_squares = deltas.safe_squares * weights.safe_squares;
    let king_reachable_safe = deltas.king_reachable_safe * weights.king_reachable_safe;
    let king_escape_ports = deltas.king_escape_ports * weights.king_escape_ports;
    let reachable_boundary = deltas.reachable_boundary * weights.reachable_boundary;
    let tactical_risk_penalty = tactical_risk.level.penalty();
    let total = safe_squares
        + king_reachable_safe
        + king_escape_ports
        + reachable_boundary
        + split_bonus
        + stabilization_bonus
        + check_bonus
        - move_risk_penalty
        - tactical_risk_penalty;

    ScoreBreakdown {
        safe_squares,
        king_reachable_safe,
        king_escape_ports,
        reachable_boundary,
        split_bonus,
        stabilization_bonus,
        check_bonus,
        move_risk_penalty,
        tactical_risk_level: tactical_risk.level,
        tactical_risk_penalty,
        tactical_risk_reasons: tactical_risk.reasons.clone(),
        total: Some(total),
    }
}

fn risk_penalty_for_move(
    position: &Position,
    move_: &CandidateMove,
    side_to_analyze: Color,
) -> i32 {
    let Some(moving_piece) = position.get(move_.from) else {
        return 0;
    };
    let defender = opposite(side_to_analyze);
    let Ok(defender_king) = position.find_king(defender) else {
        return 0;
    };
    let value = piece_value(moving_piece.piece_type);
    let next_to_defender_king = (move_.to.x - defender_king.coord.x)
        .abs()
        .max((move_.to.y - defender_king.coord.y).abs())
        == 1;
    if !next_to_defender_king {
        return 0;
    }
    let applied = position.apply_candidate_move(move_, side_to_analyze);
    if !applied.semilegal {
        return 0;
    }
    let protected_by_attacker = is_square_attacked_by(
        &applied.position,
        move_.to,
        side_to_analyze,
        AttackOptions {
            ignore_coord: Some(move_.to),
        },
    );
    if protected_by_attacker {
        0
    } else {
        (value + 99) / 100
    }
}

fn delta_text(delta: i32) -> String {
    if delta == 0 {
        "unchanged".to_string()
    } else if delta > 0 {
        format!("reduced by {delta}")
    } else {
        format!("increased by {}", delta.abs())
    }
}

struct ExplainCandidate<'a> {
    move_: &'a CandidateMove,
    side_to_analyze: Color,
    position: &'a Position,
    deltas: ContainmentDeltas,
    score: Option<i32>,
    semilegal: bool,
    warnings: &'a [String],
    checking_move: bool,
}

fn explain_candidate(input: ExplainCandidate<'_>) -> Vec<String> {
    let move_ = input.move_;
    let side_to_analyze = input.side_to_analyze;
    let position = input.position;
    let deltas = input.deltas;
    let score = input.score;
    let semilegal = input.semilegal;
    let warnings = input.warnings;
    let checking_move = input.checking_move;
    let label = move_
        .id
        .as_ref()
        .map(|id| format!("{id}: "))
        .unwrap_or_default();
    if !semilegal {
        return vec![format!(
            "{label}{}>{} is not semilegal: {}",
            format_coord(move_.from),
            format_coord(move_.to),
            warnings.join(" ")
        )];
    }

    let mut lines = Vec::new();
    let piece = position
        .get(move_.from)
        .map(format_piece)
        .unwrap_or_else(|| format!("{side_to_analyze} piece"));
    lines.push(format!(
        "{label}{piece} {}>{} scored {}.",
        format_coord(move_.from),
        format_coord(move_.to),
        score
            .map(|score| score.to_string())
            .unwrap_or_else(|| "-Infinity".to_string())
    ));
    lines.push(format!(
        "safe squares {}, king-reachable region {}, immediate escape ports {}, boundary leaks {}.",
        delta_text(deltas.safe_squares),
        delta_text(deltas.king_reachable_safe),
        delta_text(deltas.king_escape_ports),
        delta_text(deltas.reachable_boundary)
    ));
    if deltas.reachable_components < 0 {
        lines.push(
            "It splits the defender king into more disconnected safe-region components."
                .to_string(),
        );
    }
    if checking_move {
        lines.push("It also attacks the defender king in the resulting position.".to_string());
    }
    if let Some(note) = &move_.note {
        lines.push(note.clone());
    }
    lines
}

pub fn analyze_containment_candidate(
    position: &Position,
    side_to_analyze: Color,
    window: AnalysisWindow,
    move_: &CandidateMove,
    weights: ContainmentWeights,
) -> anyhow::Result<CandidateContainmentAnalysis> {
    let defender = opposite(side_to_analyze);
    let before = compute_escape_topology(position, defender, window)?;
    let applied = position.apply_candidate_move(move_, side_to_analyze);
    let after = compute_escape_topology(&applied.position, defender, window)?;
    let deltas = topology_deltas(&before, &after);
    let defender_king = applied.position.find_king(defender)?;
    let checking_move = is_square_attacked_by(
        &applied.position,
        defender_king.coord,
        side_to_analyze,
        AttackOptions::default(),
    );
    let move_risk_penalty = risk_penalty_for_move(position, move_, side_to_analyze);
    let tactical_risk = assess_tactical_risk(position, move_, side_to_analyze);
    let score_breakdown = score_deltas(
        deltas,
        move_risk_penalty,
        &tactical_risk,
        checking_move,
        applied.semilegal,
        weights,
    );
    let containment_score = score_breakdown.total;
    let baseline = analyze_candidate_baseline(position, side_to_analyze, defender, window, move_)?;
    let explanation = explain_candidate(ExplainCandidate {
        move_,
        side_to_analyze,
        position,
        deltas,
        score: containment_score,
        semilegal: applied.semilegal,
        warnings: &applied.warnings,
        checking_move,
    });

    Ok(CandidateContainmentAnalysis {
        move_: move_.clone(),
        semilegal: applied.semilegal,
        warnings: applied.warnings,
        before,
        after,
        deltas,
        baseline,
        checking_move,
        tactical_risk,
        score_breakdown,
        containment_score,
        explanation,
    })
}

pub fn rank_containment_moves(
    position: &Position,
    side_to_analyze: Color,
    window: AnalysisWindow,
    candidate_moves: &[CandidateMove],
    weights: ContainmentWeights,
) -> anyhow::Result<RankedContainmentResult> {
    let defender = opposite(side_to_analyze);
    let before = compute_escape_topology(position, defender, window)?;
    let mut candidates = Vec::new();
    for move_ in candidate_moves {
        candidates.push(analyze_containment_candidate(
            position,
            side_to_analyze,
            window,
            move_,
            weights,
        )?);
    }
    candidates.sort_by(|a, b| {
        b.containment_score
            .unwrap_or(i32::MIN)
            .cmp(&a.containment_score.unwrap_or(i32::MIN))
    });

    Ok(RankedContainmentResult {
        side_to_analyze,
        defender,
        window,
        before,
        candidates,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::load_fixture;

    #[test]
    fn ranks_containment_over_drift_and_invalid_royal_capture() {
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
        assert_eq!(
            result.candidates[0].move_.id.as_deref(),
            Some("close-north-gate")
        );
        assert!(result.candidates[0].deltas.king_reachable_safe > 0);
        assert!(!result.candidates.last().unwrap().semilegal);
        assert_eq!(result.candidates.last().unwrap().containment_score, None);
    }

    #[test]
    fn matches_corrected_example_cli_snapshot() {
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

        // The Rust engine intentionally supersedes the original TypeScript
        // snapshot here: an adjacent king destination must account for the
        // moving king vacating its current square on sliding rays.
        assert_eq!(result.before.safety.safe_square_count, 44);
        assert_eq!(result.before.components.len(), 5);
        assert_eq!(result.before.king_reachable_component_ids.len(), 1);
        assert_eq!(result.before.king_reachable_safe_count, 35);
        assert_eq!(result.before.king_escape_port_count, 3);
        assert_eq!(result.before.king_reachable_boundary_count, 9);

        let ranked = result
            .candidates
            .iter()
            .map(|candidate| {
                (
                    candidate.move_.id.as_deref().unwrap_or("(unnamed)"),
                    candidate.containment_score,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            ranked,
            vec![
                ("close-north-gate", Some(37)),
                ("quiet-away", Some(-12)),
                ("material-check", None),
            ]
        );
    }

    #[test]
    fn hanging_queen_scores_lower_than_safe_wall() {
        let fixture = load_fixture(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../src/fixtures/false-positive-hanging-queen.json"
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

        let scores: std::collections::HashMap<_, _> = result
            .candidates
            .iter()
            .map(|candidate| {
                (
                    candidate
                        .move_
                        .id
                        .as_deref()
                        .unwrap_or("(unnamed)")
                        .to_string(),
                    candidate.containment_score,
                )
            })
            .collect();

        let hanging = scores.get("hanging-adjacent-queen").copied().flatten();
        let safe = scores.get("supported-rank-wall").copied().flatten();
        assert!(
            hanging < safe,
            "hanging queen ({hanging:?}) should score below safe wall ({safe:?})"
        );

        let hanging_candidate = result
            .candidates
            .iter()
            .find(|candidate| candidate.move_.id.as_deref() == Some("hanging-adjacent-queen"))
            .unwrap();
        assert_eq!(
            hanging_candidate.tactical_risk.level,
            TacticalRiskLevel::High
        );
        assert!(hanging_candidate.tactical_risk.hanging_major_piece);
    }

    #[test]
    fn rook_sacrifice_scores_lower_than_safe_clamp() {
        let fixture = load_fixture(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../src/fixtures/rook-sac-cage.json"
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

        let scores: std::collections::HashMap<_, _> = result
            .candidates
            .iter()
            .map(|candidate| {
                (
                    candidate
                        .move_
                        .id
                        .as_deref()
                        .unwrap_or("(unnamed)")
                        .to_string(),
                    candidate.containment_score,
                )
            })
            .collect();

        let sac = scores.get("rook-sac-adjacent").copied().flatten();
        let safe = scores.get("safe-file-clamp").copied().flatten();
        assert!(
            sac < safe,
            "rook sacrifice ({sac:?}) should score below safe clamp ({safe:?})"
        );

        let sac_candidate = result
            .candidates
            .iter()
            .find(|candidate| candidate.move_.id.as_deref() == Some("rook-sac-adjacent"))
            .unwrap();
        assert_eq!(sac_candidate.tactical_risk.level, TacticalRiskLevel::High);
        assert!(sac_candidate.tactical_risk.hanging_major_piece);
    }
}
