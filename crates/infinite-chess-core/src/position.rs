use crate::coord::{
    Coord, chebyshev_distance, coord, coord_key, format_coord, gcd, subtract_coord,
};
use crate::piece::{
    Color, Piece, PieceType, PlacedPiece, format_piece, opposite, piece_from_symbol,
    symbol_from_piece,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CandidateMove {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub from: Coord,
    pub to: Coord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promotion: Option<PieceType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug)]
pub struct AppliedCandidate {
    pub position: Position,
    pub moved_piece: Option<Piece>,
    pub captured_piece: Option<Piece>,
    pub warnings: Vec<String>,
    pub semilegal: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pieces: BTreeMap<Coord, Piece>,
}

/// Castling rights for one position.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct CastlingRights {
    pub white_kingside: bool,
    pub white_queenside: bool,
    pub black_kingside: bool,
    pub black_queenside: bool,
}

/// Distinguishes finite-standard-board positions from unbounded/infinite-board research positions.
///
/// * `FiniteStandard` — an 8×8 Classical board with ranks 1..8 and files 1..8. Castling, en passant,
///   and promotion are meaningful and fully implemented.
/// * `InfiniteResearch` — a sparse coordinate map with no fixed board edge. Special rules that depend
///   on a known start rank or promotion rank are not globally defined; the engine rejects them rather
///   than guessing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BoardCompatibilityMode {
    #[default]
    InfiniteResearch,
    FiniteStandard,
}

/// A complete game state, extending [`Position`] with the metadata required for full rule legality.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct GameState {
    pub position: Position,
    pub side_to_move: Color,
    pub castling_rights: CastlingRights,
    pub en_passant_target: Option<Coord>,
    pub compat_mode: BoardCompatibilityMode,
    pub halfmove_clock: u32,
    pub fullmove_number: u32,
}

impl Position {
    pub fn new(pieces: impl IntoIterator<Item = (Coord, Piece)>) -> Self {
        Self {
            pieces: pieces.into_iter().collect(),
        }
    }

    pub fn from_pieces(pieces: impl IntoIterator<Item = PlacedPiece>) -> Self {
        Self::new(pieces.into_iter().map(|piece| {
            (
                piece.coord,
                Piece {
                    piece_type: piece.piece_type,
                    color: piece.color,
                },
            )
        }))
    }

    pub fn from_compact_icn(position: &str) -> anyhow::Result<Self> {
        let mut pieces = Vec::new();
        for raw_token in position
            .split('|')
            .map(str::trim)
            .filter(|token| !token.is_empty())
        {
            let token = raw_token.strip_suffix('+').unwrap_or(raw_token);
            let mut chars = token.chars();
            let symbol = chars
                .next()
                .ok_or_else(|| anyhow::anyhow!("Invalid compact position token: {raw_token}"))?;
            let rest = chars.as_str();
            let (x, y) = rest
                .split_once(',')
                .ok_or_else(|| anyhow::anyhow!("Invalid compact position token: {raw_token}"))?;
            pieces.push((
                coord(x.parse::<i64>()?, y.parse::<i64>()?),
                piece_from_symbol(&symbol.to_string())?,
            ));
        }
        Ok(Self::new(pieces))
    }

    pub fn get(&self, square: Coord) -> Option<Piece> {
        self.pieces.get(&square).copied()
    }

    pub fn has(&self, square: Coord) -> bool {
        self.pieces.contains_key(&square)
    }

    pub fn set(&mut self, square: Coord, piece: Piece) {
        self.pieces.insert(square, piece);
    }

    pub fn remove(&mut self, square: Coord) -> Option<Piece> {
        self.pieces.remove(&square)
    }

    pub fn all_pieces(&self) -> Vec<PlacedPiece> {
        self.pieces
            .iter()
            .map(|(coord, piece)| PlacedPiece {
                piece_type: piece.piece_type,
                color: piece.color,
                coord: *coord,
            })
            .collect()
    }

    pub fn pieces_by_color(&self, color: Color) -> Vec<PlacedPiece> {
        self.all_pieces()
            .into_iter()
            .filter(|piece| piece.color == color)
            .collect()
    }

    pub fn find_king(&self, color: Color) -> anyhow::Result<PlacedPiece> {
        self.pieces_by_color(color)
            .into_iter()
            .find(|piece| piece.piece_type == PieceType::King)
            .ok_or_else(|| anyhow::anyhow!("No {color} king in position"))
    }

    pub fn to_compact_icn(&self) -> String {
        self.all_pieces()
            .iter()
            .map(|piece| {
                format!(
                    "{}{}",
                    symbol_from_piece(Piece {
                        piece_type: piece.piece_type,
                        color: piece.color,
                    }),
                    coord_key(piece.coord)
                )
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    pub fn apply_candidate_move(
        &self,
        move_: &CandidateMove,
        side_to_move: Color,
    ) -> AppliedCandidate {
        let mut next = self.clone();
        let moving_piece = next.get(move_.from);

        let Some(moving_piece) = moving_piece else {
            return AppliedCandidate {
                position: next,
                moved_piece: None,
                captured_piece: None,
                warnings: vec![format!("No piece at {}.", format_coord(move_.from))],
                semilegal: false,
            };
        };

        if moving_piece.color != side_to_move {
            return AppliedCandidate {
                position: next,
                moved_piece: Some(moving_piece),
                captured_piece: None,
                warnings: vec![format!(
                    "Piece at {} is {}, not {}.",
                    format_coord(move_.from),
                    moving_piece.color,
                    side_to_move
                )],
                semilegal: false,
            };
        }

        let destination = next.get(move_.to);
        if destination.is_some_and(|piece| piece.color == side_to_move) {
            return AppliedCandidate {
                position: next,
                moved_piece: Some(moving_piece),
                captured_piece: destination,
                warnings: vec![format!(
                    "Destination {} is occupied by a friendly piece.",
                    format_coord(move_.to)
                )],
                semilegal: false,
            };
        }
        if destination.is_some_and(|piece| piece.piece_type == PieceType::King) {
            return AppliedCandidate {
                position: next,
                moved_piece: Some(moving_piece),
                captured_piece: destination,
                warnings: vec![format!(
                    "Candidate {}>{} captures a king; this prototype does not model royal-capture moves as legal chess moves.",
                    format_coord(move_.from),
                    format_coord(move_.to)
                )],
                semilegal: false,
            };
        }

        if let Some(warning) =
            self.validate_basic_movement(move_.from, move_.to, moving_piece, destination)
        {
            return AppliedCandidate {
                position: next,
                moved_piece: Some(moving_piece),
                captured_piece: destination,
                warnings: vec![warning],
                semilegal: false,
            };
        }

        let final_rank = if moving_piece.color == Color::White {
            8
        } else {
            1
        };
        let is_pawn_promotion =
            moving_piece.piece_type == PieceType::Pawn && move_.to.y == final_rank;
        if let Some(promotion_piece) = move_.promotion {
            if !matches!(
                promotion_piece,
                PieceType::Queen | PieceType::Rook | PieceType::Bishop | PieceType::Knight
            ) {
                return AppliedCandidate {
                    position: next,
                    moved_piece: Some(moving_piece),
                    captured_piece: destination,
                    warnings: vec![format!(
                        "Invalid promotion piece {promotion_piece} for move {}>{}.",
                        format_coord(move_.from),
                        format_coord(move_.to)
                    )],
                    semilegal: false,
                };
            }
            if !is_pawn_promotion {
                return AppliedCandidate {
                    position: next,
                    moved_piece: Some(moving_piece),
                    captured_piece: destination,
                    warnings: vec![format!(
                        "Promotion piece supplied for non-promoting move {}>{}.",
                        format_coord(move_.from),
                        format_coord(move_.to)
                    )],
                    semilegal: false,
                };
            }
        } else if is_pawn_promotion {
            // A pawn arriving on a promotion rank without an explicit choice is
            // rejected, never silently converted (see ICE-010): promotion rules
            // are not globally defined on the unbounded board, and even under
            // FiniteStandard the generated candidate set always supplies an
            // explicit piece.
            return AppliedCandidate {
                position: next,
                moved_piece: Some(moving_piece),
                captured_piece: destination,
                warnings: vec![format!(
                    "Pawn reached the promotion rank at {} but no promotion piece was supplied; the engine does not silently choose one.",
                    format_coord(move_.to)
                )],
                semilegal: false,
            };
        }

        let captured_piece = destination;
        next.remove(move_.from);
        next.remove(move_.to);
        let placed_piece = match (is_pawn_promotion, move_.promotion) {
            (true, Some(promotion_piece)) => Piece {
                piece_type: promotion_piece,
                color: moving_piece.color,
            },
            _ => moving_piece,
        };
        next.set(move_.to, placed_piece);

        AppliedCandidate {
            position: next,
            moved_piece: Some(moving_piece),
            captured_piece,
            warnings: Vec::new(),
            semilegal: true,
        }
    }

    fn validate_basic_movement(
        &self,
        from: Coord,
        to: Coord,
        moving_piece: Piece,
        destination: Option<Piece>,
    ) -> Option<String> {
        let delta = subtract_coord(to, from);
        if delta.x == 0 && delta.y == 0 {
            return Some("Candidate has identical source and destination.".to_string());
        }

        match moving_piece.piece_type {
            PieceType::King => {
                if chebyshev_distance(from, to) == 1 {
                    None
                } else {
                    Some(format!(
                        "King cannot move from {} to {} in one step.",
                        format_coord(from),
                        format_coord(to)
                    ))
                }
            }
            PieceType::Knight => {
                let (ax, ay) = (delta.x.abs(), delta.y.abs());
                if (ax == 1 && ay == 2) || (ax == 2 && ay == 1) {
                    None
                } else {
                    Some(format!(
                        "Knight cannot move from {} to {}.",
                        format_coord(from),
                        format_coord(to)
                    ))
                }
            }
            PieceType::Pawn => {
                let forward = if moving_piece.color == Color::White {
                    1
                } else {
                    -1
                };
                let start_rank = if moving_piece.color == Color::White {
                    2
                } else {
                    7
                };
                let one_forward = delta.x == 0 && delta.y == forward && destination.is_none();
                if one_forward {
                    return None;
                }
                let two_forward = delta.x == 0
                    && delta.y == forward * 2
                    && from.y == start_rank
                    && destination.is_none()
                    && !self.has(coord(from.x, from.y + forward));
                if two_forward {
                    return None;
                }
                let capture = (delta.x == 1 || delta.x == -1)
                    && delta.y == forward
                    && destination.is_some_and(|piece| piece.color != moving_piece.color);
                if capture {
                    None
                } else {
                    Some(format!(
                        "Pawn candidate {}>{} is not a basic pawn move.",
                        format_coord(from),
                        format_coord(to)
                    ))
                }
            }
            PieceType::Rook | PieceType::Bishop | PieceType::Queen => {
                let ax = delta.x.abs();
                let ay = delta.y.abs();
                let rook_aligned = delta.x == 0 || delta.y == 0;
                let bishop_aligned = ax == ay;
                let valid_slider = match moving_piece.piece_type {
                    PieceType::Rook => rook_aligned,
                    PieceType::Bishop => bishop_aligned,
                    PieceType::Queen => rook_aligned || bishop_aligned,
                    _ => false,
                };
                if !valid_slider {
                    return Some(format!(
                        "{} cannot move from {} to {} by its basic movement.",
                        moving_piece.piece_type,
                        format_coord(from),
                        format_coord(to)
                    ));
                }
                let divisor = gcd(delta.x, delta.y);
                let step = coord(delta.x / divisor, delta.y / divisor);
                let mut cursor = coord(from.x + step.x, from.y + step.y);
                while cursor != to {
                    if self.has(cursor) {
                        return Some(format!(
                            "Slider path from {} to {} is blocked at {}.",
                            format_coord(from),
                            format_coord(to),
                            format_coord(cursor)
                        ));
                    }
                    cursor = coord(cursor.x + step.x, cursor.y + step.y);
                }
                None
            }
        }
    }
}

impl GameState {
    /// Starting squares used to validate castling rights in `FiniteStandard` mode.
    pub const WHITE_KING_START: Coord = Coord { x: 5, y: 1 };
    pub const BLACK_KING_START: Coord = Coord { x: 5, y: 8 };
    pub const WHITE_KINGSIDE_ROOK_START: Coord = Coord { x: 8, y: 1 };
    pub const WHITE_QUEENSIDE_ROOK_START: Coord = Coord { x: 1, y: 1 };
    pub const BLACK_KINGSIDE_ROOK_START: Coord = Coord { x: 8, y: 8 };
    pub const BLACK_QUEENSIDE_ROOK_START: Coord = Coord { x: 1, y: 8 };

    /// Create a new game state from a position and side to move.
    pub fn new(position: Position, side_to_move: Color) -> Self {
        Self {
            position,
            side_to_move,
            castling_rights: CastlingRights::default(),
            en_passant_target: None,
            compat_mode: BoardCompatibilityMode::InfiniteResearch,
            halfmove_clock: 0,
            fullmove_number: 1,
        }
    }

    /// Create a finite-standard-board game state with the usual castling rights.
    pub fn finite_standard(position: Position, side_to_move: Color) -> Self {
        Self {
            position,
            side_to_move,
            castling_rights: CastlingRights {
                white_kingside: true,
                white_queenside: true,
                black_kingside: true,
                black_queenside: true,
            },
            en_passant_target: None,
            compat_mode: BoardCompatibilityMode::FiniteStandard,
            halfmove_clock: 0,
            fullmove_number: 1,
        }
    }

    /// Apply a move to this state and return the resulting state.
    ///
    /// The move is assumed to be legal for the current side to move; this routine performs the
    /// mechanical state update (piece movement, castling rook movement, en-passant capture,
    /// promotion, rights update, clocks).
    ///
    /// # Errors
    ///
    /// Returns an error if there is no piece on `move_.from` or if the move cannot be reconciled
    /// with the current state.
    pub fn apply_move(&self, move_: &CandidateMove) -> anyhow::Result<Self> {
        let mut next = self.clone();
        let moving = next
            .position
            .get(move_.from)
            .ok_or_else(|| anyhow::anyhow!("No piece at {}.", format_coord(move_.from)))?;
        if moving.color != self.side_to_move {
            anyhow::bail!(
                "It is {} to move, but the piece at {} is {}.",
                self.side_to_move,
                format_coord(move_.from),
                moving.color
            );
        }

        let delta = subtract_coord(move_.to, move_.from);

        // Castling: king moves two squares horizontally; the rook must also be relocated.
        if moving.piece_type == PieceType::King && delta.y == 0 && delta.x.abs() == 2 {
            let (rook_from, rook_to) = if moving.color == Color::White && delta.x > 0 {
                (Self::WHITE_KINGSIDE_ROOK_START, coord(6, 1))
            } else if moving.color == Color::White && delta.x < 0 {
                (Self::WHITE_QUEENSIDE_ROOK_START, coord(4, 1))
            } else if moving.color == Color::Black && delta.x > 0 {
                (Self::BLACK_KINGSIDE_ROOK_START, coord(6, 8))
            } else {
                (Self::BLACK_QUEENSIDE_ROOK_START, coord(4, 8))
            };
            let rook = next.position.get(rook_from).ok_or_else(|| {
                anyhow::anyhow!("Castling rook missing at {}.", format_coord(rook_from))
            })?;
            if rook.piece_type != PieceType::Rook || rook.color != moving.color {
                anyhow::bail!(
                    "Piece at {} is not the {} castling rook.",
                    format_coord(rook_from),
                    moving.color
                );
            }
            next.position.remove(move_.from);
            next.position.remove(rook_from);
            next.position.set(move_.to, moving);
            next.position.set(rook_to, rook);
        } else if moving.piece_type == PieceType::Pawn
            && (delta.x == 1 || delta.x == -1)
            && self.en_passant_target == Some(move_.to)
            && next.position.get(move_.to).is_none()
        {
            // En passant: the captured pawn sits on the square behind the destination.
            let captured_square = coord(move_.to.x, move_.from.y);
            let captured = next.position.get(captured_square).ok_or_else(|| {
                anyhow::anyhow!(
                    "En-passant capture missing victim at {}.",
                    format_coord(captured_square)
                )
            })?;
            if captured.piece_type != PieceType::Pawn || captured.color == moving.color {
                anyhow::bail!(
                    "Invalid en-passant victim at {}.",
                    format_coord(captured_square)
                );
            }
            next.position.remove(move_.from);
            next.position.remove(captured_square);
            let placed = if let Some(promotion) = move_.promotion {
                Piece {
                    piece_type: promotion,
                    color: moving.color,
                }
            } else {
                moving
            };
            next.position.set(move_.to, placed);
        } else {
            let applied = next.position.apply_candidate_move(move_, self.side_to_move);
            if !applied.semilegal {
                anyhow::bail!(
                    "Move {}>{} is not semilegal: {}",
                    format_coord(move_.from),
                    format_coord(move_.to),
                    applied.warnings.join("; ")
                );
            }
            next.position = applied.position;
        }

        // Update castling rights.
        if moving.piece_type == PieceType::King {
            if moving.color == Color::White {
                next.castling_rights.white_kingside = false;
                next.castling_rights.white_queenside = false;
            } else {
                next.castling_rights.black_kingside = false;
                next.castling_rights.black_queenside = false;
            }
        }
        if moving.piece_type == PieceType::Rook {
            if move_.from == Self::WHITE_KINGSIDE_ROOK_START {
                next.castling_rights.white_kingside = false;
            } else if move_.from == Self::WHITE_QUEENSIDE_ROOK_START {
                next.castling_rights.white_queenside = false;
            } else if move_.from == Self::BLACK_KINGSIDE_ROOK_START {
                next.castling_rights.black_kingside = false;
            } else if move_.from == Self::BLACK_QUEENSIDE_ROOK_START {
                next.castling_rights.black_queenside = false;
            }
        }
        // A rook capture on its starting square also removes the right.
        let captured_start = match move_.to {
            square if square == Self::WHITE_KINGSIDE_ROOK_START => Some((Color::White, true)),
            square if square == Self::WHITE_QUEENSIDE_ROOK_START => Some((Color::White, false)),
            square if square == Self::BLACK_KINGSIDE_ROOK_START => Some((Color::Black, true)),
            square if square == Self::BLACK_QUEENSIDE_ROOK_START => Some((Color::Black, false)),
            _ => None,
        };
        if let Some((color, kingside)) = captured_start {
            if kingside && color == Color::White {
                next.castling_rights.white_kingside = false;
            } else if !kingside && color == Color::White {
                next.castling_rights.white_queenside = false;
            } else if kingside && color == Color::Black {
                next.castling_rights.black_kingside = false;
            } else {
                next.castling_rights.black_queenside = false;
            }
        }

        // Update en-passant target.
        let forward = if moving.color == Color::White { 1 } else { -1 };
        let two_step =
            moving.piece_type == PieceType::Pawn && delta.x == 0 && delta.y == 2 * forward;
        next.en_passant_target = if two_step {
            Some(coord(move_.from.x, move_.from.y + forward))
        } else {
            None
        };

        // Update clocks and side to move.
        let is_capture = self.position.get(move_.to).is_some()
            || (moving.piece_type == PieceType::Pawn
                && self.en_passant_target == Some(move_.to)
                && delta.x != 0);
        if moving.piece_type == PieceType::Pawn || is_capture {
            next.halfmove_clock = 0;
        } else {
            next.halfmove_clock += 1;
        }
        if self.side_to_move == Color::Black {
            next.fullmove_number += 1;
        }
        next.side_to_move = opposite(self.side_to_move);

        Ok(next)
    }
}

/// Canonical, presentation-independent move identity.
///
/// Two moves are the same chess move if and only if they share `from`, `to`,
/// and `promotion`. Fixture IDs, notes, and display labels are presentation
/// metadata and are deliberately excluded; comparisons must never use them.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct MoveKey {
    pub from: Coord,
    pub to: Coord,
    pub promotion: Option<PieceType>,
}

impl MoveKey {
    pub fn new(from: Coord, to: Coord, promotion: Option<PieceType>) -> Self {
        Self {
            from,
            to,
            promotion,
        }
    }

    /// Stable display form of the canonical key: "x0,y0>x1,y1" with an
    /// optional "=piece" promotion suffix. This is a rendering of the key for
    /// reports, not an identity substitute.
    pub fn display(&self) -> String {
        let promotion = self
            .promotion
            .map(|piece| format!("={piece}"))
            .unwrap_or_default();
        format!(
            "{}>{}{}",
            format_coord(self.from),
            format_coord(self.to),
            promotion
        )
    }
}

impl CandidateMove {
    pub fn label(&self) -> String {
        self.id
            .clone()
            .unwrap_or_else(|| format!("{}>{}", format_coord(self.from), format_coord(self.to)))
    }

    /// Canonical identity of this move; independent of `id` and `note`.
    pub fn canonical_key(&self) -> MoveKey {
        MoveKey {
            from: self.from,
            to: self.to,
            promotion: self.promotion,
        }
    }
}

pub fn describe_move_piece(
    position: &Position,
    move_: &CandidateMove,
    side_to_analyze: Color,
) -> String {
    position
        .get(move_.from)
        .map(format_piece)
        .unwrap_or_else(|| format!("{side_to_analyze} piece"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(id: Option<&str>, from: (i64, i64), to: (i64, i64)) -> CandidateMove {
        CandidateMove {
            id: id.map(str::to_string),
            from: coord(from.0, from.1),
            to: coord(to.0, to.1),
            promotion: None,
            note: None,
        }
    }

    #[test]
    fn canonical_key_ignores_presentation_metadata() {
        let named = candidate(Some("rook-sac-adjacent"), (0, 0), (0, 5));
        let mut renamed = named.clone();
        renamed.id = Some("totally-different-id".to_string());
        renamed.note = Some("different note".to_string());
        assert_eq!(named.canonical_key(), renamed.canonical_key());

        let unnamed = candidate(None, (0, 0), (0, 5));
        assert_eq!(named.canonical_key(), unnamed.canonical_key());
    }

    #[test]
    fn canonical_key_distinguishes_geometry_and_promotion() {
        let a = candidate(None, (0, 0), (0, 5));
        let b = candidate(None, (0, 0), (0, 6));
        assert_ne!(a.canonical_key(), b.canonical_key());

        let mut promoted = candidate(None, (0, 6), (0, 7));
        promoted.promotion = Some(PieceType::Knight);
        let plain = candidate(None, (0, 6), (0, 7));
        assert_ne!(promoted.canonical_key(), plain.canonical_key());
        assert_eq!(
            promoted.canonical_key(),
            MoveKey::new(coord(0, 6), coord(0, 7), Some(PieceType::Knight))
        );
    }

    #[test]
    fn canonical_keys_are_ordered_and_hashable_for_maps() {
        use std::collections::BTreeSet;
        let mut keys = BTreeSet::new();
        keys.insert(candidate(Some("a"), (1, 2), (3, 4)).canonical_key());
        keys.insert(candidate(Some("b"), (1, 2), (3, 4)).canonical_key());
        keys.insert(candidate(None, (-5, -7), (0, 0)).canonical_key());
        assert_eq!(keys.len(), 2);
    }

    #[test]
    fn key_display_renders_coordinates_with_optional_promotion() {
        assert_eq!(
            MoveKey::new(coord(-3, 4), coord(12, -9), None).display(),
            "-3,4>12,-9"
        );
        assert_eq!(
            MoveKey::new(coord(0, 6), coord(0, 7), Some(PieceType::Queen)).display(),
            "0,6>0,7=queen"
        );
    }

    fn apply(
        pieces: &[(i64, i64, PieceType, Color)],
        from: (i64, i64),
        to: (i64, i64),
        promotion: Option<PieceType>,
    ) -> AppliedCandidate {
        let position = Position::new(pieces.iter().map(|(x, y, piece_type, color)| {
            (
                coord(*x, *y),
                Piece {
                    piece_type: *piece_type,
                    color: *color,
                },
            )
        }));
        let move_ = CandidateMove {
            id: None,
            from: coord(from.0, from.1),
            to: coord(to.0, to.1),
            promotion,
            note: None,
        };
        let side = position.get(move_.from).map(|p| p.color).unwrap();
        position.apply_candidate_move(&move_, side)
    }

    #[test]
    fn pawn_arriving_on_promotion_rank_without_choice_is_rejected() {
        let applied = apply(
            &[
                (0, 7, PieceType::Pawn, Color::White),
                (10, 10, PieceType::King, Color::White),
                (0, 0, PieceType::King, Color::Black),
            ],
            (0, 7),
            (0, 8),
            None,
        );
        assert!(!applied.semilegal);
        assert!(
            applied.warnings[0].contains("no promotion piece"),
            "warning should explain the rejection: {:?}",
            applied.warnings
        );
        assert_eq!(
            applied.position.get(coord(0, 7)).unwrap().piece_type,
            PieceType::Pawn,
            "the board must be unchanged"
        );
        assert!(
            applied.position.get(coord(0, 8)).is_none(),
            "the pawn must not be silently converted and moved"
        );

        let mirrored = apply(
            &[
                (5, 2, PieceType::Pawn, Color::Black),
                (10, 10, PieceType::King, Color::White),
                (-3, -3, PieceType::King, Color::Black),
            ],
            (5, 2),
            (5, 1),
            None,
        );
        assert!(!mirrored.semilegal);
    }

    #[test]
    fn explicit_promotion_choices_still_apply() {
        for piece_type in [
            PieceType::Queen,
            PieceType::Rook,
            PieceType::Bishop,
            PieceType::Knight,
        ] {
            let applied = apply(
                &[
                    (0, 7, PieceType::Pawn, Color::White),
                    (10, 10, PieceType::King, Color::White),
                    (0, 0, PieceType::King, Color::Black),
                ],
                (0, 7),
                (0, 8),
                Some(piece_type),
            );
            assert!(applied.semilegal, "{piece_type:?} promotion should apply");
            assert_eq!(
                applied.position.get(coord(0, 8)).unwrap().piece_type,
                piece_type
            );
        }
    }

    #[test]
    fn non_promoting_pawn_moves_are_unaffected_by_promotion_checks() {
        let applied = apply(
            &[
                (0, 5, PieceType::Pawn, Color::White),
                (10, 10, PieceType::King, Color::White),
                (0, 0, PieceType::King, Color::Black),
            ],
            (0, 5),
            (0, 6),
            None,
        );
        assert!(applied.semilegal);
        assert_eq!(
            applied.position.get(coord(0, 6)).unwrap().piece_type,
            PieceType::Pawn
        );
    }
}
