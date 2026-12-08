use crate::coord::{
    Coord, add_coord, chebyshev_distance, coord, coord_in_window, format_coord, sign,
    subtract_coord,
};
use crate::piece::{Color, PieceType, PlacedPiece};
use crate::position::Position;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default)]
pub struct AttackOptions {
    pub ignore_coord: Option<Coord>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AttackRay {
    pub attacker: Coord,
    pub attacker_type: PieceType,
    pub target: Coord,
    pub squares: Vec<Coord>,
    pub blocked_by: Option<Coord>,
}

pub const KNIGHT_DELTAS: [Coord; 8] = [
    Coord { x: -2, y: 1 },
    Coord { x: -1, y: 2 },
    Coord { x: 1, y: 2 },
    Coord { x: 2, y: 1 },
    Coord { x: -2, y: -1 },
    Coord { x: -1, y: -2 },
    Coord { x: 1, y: -2 },
    Coord { x: 2, y: -1 },
];

const ROOK_DIRECTIONS: [Coord; 4] = [
    Coord { x: 1, y: 0 },
    Coord { x: -1, y: 0 },
    Coord { x: 0, y: 1 },
    Coord { x: 0, y: -1 },
];

const BISHOP_DIRECTIONS: [Coord; 4] = [
    Coord { x: 1, y: 1 },
    Coord { x: -1, y: -1 },
    Coord { x: 1, y: -1 },
    Coord { x: -1, y: 1 },
];

pub fn slider_directions(piece_type: PieceType) -> Vec<Coord> {
    match piece_type {
        PieceType::Rook => ROOK_DIRECTIONS.to_vec(),
        PieceType::Bishop => BISHOP_DIRECTIONS.to_vec(),
        PieceType::Queen => ROOK_DIRECTIONS
            .iter()
            .chain(BISHOP_DIRECTIONS.iter())
            .copied()
            .collect(),
        _ => Vec::new(),
    }
}

pub fn path_clear(
    position: &Position,
    from: Coord,
    to: Coord,
    step: Coord,
    options: AttackOptions,
) -> bool {
    let mut cursor = add_coord(from, step);
    while cursor != to {
        if options.ignore_coord != Some(cursor) && position.has(cursor) {
            return false;
        }
        cursor = coord(cursor.x + step.x, cursor.y + step.y);
    }
    true
}

fn slider_step_if_attacks(piece_type: PieceType, from: Coord, target: Coord) -> Option<Coord> {
    let delta = subtract_coord(target, from);
    if delta.x == 0 && delta.y == 0 {
        return None;
    }

    let rook_aligned = delta.x == 0 || delta.y == 0;
    let bishop_aligned = delta.x.abs() == delta.y.abs();
    match piece_type {
        PieceType::Rook if rook_aligned => Some(coord(sign(delta.x), sign(delta.y))),
        PieceType::Bishop if bishop_aligned => Some(coord(sign(delta.x), sign(delta.y))),
        PieceType::Queen if rook_aligned || bishop_aligned => {
            Some(coord(sign(delta.x), sign(delta.y)))
        }
        _ => None,
    }
}

pub fn attacks_square(
    position: &Position,
    attacker: &PlacedPiece,
    target: Coord,
    options: AttackOptions,
) -> bool {
    if options.ignore_coord == Some(attacker.coord) || attacker.coord == target {
        return false;
    }

    let delta = subtract_coord(target, attacker.coord);
    match attacker.piece_type {
        PieceType::King => chebyshev_distance(attacker.coord, target) == 1,
        PieceType::Knight => KNIGHT_DELTAS.contains(&delta),
        PieceType::Pawn => {
            let forward = if attacker.color == Color::White {
                1
            } else {
                -1
            };
            delta.y == forward && (delta.x == 1 || delta.x == -1)
        }
        PieceType::Rook | PieceType::Bishop | PieceType::Queen => {
            let Some(step) = slider_step_if_attacks(attacker.piece_type, attacker.coord, target)
            else {
                return false;
            };
            path_clear(position, attacker.coord, target, step, options)
        }
    }
}

pub fn is_square_attacked_by(
    position: &Position,
    target: Coord,
    attacking_color: Color,
    options: AttackOptions,
) -> bool {
    position
        .pieces_by_color(attacking_color)
        .iter()
        .any(|attacker| attacks_square(position, attacker, target, options))
}

pub fn attack_rays_in_window(
    position: &Position,
    attacking_color: Color,
    window: crate::coord::AnalysisWindow,
) -> Vec<AttackRay> {
    let mut rays = Vec::new();
    for attacker in position.pieces_by_color(attacking_color) {
        let directions = slider_directions(attacker.piece_type);
        if directions.is_empty() {
            continue;
        }
        for direction in directions {
            let mut cursor = add_coord(attacker.coord, direction);
            let mut squares = Vec::new();
            let mut blocked_by = None;
            while coord_in_window(cursor, window) {
                squares.push(cursor);
                if position.has(cursor) {
                    blocked_by = Some(cursor);
                    break;
                }
                cursor = add_coord(cursor, direction);
            }
            if let Some(target) = squares.last().copied() {
                rays.push(AttackRay {
                    attacker: attacker.coord,
                    attacker_type: attacker.piece_type,
                    target,
                    squares,
                    blocked_by,
                });
            }
        }
    }
    rays.sort_by_key(|ray| (ray.attacker, ray.target));
    rays
}

pub fn attacked_by_explanations(
    position: &Position,
    target: Coord,
    attacking_color: Color,
) -> Vec<String> {
    position
        .pieces_by_color(attacking_color)
        .into_iter()
        .filter(|attacker| attacks_square(position, attacker, target, AttackOptions::default()))
        .map(|attacker| {
            format!(
                "{} {} at {} attacks {}",
                attacker.color,
                attacker.piece_type,
                format_coord(attacker.coord),
                format_coord(target)
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piece::{Color, Piece, PieceType};

    #[test]
    fn blocks_sliding_attacks_on_occupied_intermediate_squares() {
        let blocked = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
            (
                coord(0, 2),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::White,
                },
            ),
            (
                coord(0, 4),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(5, 5),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
        ]);
        let rook = blocked
            .pieces_by_color(Color::White)
            .into_iter()
            .find(|piece| piece.piece_type == PieceType::Rook)
            .unwrap();
        assert!(!path_clear(
            &blocked,
            coord(0, 0),
            coord(0, 4),
            coord(0, 1),
            AttackOptions::default()
        ));
        assert!(!attacks_square(
            &blocked,
            &rook,
            coord(0, 4),
            AttackOptions::default()
        ));
    }

    #[test]
    fn recognizes_unblocked_piece_attacks() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
            (
                coord(3, 3),
                Piece {
                    piece_type: PieceType::Bishop,
                    color: Color::White,
                },
            ),
            (
                coord(-2, -1),
                Piece {
                    piece_type: PieceType::Knight,
                    color: Color::White,
                },
            ),
            (
                coord(2, 2),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
            (
                coord(8, 8),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(0, 4),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
        ]);

        assert!(is_square_attacked_by(
            &position,
            coord(0, 4),
            Color::White,
            AttackOptions::default()
        ));
        assert!(!is_square_attacked_by(
            &position,
            coord(2, 1),
            Color::White,
            AttackOptions::default()
        ));
        assert!(!is_square_attacked_by(
            &position,
            coord(0, 0),
            Color::Black,
            AttackOptions::default()
        ));
        assert!(is_square_attacked_by(
            &position,
            coord(4, 4),
            Color::White,
            AttackOptions::default()
        ));
        assert!(!is_square_attacked_by(
            &position,
            coord(0, 4),
            Color::White,
            AttackOptions {
                ignore_coord: Some(coord(0, 0))
            }
        ));
        assert!(is_square_attacked_by(
            &position,
            coord(0, 1),
            Color::White,
            AttackOptions::default()
        ));
        assert!(is_square_attacked_by(
            &position,
            coord(1, 1),
            Color::Black,
            AttackOptions::default()
        ));
    }
}
