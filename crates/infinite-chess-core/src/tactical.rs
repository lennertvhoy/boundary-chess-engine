use crate::coord::{chebyshev_distance, format_coord};
use crate::piece::{Color, PieceType, opposite};
use crate::position::{CandidateMove, Position};
use crate::rays::{AttackOptions, attacks_square};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TacticalRiskLevel {
    None,
    Low,
    Medium,
    High,
}

impl TacticalRiskLevel {
    pub fn penalty(self) -> i32 {
        match self {
            TacticalRiskLevel::None => 0,
            TacticalRiskLevel::Low => 50,
            TacticalRiskLevel::Medium => 200,
            TacticalRiskLevel::High => 500,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TacticalRisk {
    pub level: TacticalRiskLevel,
    pub moved_piece_attacked: bool,
    pub attacker_count: usize,
    pub defender_count: usize,
    pub hanging_major_piece: bool,
    pub royal_collision: bool,
    pub reasons: Vec<String>,
}

impl TacticalRisk {
    pub fn none() -> Self {
        Self {
            level: TacticalRiskLevel::None,
            moved_piece_attacked: false,
            attacker_count: 0,
            defender_count: 0,
            hanging_major_piece: false,
            royal_collision: false,
            reasons: Vec::new(),
        }
    }
}

/// Assess tactical risk flags for a candidate move.
///
/// This is **not** a full static-exchange evaluation or a proof of tactical
/// safety. It is a set of simple, interpretable flags that warn when a move
/// lands a piece on an attacked/under-defended square, hangs a major piece,
/// or brings the king into illegal royal contact.
pub fn assess_tactical_risk(
    position: &Position,
    candidate_move: &CandidateMove,
    side_to_move: Color,
) -> TacticalRisk {
    let applied = position.apply_candidate_move(candidate_move, side_to_move);
    if !applied.semilegal {
        return TacticalRisk::none();
    }

    let Some(moved_piece) = applied.position.get(candidate_move.to) else {
        return TacticalRisk::none();
    };

    let defender = opposite(side_to_move);

    let attacker_count = count_attackers(&applied.position, candidate_move.to, defender);
    // Own pieces that attack the destination, excluding the moved piece that
    // now occupies the square.
    let defender_count = count_attackers(&applied.position, candidate_move.to, side_to_move);

    let moved_piece_attacked = attacker_count > 0 && defender_count == 0;

    let hanging_major_piece = moved_piece_attacked
        && matches!(
            moved_piece.piece_type,
            PieceType::Queen | PieceType::Rook | PieceType::Bishop
        );

    let royal_collision = moved_piece.piece_type == PieceType::King
        && applied
            .position
            .find_king(defender)
            .map(|king| chebyshev_distance(candidate_move.to, king.coord) == 1)
            .unwrap_or(false);

    let level = if hanging_major_piece || royal_collision {
        TacticalRiskLevel::High
    } else if moved_piece_attacked {
        TacticalRiskLevel::Medium
    } else if attacker_count > 0 {
        TacticalRiskLevel::Low
    } else {
        TacticalRiskLevel::None
    };

    let reasons = build_reasons(
        moved_piece.piece_type,
        candidate_move.to,
        attacker_count,
        defender_count,
        hanging_major_piece,
        royal_collision,
    );

    TacticalRisk {
        level,
        moved_piece_attacked,
        attacker_count,
        defender_count,
        hanging_major_piece,
        royal_collision,
        reasons,
    }
}

fn count_attackers(
    position: &Position,
    target: crate::coord::Coord,
    attacking_color: Color,
) -> usize {
    position
        .pieces_by_color(attacking_color)
        .iter()
        .filter(|piece| attacks_square(position, piece, target, AttackOptions::default()))
        .count()
}

fn build_reasons(
    piece_type: PieceType,
    target: crate::coord::Coord,
    attacker_count: usize,
    defender_count: usize,
    hanging_major_piece: bool,
    royal_collision: bool,
) -> Vec<String> {
    let mut reasons = Vec::new();
    if royal_collision {
        reasons.push(format!(
            "King ends adjacent to the enemy king at {}",
            format_coord(target)
        ));
    }
    if hanging_major_piece {
        let label = format!("{piece_type}");
        reasons.push(format!(
            "{} moved to attacked and undefended square {}",
            capitalize(&label),
            format_coord(target)
        ));
    } else if attacker_count > 0 && defender_count == 0 {
        reasons.push(format!(
            "Piece moved to attacked square {} with no defenders",
            format_coord(target)
        ));
    } else if attacker_count > 0 && defender_count > 0 {
        reasons.push(format!(
            "Piece moved to attacked square {} but is defended by {} piece(s)",
            format_coord(target),
            defender_count
        ));
    }
    reasons
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::coord;
    use crate::piece::{Color, Piece, PieceType};
    use crate::position::{CandidateMove, Position};

    #[test]
    fn safe_move_has_no_tactical_risk() {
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
                coord(-3, 3),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
        ]);
        let candidate = CandidateMove {
            id: None,
            from: coord(-3, 3),
            to: coord(-3, 4),
            promotion: None,
            note: None,
        };
        let risk = assess_tactical_risk(&position, &candidate, Color::White);
        assert_eq!(risk.level, TacticalRiskLevel::None);
        assert!(!risk.moved_piece_attacked);
        assert!(!risk.hanging_major_piece);
        assert!(!risk.royal_collision);
        assert!(risk.reasons.is_empty());
    }

    #[test]
    fn hanging_queen_is_high_risk() {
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
                coord(-3, 2),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
        ]);
        let candidate = CandidateMove {
            id: None,
            from: coord(-3, 2),
            to: coord(-1, 0),
            promotion: None,
            note: None,
        };
        let risk = assess_tactical_risk(&position, &candidate, Color::White);
        assert_eq!(risk.level, TacticalRiskLevel::High);
        assert!(risk.moved_piece_attacked);
        assert_eq!(risk.attacker_count, 1);
        assert_eq!(risk.defender_count, 0);
        assert!(risk.hanging_major_piece);
        assert!(!risk.royal_collision);
        assert!(!risk.reasons.is_empty());
    }

    #[test]
    fn defended_attacked_piece_is_low_risk() {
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
                coord(-3, 2),
                Piece {
                    piece_type: PieceType::Knight,
                    color: Color::White,
                },
            ),
            (
                coord(-1, 2),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
        ]);
        // Move the knight to a square attacked by the black king but defended
        // by the white rook on the same file.
        let candidate = CandidateMove {
            id: None,
            from: coord(-3, 2),
            to: coord(-1, 1),
            promotion: None,
            note: None,
        };
        let risk = assess_tactical_risk(&position, &candidate, Color::White);
        assert_eq!(risk.level, TacticalRiskLevel::Low);
        assert!(!risk.moved_piece_attacked);
        assert!(risk.attacker_count > 0);
        assert!(risk.defender_count > 0);
        assert!(!risk.hanging_major_piece);
    }

    #[test]
    fn royal_collision_is_high_risk() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(2, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
        ]);
        let candidate = CandidateMove {
            id: None,
            from: coord(2, 0),
            to: coord(1, 0),
            promotion: None,
            note: None,
        };
        let risk = assess_tactical_risk(&position, &candidate, Color::White);
        assert_eq!(risk.level, TacticalRiskLevel::High);
        assert!(risk.royal_collision);
        assert!(!risk.hanging_major_piece);
    }

    #[test]
    fn invalid_move_returns_none_level() {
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
        ]);
        let candidate = CandidateMove {
            id: None,
            from: coord(6, 6),
            to: coord(9, 9),
            promotion: None,
            note: None,
        };
        let risk = assess_tactical_risk(&position, &candidate, Color::White);
        assert_eq!(risk.level, TacticalRiskLevel::None);
    }
}
