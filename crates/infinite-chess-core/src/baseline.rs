use crate::coord::{AnalysisWindow, KING_DELTAS, add_coord};
use crate::escape_topology::compute_escape_topology;
use crate::king_safety::calculate_king_safety_map;
use crate::piece::{Color, piece_value};
use crate::position::{CandidateMove, Position};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BaselineMetrics {
    pub material_balance: i32,
    pub local_king_mobility: usize,
    pub naive_safe_square_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BaselineDeltas {
    pub material_delta: i32,
    pub local_king_mobility_delta: i32,
    pub naive_safe_square_delta: i32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BaselineScore {
    pub metrics: BaselineMetrics,
    pub score: i32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CandidateBaselineAnalysis {
    pub before: BaselineScore,
    pub after: BaselineScore,
    pub deltas: BaselineDeltas,
}

pub fn material_balance(position: &Position, side: Color) -> i32 {
    position.all_pieces().iter().fold(0, |sum, piece| {
        let value = piece_value(piece.piece_type);
        if piece.color == side {
            sum + value
        } else {
            sum - value
        }
    })
}

pub fn local_king_mobility(
    position: &Position,
    defender: Color,
    window: AnalysisWindow,
) -> anyhow::Result<usize> {
    let safety = calculate_king_safety_map(position, defender, window)?;
    let king = position.find_king(defender)?;
    Ok(KING_DELTAS
        .iter()
        .map(|delta| add_coord(king.coord, *delta))
        .filter(|square| {
            safety
                .safe_squares
                .contains_key(&crate::coord::coord_key(*square))
        })
        .count())
}

pub fn baseline_metrics(
    position: &Position,
    side_to_analyze: Color,
    defender: Color,
    window: AnalysisWindow,
) -> anyhow::Result<BaselineMetrics> {
    let topology = compute_escape_topology(position, defender, window)?;
    Ok(BaselineMetrics {
        material_balance: material_balance(position, side_to_analyze),
        local_king_mobility: local_king_mobility(position, defender, window)?,
        naive_safe_square_count: topology.safety.safe_square_count,
    })
}

pub fn baseline_score(metrics: BaselineMetrics) -> BaselineScore {
    BaselineScore {
        score: metrics.material_balance
            - (metrics.local_king_mobility as i32 * 20)
            - metrics.naive_safe_square_count as i32,
        metrics,
    }
}

pub fn analyze_candidate_baseline(
    position: &Position,
    side_to_analyze: Color,
    defender: Color,
    window: AnalysisWindow,
    move_: &CandidateMove,
) -> anyhow::Result<CandidateBaselineAnalysis> {
    let before = baseline_score(baseline_metrics(
        position,
        side_to_analyze,
        defender,
        window,
    )?);
    let applied = position.apply_candidate_move(move_, side_to_analyze);
    let after_position = if applied.semilegal {
        &applied.position
    } else {
        position
    };
    let after = baseline_score(baseline_metrics(
        after_position,
        side_to_analyze,
        defender,
        window,
    )?);
    let deltas = BaselineDeltas {
        material_delta: after.metrics.material_balance - before.metrics.material_balance,
        local_king_mobility_delta: before.metrics.local_king_mobility as i32
            - after.metrics.local_king_mobility as i32,
        naive_safe_square_delta: before.metrics.naive_safe_square_count as i32
            - after.metrics.naive_safe_square_count as i32,
    };
    Ok(CandidateBaselineAnalysis {
        before,
        after,
        deltas,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::load_fixture;
    use crate::piece::opposite;

    #[test]
    fn computes_baseline_scores() {
        let fixture = load_fixture(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../src/fixtures/example-containment.json"
        ))
        .unwrap();
        let defender = opposite(fixture.side_to_analyze);
        let baseline = analyze_candidate_baseline(
            &fixture.position,
            fixture.side_to_analyze,
            defender,
            fixture.analysis_window,
            &fixture.candidate_moves[0],
        )
        .unwrap();
        assert!(baseline.before.metrics.material_balance > 0);
        assert!(baseline.deltas.naive_safe_square_delta > 0);
    }
}
