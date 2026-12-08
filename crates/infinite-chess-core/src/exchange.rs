//! Approximate static exchange evaluation (SEE) for a single square.
//!
//! This is **not** a full static-exchange proof. It ignores x-ray discovery,
//! discovered checks, and promotion. It tries every available attacker, assumes
//! the opponent replies optimally with their own captures, and allows the side
//! to move to stand pat (do nothing). The result is the best net material gain
//! for the side to move, in centipawns.

use crate::coord::Coord;
use crate::piece::{Color, PieceType, opposite, piece_value};
use crate::position::Position;
use crate::rays::{AttackOptions, attacks_square};

/// Best static-exchange outcome for `side_to_move` on `target`.
///
/// Returns a positive number when a capture sequence is profitable, zero when
/// no profitable capture exists, and never a negative value because the side to
/// move can always decline to capture.
pub fn static_exchange_evaluation(position: &Position, target: Coord, side_to_move: Color) -> i32 {
    let attackers = attackers_of_type(position, target, side_to_move);
    if attackers.is_empty() {
        return 0;
    }

    let mut best = 0i32;
    for attacker in attackers {
        let Some(captured) = position.get(target) else {
            continue;
        };
        let captured_value = piece_value(captured.piece_type);

        let mut next = position.clone();
        let Some(moving_piece) = next.remove(attacker.coord) else {
            continue;
        };
        next.remove(target);
        next.set(target, moving_piece);

        let reply = static_exchange_evaluation(&next, target, opposite(side_to_move));
        let value = captured_value - reply;
        if value > best {
            best = value;
        }
    }

    best
}

fn attackers_of_type(position: &Position, target: Coord, color: Color) -> Vec<PlacedAttacker> {
    position
        .pieces_by_color(color)
        .into_iter()
        .filter(|piece| piece.piece_type != PieceType::King)
        .filter(|piece| piece.coord != target)
        .filter(|piece| attacks_square(position, piece, target, AttackOptions::default()))
        .map(|piece| PlacedAttacker { coord: piece.coord })
        .collect()
}

struct PlacedAttacker {
    coord: Coord,
}

/// Approximate exchange-derived material pressure for `side`.
///
/// Sums the best SEE gains on opponent pieces and subtracts the worst SEE
/// losses for own pieces. This is a coarse positional estimate, not a tactical
/// proof, because it double-counts resources and ignores move order.
pub fn approximate_position_exchange(position: &Position, side: Color) -> i32 {
    let opponent = opposite(side);
    let mut score = 0i32;

    for piece in position.pieces_by_color(opponent) {
        let see = static_exchange_evaluation(position, piece.coord, side);
        if see > 0 {
            score += see;
        }
    }

    for piece in position.pieces_by_color(side) {
        let see = static_exchange_evaluation(position, piece.coord, opponent);
        if see > 0 {
            score -= see;
        }
    }

    score
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::coord;
    use crate::piece::{Color, Piece, PieceType};
    use crate::position::Position;

    fn kings_apart() -> Vec<(Coord, Piece)> {
        vec![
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
        ]
    }

    #[test]
    fn queen_captures_undefended_pawn_is_winning() {
        let mut pieces = kings_apart();
        pieces.push((
            coord(1, 1),
            Piece {
                piece_type: PieceType::Queen,
                color: Color::White,
            },
        ));
        pieces.push((
            coord(2, 2),
            Piece {
                piece_type: PieceType::Pawn,
                color: Color::Black,
            },
        ));
        let position = Position::new(pieces);
        let value = static_exchange_evaluation(&position, coord(2, 2), Color::White);
        assert_eq!(value, piece_value(PieceType::Pawn));
    }

    #[test]
    fn queen_captures_defended_pawn_is_zero_see() {
        let mut pieces = kings_apart();
        pieces.push((
            coord(1, 1),
            Piece {
                piece_type: PieceType::Queen,
                color: Color::White,
            },
        ));
        pieces.push((
            coord(2, 2),
            Piece {
                piece_type: PieceType::Pawn,
                color: Color::Black,
            },
        ));
        pieces.push((
            coord(3, 3),
            Piece {
                piece_type: PieceType::Pawn,
                color: Color::Black,
            },
        ));
        let position = Position::new(pieces);
        let value = static_exchange_evaluation(&position, coord(2, 2), Color::White);
        assert_eq!(value, 0, "value={value}");
    }

    #[test]
    fn empty_square_has_zero_see() {
        let position = Position::new(kings_apart());
        let value = static_exchange_evaluation(&position, coord(5, 5), Color::White);
        assert_eq!(value, 0);
    }

    #[test]
    fn position_exchange_favors_side_attacking_hanging_piece() {
        let mut pieces = kings_apart();
        // Rook on the same file as the pawn attacks it; black king is too far to attack the rook.
        pieces.push((
            coord(2, 1),
            Piece {
                piece_type: PieceType::Rook,
                color: Color::White,
            },
        ));
        pieces.push((
            coord(2, 2),
            Piece {
                piece_type: PieceType::Pawn,
                color: Color::Black,
            },
        ));
        let position = Position::new(pieces);
        let white_score = approximate_position_exchange(&position, Color::White);
        let black_score = approximate_position_exchange(&position, Color::Black);
        assert!(
            white_score > black_score,
            "white={white_score}, black={black_score}"
        );
        assert_eq!(white_score, piece_value(PieceType::Pawn));
    }
}
