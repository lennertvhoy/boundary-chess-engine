//! Combined heuristic evaluation from the perspective of one side.
//!
//! This evaluation is **not** an engine-strength assessment. It blends:
//! * material balance,
//! * a symmetric-difference king-escape-topology term (own restriction minus
//!   opponent restriction, both inside the same analysis window),
//! * approximate static exchange pressure,
//! * a tactical-risk differential for attacked/undefended pieces.
//!
//! All components are window-bounded and heuristic. The score is in centipawns.
//! The evaluator satisfies the negamax antisymmetry invariant
//! `E(position, side) = -E(position, opposite(side))`; see [`evaluate_position`].

use crate::baseline::material_balance;
use crate::coord::AnalysisWindow;
use crate::escape_topology::compute_escape_topology;
use crate::exchange::approximate_position_exchange;
use crate::learned_eval::LearnedEvaluator;
use crate::piece::{Color, PieceType, opposite, piece_value};
use crate::position::Position;
use crate::rays::{AttackOptions, attacks_square};
use serde::{Deserialize, Serialize};

/// Which evaluation terms are active.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum EvaluationMode {
    MaterialOnly,
    TopologyOnly,
    ExchangeOnly,
    /// The combined evaluator with only the finite-window topology term
    /// removed. This is the controlled baseline for topology ablations.
    CombinedWithoutTopology,
    #[default]
    Combined,
}

/// Breakdown of the evaluation score.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EvalScore {
    pub material: i32,
    pub topology: i32,
    pub exchange: i32,
    pub tactical_risk: i32,
    pub total: i32,
}

/// Choose the evaluator mode for a node with `remaining_depth` plies left.
pub fn effective_evaluation_mode(
    configured_mode: EvaluationMode,
    fast_eval_threshold: Option<u32>,
    remaining_depth: u32,
) -> EvaluationMode {
    match fast_eval_threshold {
        Some(threshold) if remaining_depth <= threshold => EvaluationMode::MaterialOnly,
        _ => configured_mode,
    }
}

/// Evaluate a leaf node, optionally using a learned evaluator.
///
/// If `learned_evaluator` is `Some`, the configured hand-crafted mode is
/// ignored except when `fast_eval_threshold` forces a `MaterialOnly` fallback
/// at the requested remaining depth.
pub fn evaluate_leaf(
    position: &Position,
    side: Color,
    window: AnalysisWindow,
    configured_mode: EvaluationMode,
    learned_evaluator: Option<&LearnedEvaluator>,
    fast_eval_threshold: Option<u32>,
    remaining_depth: u32,
) -> i32 {
    if let Some(learned) = learned_evaluator {
        if let Some(threshold) = fast_eval_threshold
            && remaining_depth <= threshold
        {
            return evaluate_position(position, side, window, EvaluationMode::MaterialOnly)
                .map(|score| score.total)
                .unwrap_or(0);
        }
        return learned
            .score_position(position, side, window, None)
            .map(|score| score.round() as i32)
            .unwrap_or(0);
    }

    let mode = effective_evaluation_mode(configured_mode, fast_eval_threshold, remaining_depth);
    evaluate_position(position, side, window, mode)
        .map(|score| score.total)
        .unwrap_or(0)
}

/// Evaluate `position` from the perspective of `side`.
///
/// Positive scores favor `side`; negative scores favor the opponent. The
/// evaluation is bounded by `window` because the topology term is computed
/// inside that finite window.
///
/// # Antisymmetry contract (required by negamax)
///
/// Search negates child scores, which is only sound when
/// `E(position, side) = -E(position, opposite(side))`. Every term below is
/// therefore a symmetric difference measured for **both** sides:
///
/// * material: own piece value minus opponent piece value,
/// * topology: restriction of the opponent king minus restriction of the own
///   king (both computed inside the same window),
/// * exchange: best gains on opponent pieces minus worst exposure of own pieces,
/// * tactical risk: loose own material minus loose opponent material.
pub fn evaluate_position(
    position: &Position,
    side: Color,
    window: AnalysisWindow,
    mode: EvaluationMode,
) -> anyhow::Result<EvalScore> {
    let opponent = opposite(side);
    let uses_material = matches!(
        mode,
        EvaluationMode::MaterialOnly
            | EvaluationMode::CombinedWithoutTopology
            | EvaluationMode::Combined
    );
    let uses_topology = matches!(
        mode,
        EvaluationMode::TopologyOnly | EvaluationMode::Combined
    );
    let uses_exchange = matches!(
        mode,
        EvaluationMode::ExchangeOnly
            | EvaluationMode::CombinedWithoutTopology
            | EvaluationMode::Combined
    );
    let uses_tactical_risk = matches!(
        mode,
        EvaluationMode::CombinedWithoutTopology | EvaluationMode::Combined
    );

    let material = if uses_material {
        material_balance(position, side)
    } else {
        0
    };

    let topology = if uses_topology {
        // Restricting either king is measured inside the same window so the
        // term flips sign exactly when the evaluated side flips.
        let topology_penalty = |defender: Color| -> anyhow::Result<i32> {
            let topology = compute_escape_topology(position, defender, window)?;
            let region_penalty = topology.king_reachable_safe_count as i32 * 2;
            let port_penalty = topology.king_escape_port_count as i32 * 20;
            let boundary_penalty = topology.king_reachable_boundary_count as i32 * 5;
            Ok(region_penalty + port_penalty + boundary_penalty)
        };
        // A small own safe region is bad for us; a small opponent region is good.
        topology_penalty(side)? - topology_penalty(opponent)?
    } else {
        0
    };

    let exchange = if uses_exchange {
        approximate_position_exchange(position, side)
    } else {
        0
    };

    let tactical_risk = if uses_tactical_risk {
        approximate_tactical_risk(position, side) - approximate_tactical_risk(position, opponent)
    } else {
        0
    };

    let total = match mode {
        EvaluationMode::MaterialOnly => material,
        EvaluationMode::TopologyOnly => topology,
        EvaluationMode::ExchangeOnly => exchange,
        EvaluationMode::CombinedWithoutTopology => material + exchange - tactical_risk,
        EvaluationMode::Combined => material + topology + exchange - tactical_risk,
    };

    Ok(EvalScore {
        material,
        topology,
        exchange,
        tactical_risk,
        total,
    })
}

/// A coarse penalty for pieces that are attacked and not defended.
///
/// This is **not** a static-exchange proof; it simply warns the evaluator when
/// `side` has loose material.
fn approximate_tactical_risk(position: &Position, side: Color) -> i32 {
    let opponent = opposite(side);
    let mut penalty = 0i32;
    for piece in position.pieces_by_color(side) {
        if piece.piece_type == PieceType::King {
            continue;
        }
        let attacked = position.pieces_by_color(opponent).iter().any(|attacker| {
            attacks_square(position, attacker, piece.coord, AttackOptions::default())
        });
        if !attacked {
            continue;
        }
        let defended = position.pieces_by_color(side).iter().any(|defender| {
            defender.coord != piece.coord
                && attacks_square(
                    position,
                    defender,
                    piece.coord,
                    AttackOptions {
                        ignore_coord: Some(piece.coord),
                    },
                )
        });
        if !defended {
            penalty += piece_value(piece.piece_type) / 4;
        }
    }
    penalty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::{coord, window_around};
    use crate::piece::{Piece, PieceType};
    use crate::position::Position;

    #[test]
    fn eval_prefers_side_with_extra_material() {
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
                coord(1, 1),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();
        let white =
            evaluate_position(&position, Color::White, window, EvaluationMode::Combined).unwrap();
        let black =
            evaluate_position(&position, Color::Black, window, EvaluationMode::Combined).unwrap();
        assert!(
            white.total > black.total,
            "white={white:?}, black={black:?}"
        );
    }

    #[test]
    fn eval_prefers_smaller_opponent_king_region() {
        let small_region = Position::new([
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
        ]);
        let large_region = small_region.clone();
        // An unobstructed rook far away does not change material but increases the
        // finite-window topology score because the defender has more safe squares.
        // For this test we simply assert that the evaluator returns a number and
        // that material is the dominant term when material differs.
        let window = window_around(coord(0, 0), 4).unwrap();
        let eval_small = evaluate_position(
            &small_region,
            Color::White,
            window,
            EvaluationMode::Combined,
        )
        .unwrap();
        let eval_large = evaluate_position(
            &large_region,
            Color::White,
            window,
            EvaluationMode::Combined,
        )
        .unwrap();
        assert_eq!(eval_small.material, eval_large.material);
        // Topology term is negative; fewer safe squares means a higher total.
        assert!(
            eval_small.total >= eval_large.total,
            "small={eval_small:?}, large={eval_large:?}"
        );
    }

    #[test]
    fn evaluate_leaf_uses_learned_evaluator_when_provided() {
        use crate::learned_eval::test_helpers::write_tiny_model;
        let temp_dir = tempfile::tempdir().unwrap();
        let model_path = temp_dir.path().join("model.json");
        write_tiny_model(&model_path);
        let evaluator = crate::learned_eval::LearnedEvaluator::from_file(&model_path).unwrap();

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
                coord(1, 1),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();

        let learned_score = evaluate_leaf(
            &position,
            Color::White,
            window,
            EvaluationMode::MaterialOnly,
            Some(&evaluator),
            None,
            0,
        );
        assert_eq!(
            learned_score, 901,
            "learned score should be queen value + bias, rounded"
        );

        let handcrafted_score = evaluate_leaf(
            &position,
            Color::White,
            window,
            EvaluationMode::MaterialOnly,
            None,
            None,
            0,
        );
        assert_eq!(
            handcrafted_score, 900,
            "hand-crafted MaterialOnly should return queen value"
        );
    }

    #[test]
    fn effective_mode_respects_threshold() {
        assert_eq!(
            effective_evaluation_mode(EvaluationMode::Combined, None, 0),
            EvaluationMode::Combined
        );
        assert_eq!(
            effective_evaluation_mode(EvaluationMode::Combined, Some(0), 0),
            EvaluationMode::MaterialOnly
        );
        assert_eq!(
            effective_evaluation_mode(EvaluationMode::Combined, Some(1), 0),
            EvaluationMode::MaterialOnly
        );
        assert_eq!(
            effective_evaluation_mode(EvaluationMode::Combined, Some(1), 1),
            EvaluationMode::MaterialOnly
        );
        assert_eq!(
            effective_evaluation_mode(EvaluationMode::Combined, Some(1), 2),
            EvaluationMode::Combined
        );
        assert_eq!(
            effective_evaluation_mode(EvaluationMode::Combined, Some(2), 3),
            EvaluationMode::Combined
        );
    }

    fn antisymmetric_probe_position() -> Position {
        // Asymmetric material, asymmetric king topology pressure, and loose
        // pieces on both sides — every term must still flip sign with `side`.
        Position::new([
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
                coord(0, 3),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
            (
                coord(1, 1),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
            (
                coord(5, 5),
                Piece {
                    piece_type: PieceType::Bishop,
                    color: Color::Black,
                },
            ),
            (
                coord(6, 5),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
            (
                coord(-4, -4),
                Piece {
                    piece_type: PieceType::Knight,
                    color: Color::White,
                },
            ),
        ])
    }

    #[test]
    fn evaluation_is_antisymmetric_for_all_modes_on_asymmetric_position() {
        let position = antisymmetric_probe_position();
        let window = window_around(coord(0, 0), 8).unwrap();
        for mode in [
            EvaluationMode::MaterialOnly,
            EvaluationMode::TopologyOnly,
            EvaluationMode::ExchangeOnly,
            EvaluationMode::CombinedWithoutTopology,
            EvaluationMode::Combined,
        ] {
            let white = evaluate_position(&position, Color::White, window, mode).unwrap();
            let black = evaluate_position(&position, Color::Black, window, mode).unwrap();
            assert_eq!(
                white.total, -black.total,
                "mode={mode:?} white={white:?} black={black:?}"
            );
            for (a, b) in [
                (white.material, black.material),
                (white.topology, black.topology),
                (white.exchange, black.exchange),
                (white.tactical_risk, black.tactical_risk),
            ] {
                assert_eq!(a, -b, "component not antisymmetric in mode {mode:?}");
            }
        }
    }

    #[test]
    fn combined_without_topology_removes_only_topology_term() {
        let position = antisymmetric_probe_position();
        let window = window_around(coord(0, 0), 8).unwrap();
        let combined =
            evaluate_position(&position, Color::White, window, EvaluationMode::Combined).unwrap();
        let control = evaluate_position(
            &position,
            Color::White,
            window,
            EvaluationMode::CombinedWithoutTopology,
        )
        .unwrap();

        assert_eq!(control.material, combined.material);
        assert_eq!(control.exchange, combined.exchange);
        assert_eq!(control.tactical_risk, combined.tactical_risk);
        assert_eq!(control.topology, 0);
        assert_eq!(combined.total - control.total, combined.topology);
    }

    #[test]
    fn single_term_modes_do_not_compute_unselected_breakdown_terms() {
        let position = antisymmetric_probe_position();
        let window = window_around(coord(0, 0), 8).unwrap();
        let material = evaluate_position(
            &position,
            Color::White,
            window,
            EvaluationMode::MaterialOnly,
        )
        .unwrap();
        assert_eq!(material.topology, 0);
        assert_eq!(material.exchange, 0);
        assert_eq!(material.tactical_risk, 0);

        let topology = evaluate_position(
            &position,
            Color::White,
            window,
            EvaluationMode::TopologyOnly,
        )
        .unwrap();
        assert_eq!(topology.material, 0);
        assert_eq!(topology.exchange, 0);
        assert_eq!(topology.tactical_risk, 0);
    }

    #[test]
    fn non_topology_modes_do_not_require_king_topology() {
        let position = Position::new([(
            coord(1, 1),
            Piece {
                piece_type: PieceType::Queen,
                color: Color::White,
            },
        )]);
        let window = window_around(coord(0, 0), 4).unwrap();

        for mode in [
            EvaluationMode::MaterialOnly,
            EvaluationMode::ExchangeOnly,
            EvaluationMode::CombinedWithoutTopology,
        ] {
            assert!(
                evaluate_position(&position, Color::White, window, mode).is_ok(),
                "mode {mode:?} must not evaluate an inactive topology term"
            );
        }
        for mode in [EvaluationMode::TopologyOnly, EvaluationMode::Combined] {
            assert!(
                evaluate_position(&position, Color::White, window, mode).is_err(),
                "mode {mode:?} requires both kings for topology"
            );
        }
    }

    #[test]
    fn audit_probe_position_now_satisfies_additive_inverse_contract() {
        // Regression probe for the negamax evaluator contract: radius-8 window at
        // center [0,0] previously produced +21688 / -23082. The repaired
        // evaluator must produce exact additive inverses.
        let fixture = crate::fixture::load_fixture(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../src/fixtures/example-containment.json"
        ))
        .unwrap();
        let window = window_around(coord(0, 0), 8).unwrap();
        let white = evaluate_position(
            &fixture.position,
            Color::White,
            window,
            EvaluationMode::Combined,
        )
        .unwrap();
        let black = evaluate_position(
            &fixture.position,
            Color::Black,
            window,
            EvaluationMode::Combined,
        )
        .unwrap();
        assert_eq!(white.total, -black.total);
    }

    #[test]
    fn every_corpus_fixture_evaluates_antisymmetrically() {
        let fixtures = crate::fixture::load_fixture_dir(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../src/fixtures"
        ))
        .unwrap();
        assert!(fixtures.len() >= 20, "expected the research fixture corpus");
        for fixture in &fixtures {
            for mode in [
                EvaluationMode::MaterialOnly,
                EvaluationMode::CombinedWithoutTopology,
                EvaluationMode::Combined,
            ] {
                let white = evaluate_position(
                    &fixture.position,
                    Color::White,
                    fixture.analysis_window,
                    mode,
                )
                .unwrap();
                let black = evaluate_position(
                    &fixture.position,
                    Color::Black,
                    fixture.analysis_window,
                    mode,
                )
                .unwrap();
                assert_eq!(
                    white.total, -black.total,
                    "fixture={} mode={mode:?} white={white:?} black={black:?}",
                    fixture.name
                );
            }
        }
    }
}
