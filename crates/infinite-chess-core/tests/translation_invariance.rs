//! Translation-invariance regression tests for sparse infinite-board move generation.
//!
//! On an unbounded board without rank-bound special rules (castling, en passant, promotion),
//! shifting every piece and the analysis window by any integer vector `(dx, dy)` — including
//! large negative coordinates — must produce an identical normalized legal move set and
//! identical legality-filter statistics.

use infinite_chess_core::coord::{AnalysisWindow, Coord, add_coord, coord, subtract_coord};
use infinite_chess_core::piece::{Color, Piece, PieceType};
use infinite_chess_core::position::Position;
use infinite_chess_core::pseudo_legal::{MoveGenOptions, is_check, legal_moves_with_stats};

fn placed(piece_type: PieceType, color: Color, square: Coord) -> (Coord, Piece) {
    (square, Piece { piece_type, color })
}

fn translate_position(position: &Position, offset: Coord) -> Position {
    Position::new(position.all_pieces().into_iter().map(|piece| {
        (
            add_coord(piece.coord, offset),
            Piece {
                piece_type: piece.piece_type,
                color: piece.color,
            },
        )
    }))
}

fn translate_window(window: AnalysisWindow, offset: Coord) -> AnalysisWindow {
    AnalysisWindow {
        min_x: window.min_x + offset.x,
        max_x: window.max_x + offset.x,
        min_y: window.min_y + offset.y,
        max_y: window.max_y + offset.y,
    }
}

fn normalized_legal_moves(
    position: &Position,
    side: Color,
    window: AnalysisWindow,
    offset: Coord,
) -> (Vec<(Coord, Coord, Option<PieceType>)>, usize) {
    let options = MoveGenOptions::new(window);
    let (moves, stats) = legal_moves_with_stats(position, side, options);
    assert_eq!(moves.len(), stats.legal);
    let mut normalized: Vec<(Coord, Coord, Option<PieceType>)> = moves
        .into_iter()
        .map(|m| {
            (
                subtract_coord(m.from, offset),
                subtract_coord(m.to, offset),
                m.promotion,
            )
        })
        .collect();
    normalized.sort();
    (normalized, stats.illegal_own_king_exposed)
}

#[test]
fn sparse_legal_moves_are_translation_invariant_under_negative_offsets() {
    // Rich sparse position with pins, sliders, knights, captures, and king-safety constraints.
    let base_position = Position::new([
        placed(PieceType::King, Color::White, coord(0, 0)),
        placed(PieceType::Rook, Color::White, coord(0, 2)), // pinned by black rook on file 0
        placed(PieceType::Bishop, Color::White, coord(2, 1)),
        placed(PieceType::Knight, Color::White, coord(-2, 1)),
        placed(PieceType::Queen, Color::White, coord(3, -2)),
        placed(PieceType::King, Color::Black, coord(7, 6)),
        placed(PieceType::Rook, Color::Black, coord(0, 6)),
        placed(PieceType::Bishop, Color::Black, coord(-3, 4)),
        placed(PieceType::Knight, Color::Black, coord(1, -2)),
    ]);

    let base_window = AnalysisWindow {
        min_x: -6,
        max_x: 9,
        min_y: -5,
        max_y: 8,
    };

    let offsets = [
        coord(-1_000, -1_000),
        coord(-1_000_000, -500_000),
        coord(-42, 777),
    ];

    for side in [Color::White, Color::Black] {
        let base_options = MoveGenOptions::new(base_window);
        let (base_raw, base_stats) = legal_moves_with_stats(&base_position, side, base_options);
        assert!(
            !base_raw.is_empty(),
            "test position must have legal moves for {side}"
        );
        let (base_moves, base_exposed) =
            normalized_legal_moves(&base_position, side, base_window, coord(0, 0));
        if side == Color::White {
            assert!(
                base_exposed > 0,
                "pinned white rook should exercise illegal-own-king-exposed filtering"
            );
        }

        for offset in offsets {
            let shifted_position = translate_position(&base_position, offset);
            let shifted_window = translate_window(base_window, offset);
            let shifted_options = MoveGenOptions::new(shifted_window);

            assert_eq!(
                is_check(&shifted_position, side),
                is_check(&base_position, side),
                "check status drifted for {side} at offset {offset:?}"
            );

            let (_, shifted_stats) =
                legal_moves_with_stats(&shifted_position, side, shifted_options);
            assert_eq!(
                shifted_stats, base_stats,
                "legality stats drifted for {side} at offset {offset:?}"
            );

            let (shifted_moves, shifted_exposed) =
                normalized_legal_moves(&shifted_position, side, shifted_window, offset);
            assert_eq!(
                shifted_exposed, base_exposed,
                "exposed-king rejection count drifted for {side} at offset {offset:?}"
            );
            assert_eq!(
                shifted_moves, base_moves,
                "normalized legal moves drifted for {side} at offset {offset:?}"
            );
        }
    }
}
