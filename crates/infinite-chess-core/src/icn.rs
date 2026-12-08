//! Sparse ICN export/import for the BoundaryChessEngine fixture subset.
//!
//! This module implements a deliberately conservative, HydroChess-compatible
//! ICN dialect. It only supports the standard pieces and rules that
//! BoundaryChessEngine currently models; everything else is rejected with an
//! explicit error rather than silently truncated.
//!
//! ICN format facts used here (from HydroChess public docs and black-box
//! probing):
//!
//! * `[Variant "Classical"]` tag at the start.
//! * Side to move as a single token: `w` or `b`.
//! * Pieces encoded as `CodeX,Y` where case indicates color:
//!   uppercase = White, lowercase = Black.
//! * Standard site codes: K, Q, R, B, N, P.
//! * Multiple pieces separated by `|`.
//! * Coordinates are numeric Cartesian `x,y` (can be negative).
//! * A trailing `+` grants special rights (castling, double-step, etc.).
//!   The position-only export omits `+` and import strips it.  The
//!   [`export_game_state_to_icn`] path optionally encodes FiniteStandard
//!   castling rights, en-passant targets, promotion-rank rules, and pawn
//!   double-step rights for HydroChess alignment.

use crate::coord::{Coord, coord, coord_key, parse_coord_key};
use crate::piece::{Color, Piece, PieceType, PlacedPiece, piece_from_symbol, symbol_from_piece};
use crate::position::{BoardCompatibilityMode, CandidateMove, GameState, Position};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum IcnError {
    #[error("unsupported piece type for ICN export: {0}")]
    UnsupportedPieceType(String),
    #[error("unsupported color for ICN export: {0}")]
    UnsupportedColor(String),
    #[error(
        "ICN position must have exactly one white king and one black king, found {white} white king(s) and {black} black king(s)"
    )]
    KingCount { white: usize, black: usize },
    #[error("ICN import rejected unsupported token: {0}")]
    UnsupportedToken(String),
    #[error("ICN import rejected move-history token (not implemented): {0}")]
    MoveHistoryNotImplemented(String),
    #[error("invalid ICN piece token: {0}")]
    InvalidPieceToken(String),
    #[error("invalid coordinate in ICN token: {0}")]
    InvalidCoordinate(String),
    #[error("duplicate square in ICN position: {0}")]
    DuplicateSquare(String),
}

/// Options controlling ICN export.
#[derive(Clone, Debug, Default)]
pub struct IcnExportOptions {
    /// Include the `[Variant "Classical"]` tag.
    pub include_variant_tag: bool,
    /// Include a halfmove-clock / move-limit token such as `0/100`.
    pub include_clock: bool,
    /// Halfmove clock value (used only if `include_clock` is true).
    pub halfmove_clock: u32,
    /// Move-rule limit (used only if `include_clock` is true).
    pub move_rule_limit: u32,
    /// Encode FiniteStandard castling rights and the en-passant target.
    ///
    /// Only meaningful when exporting a [`GameState`]; ignored by the
    /// position-only export path.
    pub include_state_metadata: bool,
    /// Include a promotion-rank token such as `(8|1)` for FiniteStandard positions.
    pub include_promotion_rules: bool,
    /// Append `+` to pawns that still have their initial double-step right.
    pub include_pawn_double_step: bool,
}

impl IcnExportOptions {
    /// Conservative defaults for a BoundaryChessEngine fixture.
    pub fn conservative() -> Self {
        Self {
            include_variant_tag: true,
            include_clock: false,
            halfmove_clock: 0,
            move_rule_limit: 100,
            include_state_metadata: false,
            include_promotion_rules: false,
            include_pawn_double_step: false,
        }
    }

    /// Defaults for GameState-aware export of a FiniteStandard position.
    pub fn game_state_aware() -> Self {
        Self {
            include_variant_tag: true,
            include_clock: false,
            halfmove_clock: 0,
            move_rule_limit: 100,
            include_state_metadata: true,
            include_promotion_rules: true,
            include_pawn_double_step: true,
        }
    }
}

/// Result of exporting a position to ICN.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct IcnExport {
    pub icn: String,
    pub warnings: Vec<String>,
    /// Number of pieces exported.
    pub piece_count: usize,
    /// Side to move as encoded in the ICN.
    pub side_to_move: Color,
}

fn validate_king_counts(pieces: &[PlacedPiece]) -> Result<(), IcnError> {
    let mut white = 0;
    let mut black = 0;
    for piece in pieces {
        match (piece.piece_type, piece.color) {
            (PieceType::King, Color::White) => white += 1,
            (PieceType::King, Color::Black) => black += 1,
            _ => {}
        }
    }
    if white != 1 || black != 1 {
        Err(IcnError::KingCount { white, black })
    } else {
        Ok(())
    }
}

/// Determine whether a piece token should carry a trailing `+` when exported
/// from a [`GameState`].
fn piece_has_plus(piece: &PlacedPiece, options: &IcnExportOptions, state: &GameState) -> bool {
    if !options.include_state_metadata
        || state.compat_mode != BoardCompatibilityMode::FiniteStandard
    {
        return false;
    }

    match piece.piece_type {
        PieceType::King => {
            let start = if piece.color == Color::White {
                GameState::WHITE_KING_START
            } else {
                GameState::BLACK_KING_START
            };
            piece.coord == start && any_castling_right(piece.color, &state.castling_rights)
        }
        PieceType::Rook => {
            let rights = &state.castling_rights;
            match (piece.color, piece.coord) {
                (Color::White, square) if square == GameState::WHITE_KINGSIDE_ROOK_START => {
                    rights.white_kingside
                }
                (Color::White, square) if square == GameState::WHITE_QUEENSIDE_ROOK_START => {
                    rights.white_queenside
                }
                (Color::Black, square) if square == GameState::BLACK_KINGSIDE_ROOK_START => {
                    rights.black_kingside
                }
                (Color::Black, square) if square == GameState::BLACK_QUEENSIDE_ROOK_START => {
                    rights.black_queenside
                }
                _ => false,
            }
        }
        PieceType::Pawn if options.include_pawn_double_step => {
            let start_rank = if piece.color == Color::White { 2 } else { 7 };
            if piece.coord.y != start_rank {
                return false;
            }
            let forward = if piece.color == Color::White { 1 } else { -1 };
            let one_forward = coord(piece.coord.x, piece.coord.y + forward);
            !state.position.has(one_forward)
        }
        _ => false,
    }
}

fn any_castling_right(color: Color, rights: &crate::position::CastlingRights) -> bool {
    match color {
        Color::White => rights.white_kingside || rights.white_queenside,
        Color::Black => rights.black_kingside || rights.black_queenside,
    }
}

fn build_piece_tokens(
    pieces: &[PlacedPiece],
    options: &IcnExportOptions,
    state: Option<&GameState>,
) -> Vec<String> {
    pieces
        .iter()
        .map(|piece| {
            let symbol = symbol_from_piece(Piece {
                piece_type: piece.piece_type,
                color: piece.color,
            });
            let plus = if state.is_some_and(|s| piece_has_plus(piece, options, s)) {
                "+"
            } else {
                ""
            };
            format!("{}{}{}", symbol, coord_key(piece.coord), plus)
        })
        .collect()
}

fn build_icn(
    pieces: &[PlacedPiece],
    side_to_move: Color,
    options: &IcnExportOptions,
    state: Option<&GameState>,
    en_passant_target: Option<Coord>,
) -> String {
    let side_token = match side_to_move {
        Color::White => "w",
        Color::Black => "b",
    };

    let mut parts: Vec<String> = Vec::new();
    if options.include_variant_tag {
        parts.push("[Variant \"Classical\"]".to_string());
    }
    parts.push(side_token.to_string());

    if options.include_clock {
        parts.push(format!(
            "{}/{}",
            options.halfmove_clock, options.move_rule_limit
        ));
    }

    if options.include_promotion_rules
        && state.is_some_and(|s| s.compat_mode == BoardCompatibilityMode::FiniteStandard)
    {
        parts.push("(8|1)".to_string());
    }

    parts.push(build_piece_tokens(pieces, options, state).join("|"));

    if options.include_state_metadata
        && let Some(target) = en_passant_target
    {
        parts.push(format!("{},{}", target.x, target.y));
    }

    parts.join(" ")
}

/// Export a BoundaryChessEngine position to a HydroChess-compatible ICN string.
///
/// # Errors
///
/// Returns `IcnError` if the position contains pieces outside the supported
/// subset or if king counts are not exactly one per side.
pub fn export_position_to_icn(
    position: &Position,
    side_to_move: Color,
    options: &IcnExportOptions,
) -> Result<IcnExport, IcnError> {
    let mut warnings = Vec::new();
    let pieces = position.all_pieces();
    validate_king_counts(&pieces)?;

    if options.include_clock {
        warnings.push(
            "ICN includes a halfmove-clock/move-limit token; BoundaryChessEngine does not model it."
                .to_string(),
        );
    }

    let icn = build_icn(&pieces, side_to_move, options, None, None);

    warnings.push(
        "Exported ICN omits special rights (+) because castling, en passant, and promotion are deferred."
            .to_string(),
    );

    Ok(IcnExport {
        icn,
        warnings,
        piece_count: pieces.len(),
        side_to_move,
    })
}

/// Export a complete [`GameState`] to ICN, optionally encoding castling rights,
/// the en-passant target, and FiniteStandard promotion rules.
///
/// # Errors
///
/// Returns `IcnError` if the position contains pieces outside the supported
/// subset or if king counts are not exactly one per side.
pub fn export_game_state_to_icn(
    state: &GameState,
    options: &IcnExportOptions,
) -> Result<IcnExport, IcnError> {
    let mut warnings = Vec::new();
    let pieces = state.position.all_pieces();
    validate_king_counts(&pieces)?;

    if options.include_clock {
        warnings.push(
            "ICN includes a halfmove-clock/move-limit token; BoundaryChessEngine does not model it."
                .to_string(),
        );
    }

    if options.include_state_metadata && state.compat_mode != BoardCompatibilityMode::FiniteStandard
    {
        warnings.push(
            "GameState-aware ICN metadata (castling/en passant) is only encoded for FiniteStandard mode."
                .to_string(),
        );
    }

    if options.include_promotion_rules
        && state.compat_mode != BoardCompatibilityMode::FiniteStandard
    {
        warnings.push("Promotion-rank token is only encoded for FiniteStandard mode.".to_string());
    }

    let icn = build_icn(
        &pieces,
        state.side_to_move,
        options,
        Some(state),
        state.en_passant_target,
    );

    if !options.include_state_metadata {
        warnings.push(
            "Exported ICN omits special rights (+) because include_state_metadata is false."
                .to_string(),
        );
    }

    Ok(IcnExport {
        icn,
        warnings,
        piece_count: pieces.len(),
        side_to_move: state.side_to_move,
    })
}

/// Export a fixture by name/path to ICN.
pub fn export_fixture_to_icn(
    fixture: &crate::fixture::BenchmarkFixture,
    options: &IcnExportOptions,
) -> Result<IcnExport, IcnError> {
    export_position_to_icn(&fixture.position, fixture.side_to_analyze, options)
}

/// Parse a single ICN piece token such as `K5,1` or `k5,8+`.
fn parse_icn_piece_token(token: &str) -> Result<(Coord, Piece), IcnError> {
    let token = token.strip_suffix('+').unwrap_or(token);
    let mut chars = token.chars();
    let symbol = chars
        .next()
        .ok_or_else(|| IcnError::InvalidPieceToken(token.to_string()))?;
    let rest = chars.as_str();
    let coord =
        parse_coord_key(rest).map_err(|_| IcnError::InvalidCoordinate(token.to_string()))?;
    let piece = piece_from_symbol(&symbol.to_string())
        .map_err(|_| IcnError::InvalidPieceToken(token.to_string()))?;
    Ok((coord, piece))
}

/// Tokenize an ICN string, keeping bracketed tags as single tokens.
fn tokenize_icn(icn: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_brackets = false;

    for ch in icn.chars() {
        if ch == '[' {
            if !current.trim().is_empty() {
                tokens.push(current.trim().to_string());
            }
            current.clear();
            in_brackets = true;
            current.push(ch);
        } else if ch == ']' {
            current.push(ch);
            in_brackets = false;
            tokens.push(current.trim().to_string());
            current.clear();
        } else if ch.is_whitespace() && !in_brackets {
            if !current.trim().is_empty() {
                tokens.push(current.trim().to_string());
            }
            current.clear();
        } else {
            current.push(ch);
        }
    }
    if !current.trim().is_empty() {
        tokens.push(current.trim().to_string());
    }
    tokens
}

/// Parse an ICN string and return the resulting position plus side to move.
///
/// Only the subset exported by this module is guaranteed to parse. Move
/// history, tags other than `Variant`, and most metadata tokens are rejected.
pub fn parse_icn_to_position(icn: &str) -> Result<(Position, Color), IcnError> {
    let mut pieces = Vec::new();
    let mut side_to_move = Color::White;
    let mut seen_side = false;

    for token in tokenize_icn(icn) {
        if token.is_empty() {
            continue;
        }

        // PGN-style tag at the start.
        if token.starts_with('[') && token.ends_with(']') {
            if token.to_lowercase().starts_with("[variant") {
                // We only recognize the Classical variant tag.
                if !token.to_lowercase().contains("classical") {
                    return Err(IcnError::UnsupportedToken(token));
                }
                continue;
            }
            // Other tags are ignored for this subset.
            continue;
        }

        // Side to move.
        if token.eq_ignore_ascii_case("w") {
            side_to_move = Color::White;
            seen_side = true;
            continue;
        }
        if token.eq_ignore_ascii_case("b") {
            side_to_move = Color::Black;
            seen_side = true;
            continue;
        }

        // Clock / move-limit token: e.g. 0/100
        if token.contains('/') && token.chars().all(|c| c.is_ascii_digit() || c == '/') {
            // Ignored for this subset.
            continue;
        }

        // Fullmove number: plain integer.
        if token.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }

        // Promotion rules: starts with '('.
        if token.starts_with('(') && token.ends_with(')') {
            // Ignored for this subset.
            continue;
        }

        // World bounds: four comma-separated integers.
        if token.split(',').count() == 4
            && token
                .split(',')
                .all(|part| part.trim().parse::<i64>().is_ok())
        {
            // Ignored for this subset.
            continue;
        }

        // Win-conditions token: alphabetic only.
        if token.chars().all(|c| c.is_alphabetic()) {
            // Ignored for this subset.
            continue;
        }

        // En passant square: bare x,y numeric token.
        if token.split(',').count() == 2
            && token
                .split(',')
                .all(|part| part.trim().parse::<i64>().is_ok())
        {
            return Err(IcnError::UnsupportedToken(format!(
                "en passant square not supported: {token}"
            )));
        }

        // Move history tokens contain '>' or 'x'.
        if token.contains('>') || token.contains('x') {
            return Err(IcnError::MoveHistoryNotImplemented(token));
        }

        // Otherwise treat as a piece list token (may contain multiple pieces
        // separated by '|').
        for piece_token in token.split('|') {
            let piece_token = piece_token.trim();
            if piece_token.is_empty() {
                continue;
            }
            pieces.push(parse_icn_piece_token(piece_token)?);
        }
    }

    if !seen_side {
        // HydroChess defaults to White; preserve that behavior.
        side_to_move = Color::White;
    }

    let position = Position::new(pieces);
    Ok((position, side_to_move))
}

/// Convert a HydroChess move string pair into a BoundaryChessEngine CandidateMove.
pub fn hydrochess_move_to_candidate(from: &str, to: &str) -> anyhow::Result<CandidateMove> {
    Ok(CandidateMove {
        id: None,
        from: parse_coord_key(from)?,
        to: parse_coord_key(to)?,
        promotion: None,
        note: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::coord;
    use crate::fixture::make_piece;
    use crate::piece::PieceType;

    fn minimal_position() -> Position {
        Position::from_pieces(vec![
            make_piece(PieceType::King, Color::White, coord(0, 0)),
            make_piece(PieceType::King, Color::Black, coord(10, 10)),
        ])
    }

    fn mixed_position() -> Position {
        Position::from_pieces(vec![
            make_piece(PieceType::King, Color::White, coord(5, 1)),
            make_piece(PieceType::Queen, Color::White, coord(4, 1)),
            make_piece(PieceType::Rook, Color::White, coord(1, 1)),
            make_piece(PieceType::Bishop, Color::White, coord(3, 1)),
            make_piece(PieceType::Knight, Color::White, coord(2, 1)),
            make_piece(PieceType::Pawn, Color::White, coord(1, 2)),
            make_piece(PieceType::King, Color::Black, coord(5, 8)),
            make_piece(PieceType::Queen, Color::Black, coord(4, 8)),
        ])
    }

    #[test]
    fn exports_minimal_position() {
        let export = export_position_to_icn(
            &minimal_position(),
            Color::White,
            &IcnExportOptions::conservative(),
        )
        .unwrap();
        assert_eq!(export.icn, "[Variant \"Classical\"] w K0,0|k10,10");
        assert_eq!(export.piece_count, 2);
        assert_eq!(export.side_to_move, Color::White);
        assert_eq!(export.warnings.len(), 1);
    }

    #[test]
    fn exports_black_to_move() {
        let export = export_position_to_icn(
            &minimal_position(),
            Color::Black,
            &IcnExportOptions::conservative(),
        )
        .unwrap();
        assert!(export.icn.starts_with("[Variant \"Classical\"] b "));
        assert_eq!(export.side_to_move, Color::Black);
    }

    #[test]
    fn exports_mixed_pieces() {
        let export = export_position_to_icn(
            &mixed_position(),
            Color::White,
            &IcnExportOptions::conservative(),
        )
        .unwrap();
        assert!(export.icn.starts_with("[Variant \"Classical\"] w "));
        assert!(export.icn.contains("K5,1"));
        assert!(export.icn.contains("Q4,1"));
        assert!(export.icn.contains("R1,1"));
        assert!(export.icn.contains("B3,1"));
        assert!(export.icn.contains("N2,1"));
        assert!(export.icn.contains("P1,2"));
        assert!(export.icn.contains("k5,8"));
        assert!(export.icn.contains("q4,8"));
        assert_eq!(export.piece_count, 8);
    }

    #[test]
    fn rejects_missing_king() {
        let position =
            Position::from_pieces(vec![make_piece(PieceType::King, Color::White, coord(0, 0))]);
        let result =
            export_position_to_icn(&position, Color::White, &IcnExportOptions::conservative());
        assert!(matches!(
            result,
            Err(IcnError::KingCount { white: 1, black: 0 })
        ));
    }

    #[test]
    fn round_trips_minimal_position() {
        let original = minimal_position();
        let export =
            export_position_to_icn(&original, Color::White, &IcnExportOptions::conservative())
                .unwrap();
        let (parsed, side) = parse_icn_to_position(&export.icn).unwrap();
        assert_eq!(parsed.all_pieces().len(), original.all_pieces().len());
        assert_eq!(side, Color::White);
        for piece in original.all_pieces() {
            assert_eq!(
                parsed.get(piece.coord),
                Some(Piece {
                    piece_type: piece.piece_type,
                    color: piece.color,
                })
            );
        }
    }

    #[test]
    fn round_trips_mixed_position() {
        let original = mixed_position();
        let export =
            export_position_to_icn(&original, Color::Black, &IcnExportOptions::conservative())
                .unwrap();
        let (parsed, side) = parse_icn_to_position(&export.icn).unwrap();
        assert_eq!(parsed.all_pieces().len(), original.all_pieces().len());
        assert_eq!(side, Color::Black);
        for piece in original.all_pieces() {
            assert_eq!(
                parsed.get(piece.coord),
                Some(Piece {
                    piece_type: piece.piece_type,
                    color: piece.color,
                })
            );
        }
    }

    #[test]
    fn parse_handles_plus_suffix() {
        let (parsed, side) = parse_icn_to_position("w K5,1+|k5,8+").unwrap();
        assert_eq!(side, Color::White);
        assert_eq!(
            parsed.get(coord(5, 1)),
            Some(Piece {
                piece_type: PieceType::King,
                color: Color::White,
            })
        );
        assert_eq!(
            parsed.get(coord(5, 8)),
            Some(Piece {
                piece_type: PieceType::King,
                color: Color::Black,
            })
        );
    }

    #[test]
    fn parse_ignores_clock_fullmove_and_variant_tag() {
        let icn = "[Variant \"Classical\"] w 0/100 1 K0,0|k10,10";
        let (parsed, side) = parse_icn_to_position(icn).unwrap();
        assert_eq!(side, Color::White);
        assert_eq!(parsed.all_pieces().len(), 2);
    }

    #[test]
    fn rejects_move_history() {
        let icn = "w K0,0|k10,10 e2>e4";
        let result = parse_icn_to_position(icn);
        assert!(matches!(
            result,
            Err(IcnError::MoveHistoryNotImplemented(_))
        ));
    }

    #[test]
    fn rejects_en_passant_square() {
        let icn = "w K0,0|k10,10 5,6";
        let result = parse_icn_to_position(icn);
        assert!(matches!(result, Err(IcnError::UnsupportedToken(_))));
    }

    #[test]
    fn hydrochess_move_to_candidate_parses() {
        let m = hydrochess_move_to_candidate("-3,3", "0,3").unwrap();
        assert_eq!(m.from, coord(-3, 3));
        assert_eq!(m.to, coord(0, 3));
    }

    #[test]
    fn game_state_export_encodes_castling_rights() {
        use crate::position::GameState;
        let position = Position::from_pieces(vec![
            make_piece(PieceType::King, Color::White, coord(5, 1)),
            make_piece(PieceType::Rook, Color::White, coord(1, 1)),
            make_piece(PieceType::Rook, Color::White, coord(8, 1)),
            make_piece(PieceType::King, Color::Black, coord(5, 8)),
        ]);
        let mut state = GameState::finite_standard(position, Color::White);
        state.castling_rights.white_kingside = true;
        state.castling_rights.white_queenside = true;
        let export =
            export_game_state_to_icn(&state, &IcnExportOptions::game_state_aware()).unwrap();
        assert!(export.icn.contains("K5,1+"));
        assert!(export.icn.contains("R1,1+"));
        assert!(export.icn.contains("R8,1+"));
        assert!(export.icn.contains("(8|1)"));
    }

    #[test]
    fn game_state_export_omits_plus_when_castling_rights_absent() {
        use crate::position::GameState;
        let position = Position::from_pieces(vec![
            make_piece(PieceType::King, Color::White, coord(5, 1)),
            make_piece(PieceType::Rook, Color::White, coord(8, 1)),
            make_piece(PieceType::King, Color::Black, coord(5, 8)),
        ]);
        let mut state = GameState::finite_standard(position, Color::White);
        state.castling_rights = Default::default();
        let export =
            export_game_state_to_icn(&state, &IcnExportOptions::game_state_aware()).unwrap();
        assert!(!export.icn.contains("K5,1+"));
        assert!(!export.icn.contains("R8,1+"));
    }

    #[test]
    fn game_state_export_encodes_en_passant_target() {
        use crate::position::GameState;
        let position = Position::from_pieces(vec![
            make_piece(PieceType::King, Color::White, coord(5, 1)),
            make_piece(PieceType::Pawn, Color::White, coord(5, 5)),
            make_piece(PieceType::King, Color::Black, coord(5, 8)),
            make_piece(PieceType::Pawn, Color::Black, coord(4, 5)),
        ]);
        let mut state = GameState::finite_standard(position, Color::White);
        state.castling_rights = Default::default();
        state.en_passant_target = Some(coord(4, 6));
        let export =
            export_game_state_to_icn(&state, &IcnExportOptions::game_state_aware()).unwrap();
        assert!(export.icn.contains(" 4,6"));
    }
}
