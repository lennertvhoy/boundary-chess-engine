use crate::coord::{
    AnalysisWindow, Coord, KING_DELTAS, add_coord, coord_in_window, coord_key, coords_in_window,
    is_boundary_square,
};
use crate::piece::{Color, opposite};
use crate::position::Position;
use crate::rays::{AttackOptions, is_square_attacked_by};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SafeSquareKind {
    Empty,
    CurrentKing,
    Capture,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SafeSquare {
    pub coord: Coord,
    pub key: String,
    pub kind: SafeSquareKind,
    pub boundary: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct KingSafetyMap {
    pub defender: Color,
    pub attacker: Color,
    pub king: Coord,
    pub window: AnalysisWindow,
    pub safe_squares: BTreeMap<String, SafeSquare>,
    pub safe_square_count: usize,
    pub immediate_escape_squares: Vec<SafeSquare>,
    pub current_square_safe: bool,
}

pub fn is_king_destination_safe(
    position: &Position,
    defender: Color,
    square: Coord,
    window: AnalysisWindow,
) -> anyhow::Result<Option<SafeSquare>> {
    if !coord_in_window(square, window) {
        return Ok(None);
    }

    let attacker = opposite(defender);
    let defender_king = position.find_king(defender)?;
    let attacker_king = position.find_king(attacker)?;
    let occupant = position.get(square);

    if occupant.is_some_and(|piece| piece.color == defender) && square != defender_king.coord {
        return Ok(None);
    }
    if square == attacker_king.coord {
        return Ok(None);
    }
    // The topology map also contains non-adjacent static cells. Only an
    // adjacent square is an actual king destination, so only that case must
    // simulate vacating the current square before checking sliding attacks.
    let king_move = KING_DELTAS
        .iter()
        .any(|delta| add_coord(defender_king.coord, *delta) == square);
    let mut without_defender_king = position.clone();
    if king_move {
        without_defender_king.remove(defender_king.coord);
    }
    let attack_position = if king_move {
        &without_defender_king
    } else {
        position
    };
    if is_square_attacked_by(attack_position, square, attacker, AttackOptions::default()) {
        return Ok(None);
    }
    if KING_DELTAS
        .iter()
        .any(|delta| add_coord(attacker_king.coord, *delta) == square)
    {
        return Ok(None);
    }

    let kind = if square == defender_king.coord {
        SafeSquareKind::CurrentKing
    } else if occupant.is_some_and(|piece| piece.color == attacker) {
        let protected_by_other_attacker = is_square_attacked_by(
            attack_position,
            square,
            attacker,
            AttackOptions {
                ignore_coord: Some(square),
            },
        );
        if protected_by_other_attacker {
            return Ok(None);
        }
        SafeSquareKind::Capture
    } else {
        SafeSquareKind::Empty
    };

    Ok(Some(SafeSquare {
        coord: square,
        key: coord_key(square),
        kind,
        boundary: is_boundary_square(square, window),
    }))
}

pub fn calculate_king_safety_map(
    position: &Position,
    defender: Color,
    window: AnalysisWindow,
) -> anyhow::Result<KingSafetyMap> {
    let king = position.find_king(defender)?;
    let mut safe_squares = BTreeMap::new();
    for square in coords_in_window(window) {
        if let Some(safe) = is_king_destination_safe(position, defender, square, window)? {
            safe_squares.insert(safe.key.clone(), safe);
        }
    }

    let immediate_escape_squares = KING_DELTAS
        .iter()
        .filter_map(|delta| {
            safe_squares
                .get(&coord_key(add_coord(king.coord, *delta)))
                .cloned()
        })
        .collect::<Vec<_>>();
    let current_square_safe = safe_squares.contains_key(&coord_key(king.coord));
    Ok(KingSafetyMap {
        defender,
        attacker: opposite(defender),
        king: king.coord,
        window,
        safe_square_count: safe_squares.len(),
        safe_squares,
        immediate_escape_squares,
        current_square_safe,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::{coord, window_around};
    use crate::piece::{Piece, PieceType};

    #[test]
    fn excludes_friendly_and_attacked_squares() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(6, 6),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(0, 2),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
            (
                coord(1, 0),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
        ]);
        let safety = calculate_king_safety_map(
            &position,
            Color::Black,
            window_around(coord(0, 0), 2).unwrap(),
        )
        .unwrap();

        assert!(!safety.safe_squares.contains_key(&coord_key(coord(0, 1))));
        assert!(!safety.safe_squares.contains_key(&coord_key(coord(1, 0))));
        assert!(safety.safe_squares.contains_key(&coord_key(coord(-1, -1))));
        assert!(!safety.immediate_escape_squares.is_empty());
    }

    #[test]
    fn moving_king_does_not_hide_a_slider_attack_behind_its_current_square() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(6, 6),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(-3, 0),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();

        assert!(
            is_king_destination_safe(&position, Color::Black, coord(1, 0), window)
                .unwrap()
                .is_none()
        );
    }
}
