//! Window-bounded pseudo-legal move generation for standard pieces on a sparse infinite board.
//!
//! This module does **not** claim to generate "all" pseudo-legal moves on an infinite board.
//! Every generated destination is constrained to an [`AnalysisWindow`]. Sliders stop at the
//! window edge, so moves that would otherwise be possible on an unbounded board are omitted.
//!
//! Special-case rules are explicitly deferred and labelled in the code:
//! * castling,
//! * en passant,
//! * promotion (any variant),
//! * full true-legal move generation unless [`filter_legal_moves`] is used.
//!
//! The king destinations produced by [`king_moves`] are filtered by attacked squares and
//! friendly occupancy, which is true legal-king-destination filtering rather than
//! pseudo-legal. The public entry point [`pseudo_legal_moves_for_side`] therefore returns
//! legal king moves mixed with pseudo-legal non-king moves. Call [`legal_moves_for_side`]
//! (or [`filter_legal_moves`]) to remove non-king moves that leave the side's own king in
//! check.

use crate::coord::{
    AnalysisWindow, Coord, KING_DELTAS, add_coord, coord, coord_in_window, is_boundary_square,
};
use crate::piece::{Color, PieceType, opposite};
use crate::position::{CandidateMove, Position};
use crate::rays::{AttackOptions, KNIGHT_DELTAS, is_square_attacked_by, slider_directions};
use serde::{Deserialize, Serialize};

/// Options controlling move generation and classification.
#[derive(Clone, Copy, Debug)]
pub struct MoveGenOptions {
    /// Analysis window that bounds every generated destination.
    pub window: AnalysisWindow,
    /// When true (the default), destinations outside `window` are classified
    /// as [`MoveLegality::OutsideCandidateWindow`] without a rule verdict.
    ///
    /// The symbolic event layer sets this to `false`: it deliberately proposes
    /// beyond-window representatives that are then judged by pure rule
    /// legality, including own-king exposure.
    pub enforce_destination_window: bool,
}

impl MoveGenOptions {
    /// Create options from the given analysis window.
    pub fn new(window: AnalysisWindow) -> Self {
        Self {
            window,
            enforce_destination_window: true,
        }
    }
}

/// Legality classification for a single pseudo-legal candidate move.
///
/// Concrete legality is decidable against the complete finite sparse position:
/// a move either violates a rule or it does not. The analysis window is a
/// generation policy of this bounded generator; it never changes whether a
/// concrete move is legal. Uncertainty about *which moves were generated*
/// (coverage) is reported separately in [`LegalityFilterStats`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum MoveLegality {
    /// The move is legal against the complete position: basic movement holds
    /// and it does not expose the side's own king.
    Legal,
    /// The move violates a piece-movement or capture rule (e.g. royal capture).
    IllegalPieceRule,
    /// The move leaves the side's own king in check.
    IllegalOwnKingExposed,
    /// The destination lies outside the configured candidate window.
    ///
    /// This is a **generation policy** outcome, not a legality verdict: the
    /// move may well be legal on the unbounded board but was excluded from the
    /// finite candidate domain by configuration.
    OutsideCandidateWindow,
}

/// Counters produced by the legality-filtering pass.
///
/// `window_edge_coverage` reports a *candidate-coverage* property: how many
/// accepted candidates have their destination on the analysis-window edge.
/// Those destinations sit next to squares the generator never considered, so
/// the candidate set around them is incomplete even though each individual
/// move's concrete legality above is exact. It is a subset of `legal`, **not**
/// an additional classification; the sum helpers below deliberately do not
/// include it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct LegalityFilterStats {
    pub legal: usize,
    pub illegal_piece_rule: usize,
    pub illegal_own_king_exposed: usize,
    pub outside_candidate_window: usize,
    pub window_edge_coverage: usize,
}

impl LegalityFilterStats {
    /// Total number of pseudo-legal moves that entered the filter.
    pub fn total_pseudo(&self) -> usize {
        self.legal
            + self.illegal_piece_rule
            + self.illegal_own_king_exposed
            + self.outside_candidate_window
    }

    /// Total number of moves rejected as illegal by the rules of chess.
    ///
    /// Window-policy exclusions are coverage decisions and deliberately not
    /// counted here.
    pub fn total_illegal(&self) -> usize {
        self.illegal_piece_rule + self.illegal_own_king_exposed
    }

    /// Number of candidates kept for search. Every kept candidate is legal;
    /// `window_edge_coverage` counts how many of them touch the window edge.
    pub fn total_kept(&self) -> usize {
        self.legal
    }
}

/// Classify the legality of a single pseudo-legal candidate move.
///
/// The move is assumed to have been generated by the pseudo-legal generator for `side`
/// inside `options.window`.  Classification applies the move to a temporary position and
/// tests whether the side's own king is left in check. A destination touching the window
/// edge does **not** make this classification uncertain: concrete legality depends only on
/// the complete finite position, which is fully available here.
pub fn classify_move_legality(
    position: &Position,
    side: Color,
    move_: &CandidateMove,
    options: MoveGenOptions,
) -> MoveLegality {
    if !coord_in_window(move_.to, options.window) && options.enforce_destination_window {
        return MoveLegality::OutsideCandidateWindow;
    }

    let applied = position.apply_candidate_move(move_, side);
    if !applied.semilegal {
        return MoveLegality::IllegalPieceRule;
    }

    if is_check(&applied.position, side) {
        return MoveLegality::IllegalOwnKingExposed;
    }

    MoveLegality::Legal
}

/// Filter and classify a list of pseudo-legal moves.
///
/// Returns the list of legal moves together with counts for every category.
/// Moves whose destination lies on the window edge are legal and are kept;
/// they are additionally counted in [`LegalityFilterStats::window_edge_coverage`]
/// because the candidate set around them is known to be incomplete.
pub fn filter_and_classify_moves(
    position: &Position,
    side: Color,
    pseudo_legal_moves: Vec<CandidateMove>,
    options: MoveGenOptions,
) -> (Vec<CandidateMove>, LegalityFilterStats) {
    let mut legal = Vec::new();
    let mut stats = LegalityFilterStats::default();
    for move_ in pseudo_legal_moves {
        match classify_move_legality(position, side, &move_, options) {
            MoveLegality::Legal => {
                stats.legal += 1;
                if is_boundary_square(move_.to, options.window) {
                    stats.window_edge_coverage += 1;
                }
                legal.push(move_);
            }
            MoveLegality::IllegalPieceRule => stats.illegal_piece_rule += 1,
            MoveLegality::IllegalOwnKingExposed => stats.illegal_own_king_exposed += 1,
            MoveLegality::OutsideCandidateWindow => stats.outside_candidate_window += 1,
        }
    }
    (legal, stats)
}

/// Generate window-bounded pseudo-legal moves for `side`.
///
/// King moves are true legal destinations inside the window; all other moves are
/// pseudo-legal. This routine does **not** filter non-king moves that leave the
/// side's own king in check.
pub fn pseudo_legal_moves_for_side(
    position: &Position,
    side: Color,
    options: MoveGenOptions,
) -> Vec<CandidateMove> {
    let mut moves = Vec::new();
    for piece in position.pieces_by_color(side) {
        let generated = match piece.piece_type {
            PieceType::King => king_moves(position, piece.coord, side, options),
            PieceType::Knight => knight_moves(position, piece.coord, side, options),
            PieceType::Pawn => pawn_moves(position, piece.coord, side, options),
            PieceType::Rook | PieceType::Bishop | PieceType::Queen => {
                slider_moves(position, piece.coord, side, piece.piece_type, options)
            }
        };
        moves.extend(generated);
    }
    moves
}

/// Filter a list of pseudo-legal moves, keeping only those that do not leave the
/// side's own king in check.
///
/// Moves that fail semilegal validation (e.g. a generated royal capture) are skipped.
pub fn filter_legal_moves(
    position: &Position,
    side: Color,
    pseudo_legal_moves: Vec<CandidateMove>,
) -> Vec<CandidateMove> {
    pseudo_legal_moves
        .into_iter()
        .filter(|move_| {
            let applied = position.apply_candidate_move(move_, side);
            applied.semilegal && !is_check(&applied.position, side)
        })
        .collect()
}

/// Convenience wrapper that generates window-bounded pseudo-legal moves and then
/// filters out moves that leave the side's own king in check.
pub fn legal_moves_for_side(
    position: &Position,
    side: Color,
    options: MoveGenOptions,
) -> Vec<CandidateMove> {
    let pseudo = pseudo_legal_moves_for_side(position, side, options);
    filter_legal_moves(position, side, pseudo)
}

/// Generate moves for `side` and classify each one.
///
/// Returns the legal moves plus counts for every classification, including how
/// many kept candidates touch the analysis-window edge
/// ([`LegalityFilterStats::window_edge_coverage`]). Use this in search when the
/// caller needs to report both rule rejections and candidate-coverage limits.
pub fn legal_moves_with_stats(
    position: &Position,
    side: Color,
    options: MoveGenOptions,
) -> (Vec<CandidateMove>, LegalityFilterStats) {
    let pseudo = pseudo_legal_moves_for_side(position, side, options);
    filter_and_classify_moves(position, side, pseudo, options)
}

/// Return `true` if `side`'s king is attacked by the opponent.
pub fn is_check(position: &Position, side: Color) -> bool {
    position
        .find_king(side)
        .map(|king| {
            is_square_attacked_by(
                position,
                king.coord,
                opposite(side),
                AttackOptions::default(),
            )
        })
        .unwrap_or(false)
}

fn king_moves(
    position: &Position,
    from: Coord,
    color: Color,
    options: MoveGenOptions,
) -> Vec<CandidateMove> {
    let mut moves = Vec::new();
    for delta in KING_DELTAS {
        let to = add_coord(from, delta);
        if !coord_in_window(to, options.window) {
            continue;
        }
        if position.get(to).is_some_and(|piece| piece.color == color) {
            continue;
        }
        if is_square_attacked_by(position, to, opposite(color), AttackOptions::default()) {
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

fn knight_moves(
    position: &Position,
    from: Coord,
    color: Color,
    options: MoveGenOptions,
) -> Vec<CandidateMove> {
    let mut moves = Vec::new();
    for delta in KNIGHT_DELTAS {
        let to = add_coord(from, delta);
        if !coord_in_window(to, options.window) {
            continue;
        }
        if position.get(to).is_some_and(|piece| piece.color == color) {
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

fn pawn_moves(
    position: &Position,
    from: Coord,
    color: Color,
    options: MoveGenOptions,
) -> Vec<CandidateMove> {
    let mut moves = Vec::new();
    let forward = if color == Color::White { 1 } else { -1 };
    let start_rank = if color == Color::White { 2 } else { 7 };

    // One square forward.
    let one_forward = coord(from.x, from.y + forward);
    if coord_in_window(one_forward, options.window) && !position.has(one_forward) {
        moves.push(CandidateMove {
            id: None,
            from,
            to: one_forward,
            promotion: None,
            note: None,
        });

        // Two squares forward from the start rank, only if the intermediate square is clear.
        // Promotion on the final rank is intentionally deferred; this is a standard pawn push.
        if from.y == start_rank {
            let two_forward = coord(from.x, from.y + 2 * forward);
            if coord_in_window(two_forward, options.window)
                && !position.has(coord(from.x, from.y + forward))
                && !position.has(two_forward)
            {
                moves.push(CandidateMove {
                    id: None,
                    from,
                    to: two_forward,
                    promotion: None,
                    note: None,
                });
            }
        }
    }

    // Diagonal captures. En passant is intentionally deferred.
    for dx in [-1, 1] {
        let to = coord(from.x + dx, from.y + forward);
        if coord_in_window(to, options.window)
            && position.get(to).is_some_and(|piece| piece.color != color)
        {
            moves.push(CandidateMove {
                id: None,
                from,
                to,
                promotion: None,
                note: None,
            });
        }
    }

    moves
}

fn slider_moves(
    position: &Position,
    from: Coord,
    color: Color,
    piece_type: PieceType,
    options: MoveGenOptions,
) -> Vec<CandidateMove> {
    let mut moves = Vec::new();
    for direction in slider_directions(piece_type) {
        let mut cursor = add_coord(from, direction);
        while coord_in_window(cursor, options.window) {
            if let Some(occupant) = position.get(cursor) {
                if occupant.color != color && occupant.piece_type != PieceType::King {
                    // Enemy non-royal capture is allowed, then the ray stops.
                    moves.push(CandidateMove {
                        id: None,
                        from,
                        to: cursor,
                        promotion: None,
                        note: None,
                    });
                }
                // Friendly pieces and enemy kings both block further movement.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piece::{Color, Piece, PieceType};

    fn window(min_x: i64, max_x: i64, min_y: i64, max_y: i64) -> AnalysisWindow {
        AnalysisWindow {
            min_x,
            max_x,
            min_y,
            max_y,
        }
    }

    fn piece(piece_type: PieceType, color: Color, at: Coord) -> (Coord, Piece) {
        (at, Piece { piece_type, color })
    }

    fn contains_move(moves: &[CandidateMove], from: Coord, to: Coord) -> bool {
        moves.iter().any(|m| m.from == from && m.to == to)
    }

    fn move_count(moves: &[CandidateMove], from: Coord) -> usize {
        moves.iter().filter(|m| m.from == from).count()
    }

    #[test]
    fn king_can_move_to_all_unoccupied_adjacent_squares_inside_window() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-2, 2, -2, 2)),
        );
        assert_eq!(move_count(&moves, coord(0, 0)), 8);
        assert!(contains_move(&moves, coord(0, 0), coord(1, 1)));
        assert!(contains_move(&moves, coord(0, 0), coord(-1, -1)));
    }

    #[test]
    fn king_cannot_move_into_check_or_onto_friendly_piece() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::Rook, Color::White, coord(0, 1)), // occupies (0,1)
            piece(PieceType::Rook, Color::Black, coord(5, -1)), // attacks rank y=-1
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-2, 2, -2, 2)),
        );
        // Upwards blocked by own rook; downwards attacked by black rook.
        assert!(!contains_move(&moves, coord(0, 0), coord(0, 1)));
        assert!(!contains_move(&moves, coord(0, 0), coord(0, -1)));
        // Sideways escapes remain available.
        assert!(contains_move(&moves, coord(0, 0), coord(1, 0)));
        assert!(contains_move(&moves, coord(0, 0), coord(-1, 0)));
    }

    #[test]
    fn king_cannot_move_adjacent_to_opponent_king() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::King, Color::Black, coord(2, 0)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-2, 3, -2, 2)),
        );
        // d1 (1,0) would be adjacent to the black king and is attacked by it.
        assert!(!contains_move(&moves, coord(0, 0), coord(1, 0)));
    }

    #[test]
    fn knight_jumps_inside_window_and_ignores_occupants() {
        let position = Position::new([
            piece(PieceType::Knight, Color::White, coord(0, 0)),
            // Pieces on squares the knight jumps over; they do not block destinations.
            piece(PieceType::Pawn, Color::White, coord(1, 1)),
            piece(PieceType::Pawn, Color::Black, coord(2, 1)), // enemy capture destination
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-2, 2, -2, 2)),
        );
        // All 8 knight destinations from (0,0) are inside the window.
        assert_eq!(move_count(&moves, coord(0, 0)), 8);
        assert!(contains_move(&moves, coord(0, 0), coord(2, 1)));
    }

    #[test]
    fn knight_cannot_capture_friendly_piece() {
        let position = Position::new([
            piece(PieceType::Knight, Color::White, coord(0, 0)),
            piece(PieceType::Pawn, Color::White, coord(2, 1)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-2, 2, -2, 2)),
        );
        assert!(!contains_move(&moves, coord(0, 0), coord(2, 1)));
        assert_eq!(move_count(&moves, coord(0, 0)), 7);
    }

    #[test]
    fn knight_respects_window_bounds() {
        let position = Position::new([
            piece(PieceType::Knight, Color::White, coord(0, 0)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(0, 1, 0, 1)),
        );
        // Only (1,2) and (2,1) are outside; all others are outside the tiny window.
        assert!(moves.is_empty());
    }

    #[test]
    fn white_pawn_pushes_and_captures() {
        let position = Position::new([
            piece(PieceType::Pawn, Color::White, coord(0, 2)),
            piece(PieceType::Pawn, Color::Black, coord(1, 3)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-2, 2, 0, 5)),
        );
        assert!(contains_move(&moves, coord(0, 2), coord(0, 3)));
        assert!(contains_move(&moves, coord(0, 2), coord(0, 4)));
        assert!(contains_move(&moves, coord(0, 2), coord(1, 3)));
        assert!(!contains_move(&moves, coord(0, 2), coord(-1, 3)));
    }

    #[test]
    fn black_pawn_pushes_and_captures() {
        let position = Position::new([
            piece(PieceType::Pawn, Color::Black, coord(0, 7)),
            piece(PieceType::Pawn, Color::White, coord(-1, 6)),
            piece(PieceType::King, Color::White, coord(10, 10)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::Black,
            MoveGenOptions::new(window(-2, 2, 4, 8)),
        );
        assert!(contains_move(&moves, coord(0, 7), coord(0, 6)));
        assert!(contains_move(&moves, coord(0, 7), coord(0, 5)));
        assert!(contains_move(&moves, coord(0, 7), coord(-1, 6)));
    }

    #[test]
    fn pawn_two_step_requires_clear_path_and_start_rank() {
        let position = Position::new([
            piece(PieceType::Pawn, Color::White, coord(0, 2)),
            piece(PieceType::Pawn, Color::White, coord(0, 3)), // blocks both one-step and two-step
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-2, 2, 0, 5)),
        );
        assert!(!contains_move(&moves, coord(0, 2), coord(0, 3)));
        assert!(!contains_move(&moves, coord(0, 2), coord(0, 4)));
    }

    #[test]
    fn pawn_cannot_capture_friendly_piece() {
        let position = Position::new([
            piece(PieceType::Pawn, Color::White, coord(0, 2)),
            piece(PieceType::Pawn, Color::White, coord(1, 3)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-2, 2, 0, 5)),
        );
        assert!(!contains_move(&moves, coord(0, 2), coord(1, 3)));
    }

    #[test]
    fn rook_moves_blocked_by_friendly_piece_and_captures_enemy() {
        let position = Position::new([
            piece(PieceType::Rook, Color::White, coord(0, 0)),
            piece(PieceType::Pawn, Color::White, coord(0, 1)), // blocks positive y
            piece(PieceType::Pawn, Color::Black, coord(0, -2)), // capturable
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-3, 3, -3, 3)),
        );
        // Can move along negative y up to and including the enemy pawn.
        assert!(contains_move(&moves, coord(0, 0), coord(0, -1)));
        assert!(contains_move(&moves, coord(0, 0), coord(0, -2)));
        assert!(!contains_move(&moves, coord(0, 0), coord(0, -3)));
        // Positive y blocked immediately by friendly pawn.
        assert!(!contains_move(&moves, coord(0, 0), coord(0, 1)));
        // Negative x is clear.
        assert!(contains_move(&moves, coord(0, 0), coord(-1, 0)));
    }

    #[test]
    fn bishop_moves_along_diagonals_and_stops_at_window_edge() {
        let position = Position::new([
            piece(PieceType::Bishop, Color::White, coord(0, 0)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-2, 2, -2, 2)),
        );
        // Four diagonals, two squares each from (0,0) within the window.
        assert_eq!(move_count(&moves, coord(0, 0)), 8);
        assert!(contains_move(&moves, coord(0, 0), coord(2, 2)));
        assert!(contains_move(&moves, coord(0, 0), coord(-2, -2)));
        assert!(!contains_move(&moves, coord(0, 0), coord(3, 3)));
    }

    #[test]
    fn queen_combines_rook_and_bishop_movement() {
        let position = Position::new([
            piece(PieceType::Queen, Color::White, coord(0, 0)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-1, 1, -1, 1)),
        );
        // 8 surrounding squares, all inside the window.
        assert_eq!(move_count(&moves, coord(0, 0)), 8);
    }

    #[test]
    fn slider_rejects_royal_capture() {
        let position = Position::new([
            piece(PieceType::Rook, Color::White, coord(0, 0)),
            piece(PieceType::King, Color::Black, coord(0, -3)),
        ]);
        let moves = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-1, 1, -4, 1)),
        );
        // The rook can move to (0,-1) and (0,-2), but cannot capture the king.
        assert!(contains_move(&moves, coord(0, 0), coord(0, -1)));
        assert!(contains_move(&moves, coord(0, 0), coord(0, -2)));
        assert!(!contains_move(&moves, coord(0, 0), coord(0, -3)));
    }

    #[test]
    fn generation_is_window_bounded() {
        let position = Position::new([
            piece(PieceType::Rook, Color::White, coord(0, 0)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let small = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-1, 1, -1, 1)),
        );
        let large = pseudo_legal_moves_for_side(
            &position,
            Color::White,
            MoveGenOptions::new(window(-3, 3, -3, 3)),
        );
        assert!(small.len() < large.len());
        assert!(!contains_move(&small, coord(0, 0), coord(0, 2)));
        assert!(contains_move(&large, coord(0, 0), coord(0, 2)));
    }

    #[test]
    fn is_check_detects_attacked_king() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::Rook, Color::Black, coord(0, 5)),
        ]);
        assert!(is_check(&position, Color::White));
        assert!(!is_check(&position, Color::Black));
    }

    #[test]
    fn filter_legal_moves_removes_moves_that_leave_king_in_check() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::Rook, Color::White, coord(0, 1)), // pinned along the file
            piece(PieceType::Rook, Color::Black, coord(0, 5)), // gives check along the file
        ]);
        let options = MoveGenOptions::new(window(-2, 2, -2, 5));
        let pseudo = pseudo_legal_moves_for_side(&position, Color::White, options);
        // The rook can move sideways pseudo-legally, but moving off the file would leave the
        // king in check.
        let legal = filter_legal_moves(&position, Color::White, pseudo);
        assert!(legal.iter().all(|m| m.from != coord(0, 1) || m.to.x == 0));
        assert!(legal.iter().any(|m| m.from == coord(0, 1)));
    }

    #[test]
    fn filter_legal_moves_allows_capturing_the_checking_piece() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::Rook, Color::White, coord(0, 4)),
            piece(PieceType::Rook, Color::Black, coord(0, 5)),
        ]);
        let options = MoveGenOptions::new(window(-2, 2, -2, 5));
        let legal = legal_moves_for_side(&position, Color::White, options);
        assert!(contains_move(&legal, coord(0, 4), coord(0, 5)));
    }

    #[test]
    fn filter_legal_moves_keeps_king_escapes_and_blocks() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::Rook, Color::Black, coord(0, 3)),
        ]);
        let options = MoveGenOptions::new(window(-2, 2, -2, 3));
        let legal = legal_moves_for_side(&position, Color::White, options);
        // King can move off the attacked file.
        assert!(contains_move(&legal, coord(0, 0), coord(1, 0)));
        assert!(contains_move(&legal, coord(0, 0), coord(1, 1)));
        // King cannot stay on the file or move further up the file.
        assert!(!contains_move(&legal, coord(0, 0), coord(0, 1)));
    }

    #[test]
    fn legal_moves_for_side_is_consistent_with_filter() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::Knight, Color::White, coord(2, 2)),
            piece(PieceType::Rook, Color::Black, coord(0, 5)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let options = MoveGenOptions::new(window(-2, 5, -2, 5));
        let pseudo = pseudo_legal_moves_for_side(&position, Color::White, options);
        let filtered = filter_legal_moves(&position, Color::White, pseudo.clone());
        let direct = legal_moves_for_side(&position, Color::White, options);
        assert_eq!(filtered, direct);
        assert!(filtered.len() <= pseudo.len());
    }

    #[test]
    fn classify_pinned_slider_off_pin_line_exposes_king() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::Rook, Color::White, coord(0, 2)), // pinned
            piece(PieceType::Rook, Color::Black, coord(0, 5)), // gives check along the file
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let options = MoveGenOptions::new(window(-2, 2, -2, 5));
        let bad_move = CandidateMove {
            id: None,
            from: coord(0, 2),
            to: coord(1, 2),
            promotion: None,
            note: None,
        };
        let good_move = CandidateMove {
            id: None,
            from: coord(0, 2),
            to: coord(0, 3),
            promotion: None,
            note: None,
        };
        assert_eq!(
            classify_move_legality(&position, Color::White, &bad_move, options),
            MoveLegality::IllegalOwnKingExposed
        );
        assert_eq!(
            classify_move_legality(&position, Color::White, &good_move, options),
            MoveLegality::Legal
        );
    }

    #[test]
    fn classify_king_cannot_move_into_attacked_square() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::Rook, Color::Black, coord(0, 5)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let options = MoveGenOptions::new(window(-2, 2, -2, 2));
        let up = CandidateMove {
            id: None,
            from: coord(0, 0),
            to: coord(0, 1),
            promotion: None,
            note: None,
        };
        let sideways = CandidateMove {
            id: None,
            from: coord(0, 0),
            to: coord(1, 0),
            promotion: None,
            note: None,
        };
        assert_eq!(
            classify_move_legality(&position, Color::White, &up, options),
            MoveLegality::IllegalOwnKingExposed
        );
        assert_eq!(
            classify_move_legality(&position, Color::White, &sideways, options),
            MoveLegality::Legal
        );
    }

    #[test]
    fn classify_capture_cannot_expose_own_king() {
        // A pinned knight shields the white king from a black queen on the same diagonal.
        // Capturing an enemy pawn off the diagonal removes the shield and leaves the king in check.
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::Knight, Color::White, coord(2, 2)), // shields king from queen
            piece(PieceType::Pawn, Color::Black, coord(4, 3)),   // capturable off the diagonal
            piece(PieceType::Queen, Color::Black, coord(5, 5)),  // attacks diagonal
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let options = MoveGenOptions::new(window(-1, 5, -1, 5));
        let bad_capture = CandidateMove {
            id: None,
            from: coord(2, 2),
            to: coord(4, 3),
            promotion: None,
            note: None,
        };
        assert_eq!(
            classify_move_legality(&position, Color::White, &bad_capture, options),
            MoveLegality::IllegalOwnKingExposed
        );
    }

    #[test]
    fn classify_blocking_move_resolves_check() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::Rook, Color::White, coord(1, 2)),
            piece(PieceType::Rook, Color::Black, coord(0, 4)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let options = MoveGenOptions::new(window(-2, 2, -2, 4));
        let block = CandidateMove {
            id: None,
            from: coord(1, 2),
            to: coord(0, 2),
            promotion: None,
            note: None,
        };
        assert_eq!(
            classify_move_legality(&position, Color::White, &block, options),
            MoveLegality::Legal
        );
    }

    #[test]
    fn classify_window_boundary_move_is_legal_and_counted_as_coverage() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let options = MoveGenOptions::new(window(-1, 1, -1, 1));
        let boundary_move = CandidateMove {
            id: None,
            from: coord(0, 0),
            to: coord(1, 0),
            promotion: None,
            note: None,
        };
        // The move passes every concrete rule check against the complete
        // position; touching the configured window edge is a coverage
        // property of the generator, not a legality verdict.
        assert_eq!(
            classify_move_legality(&position, Color::White, &boundary_move, options),
            MoveLegality::Legal
        );

        let (kept, stats) = filter_and_classify_moves(
            &position,
            Color::White,
            vec![boundary_move.clone()],
            options,
        );
        assert_eq!(kept, vec![boundary_move]);
        assert_eq!(stats.window_edge_coverage, 1);
        assert_eq!(stats.legal, 1);
        assert_eq!(stats.total_kept(), 1);
        // The coverage counter annotates the kept move; it must not inflate
        // the pseudo-legal total.
        assert_eq!(stats.total_pseudo(), 1);
    }

    #[test]
    fn classify_outside_window_is_policy_not_legality() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(-10, -10)),
            piece(PieceType::Rook, Color::White, coord(0, 0)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let tiny_window = MoveGenOptions::new(window(-1, 1, -1, 1));
        let outside = CandidateMove {
            id: None,
            from: coord(0, 0),
            to: coord(5, 0),
            promotion: None,
            note: None,
        };
        assert_eq!(
            classify_move_legality(&position, Color::White, &outside, tiny_window),
            MoveLegality::OutsideCandidateWindow
        );
        // The same concrete move is unambiguously legal under the larger
        // window: the window never changed the legality facts.
        let large_window = MoveGenOptions::new(window(-6, 6, -6, 6));
        assert_eq!(
            classify_move_legality(&position, Color::White, &outside, large_window),
            MoveLegality::Legal
        );
    }

    #[test]
    fn legal_moves_with_stats_counts_all_categories() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::Rook, Color::White, coord(0, 2)), // pinned
            piece(PieceType::Rook, Color::Black, coord(0, 5)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let options = MoveGenOptions::new(window(-2, 2, -2, 5));
        let (moves, stats) = legal_moves_with_stats(&position, Color::White, options);
        assert!(!moves.is_empty());
        assert_eq!(
            stats.total_pseudo(),
            stats.legal
                + stats.illegal_piece_rule
                + stats.illegal_own_king_exposed
                + stats.outside_candidate_window
        );
        assert_eq!(
            stats.total_pseudo(),
            stats.total_illegal() + stats.total_kept()
        );
        assert!(stats.illegal_own_king_exposed > 0);
        assert!(stats.total_kept() > 0);
        assert_eq!(moves.len(), stats.total_kept());
        assert!(stats.window_edge_coverage <= stats.legal);
    }

    #[test]
    fn interior_moves_are_not_counted_as_edge_coverage() {
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(0, 0)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        // Window strictly contains all king destinations, so no kept candidate
        // can touch the edge.
        let options = MoveGenOptions::new(window(-3, 3, -3, 3));
        let (moves, stats) = legal_moves_with_stats(&position, Color::White, options);
        assert_eq!(moves.len(), 8);
        assert_eq!(stats.window_edge_coverage, 0);
        assert_eq!(stats.legal, 8);
    }

    #[test]
    fn promotionless_pawn_arrival_on_final_rank_is_filtered_and_counted() {
        // A white pawn on rank 7 can push to rank 8 inside the window. The
        // generated candidate has no promotion piece (promotion generation is
        // deferred for InfiniteResearch), so classification must reject it as a
        // rule violation instead of letting apply silently crown a queen.
        let position = Position::new([
            piece(PieceType::King, Color::White, coord(4, 4)),
            piece(PieceType::Pawn, Color::White, coord(0, 7)),
            piece(PieceType::King, Color::Black, coord(10, 10)),
        ]);
        let options = MoveGenOptions::new(window(-2, 2, 5, 9));
        let pseudo = pseudo_legal_moves_for_side(&position, Color::White, options);
        assert!(
            pseudo
                .iter()
                .any(|m| m.from == coord(0, 7) && m.to == coord(0, 8)),
            "generator should emit the physical pawn arrival"
        );

        let (legal, stats) = legal_moves_with_stats(&position, Color::White, options);
        assert!(
            !legal
                .iter()
                .any(|m| m.from == coord(0, 7) && m.to == coord(0, 8)),
            "promotion-less final-rank arrival must not survive filtering"
        );
        assert!(
            stats.illegal_piece_rule > 0,
            "the rejection must be counted in illegal_piece_rule: {stats:?}"
        );

        let arrival = pseudo
            .iter()
            .find(|m| m.from == coord(0, 7) && m.to == coord(0, 8))
            .unwrap();
        assert_eq!(
            classify_move_legality(&position, Color::White, arrival, options),
            MoveLegality::IllegalPieceRule
        );
    }
}
