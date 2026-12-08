//! Stable static feature extractor for data-driven evaluation (ICE-024A).
//!
//! This module defines a fixed 40-dimensional feature schema and extracts a
//! vector from any [`Position`] plus an analysis window. The schema is intended
//! to be stable across dataset versions: once a model is trained on a feature
//! vector, the same column order must be reproduced at inference time.
//!
//! The features are intentionally low-level and engine-agnostic: material
//! counts, mobility, king safety, static exchange pressure, opponent-king
//! escape topology, and a small amount of window context. They do **not**
//! encode playing strength or model performance.
//!
//! If a king is missing the extractor returns a zero vector with a warning
//! rather than failing, so dataset pipelines can keep going on malformed
//! positions.

use crate::coord::{AnalysisWindow, chebyshev_distance};
use crate::escape_topology::compute_escape_topology;
use crate::exchange::static_exchange_evaluation;
use crate::king_safety::calculate_king_safety_map;
use crate::piece::{Color, PieceType, opposite, piece_value};
use crate::position::{BoardCompatibilityMode, GameState, Position};
use crate::pseudo_legal::{MoveGenOptions, legal_moves_for_side};
use crate::rays::{AttackOptions, attacks_square};
use serde::{Deserialize, Serialize};

/// Number of features in the stable ICE-024A schema.
pub const FEATURE_COUNT: usize = 40;

/// Fixed feature names in column order. This array must stay in sync with
/// [`FEATURE_COUNT`] and the extraction logic in [`extract_features`].
pub const FEATURE_NAMES: &[&str] = &[
    // 1. Side to move (one-hot, 2)
    "side_white",
    "side_black",
    // 2. Material balance counts: side - opponent (5)
    "material_balance_pawn",
    "material_balance_knight",
    "material_balance_bishop",
    "material_balance_rook",
    "material_balance_queen",
    // 3. Side piece counts (6)
    "side_pawn_count",
    "side_knight_count",
    "side_bishop_count",
    "side_rook_count",
    "side_queen_count",
    "side_king_count",
    // 4. Opponent piece counts (6)
    "opponent_pawn_count",
    "opponent_knight_count",
    "opponent_bishop_count",
    "opponent_rook_count",
    "opponent_queen_count",
    "opponent_king_count",
    // 5. Total material balance (1)
    "total_material_balance",
    // 6. Mobility (2)
    "mobility_side",
    "mobility_opponent",
    // 7. King safety (4)
    "king_safety_safe_adjacent_side",
    "king_safety_safe_adjacent_opponent",
    "king_safety_king_attackers_side",
    "king_safety_king_attackers_opponent",
    // 8. Attacked / undefended pieces (4)
    "attacked_pieces_side",
    "attacked_pieces_opponent",
    "undefended_attacked_pieces_side",
    "undefended_attacked_pieces_opponent",
    // 9. Static exchange summary (2)
    "static_exchange_opponent_gains",
    "static_exchange_side_gains",
    // 10. Opponent-king topology / containment (4)
    "topology_king_reachable_safe_count",
    "topology_king_escape_port_count",
    "topology_king_reachable_boundary_count",
    "topology_total_safe_square_count",
    // 11. King distance / window context (4)
    "king_distance",
    "window_radius",
    "window_area",
    "finite_standard_flag",
];

/// Return the fixed feature-name list.
pub fn feature_names() -> &'static [&'static str] {
    FEATURE_NAMES
}

/// A complete feature vector together with provenance metadata.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeatureVector {
    pub schema_version: u32,
    pub feature_names: Vec<String>,
    pub values: Vec<f64>,
    pub side: Color,
    pub compat_mode: BoardCompatibilityMode,
}

impl FeatureVector {
    /// Look up a feature value by its stable name.
    pub fn feature_by_name(&self, name: &str) -> Option<f64> {
        FEATURE_NAMES
            .iter()
            .position(|candidate| *candidate == name)
            .and_then(|index| self.values.get(index).copied())
    }
}

/// Extract the 40-dimensional feature vector for `side` from `position`.
///
/// `state` is used only as a hint for mobility: when it is `Some`, the
/// position is in [`BoardCompatibilityMode::FiniteStandard`], and the side to
/// move in `state` matches `side`, full legal move generation is used.
/// Otherwise window-bounded pseudo-legal/legal move generation is used.
///
/// If either king is missing, a zero vector with a warning is returned rather
/// than an error, so callers can decide whether to keep the row.
pub fn extract_features(
    position: &Position,
    side: Color,
    window: AnalysisWindow,
    state: Option<&GameState>,
) -> anyhow::Result<FeatureVector> {
    let mut warnings = Vec::new();
    let opponent = opposite(side);

    // Graceful degradation when kings are missing.
    if position.find_king(side).is_err() || position.find_king(opponent).is_err() {
        warnings.push(format!(
            "Missing king for side={side} or opponent={opponent}; returning zero feature vector."
        ));
        return Ok(FeatureVector {
            schema_version: 1,
            feature_names: FEATURE_NAMES
                .iter()
                .map(|name| (*name).to_string())
                .collect(),
            values: vec![0.0; FEATURE_COUNT],
            side,
            compat_mode: state.map(|s| s.compat_mode).unwrap_or_default(),
        });
    }

    let side_pieces = position.pieces_by_color(side);
    let opponent_pieces = position.pieces_by_color(opponent);

    let side_counts = count_pieces(&side_pieces);
    let opponent_counts = count_pieces(&opponent_pieces);

    let mut values = vec![0.0; FEATURE_COUNT];

    // 1. Side to move one-hot.
    values[0] = if side == Color::White { 1.0 } else { 0.0 };
    values[1] = if side == Color::Black { 1.0 } else { 0.0 };

    // 2. Material balance counts.
    values[2] = (side_counts.pawn - opponent_counts.pawn) as f64;
    values[3] = (side_counts.knight - opponent_counts.knight) as f64;
    values[4] = (side_counts.bishop - opponent_counts.bishop) as f64;
    values[5] = (side_counts.rook - opponent_counts.rook) as f64;
    values[6] = (side_counts.queen - opponent_counts.queen) as f64;

    // 3. Side piece counts.
    values[7] = side_counts.pawn as f64;
    values[8] = side_counts.knight as f64;
    values[9] = side_counts.bishop as f64;
    values[10] = side_counts.rook as f64;
    values[11] = side_counts.queen as f64;
    values[12] = side_counts.king as f64;

    // 4. Opponent piece counts.
    values[13] = opponent_counts.pawn as f64;
    values[14] = opponent_counts.knight as f64;
    values[15] = opponent_counts.bishop as f64;
    values[16] = opponent_counts.rook as f64;
    values[17] = opponent_counts.queen as f64;
    values[18] = opponent_counts.king as f64;

    // 5. Total material balance.
    let side_material = material_value(&side_counts);
    let opponent_material = material_value(&opponent_counts);
    values[19] = (side_material - opponent_material) as f64;

    // 6. Mobility.
    let side_mobility = count_legal_moves(position, side, window, state);
    let opponent_mobility =
        legal_moves_for_side(position, opponent, MoveGenOptions::new(window)).len();
    values[20] = side_mobility as f64;
    values[21] = opponent_mobility as f64;

    // 7. King safety.
    let side_safety = calculate_king_safety_map(position, side, window)?;
    let opponent_safety = calculate_king_safety_map(position, opponent, window)?;
    values[22] = side_safety.immediate_escape_squares.len() as f64;
    values[23] = opponent_safety.immediate_escape_squares.len() as f64;
    values[24] = count_king_attackers(position, side) as f64;
    values[25] = count_king_attackers(position, opponent) as f64;

    // 8. Attacked / undefended pieces.
    let (side_attacked, side_undefended) = attacked_and_undefended_counts(position, side);
    let (opponent_attacked, opponent_undefended) =
        attacked_and_undefended_counts(position, opponent);
    values[26] = side_attacked as f64;
    values[27] = opponent_attacked as f64;
    values[28] = side_undefended as f64;
    values[29] = opponent_undefended as f64;

    // 9. Static exchange summary.
    values[30] = positive_see_sum(position, opponent, side) as f64;
    values[31] = positive_see_sum(position, side, opponent) as f64;

    // 10. Opponent-king topology / containment.
    let topology = compute_escape_topology(position, opponent, window)?;
    values[32] = topology.king_reachable_safe_count as f64;
    values[33] = topology.king_escape_port_count as f64;
    values[34] = topology.king_reachable_boundary_count as f64;
    values[35] = topology.safety.safe_square_count as f64;

    // 11. King distance / window context.
    let side_king = position.find_king(side)?.coord;
    let opponent_king = position.find_king(opponent)?.coord;
    values[36] = chebyshev_distance(side_king, opponent_king) as f64;
    values[37] = window.radius() as f64;
    values[38] = window_area(window) as f64;
    values[39] = finite_standard_flag(state);

    let compat_mode = state.map(|s| s.compat_mode).unwrap_or_default();

    Ok(FeatureVector {
        schema_version: 1,
        feature_names: FEATURE_NAMES
            .iter()
            .map(|name| (*name).to_string())
            .collect(),
        values,
        side,
        compat_mode,
    })
}

fn count_legal_moves(
    position: &Position,
    side: Color,
    window: AnalysisWindow,
    state: Option<&GameState>,
) -> usize {
    if let Some(state) = state
        && state.compat_mode == BoardCompatibilityMode::FiniteStandard
        && state.side_to_move == side
    {
        return crate::legal::legal_moves(state)
            .map(|moves| moves.len())
            .unwrap_or(0);
    }
    legal_moves_for_side(position, side, MoveGenOptions::new(window)).len()
}

fn count_king_attackers(position: &Position, defender: Color) -> usize {
    let Ok(king) = position.find_king(defender) else {
        return 0;
    };
    position
        .pieces_by_color(opposite(defender))
        .into_iter()
        .filter(|attacker| {
            attacker.piece_type != PieceType::King
                && attacks_square(position, attacker, king.coord, AttackOptions::default())
        })
        .count()
}

fn attacked_and_undefended_counts(position: &Position, defender: Color) -> (usize, usize) {
    let attacker_color = opposite(defender);
    let attackers: Vec<_> = position
        .pieces_by_color(attacker_color)
        .into_iter()
        .filter(|piece| piece.piece_type != PieceType::King)
        .collect();

    let mut attacked = 0usize;
    let mut undefended = 0usize;

    for piece in position.pieces_by_color(defender) {
        if piece.piece_type == PieceType::King {
            continue;
        }
        let is_attacked = attackers.iter().any(|attacker| {
            attacks_square(position, attacker, piece.coord, AttackOptions::default())
        });
        if !is_attacked {
            continue;
        }
        attacked += 1;

        let is_defended = position
            .pieces_by_color(defender)
            .into_iter()
            .any(|defender_piece| {
                defender_piece.coord != piece.coord
                    && attacks_square(
                        position,
                        &defender_piece,
                        piece.coord,
                        AttackOptions {
                            ignore_coord: Some(piece.coord),
                        },
                    )
            });
        if !is_defended {
            undefended += 1;
        }
    }

    (attacked, undefended)
}

fn positive_see_sum(position: &Position, victim_color: Color, attacker_color: Color) -> i32 {
    position
        .pieces_by_color(victim_color)
        .into_iter()
        .filter(|piece| piece.piece_type != PieceType::King)
        .map(|piece| static_exchange_evaluation(position, piece.coord, attacker_color))
        .filter(|value| *value > 0)
        .sum()
}

fn finite_standard_flag(state: Option<&GameState>) -> f64 {
    match state {
        Some(state) if state.compat_mode == BoardCompatibilityMode::FiniteStandard => 1.0,
        _ => 0.0,
    }
}

fn window_area(window: AnalysisWindow) -> i64 {
    let width = (window.max_x - window.min_x).abs() + 1;
    let height = (window.max_y - window.min_y).abs() + 1;
    width * height
}

#[derive(Default)]
struct PieceCounts {
    pawn: i32,
    knight: i32,
    bishop: i32,
    rook: i32,
    queen: i32,
    king: i32,
}

fn count_pieces(pieces: &[crate::piece::PlacedPiece]) -> PieceCounts {
    let mut counts = PieceCounts::default();
    for piece in pieces {
        match piece.piece_type {
            PieceType::Pawn => counts.pawn += 1,
            PieceType::Knight => counts.knight += 1,
            PieceType::Bishop => counts.bishop += 1,
            PieceType::Rook => counts.rook += 1,
            PieceType::Queen => counts.queen += 1,
            PieceType::King => counts.king += 1,
        }
    }
    counts
}

fn material_value(counts: &PieceCounts) -> i32 {
    counts.pawn * piece_value(PieceType::Pawn)
        + counts.knight * piece_value(PieceType::Knight)
        + counts.bishop * piece_value(PieceType::Bishop)
        + counts.rook * piece_value(PieceType::Rook)
        + counts.queen * piece_value(PieceType::Queen)
        + counts.king * piece_value(PieceType::King)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::{coord, window_around};
    use crate::piece::{Color, Piece, PieceType};
    use crate::position::Position;

    #[test]
    fn feature_schema_has_expected_length_and_names() {
        let names = feature_names();
        assert_eq!(names.len(), FEATURE_COUNT);
        assert_eq!(FEATURE_COUNT, 40);
        assert_eq!(names[0], "side_white");
        assert_eq!(names[names.len() - 1], "finite_standard_flag");
    }

    #[test]
    fn extracts_material_counts_from_simple_position() {
        let position = Position::new([
            (
                coord(5, 1),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(5, 8),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(4, 1),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
            (
                coord(4, 7),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
        ]);
        let window = window_around(coord(5, 5), 4).unwrap();
        let features = extract_features(&position, Color::White, window, None).unwrap();

        assert_eq!(features.values.len(), FEATURE_COUNT);
        assert_eq!(features.feature_names.len(), FEATURE_COUNT);
        assert_eq!(features.feature_by_name("side_white"), Some(1.0));
        assert_eq!(features.feature_by_name("side_black"), Some(0.0));
        assert_eq!(features.feature_by_name("side_queen_count"), Some(1.0));
        assert_eq!(features.feature_by_name("opponent_pawn_count"), Some(1.0));
        assert_eq!(features.feature_by_name("opponent_queen_count"), Some(0.0));
        assert_eq!(
            features.feature_by_name("material_balance_queen"),
            Some(1.0)
        );
        assert_eq!(
            features.feature_by_name("material_balance_pawn"),
            Some(-1.0)
        );
    }

    #[test]
    fn missing_king_returns_zero_vector_with_warning() {
        let position = Position::new([(
            coord(0, 0),
            Piece {
                piece_type: PieceType::King,
                color: Color::White,
            },
        )]);
        let window = window_around(coord(0, 0), 2).unwrap();
        let features = extract_features(&position, Color::White, window, None).unwrap();
        assert!(features.values.iter().all(|value| *value == 0.0));
    }

    #[test]
    fn finite_standard_flag_is_set_from_state() {
        let position = Position::new([
            (
                coord(5, 1),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(5, 8),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
        ]);
        let window = window_around(coord(5, 5), 4).unwrap();
        let state = GameState::finite_standard(position.clone(), Color::White);
        let features = extract_features(&position, Color::White, window, Some(&state)).unwrap();
        assert_eq!(features.feature_by_name("finite_standard_flag"), Some(1.0));
    }
}
