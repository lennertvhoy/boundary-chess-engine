//! Full legal move generation for finite-standard-board positions.
//!
//! This module implements castling, en passant, and promotion for Classical 8×8 chess
//! (`BoardCompatibilityMode::FiniteStandard`). It does **not** impose an analysis window,
//! so perft counts match standard chess references.
//!
//! `BoardCompatibilityMode::InfiniteResearch` positions are not handled here; use the
//! existing window-bounded [`pseudo_legal`] module for research move generation.

use crate::coord::{Coord, KING_DELTAS, add_coord, coord};
use crate::piece::{Color, PieceType, opposite};
use crate::position::{BoardCompatibilityMode, CandidateMove, GameState};
use crate::pseudo_legal::is_check;
use crate::rays::{AttackOptions, KNIGHT_DELTAS, is_square_attacked_by, slider_directions};

/// Generate all legal moves for the side to move in `state`.
///
/// # Errors
///
/// Returns an error if the position is in `InfiniteResearch` mode, because special rules
/// (castling/en passant/promotion) are not globally defined on an unbounded board.
pub fn legal_moves(state: &GameState) -> anyhow::Result<Vec<CandidateMove>> {
    match state.compat_mode {
        BoardCompatibilityMode::FiniteStandard => Ok(legal_moves_finite_standard(state)),
        BoardCompatibilityMode::InfiniteResearch => anyhow::bail!(
            "Full legal move generation is only supported for FiniteStandard compatibility mode. \
             Use pseudo_legal::legal_moves_for_side for window-bounded research positions."
        ),
    }
}

fn legal_moves_finite_standard(state: &GameState) -> Vec<CandidateMove> {
    let side = state.side_to_move;
    let mut pseudo = Vec::new();
    for piece in state.position.pieces_by_color(side) {
        let generated = match piece.piece_type {
            PieceType::King => {
                let mut king_moves = king_moves_standard(state, piece.coord);
                king_moves.extend(castling_moves(state, piece.coord));
                king_moves
            }
            PieceType::Knight => knight_moves_standard(state, piece.coord),
            PieceType::Pawn => pawn_moves_standard(state, piece.coord),
            PieceType::Rook | PieceType::Bishop | PieceType::Queen => {
                slider_moves_standard(state, piece.coord, piece.piece_type)
            }
        };
        pseudo.extend(generated);
    }
    filter_legal_moves(state, pseudo)
}

fn filter_legal_moves(state: &GameState, pseudo: Vec<CandidateMove>) -> Vec<CandidateMove> {
    pseudo
        .into_iter()
        .filter(|move_| {
            state
                .apply_move(move_)
                .map(|next| !is_king_in_check(&next, state.side_to_move))
                .unwrap_or(false)
        })
        .collect()
}

fn is_king_in_check(state: &GameState, side: Color) -> bool {
    is_check(&state.position, side)
}

fn king_moves_standard(state: &GameState, from: Coord) -> Vec<CandidateMove> {
    let color = state.side_to_move;
    let mut moves = Vec::new();
    for delta in KING_DELTAS {
        let to = add_coord(from, delta);
        if !on_standard_board(to) {
            continue;
        }
        if state
            .position
            .get(to)
            .is_some_and(|piece| piece.color == color)
        {
            continue;
        }
        if is_square_attacked_by(
            &state.position,
            to,
            opposite(color),
            AttackOptions::default(),
        ) {
            continue;
        }
        moves.push(CandidateMove {
            id: None,
            from,
            to,
            promotion: None,
            note: None,
        });
    }
    moves
}

fn knight_moves_standard(state: &GameState, from: Coord) -> Vec<CandidateMove> {
    let color = state.side_to_move;
    let mut moves = Vec::new();
    for delta in KNIGHT_DELTAS {
        let to = add_coord(from, delta);
        if !on_standard_board(to) {
            continue;
        }
        if state
            .position
            .get(to)
            .is_some_and(|piece| piece.color == color)
        {
            continue;
        }
        moves.push(CandidateMove {
            id: None,
            from,
            to,
            promotion: None,
            note: None,
        });
    }
    moves
}

fn pawn_moves_standard(state: &GameState, from: Coord) -> Vec<CandidateMove> {
    let color = state.side_to_move;
    let forward = if color == Color::White { 1 } else { -1 };
    let start_rank = if color == Color::White { 2 } else { 7 };
    let final_rank = if color == Color::White { 8 } else { 1 };
    let mut moves = Vec::new();

    // One square forward.
    let one_forward = coord(from.x, from.y + forward);
    if on_standard_board(one_forward) && !state.position.has(one_forward) {
        push_pawn_destinations(&mut moves, from, one_forward, final_rank);
    }

    // Two squares forward from the start rank.
    if from.y == start_rank && !state.position.has(one_forward) && on_standard_board(one_forward) {
        let two_forward = coord(from.x, from.y + 2 * forward);
        if on_standard_board(two_forward) && !state.position.has(two_forward) {
            moves.push(CandidateMove {
                id: None,
                from,
                to: two_forward,
                promotion: None,
                note: None,
            });
        }
    }

    // Diagonal captures and en passant.
    for dx in [-1, 1] {
        let to = coord(from.x + dx, from.y + forward);
        if !on_standard_board(to) {
            continue;
        }
        if let Some(occupant) = state.position.get(to) {
            if occupant.color != color && occupant.piece_type != PieceType::King {
                push_pawn_destinations(&mut moves, from, to, final_rank);
            }
        } else if state.en_passant_target == Some(to) {
            moves.push(CandidateMove {
                id: None,
                from,
                to,
                promotion: None,
                note: Some("en-passant".to_string()),
            });
        }
    }

    moves
}

fn push_pawn_destinations(moves: &mut Vec<CandidateMove>, from: Coord, to: Coord, final_rank: i64) {
    if to.y == final_rank {
        for promotion in [
            PieceType::Queen,
            PieceType::Rook,
            PieceType::Bishop,
            PieceType::Knight,
        ] {
            moves.push(CandidateMove {
                id: None,
                from,
                to,
                promotion: Some(promotion),
                note: None,
            });
        }
    } else {
        moves.push(CandidateMove {
            id: None,
            from,
            to,
            promotion: None,
            note: None,
        });
    }
}

fn slider_moves_standard(
    state: &GameState,
    from: Coord,
    piece_type: PieceType,
) -> Vec<CandidateMove> {
    let color = state.side_to_move;
    let mut moves = Vec::new();
    for direction in slider_directions(piece_type) {
        let mut cursor = add_coord(from, direction);
        while on_standard_board(cursor) {
            if let Some(occupant) = state.position.get(cursor) {
                if occupant.color != color && occupant.piece_type != PieceType::King {
                    moves.push(CandidateMove {
                        id: None,
                        from,
                        to: cursor,
                        promotion: None,
                        note: None,
                    });
                }
                break;
            }
            moves.push(CandidateMove {
                id: None,
                from,
                to: cursor,
                promotion: None,
                note: None,
            });
            cursor = add_coord(cursor, direction);
        }
    }
    moves
}

fn castling_moves(state: &GameState, king_square: Coord) -> Vec<CandidateMove> {
    let mut moves = Vec::new();
    let side = state.side_to_move;
    let is_white = side == Color::White;
    let expected_king_start = if is_white {
        GameState::WHITE_KING_START
    } else {
        GameState::BLACK_KING_START
    };
    if king_square != expected_king_start {
        return moves;
    }

    let rank = if is_white { 1 } else { 8 };
    let (kingside_allowed, queenside_allowed) = if is_white {
        (
            state.castling_rights.white_kingside,
            state.castling_rights.white_queenside,
        )
    } else {
        (
            state.castling_rights.black_kingside,
            state.castling_rights.black_queenside,
        )
    };

    if kingside_allowed {
        let f = coord(6, rank);
        let g = coord(7, rank);
        if !state.position.has(f)
            && !state.position.has(g)
            && !is_check(&state.position, side)
            && !is_square_attacked_by(&state.position, f, opposite(side), AttackOptions::default())
            && !is_square_attacked_by(&state.position, g, opposite(side), AttackOptions::default())
        {
            moves.push(CandidateMove {
                id: None,
                from: king_square,
                to: g,
                promotion: None,
                note: Some("castling".to_string()),
            });
        }
    }

    if queenside_allowed {
        let b = coord(2, rank);
        let c = coord(3, rank);
        let d = coord(4, rank);
        if !state.position.has(b)
            && !state.position.has(c)
            && !state.position.has(d)
            && !is_check(&state.position, side)
            && !is_square_attacked_by(&state.position, d, opposite(side), AttackOptions::default())
            && !is_square_attacked_by(&state.position, c, opposite(side), AttackOptions::default())
        {
            moves.push(CandidateMove {
                id: None,
                from: king_square,
                to: c,
                promotion: None,
                note: Some("castling".to_string()),
            });
        }
    }

    moves
}

fn on_standard_board(c: Coord) -> bool {
    c.x >= 1 && c.x <= 8 && c.y >= 1 && c.y <= 8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::coord;
    use crate::piece::{Color, Piece, PieceType};
    use crate::position::Position;

    fn piece(piece_type: PieceType, color: Color, at: Coord) -> (Coord, Piece) {
        (at, Piece { piece_type, color })
    }

    fn standard_start() -> GameState {
        let position = Position::new([
            piece(PieceType::Rook, Color::White, coord(1, 1)),
            piece(PieceType::Knight, Color::White, coord(2, 1)),
            piece(PieceType::Bishop, Color::White, coord(3, 1)),
            piece(PieceType::Queen, Color::White, coord(4, 1)),
            piece(PieceType::King, Color::White, coord(5, 1)),
            piece(PieceType::Bishop, Color::White, coord(6, 1)),
            piece(PieceType::Knight, Color::White, coord(7, 1)),
            piece(PieceType::Rook, Color::White, coord(8, 1)),
            piece(PieceType::Pawn, Color::White, coord(1, 2)),
            piece(PieceType::Pawn, Color::White, coord(2, 2)),
            piece(PieceType::Pawn, Color::White, coord(3, 2)),
            piece(PieceType::Pawn, Color::White, coord(4, 2)),
            piece(PieceType::Pawn, Color::White, coord(5, 2)),
            piece(PieceType::Pawn, Color::White, coord(6, 2)),
            piece(PieceType::Pawn, Color::White, coord(7, 2)),
            piece(PieceType::Pawn, Color::White, coord(8, 2)),
            piece(PieceType::Rook, Color::Black, coord(1, 8)),
            piece(PieceType::Knight, Color::Black, coord(2, 8)),
            piece(PieceType::Bishop, Color::Black, coord(3, 8)),
            piece(PieceType::Queen, Color::Black, coord(4, 8)),
            piece(PieceType::King, Color::Black, coord(5, 8)),
            piece(PieceType::Bishop, Color::Black, coord(6, 8)),
            piece(PieceType::Knight, Color::Black, coord(7, 8)),
            piece(PieceType::Rook, Color::Black, coord(8, 8)),
            piece(PieceType::Pawn, Color::Black, coord(1, 7)),
            piece(PieceType::Pawn, Color::Black, coord(2, 7)),
            piece(PieceType::Pawn, Color::Black, coord(3, 7)),
            piece(PieceType::Pawn, Color::Black, coord(4, 7)),
            piece(PieceType::Pawn, Color::Black, coord(5, 7)),
            piece(PieceType::Pawn, Color::Black, coord(6, 7)),
            piece(PieceType::Pawn, Color::Black, coord(7, 7)),
            piece(PieceType::Pawn, Color::Black, coord(8, 7)),
        ]);
        GameState::finite_standard(position, Color::White)
    }

    #[test]
    fn standard_start_white_has_twenty_legal_moves() {
        let state = standard_start();
        let moves = legal_moves(&state).unwrap();
        assert_eq!(moves.len(), 20);
    }

    #[test]
    fn castling_is_generated_when_rights_and_conditions_hold() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(5, 1)),
            piece(PieceType::Rook, Color::White, coord(8, 1)),
            piece(PieceType::Rook, Color::White, coord(1, 1)),
            piece(PieceType::King, Color::Black, coord(5, 8)),
        ]);
        let mut state = GameState::finite_standard(position, Color::White);
        state.castling_rights.white_kingside = true;
        state.castling_rights.white_queenside = true;
        state.castling_rights.black_kingside = false;
        state.castling_rights.black_queenside = false;
        let moves = legal_moves(&state).unwrap();
        assert!(
            moves
                .iter()
                .any(|m| m.from == coord(5, 1) && m.to == coord(7, 1))
        );
        assert!(
            moves
                .iter()
                .any(|m| m.from == coord(5, 1) && m.to == coord(3, 1))
        );
    }

    #[test]
    fn castling_blocked_by_attack_on_king_or_passage_squares() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(5, 1)),
            piece(PieceType::Rook, Color::White, coord(8, 1)),
            piece(PieceType::Rook, Color::Black, coord(5, 5)), // attacks f1 and e1
            piece(PieceType::King, Color::Black, coord(1, 8)),
        ]);
        let mut state = GameState::finite_standard(position, Color::White);
        state.castling_rights.white_kingside = true;
        let moves = legal_moves(&state).unwrap();
        assert!(
            !moves
                .iter()
                .any(|m| m.from == coord(5, 1) && m.to == coord(7, 1))
        );
    }

    #[test]
    fn en_passant_is_generated_and_captures_correctly() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(5, 1)),
            piece(PieceType::Pawn, Color::White, coord(5, 5)),
            piece(PieceType::Pawn, Color::Black, coord(4, 7)),
            piece(PieceType::King, Color::Black, coord(5, 8)),
        ]);
        let mut state = GameState::finite_standard(position, Color::Black);
        state.castling_rights = Default::default();
        // Black pushes pawn from d7 to d5, setting the en-passant target on d6.
        let push = CandidateMove {
            id: None,
            from: coord(4, 7),
            to: coord(4, 5),
            promotion: None,
            note: None,
        };
        let state = state.apply_move(&push).unwrap();
        assert_eq!(state.en_passant_target, Some(coord(4, 6)));
        let moves = legal_moves(&state).unwrap();
        assert!(
            moves
                .iter()
                .any(|m| m.from == coord(5, 5) && m.to == coord(4, 6))
        );
    }

    #[test]
    fn promotion_generates_four_choices() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(5, 1)),
            piece(PieceType::Pawn, Color::White, coord(5, 7)),
            piece(PieceType::King, Color::Black, coord(1, 8)),
        ]);
        let state = GameState::finite_standard(position, Color::White);
        let moves = legal_moves(&state).unwrap();
        let promotions: Vec<_> = moves
            .iter()
            .filter(|m| m.from == coord(5, 7) && m.to == coord(5, 8))
            .collect();
        assert_eq!(promotions.len(), 4);
        assert!(
            promotions
                .iter()
                .any(|m| m.promotion == Some(PieceType::Queen))
        );
        assert!(
            promotions
                .iter()
                .any(|m| m.promotion == Some(PieceType::Rook))
        );
        assert!(
            promotions
                .iter()
                .any(|m| m.promotion == Some(PieceType::Bishop))
        );
        assert!(
            promotions
                .iter()
                .any(|m| m.promotion == Some(PieceType::Knight))
        );
    }

    #[test]
    fn pinned_piece_cannot_move_off_pin_line() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(5, 1)),
            piece(PieceType::Rook, Color::White, coord(5, 4)),
            piece(PieceType::Rook, Color::Black, coord(5, 8)),
            piece(PieceType::King, Color::Black, coord(1, 8)),
        ]);
        let mut state = GameState::finite_standard(position, Color::White);
        state.castling_rights = Default::default();
        let moves = legal_moves(&state).unwrap();
        assert!(moves.iter().all(|m| m.from != coord(5, 4) || m.to.x == 5));
    }
}
