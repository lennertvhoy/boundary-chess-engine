//! Certified escape topology oracle for finite Infinite Chess positions.
//!
//! Replaces the window-clipped BFS heuristic in [`crate::escape_topology`] with
//! a tri-state certificate carrying typed proof witnesses:
//! [`EscapeCertificate::FiniteStaticComponent`],
//! [`EscapeCertificate::InfiniteStaticRayEscape`],
//! or [`EscapeCertificate::Unknown`].
//!
//! ## Semantic Contract — Static Attack Topology
//!
//! The oracle operates under a declared model identified by
//! [`TopologyModel::StaticAttacksPermanentObstaclesV1`]:
//!
//! - **Pieces are permanent obstacles.** The king cannot capture enemy pieces
//!   or move through friendly pieces. All occupied squares (except the king's
//!   own starting square) are impassable throughout the BFS.
//! - **Attacks are static.** The attack set is computed once from the original
//!   position with the defender king removed as a blocker (X-ray conservative).
//!   It does not change as the king moves.
//! - **The BFS state is a square coordinate.** Because the board never changes,
//!   square-only visited-set deduplication is sound: all paths to the same
//!   square see the identical attack set.
//!
//! **This is NOT a chess-strength cage proof.** `FiniteStaticComponent` means
//! the king's connected component of empty, statically safe squares is finite
//! when all pieces are treated as permanent obstacles. It does not account for
//! captures, piece movement, pins, or tactical sequences. Any evaluation,
//! benchmark, or documentation that shortens this to "caged" is misusing the
//! certificate.
//!
//! ## Proof Architecture
//!
//! ### FiniteStaticComponent — `ExhaustedBoundedComponent`
//!
//! The BFS visits every empty, unattacked square reachable from the king via
//! king moves within the critical region. If the BFS exhausts without reaching
//! the boundary, the reachable safe component is provably finite: no more
//! adjacent safe square exists.
//!
//! ### InfiniteStaticRayEscape — `InfiniteSafeRay`
//!
//! The BFS reaches an exit square E on the critical-region boundary. From E,
//! we verify that at least one **outward cardinal direction** D yields an
//! escape ray R = {E + k·D : k ≥ 1} that no enemy piece can attack.
//!
//! The verification has two phases:
//!
//! 1. **Non-slider horizon** (`non_slider_horizon`): squares on R within
//!    attack range of enemy knights (range 2), kings (range 1), or pawns
//!    (range 1) are individually checked via `is_square_attacked_by`.
//!    Because the critical region has margin ≥ 2, the exit square is at least
//!    margin squares from every piece, so the first ray square is at distance
//!    margin + 1 ≥ 3 > 2 from every piece. Thus `non_slider_horizon` is
//!    always 0 in practice, but is computed explicitly per certificate.
//!
//! 2. **Slider elimination** (`sliders_eliminated`): for every enemy slider,
//!    we geometrically determine whether its ray can intersect any square on R
//!    and, if so, whether the ray is unobstructed to that intersection:
//!    - **Rook/Queen orthogonal:** checks whether the slider attacks the first
//!      ray square. If it does, the entire ray is blocked; if not, the slider
//!      cannot attack any ray square.
//!    - **Bishop/Queen diagonal:** computes the lattice intersection of each
//!      diagonal with R and checks whether the slider's ray reaches it.
//!
//! If all sliders are eliminated, the ray is safe to infinity.
//!
//! ### Unknown
//!
//! - `BudgetExhausted`: BFS exceeded the node budget.
//! - `BoundaryReachUncertified`: BFS reached the boundary but no outward
//!   direction passed ray verification. This indicates a limitation of the
//!   straight-line proof system, not necessarily that escape is impossible.

use crate::coord::{
    AnalysisWindow, Coord, KING_DELTAS, add_coord, chebyshev_distance, coord, coord_in_window,
    coord_key,
};
use crate::piece::{Color, PieceType, PlacedPiece, opposite};
use crate::position::Position;
use crate::rays::{AttackOptions, attacks_square, is_square_attacked_by};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

// ── Public types ───────────────────────────────────────────────────────────

/// Identifies the semantic model under which the certificate is valid.
///
/// Every certificate carries this so consumers cannot accidentally treat
/// a static-topology result as a chess-strength cage proof.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TopologyModel {
    /// Static attacks, permanent obstacles. Pieces do not move, are not
    /// captured, and the attack set is computed once with the defender king
    /// removed as a blocker.
    #[serde(rename = "static-attacks-permanent-obstacles-v1")]
    StaticAttacksPermanentObstaclesV1,
}

/// Configuration for the escape certificate oracle.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EscapeCertificateConfig {
    /// Margin added to the piece bounding box to form the critical region.
    ///
    /// Must be ≥ 2 so that all finite-range attacks (knight at Chebyshev
    /// distance 2, pawn/king at distance 1) are contained within the critical
    /// region and cannot reach the escape ray.
    pub margin: i64,

    /// Maximum BFS nodes before returning [`EscapeCertificate::Unknown`].
    pub node_budget: usize,
}

impl Default for EscapeCertificateConfig {
    fn default() -> Self {
        Self {
            margin: 3,
            node_budget: 100_000,
        }
    }
}

/// Identifies the proof rule used to certify a non-`Unknown` outcome.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "rule", rename_all = "kebab-case")]
pub enum ProofRule {
    /// BFS exhausted within the critical region; the safe component is provably
    /// finite because no adjacent unvisited safe square exists.
    ExhaustedBoundedComponent,

    /// From the exit square, a straight-line ray in `direction` was verified
    /// free of all enemy attacks to infinity.
    InfiniteSafeRay {
        direction: Coord,
        /// Number of ray squares from the exit that fall within non-slider
        /// attack range and were individually checked. Always 0 when
        /// margin ≥ 2, but computed explicitly per certificate.
        non_slider_horizon: usize,
        /// Number of enemy sliders geometrically checked and ruled out.
        sliders_eliminated: usize,
    },
}

/// Why the oracle returned [`EscapeCertificate::Unknown`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnknownReason {
    /// BFS exceeded the node budget before exhausting or reaching the boundary.
    BudgetExhausted,

    /// BFS reached the critical-region boundary but no outward escape ray
    /// could be certified via [`ProofRule::InfiniteSafeRay`].
    BoundaryReachUncertified,
}

/// Certified escape topology for the defending king in a finite position.
///
/// Every variant carries a [`TopologyModel`] so the semantic contract is
/// impossible to overlook in serialized output.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
pub enum EscapeCertificate {
    /// The king's connected component of empty, statically safe squares is
    /// provably finite under [`TopologyModel::StaticAttacksPermanentObstaclesV1`].
    ///
    /// The component is rooted at the defender king's own square, which is a
    /// member by definition and exempt from destination-safety (a defender
    /// that is statically in check still has a well-defined reachable safe
    /// region). All other member squares are unoccupied and statically safe.
    FiniteStaticComponent {
        model: TopologyModel,
        defender: Color,
        king: Coord,
        proof_rule: ProofRule,
        component_size: usize,
        /// Up to 64 component squares for evidence and inspection.
        component_sample: Vec<Coord>,
        /// Unsafe or occupied squares adjacent to the component (boundary).
        boundary_squares: Vec<Coord>,
        critical_region: AnalysisWindow,
    },

    /// The king can provably reach infinity along a certified escape ray
    /// under [`TopologyModel::StaticAttacksPermanentObstaclesV1`].
    InfiniteStaticRayEscape {
        model: TopologyModel,
        defender: Color,
        king: Coord,
        proof_rule: ProofRule,
        /// Concrete path from the king to the exit square (BFS witness).
        escape_path: Vec<Coord>,
        exit_square: Coord,
        critical_region: AnalysisWindow,
    },

    /// The oracle could not certify the position.
    Unknown {
        model: TopologyModel,
        defender: Color,
        king: Coord,
        reason: UnknownReason,
        visited: usize,
        budget: usize,
        critical_region: AnalysisWindow,
    },
}

impl EscapeCertificate {
    pub fn is_finite_static_component(&self) -> bool {
        matches!(self, Self::FiniteStaticComponent { .. })
    }

    pub fn is_infinite_static_ray_escape(&self) -> bool {
        matches!(self, Self::InfiniteStaticRayEscape { .. })
    }

    pub fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown { .. })
    }
}

// ── Internal helpers ───────────────────────────────────────────────────────

fn compute_critical_region(position: &Position, margin: i64) -> Option<AnalysisWindow> {
    let pieces = position.all_pieces();
    if pieces.is_empty() {
        return None;
    }
    let min_x = pieces.iter().map(|p| p.coord.x).min().unwrap() - margin;
    let max_x = pieces.iter().map(|p| p.coord.x).max().unwrap() + margin;
    let min_y = pieces.iter().map(|p| p.coord.y).min().unwrap() - margin;
    let max_y = pieces.iter().map(|p| p.coord.y).max().unwrap() + margin;
    Some(AnalysisWindow {
        min_x,
        max_x,
        min_y,
        max_y,
    })
}

fn is_on_boundary(square: Coord, region: AnalysisWindow) -> bool {
    square.x == region.min_x
        || square.x == region.max_x
        || square.y == region.min_y
        || square.y == region.max_y
}

/// Outward cardinal directions from an exit square on the critical-region
/// boundary. A corner exit yields two directions.
fn outward_directions(exit: Coord, region: AnalysisWindow) -> Vec<Coord> {
    let mut dirs = Vec::new();
    if exit.x == region.min_x {
        dirs.push(coord(-1, 0));
    }
    if exit.x == region.max_x {
        dirs.push(coord(1, 0));
    }
    if exit.y == region.min_y {
        dirs.push(coord(0, -1));
    }
    if exit.y == region.max_y {
        dirs.push(coord(0, 1));
    }
    dirs
}

/// Check whether `square` is a safe king destination under static topology.
///
/// All pieces are permanent obstacles (except the king's own starting square).
/// The attack set is computed with the defender king removed as a blocker
/// (X-ray conservative). No captures are modelled.
fn is_safe_king_destination(
    position: &Position,
    square: Coord,
    defender: Color,
    defender_king: Coord,
    attacker_king: Coord,
) -> bool {
    if square == attacker_king {
        return false;
    }
    // Static-topology: all pieces are permanent obstacles.
    if position.has(square) && square != defender_king {
        return false;
    }
    // X-ray conservative: remove king as blocker.
    if is_square_attacked_by(
        position,
        square,
        opposite(defender),
        AttackOptions {
            ignore_coord: Some(defender_king),
        },
    ) {
        return false;
    }
    if chebyshev_distance(square, attacker_king) <= 1 {
        return false;
    }
    true
}

/// Compute the lattice points where a bishop/queen diagonal through `slider`
/// intersects the escape ray from `exit` in `direction`.
fn diagonal_intersections_with_ray(slider: Coord, exit: Coord, direction: Coord) -> Vec<Coord> {
    let (sx, sy) = (slider.x, slider.y);
    let (ex, ey) = (exit.x, exit.y);

    if direction.x == 0 {
        let y1 = ex + sy - sx;
        let y2 = -ex + sy + sx;
        [y1, y2]
            .into_iter()
            .filter(|&y| if direction.y > 0 { y > ey } else { y < ey })
            .map(|y| coord(ex, y))
            .collect()
    } else {
        let x1 = ey - sy + sx;
        let x2 = sy + sx - ey;
        [x1, x2]
            .into_iter()
            .filter(|&x| if direction.x > 0 { x > ex } else { x < ex })
            .map(|x| coord(x, ey))
            .collect()
    }
}

/// Compute the non-slider horizon: the number of ray squares from the exit
/// that fall within attack range of any enemy non-slider piece.
///
/// Knights have Chebyshev range 2; kings and pawns have range 1. A ray square
/// at distance k from the exit is at Chebyshev distance ≥ margin + k from any
/// piece (since the exit is on the boundary, margin beyond the nearest piece).
/// For margin ≥ 2 and k ≥ 1, this is ≥ 3 > 2, so the horizon is always 0.
fn compute_non_slider_horizon(
    exit: Coord,
    direction: Coord,
    attacker_pieces: &[PlacedPiece],
) -> usize {
    let mut horizon = 0usize;
    for piece in attacker_pieces {
        if matches!(
            piece.piece_type,
            PieceType::Rook | PieceType::Bishop | PieceType::Queen
        ) {
            continue; // slider — handled separately
        }
        // Knight range = 2, king/pawn range = 1.
        let range = match piece.piece_type {
            PieceType::Knight => 2,
            _ => 1,
        };
        for k in 1..=range + 1 {
            let sq = coord(exit.x + direction.x * k, exit.y + direction.y * k);
            let dist = chebyshev_distance(sq, piece.coord);
            if dist <= range {
                horizon = horizon.max(k as usize);
            }
        }
    }
    horizon
}

/// Verify that no enemy piece can attack any square on the escape ray from
/// `exit` in `direction`.
///
/// Returns `Some((non_slider_horizon, sliders_eliminated))` if certified safe.
fn verify_escape_ray(
    position: &Position,
    exit: Coord,
    direction: Coord,
    attacker: Color,
    attacker_pieces: &[PlacedPiece],
    defender_king: Coord,
) -> Option<(usize, usize)> {
    let opts = AttackOptions {
        ignore_coord: Some(defender_king),
    };
    let adjacent = add_coord(exit, direction);

    // 1. Non-slider horizon: individually check close ray squares.
    let non_slider_horizon = compute_non_slider_horizon(exit, direction, attacker_pieces);
    for k in 1..=non_slider_horizon {
        let sq = coord(
            exit.x + direction.x * k as i64,
            exit.y + direction.y * k as i64,
        );
        if is_square_attacked_by(position, sq, attacker, opts) {
            return None;
        }
    }

    // 2. Slider elimination.
    let mut sliders_eliminated = 0usize;
    for piece in attacker_pieces {
        let is_slider_rq = matches!(piece.piece_type, PieceType::Rook | PieceType::Queen);
        let is_slider_bq = matches!(piece.piece_type, PieceType::Bishop | PieceType::Queen);

        if !is_slider_rq && !is_slider_bq {
            continue;
        }

        if is_slider_rq && attacks_square(position, piece, adjacent, opts) {
            return None;
        }

        if is_slider_bq {
            for intersection in diagonal_intersections_with_ray(piece.coord, exit, direction) {
                if attacks_square(position, piece, intersection, opts) {
                    return None;
                }
            }
        }

        sliders_eliminated += 1;
    }

    Some((non_slider_horizon, sliders_eliminated))
}

// ── Public API ─────────────────────────────────────────────────────────────

/// Compute the certified escape topology for the defending king.
///
/// See the [module documentation](self) for the semantic contract.
///
/// # Errors
///
/// Returns an error if either king is missing, the position is empty, or the
/// margin is less than 2.
pub fn compute_escape_certificate(
    position: &Position,
    defender: Color,
    config: EscapeCertificateConfig,
) -> anyhow::Result<EscapeCertificate> {
    if config.margin < 2 {
        anyhow::bail!(
            "Escape certificate margin must be >= 2 (got {}); smaller margins do not contain all finite-range attacks",
            config.margin
        );
    }

    let attacker = opposite(defender);
    let defender_king = position.find_king(defender)?.coord;
    let attacker_king = position.find_king(attacker)?.coord;
    let critical_region = compute_critical_region(position, config.margin)
        .ok_or_else(|| anyhow::anyhow!("Position has no pieces"))?;

    let model = TopologyModel::StaticAttacksPermanentObstaclesV1;
    let attacker_pieces = position.pieces_by_color(attacker);

    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut parent: BTreeMap<String, Coord> = BTreeMap::new();
    let mut boundary_squares: BTreeSet<String> = BTreeSet::new();
    let mut component_squares: Vec<Coord> = Vec::new();
    let mut reached_boundary = false;

    visited.insert(coord_key(defender_king));
    let mut queue: VecDeque<Coord> = VecDeque::from([defender_king]);

    while let Some(current) = queue.pop_front() {
        component_squares.push(current);

        if component_squares.len() > config.node_budget {
            return Ok(EscapeCertificate::Unknown {
                model,
                defender,
                king: defender_king,
                reason: UnknownReason::BudgetExhausted,
                visited: component_squares.len(),
                budget: config.node_budget,
                critical_region,
            });
        }

        if current != defender_king && is_on_boundary(current, critical_region) {
            reached_boundary = true;
            let dirs = outward_directions(current, critical_region);
            for dir in &dirs {
                if let Some((non_slider_horizon, sliders_eliminated)) = verify_escape_ray(
                    position,
                    current,
                    *dir,
                    attacker,
                    &attacker_pieces,
                    defender_king,
                ) {
                    let escape_path = reconstruct_path(&parent, defender_king, current);
                    return Ok(EscapeCertificate::InfiniteStaticRayEscape {
                        model,
                        defender,
                        king: defender_king,
                        proof_rule: ProofRule::InfiniteSafeRay {
                            direction: *dir,
                            non_slider_horizon,
                            sliders_eliminated,
                        },
                        escape_path,
                        exit_square: current,
                        critical_region,
                    });
                }
            }
        }

        for delta in &KING_DELTAS {
            let next = add_coord(current, *delta);
            if !coord_in_window(next, critical_region) {
                continue;
            }
            let next_key = coord_key(next);
            if visited.contains(&next_key) {
                continue;
            }
            if is_safe_king_destination(position, next, defender, defender_king, attacker_king) {
                visited.insert(next_key.clone());
                parent.insert(next_key, current);
                queue.push_back(next);
            } else {
                boundary_squares.insert(next_key);
            }
        }
    }

    if reached_boundary {
        return Ok(EscapeCertificate::Unknown {
            model,
            defender,
            king: defender_king,
            reason: UnknownReason::BoundaryReachUncertified,
            visited: component_squares.len(),
            budget: config.node_budget,
            critical_region,
        });
    }

    let boundary_coords: Vec<Coord> = boundary_squares
        .iter()
        .filter_map(|key| crate::coord::parse_coord_key(key).ok())
        .collect();

    Ok(EscapeCertificate::FiniteStaticComponent {
        model,
        defender,
        king: defender_king,
        proof_rule: ProofRule::ExhaustedBoundedComponent,
        component_size: component_squares.len(),
        component_sample: component_squares.iter().copied().take(64).collect(),
        boundary_squares: boundary_coords,
        critical_region,
    })
}

fn reconstruct_path(parent: &BTreeMap<String, Coord>, start: Coord, end: Coord) -> Vec<Coord> {
    let mut path = vec![end];
    let mut cursor = end;
    while cursor != start {
        match parent.get(&coord_key(cursor)) {
            Some(prev) => {
                path.push(*prev);
                cursor = *prev;
            }
            None => break,
        }
    }
    path.reverse();
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::coord;
    use crate::piece::{Piece, PieceType};

    fn kp(pieces: &[(i64, i64, PieceType, Color)]) -> Position {
        Position::new(pieces.iter().map(|(x, y, pt, c)| {
            (
                coord(*x, *y),
                Piece {
                    piece_type: *pt,
                    color: *c,
                },
            )
        }))
    }

    fn cfg() -> EscapeCertificateConfig {
        EscapeCertificateConfig::default()
    }

    fn cfg_budget(budget: usize) -> EscapeCertificateConfig {
        EscapeCertificateConfig {
            margin: 3,
            node_budget: budget,
        }
    }

    fn translate(pos: &Position, dx: i64, dy: i64) -> Position {
        Position::from_pieces(pos.all_pieces().into_iter().map(|p| PlacedPiece {
            coord: coord(p.coord.x + dx, p.coord.y + dy),
            ..p
        }))
    }

    fn reflect_x(pos: &Position) -> Position {
        Position::from_pieces(pos.all_pieces().into_iter().map(|p| PlacedPiece {
            coord: coord(-p.coord.x, p.coord.y),
            ..p
        }))
    }

    fn cert(pos: &Position, defender: Color) -> EscapeCertificate {
        compute_escape_certificate(pos, defender, cfg()).unwrap()
    }

    // ========================================================================
    //  Semantic contract
    // ========================================================================

    #[test]
    fn static_topology_enemy_pieces_are_obstacles_not_capturable() {
        // Under static topology, an undefended enemy rook is a permanent
        // obstacle. Two rooks at (0,0) and (6,6) form lines x=0, y=0, x=6, y=6.
        // The king at (3,3) cannot capture either rook (they are obstacles),
        // and the rook lines are impermeable barriers.
        // This IS a FiniteCage under static topology — unlike legal-move
        // semantics where the king could capture an undefended rook.
        let pos = kp(&[
            (3, 3, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (6, 6, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let c = cert(&pos, Color::Black);
        assert!(
            c.is_finite_static_component(),
            "static topology: undefended rooks are obstacles, not capturable: {c:?}"
        );
    }

    // ========================================================================
    //  UnboundedEscape — basic cases
    // ========================================================================

    #[test]
    fn open_plane_is_infinite_static_ray_escape() {
        let pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_infinite_static_ray_escape());
    }

    #[test]
    fn single_rook_is_infinite_static_ray_escape() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (5, 2, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_infinite_static_ray_escape());
    }

    #[test]
    fn bishop_pair_is_not_a_cage() {
        let pos = kp(&[
            (2, 0, PieceType::King, Color::Black),
            (0, 0, PieceType::Bishop, Color::White),
            (4, 0, PieceType::Bishop, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_infinite_static_ray_escape());
    }

    #[test]
    fn queen_diagonal_alone_is_not_a_cage() {
        let pos = kp(&[
            (3, 3, PieceType::King, Color::Black),
            (5, 5, PieceType::Queen, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_infinite_static_ray_escape());
    }

    #[test]
    fn infinite_static_ray_escape_carries_infinite_safe_ray_proof() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (5, 2, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let c = cert(&pos, Color::Black);
        if let EscapeCertificate::InfiniteStaticRayEscape { proof_rule, .. } = &c {
            assert!(
                matches!(proof_rule, ProofRule::InfiniteSafeRay { .. }),
                "{proof_rule:?}"
            );
        } else {
            panic!("expected InfiniteStaticRayEscape: {c:?}");
        }
    }

    #[test]
    fn infinite_safe_ray_includes_non_slider_horizon() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (5, 2, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let c = cert(&pos, Color::Black);
        if let EscapeCertificate::InfiniteStaticRayEscape {
            proof_rule:
                ProofRule::InfiniteSafeRay {
                    non_slider_horizon, ..
                },
            ..
        } = c
        {
            assert_eq!(non_slider_horizon, 0, "margin >= 2 means horizon is 0");
        } else {
            panic!();
        }
    }

    // ========================================================================
    //  FiniteCage — basic cases
    // ========================================================================

    #[test]
    fn four_rook_cage_is_finite_static_component() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let c = cert(&pos, Color::Black);
        assert!(c.is_finite_static_component());
        if let EscapeCertificate::FiniteStaticComponent {
            component_size,
            proof_rule,
            ..
        } = &c
        {
            assert_eq!(*component_size, 9);
            assert_eq!(*proof_rule, ProofRule::ExhaustedBoundedComponent);
        }
    }

    #[test]
    fn two_rooks_with_bishop_protection_form_cage() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 5, PieceType::Rook, Color::White),
            (5, 0, PieceType::Rook, Color::White),
            (1, 6, PieceType::Bishop, Color::White),
            (6, -1, PieceType::Bishop, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_finite_static_component());
    }

    #[test]
    fn king_surrounded_by_friendly_pawns_is_finite_static_component() {
        let pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (-1, 1, PieceType::Pawn, Color::Black),
            (0, 1, PieceType::Pawn, Color::Black),
            (1, 1, PieceType::Pawn, Color::Black),
            (-1, 0, PieceType::Pawn, Color::Black),
            (1, 0, PieceType::Pawn, Color::Black),
            (-1, -1, PieceType::Pawn, Color::Black),
            (0, -1, PieceType::Pawn, Color::Black),
            (1, -1, PieceType::Pawn, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        let c = cert(&pos, Color::Black);
        assert!(c.is_finite_static_component());
        if let EscapeCertificate::FiniteStaticComponent { component_size, .. } = &c {
            assert_eq!(*component_size, 1);
        }
    }

    #[test]
    fn tight_rook_cage_with_bishops_inside_still_finite() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (1, 3, PieceType::Bishop, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_finite_static_component());
    }

    #[test]
    fn enemy_piece_inside_cage_is_obstacle_under_static_topology() {
        // Four-rook cage with an enemy knight inside. Under static topology,
        // the knight is a permanent obstacle. The cage still holds.
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (3, 2, PieceType::Knight, Color::White),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_finite_static_component());
    }

    // ========================================================================
    //  Blocked-ray gaps
    // ========================================================================

    #[test]
    fn rook_cage_with_blocked_ray_has_escape_gap() {
        let pos = kp(&[
            (3, 3, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (6, 6, PieceType::Rook, Color::White),
            (0, 3, PieceType::Pawn, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_infinite_static_ray_escape());
    }

    #[test]
    fn distant_blocker_in_rook_ray_creates_far_gap() {
        let pos = kp(&[
            (10, 10, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (20, 20, PieceType::Rook, Color::White),
            (0, 15, PieceType::Pawn, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_infinite_static_ray_escape());
    }

    // ========================================================================
    //  Mixed geometry
    // ========================================================================

    #[test]
    fn rook_cage_with_diagonal_attacks_inside_still_caged() {
        let pos = kp(&[
            (5, 5, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (10, 0, PieceType::Rook, Color::White),
            (0, 10, PieceType::Rook, Color::White),
            (10, 10, PieceType::Rook, Color::White),
            (3, 7, PieceType::Bishop, Color::White),
            (7, 3, PieceType::Bishop, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_finite_static_component());
    }

    #[test]
    fn four_queen_cage_is_finite_static_component() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Queen, Color::White),
            (4, 0, PieceType::Queen, Color::White),
            (0, 4, PieceType::Queen, Color::White),
            (4, 4, PieceType::Queen, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_finite_static_component());
    }

    // ========================================================================
    //  Unknown
    // ========================================================================

    #[test]
    fn tiny_budget_returns_unknown_budget_exhausted() {
        let pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        let c = compute_escape_certificate(&pos, Color::Black, cfg_budget(1)).unwrap();
        assert!(c.is_unknown());
        if let EscapeCertificate::Unknown { reason, .. } = &c {
            assert_eq!(*reason, UnknownReason::BudgetExhausted);
        }
    }

    #[test]
    fn margin_below_two_is_rejected() {
        let pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        let config = EscapeCertificateConfig {
            margin: 1,
            node_budget: 1000,
        };
        assert!(compute_escape_certificate(&pos, Color::Black, config).is_err());
    }

    // ========================================================================
    //  Large coordinates
    // ========================================================================

    #[test]
    fn large_coordinate_cage_is_detected() {
        let pos = kp(&[
            (50000, 50000, PieceType::King, Color::Black),
            (49997, 49997, PieceType::Rook, Color::White),
            (50003, 49997, PieceType::Rook, Color::White),
            (49997, 50003, PieceType::Rook, Color::White),
            (50003, 50003, PieceType::Rook, Color::White),
            (99999, 99999, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_finite_static_component());
    }

    #[test]
    fn large_coordinate_escape_is_detected() {
        let pos = kp(&[
            (50000, 50000, PieceType::King, Color::Black),
            (50005, 50000, PieceType::Rook, Color::White),
            (99999, 99999, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_infinite_static_ray_escape());
    }

    // ========================================================================
    //  Metamorphic: translation and reflection
    // ========================================================================

    #[test]
    fn translated_cage_is_still_cage() {
        let base = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        for &(dx, dy) in &[(0i64, 0i64), (17, -23), (-500, 999), (1, 1)] {
            let shifted = translate(&base, dx, dy);
            assert!(
                cert(&shifted, Color::Black).is_finite_static_component(),
                "translate({dx},{dy})"
            );
        }
    }

    #[test]
    fn reflected_cage_is_still_cage() {
        let base = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&reflect_x(&base), Color::Black).is_finite_static_component());
    }

    #[test]
    fn translated_escape_is_still_escape() {
        let base = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (5, 2, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        for &(dx, dy) in &[(0i64, 0i64), (-7, 13), (1000, -2000)] {
            let shifted = translate(&base, dx, dy);
            assert!(cert(&shifted, Color::Black).is_infinite_static_ray_escape());
        }
    }

    // ========================================================================
    //  Path and proof-witness properties
    // ========================================================================

    #[test]
    fn escape_path_starts_at_king_and_ends_at_boundary() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (5, 2, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let c = cert(&pos, Color::Black);
        if let EscapeCertificate::InfiniteStaticRayEscape {
            king,
            escape_path,
            exit_square,
            critical_region,
            ..
        } = c
        {
            assert_eq!(*escape_path.first().unwrap(), king);
            assert_eq!(*escape_path.last().unwrap(), exit_square);
            assert!(is_on_boundary(exit_square, critical_region));
            assert!(escape_path.len() >= 2);
        } else {
            panic!();
        }
    }

    #[test]
    fn certificate_is_deterministic() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert_eq!(cert(&pos, Color::Black), cert(&pos, Color::Black));
    }

    #[test]
    fn certificate_serializes_to_json() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let c = cert(&pos, Color::Black);
        let json = serde_json::to_string(&c).unwrap();
        assert!(json.contains("finite-static-component"));
        assert!(json.contains("exhausted-bounded-component"));
        let round_trip: EscapeCertificate = serde_json::from_str(&json).unwrap();
        assert_eq!(c, round_trip);
    }

    #[test]
    fn infinite_static_ray_escape_json_contains_infinite_safe_ray() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (5, 2, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let json = serde_json::to_string(&cert(&pos, Color::Black)).unwrap();
        assert!(json.contains("infinite-safe-ray"));
        assert!(json.contains("non_slider_horizon"));
    }

    // ========================================================================
    //  Adversarial
    // ========================================================================

    #[test]
    fn cross_of_rooks_king_escapes_diagonally() {
        let pos = kp(&[
            (50, 50, PieceType::King, Color::Black),
            (50, 0, PieceType::Rook, Color::White),
            (0, 50, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_infinite_static_ray_escape());
    }

    #[test]
    fn defender_knight_inside_rook_cage_still_caged() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (3, 2, PieceType::Knight, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        assert!(cert(&pos, Color::Black).is_finite_static_component());
    }
}
