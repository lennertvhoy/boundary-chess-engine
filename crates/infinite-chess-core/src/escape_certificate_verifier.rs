//! Independent verifier for escape certificates.
//!
//! Accepts a serialized [`EscapeCertificate`] and the original position, then
//! independently validates the claim without reusing the producer's internal
//! helpers. Every check uses distinct code paths for geometric predicates,
//! BFS state, and boundary logic.
//!
//! This is ICE-030B2: the verifier must be usable by a third party who has
//! only the public API of `infinite-chess-core` and the serialized certificate.

use crate::coord::{
    Coord, KING_DELTAS, add_coord, chebyshev_distance, coord, coord_in_window, is_boundary_square,
};
use crate::escape_certificate::{EscapeCertificate, ProofRule, TopologyModel, UnknownReason};
use crate::piece::{Color, PieceType, PlacedPiece, opposite};
use crate::position::Position;
use crate::rays::{AttackOptions, attacks_square, is_square_attacked_by};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Outcome of an independent certificate verification.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct VerificationOutcome {
    /// Whether the certificate is structurally sound and the claims hold.
    pub valid: bool,
    /// Human-readable details of each check.
    pub details: Vec<String>,
}

/// Error returned when the certificate cannot be verified due to structural
/// mismatch (wrong position, missing kings, etc.).
#[derive(Clone, Debug)]
pub struct VerificationError {
    pub message: String,
}

/// Verify an escape certificate against the position independently.
///
/// This function does NOT call any producer helper:
/// - `verify_escape_ray`
/// - `compute_non_slider_horizon`
/// - `diagonal_intersections_with_ray`
/// - `is_safe_king_destination`
/// - `reconstruct_path`
/// - `compute_critical_region`
/// - `is_on_boundary` (private)
/// - `outward_directions` (private)
///
/// It re-implements all verification logic with independent code paths.
pub fn verify_escape_certificate(
    cert: &EscapeCertificate,
    position: &Position,
    defender: Color,
) -> Result<VerificationOutcome, VerificationError> {
    let attacker = opposite(defender);

    let defender_king_count = position
        .pieces_by_color(defender)
        .into_iter()
        .filter(|piece| piece.piece_type == PieceType::King)
        .count();
    let attacker_king_count = position
        .pieces_by_color(attacker)
        .into_iter()
        .filter(|piece| piece.piece_type == PieceType::King)
        .count();
    if defender_king_count != 1 || attacker_king_count != 1 {
        return Err(VerificationError {
            message: format!(
                "certificate verification requires exactly one king for each color (defender={defender_king_count}, attacker={attacker_king_count})"
            ),
        });
    }

    let defender_king = position
        .find_king(defender)
        .map_err(|_| VerificationError {
            message: "Defender king not found in position".to_string(),
        })?
        .coord;

    let attacker_king = Some(
        position
            .find_king(attacker)
            .map_err(|_| VerificationError {
                message: "Attacker king not found in position".to_string(),
            })?
            .coord,
    );

    // Common structural checks.
    if cert.model() != &TopologyModel::StaticAttacksPermanentObstaclesV1 {
        return Ok(VerificationOutcome {
            valid: false,
            details: vec![format!("Unexpected topology model: {:?}", cert.model())],
        });
    }

    match cert {
        EscapeCertificate::FiniteStaticComponent {
            king,
            component_size,
            component_sample,
            boundary_squares,
            critical_region,
            ..
        } => {
            if *king != defender_king {
                return Ok(VerificationOutcome {
                    valid: false,
                    details: vec![format!(
                        "King mismatch: certificate has {} but position has {}",
                        crate::coord::format_coord(*king),
                        crate::coord::format_coord(defender_king)
                    )],
                });
            }
            verify_finite_static_component(
                position,
                defender,
                defender_king,
                attacker_king,
                *component_size,
                component_sample,
                boundary_squares,
                *critical_region,
            )
        }
        EscapeCertificate::InfiniteStaticRayEscape {
            king,
            escape_path,
            exit_square,
            critical_region,
            proof_rule,
            ..
        } => {
            if *king != defender_king {
                return Ok(VerificationOutcome {
                    valid: false,
                    details: vec![format!(
                        "King mismatch: certificate has {} but position has {}",
                        crate::coord::format_coord(*king),
                        crate::coord::format_coord(defender_king)
                    )],
                });
            }
            verify_infinite_static_ray_escape(
                position,
                defender,
                attacker,
                defender_king,
                attacker_king,
                escape_path,
                *exit_square,
                *critical_region,
                proof_rule,
            )
        }
        EscapeCertificate::Unknown {
            reason,
            visited,
            budget,
            critical_region,
            ..
        } => verify_unknown(
            position,
            defender,
            defender_king,
            attacker_king,
            *reason,
            *visited,
            *budget,
            *critical_region,
        ),
    }
}

impl EscapeCertificate {
    fn model(&self) -> &TopologyModel {
        match self {
            EscapeCertificate::FiniteStaticComponent { model, .. } => model,
            EscapeCertificate::InfiniteStaticRayEscape { model, .. } => model,
            EscapeCertificate::Unknown { model, .. } => model,
        }
    }
}

// ── Independent checkers ───────────────────────────────────────────────────

fn validate_critical_region(
    position: &Position,
    defender_king: Coord,
    critical_region: crate::coord::AnalysisWindow,
) -> Option<String> {
    if critical_region.min_x > critical_region.max_x
        || critical_region.min_y > critical_region.max_y
    {
        return Some("Critical region has inverted bounds".to_string());
    }
    if is_boundary_square(defender_king, critical_region) {
        return Some("Defender king must be strictly inside the critical region".to_string());
    }
    if let Some(piece) = position
        .all_pieces()
        .into_iter()
        .find(|piece| is_boundary_square(piece.coord, critical_region))
    {
        return Some(format!(
            "Position piece at ({},{}) lies on the critical-region boundary",
            piece.coord.x, piece.coord.y
        ));
    }
    None
}

fn invalid_outcome(detail: impl Into<String>) -> VerificationOutcome {
    VerificationOutcome {
        valid: false,
        details: vec![detail.into()],
    }
}

/// Independent check for [`EscapeCertificate::FiniteStaticComponent`].
///
/// Verifies that:
/// - `critical_region` matches the piece bounding-box expanded by margin (inferred).
/// - The component sample squares are all safe under static topology.
/// - The component is connected via king moves within the region.
/// - Each component square is within the critical region.
/// - Each boundary square is unsafe (attacked or occupied) under static topology.
/// - No safe, unvisited, adjacent square exists outside the sample
///   (exhaustion check using the full BFS).
#[allow(clippy::too_many_arguments)]
fn verify_finite_static_component(
    position: &Position,
    defender: Color,
    defender_king: Coord,
    attacker_king: Option<Coord>,
    component_size: usize,
    component_sample: &[Coord],
    boundary_squares: &[Coord],
    critical_region: crate::coord::AnalysisWindow,
) -> Result<VerificationOutcome, VerificationError> {
    let mut details = Vec::new();

    if let Some(detail) = validate_critical_region(position, defender_king, critical_region) {
        return Ok(invalid_outcome(detail));
    }

    let sample_set: BTreeSet<Coord> = component_sample.iter().copied().collect();

    if sample_set.len() != component_sample.len() {
        return Ok(invalid_outcome(
            "Component sample contains duplicate coordinates",
        ));
    }

    // 1. All sample squares are within the critical region.
    let sample_ok = component_sample
        .iter()
        .all(|sq| coord_in_window(*sq, critical_region));
    if !sample_ok {
        details.push("Some component squares are outside the critical region".to_string());
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }

    // 2. All sample squares are safe under static topology.
    //
    // The defender king's own square is the BFS root of the component and is
    // exempt from destination-safety (mirroring the occupancy exemption in
    // `is_safe_destination` and the `to != defender_king` guard on escape
    // paths). Without this exemption a defender that is statically in check
    // could never receive a verifiable certificate, because check 3 below
    // requires the king square to be part of the sample.
    for sq in component_sample {
        if *sq != defender_king
            && !is_safe_destination(position, *sq, defender, defender_king, attacker_king)
        {
            details.push(format!(
                "Component square ({},{}) is not safe under static topology",
                sq.x, sq.y
            ));
            return Ok(VerificationOutcome {
                valid: false,
                details,
            });
        }
    }

    // 3. The king is in the sample.
    if !sample_set.contains(&defender_king) {
        details.push("Defender king not in component sample".to_string());
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }

    // 4. Verify connectivity: BFS within the sample from the king reaches all
    //    sample squares. Independent BFS using only public primitives.
    let mut visited: BTreeSet<Coord> = BTreeSet::new();
    let mut stack = vec![defender_king];
    visited.insert(defender_king);

    while let Some(current) = stack.pop() {
        for delta in &KING_DELTAS {
            let next = add_coord(current, *delta);
            if !coord_in_window(next, critical_region) {
                continue;
            }
            if visited.contains(&next) {
                continue;
            }
            if sample_set.contains(&next) {
                visited.insert(next);
                stack.push(next);
            }
        }
    }

    if visited.len() != sample_set.len() {
        details.push(format!(
            "Component sample is disconnected: BFS from king reaches {}/{} squares",
            visited.len(),
            sample_set.len()
        ));
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }

    // 5. Verify boundary squares are all unsafe or occupied.
    for sq in boundary_squares {
        if !coord_in_window(*sq, critical_region) {
            details.push(format!(
                "Boundary square ({},{}) is outside the critical region",
                sq.x, sq.y
            ));
            return Ok(VerificationOutcome {
                valid: false,
                details,
            });
        }
        if is_safe_destination(position, *sq, defender, defender_king, attacker_king) {
            details.push(format!(
                "Boundary square ({},{}) is actually safe under static topology",
                sq.x, sq.y
            ));
            return Ok(VerificationOutcome {
                valid: false,
                details,
            });
        }
    }

    // 6. Exhaustion check: independent full BFS within the critical region.
    let mut bfs_visited: BTreeSet<Coord> = BTreeSet::new();
    let mut queue = vec![defender_king];
    bfs_visited.insert(defender_king);
    let mut bfs_reached_boundary = false;
    let mut discovered_boundary: BTreeSet<Coord> = BTreeSet::new();

    while let Some(current) = queue.pop() {
        for delta in &KING_DELTAS {
            let next = add_coord(current, *delta);
            if !coord_in_window(next, critical_region) {
                continue;
            }
            if bfs_visited.contains(&next) {
                continue;
            }
            if is_safe_destination(position, next, defender, defender_king, attacker_king) {
                bfs_visited.insert(next);
                queue.push(next);
                if is_boundary_square(next, critical_region) {
                    bfs_reached_boundary = true;
                }
            } else {
                discovered_boundary.insert(next);
            }
        }
    }

    if bfs_reached_boundary {
        details.push(
            "Finite component reaches the critical-region boundary; exhaustion is not proven"
                .to_string(),
        );
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }

    if bfs_visited.len() != component_size {
        details.push(format!(
            "Component size mismatch: certificate says {component_size}, independent BFS finds {}",
            bfs_visited.len()
        ));
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }

    if !sample_set.iter().all(|square| bfs_visited.contains(square)) {
        details
            .push("Component sample contains a square outside the reachable component".to_string());
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }

    let declared_boundary: BTreeSet<Coord> = boundary_squares.iter().copied().collect();
    if declared_boundary.len() != boundary_squares.len() {
        details.push("Boundary list contains duplicate coordinates".to_string());
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }
    if declared_boundary != discovered_boundary {
        details.push(format!(
            "Boundary list does not exactly match the independently discovered boundary (declared={}, discovered={})",
            declared_boundary.len(),
            discovered_boundary.len()
        ));
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }

    details.push(format!(
        "FiniteStaticComponent verified: {component_size} squares, {} boundary squares",
        boundary_squares.len()
    ));
    Ok(VerificationOutcome {
        valid: true,
        details,
    })
}

/// Independent check for [`EscapeCertificate::InfiniteStaticRayEscape`].
///
/// Verifies:
/// - The escape path is a valid king-move path within the critical region.
/// - The exit square is on the critical region boundary.
/// - The proof rule direction is outward from the boundary.
/// - The escape ray is independently verified safe.
#[allow(clippy::too_many_arguments)]
fn verify_infinite_static_ray_escape(
    position: &Position,
    defender: Color,
    attacker: Color,
    defender_king: Coord,
    attacker_king: Option<Coord>,
    escape_path: &[Coord],
    exit_square: Coord,
    critical_region: crate::coord::AnalysisWindow,
    proof_rule: &ProofRule,
) -> Result<VerificationOutcome, VerificationError> {
    let mut details = Vec::new();

    if let Some(detail) = validate_critical_region(position, defender_king, critical_region) {
        return Ok(invalid_outcome(detail));
    }

    // 1. Path starts at king.
    if escape_path.first() != Some(&defender_king) {
        details.push("Escape path does not start at the defender king".to_string());
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }

    // 2. Path ends at exit square.
    if escape_path.last() != Some(&exit_square) {
        details.push("Escape path does not end at the exit square".to_string());
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }

    // 3. Each step is a valid king move and the destination is safe.
    for window in escape_path.windows(2) {
        let from = window[0];
        let to = window[1];
        if !coord_in_window(from, critical_region) || !coord_in_window(to, critical_region) {
            details.push("Escape path leaves the critical region".to_string());
            return Ok(VerificationOutcome {
                valid: false,
                details,
            });
        }
        let dx = (to.x - from.x).abs();
        let dy = (to.y - from.y).abs();
        if dx > 1 || dy > 1 || (dx == 0 && dy == 0) {
            details.push(format!(
                "Invalid king move in escape path: ({},{}) -> ({},{})",
                from.x, from.y, to.x, to.y
            ));
            return Ok(VerificationOutcome {
                valid: false,
                details,
            });
        }
        if to != defender_king
            && !is_safe_destination(position, to, defender, defender_king, attacker_king)
        {
            details.push(format!(
                "Path square ({},{}) is not safe under static topology",
                to.x, to.y
            ));
            return Ok(VerificationOutcome {
                valid: false,
                details,
            });
        }
    }

    // 4. Exit square is on the boundary.
    if !is_boundary_square(exit_square, critical_region) {
        details.push(format!(
            "Exit square ({},{}) is not on the critical region boundary",
            exit_square.x, exit_square.y
        ));
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }

    // 5. The proof rule must be InfiniteSafeRay.
    let (direction, claimed_non_slider_horizon, claimed_sliders_eliminated) = match proof_rule {
        ProofRule::InfiniteSafeRay {
            direction,
            non_slider_horizon,
            sliders_eliminated,
        } => (*direction, *non_slider_horizon, *sliders_eliminated),
        _ => {
            details.push(format!(
                "Expected InfiniteSafeRay proof rule, got {:?}",
                proof_rule
            ));
            return Ok(VerificationOutcome {
                valid: false,
                details,
            });
        }
    };

    // 6. Direction is one unit cardinal step outward from the boundary.
    let unit_cardinal = matches!(
        (direction.x, direction.y),
        (-1, 0) | (1, 0) | (0, -1) | (0, 1)
    );
    if !unit_cardinal {
        details.push(format!(
            "Direction ({},{}) is not a unit cardinal direction",
            direction.x, direction.y
        ));
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }
    let outward_ok = (exit_square.x == critical_region.min_x && direction.x == -1)
        || (exit_square.x == critical_region.max_x && direction.x == 1)
        || (exit_square.y == critical_region.min_y && direction.y == -1)
        || (exit_square.y == critical_region.max_y && direction.y == 1);
    if !outward_ok {
        details.push(format!(
            "Direction ({},{}) is not outward from boundary at ({},{})",
            direction.x, direction.y, exit_square.x, exit_square.y
        ));
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }

    // 7. Independently verify the escape ray.
    let attacker_pieces = position.pieces_by_color(attacker);
    let opts = AttackOptions {
        ignore_coord: Some(defender_king),
    };

    // 7a. Non-slider horizon: independently compute it.
    let actual_horizon =
        compute_non_slider_horizon_independent(exit_square, direction, &attacker_pieces);
    if actual_horizon != claimed_non_slider_horizon {
        details.push(format!(
            "Non-slider horizon mismatch: certificate says {claimed_non_slider_horizon}, independent check finds {actual_horizon}"
        ));
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }

    // 7b. Check non-slider ray squares within horizon.
    for k in 1..=actual_horizon {
        let sq = coord(
            exit_square.x + direction.x * k as i64,
            exit_square.y + direction.y * k as i64,
        );
        if is_square_attacked_by(position, sq, attacker, opts) {
            details.push(format!(
                "Non-slider horizon square ({},{}) at k={k} is attacked",
                sq.x, sq.y
            ));
            return Ok(VerificationOutcome {
                valid: false,
                details,
            });
        }
    }

    // 7c. Independently eliminate sliders.
    let adjacent = add_coord(exit_square, direction);
    let mut actual_sliders_eliminated = 0usize; // don't shadow

    for piece in &attacker_pieces {
        let is_slider_rq = matches!(piece.piece_type, PieceType::Rook | PieceType::Queen);
        let is_slider_bq = matches!(piece.piece_type, PieceType::Bishop | PieceType::Queen);

        if !is_slider_rq && !is_slider_bq {
            continue;
        }

        if is_slider_rq && attacks_square(position, piece, adjacent, opts) {
            details.push(format!(
                "Rook/queen slider at ({},{}) attacks the first ray square",
                piece.coord.x, piece.coord.y
            ));
            return Ok(VerificationOutcome {
                valid: false,
                details,
            });
        }

        if is_slider_bq {
            for intersection in
                diagonal_intersections_independent(piece.coord, exit_square, direction)
            {
                if attacks_square(position, piece, intersection, opts) {
                    details.push(format!(
                        "Bishop/queen slider at ({},{}) attacks ray intersection ({},{})",
                        piece.coord.x, piece.coord.y, intersection.x, intersection.y
                    ));
                    return Ok(VerificationOutcome {
                        valid: false,
                        details,
                    });
                }
            }
        }

        actual_sliders_eliminated += 1;
    }

    if actual_sliders_eliminated != claimed_sliders_eliminated {
        details.push(format!(
            "Sliders eliminated count mismatch: certificate says {claimed_sliders_eliminated}, independent check finds {actual_sliders_eliminated}"
        ));
        return Ok(VerificationOutcome {
            valid: false,
            details,
        });
    }

    details.push(format!(
        "InfiniteStaticRayEscape verified: path length {}, exit ({},{}), direction ({},{}), non-slider horizon {actual_horizon}, sliders eliminated {actual_sliders_eliminated}",
        escape_path.len(),
        exit_square.x,
        exit_square.y,
        direction.x,
        direction.y,
    ));
    Ok(VerificationOutcome {
        valid: true,
        details,
    })
}

/// Independent check for [`EscapeCertificate::Unknown`].
#[allow(clippy::too_many_arguments)]
fn verify_unknown(
    position: &Position,
    defender: Color,
    defender_king: Coord,
    attacker_king: Option<Coord>,
    reason: UnknownReason,
    visited: usize,
    budget: usize,
    critical_region: crate::coord::AnalysisWindow,
) -> Result<VerificationOutcome, VerificationError> {
    let mut details = Vec::new();

    if let Some(detail) = validate_critical_region(position, defender_king, critical_region) {
        return Ok(invalid_outcome(detail));
    }

    match reason {
        UnknownReason::BudgetExhausted => {
            if visited <= budget {
                return Ok(invalid_outcome(format!(
                    "BudgetExhausted certificate reports visited={visited} within budget={budget}"
                )));
            }
            // Verify that the BFS would indeed exceed the budget by counting
            // reachable safe squares up to budget+1.
            let mut count = 0usize;
            let mut stack = vec![defender_king];
            let mut seen: BTreeSet<Coord> = BTreeSet::new();
            seen.insert(defender_king);

            while let Some(current) = stack.pop() {
                count += 1;
                if count > budget {
                    break;
                }
                for delta in &KING_DELTAS {
                    let next = add_coord(current, *delta);
                    if !coord_in_window(next, critical_region) {
                        continue;
                    }
                    if seen.contains(&next) {
                        continue;
                    }
                    if is_safe_destination(position, next, defender, defender_king, attacker_king) {
                        seen.insert(next);
                        stack.push(next);
                    }
                }
            }

            if count <= budget {
                details.push(format!(
                    "Budget exhaustion not confirmed: independent BFS only used {count}/{budget} nodes before exhausting"
                ));
                return Ok(VerificationOutcome {
                    valid: false,
                    details,
                });
            }

            details.push(format!(
                "BudgetExhausted verified: visited {visited}/{budget} nodes"
            ));
        }
        UnknownReason::BoundaryReachUncertified => {
            // Verify that the BFS reaches at least one boundary square and
            // that no outward unit-cardinal ray from any reachable boundary
            // square satisfies the independent ray proof.
            let mut stack = vec![defender_king];
            let mut seen: BTreeSet<Coord> = BTreeSet::new();
            seen.insert(defender_king);
            let mut boundary_squares: BTreeSet<Coord> = BTreeSet::new();

            while let Some(current) = stack.pop() {
                if current != defender_king && is_boundary_square(current, critical_region) {
                    boundary_squares.insert(current);
                }
                for delta in &KING_DELTAS {
                    let next = add_coord(current, *delta);
                    if !coord_in_window(next, critical_region) {
                        continue;
                    }
                    if seen.contains(&next) {
                        continue;
                    }
                    if is_safe_destination(position, next, defender, defender_king, attacker_king) {
                        seen.insert(next);
                        stack.push(next);
                    }
                }
            }

            if boundary_squares.is_empty() {
                return Ok(invalid_outcome(
                    "BoundaryReachUncertified not confirmed: independent BFS did not reach the boundary",
                ));
            }

            let attacker = opposite(defender);
            for exit in &boundary_squares {
                let mut directions = Vec::new();
                if exit.x == critical_region.min_x {
                    directions.push(coord(-1, 0));
                }
                if exit.x == critical_region.max_x {
                    directions.push(coord(1, 0));
                }
                if exit.y == critical_region.min_y {
                    directions.push(coord(0, -1));
                }
                if exit.y == critical_region.max_y {
                    directions.push(coord(0, 1));
                }
                if directions.iter().any(|direction| {
                    independent_escape_ray_is_safe(
                        position,
                        *exit,
                        *direction,
                        attacker,
                        defender_king,
                    )
                }) {
                    return Ok(invalid_outcome(format!(
                        "BoundaryReachUncertified is contradicted: a reachable boundary square ({},{}) has a certifiable outward ray",
                        exit.x, exit.y
                    )));
                }
            }

            details.push(format!(
                "BoundaryReachUncertified verified: BFS reached {} boundary square(s) and no outward ray was certifiable",
                boundary_squares.len()
            ));
        }
    }

    Ok(VerificationOutcome {
        valid: true,
        details,
    })
}

fn independent_escape_ray_is_safe(
    position: &Position,
    exit: Coord,
    direction: Coord,
    attacker: Color,
    defender_king: Coord,
) -> bool {
    let unit_cardinal = matches!(
        (direction.x, direction.y),
        (-1, 0) | (1, 0) | (0, -1) | (0, 1)
    );
    if !unit_cardinal {
        return false;
    }

    let attacker_pieces = position.pieces_by_color(attacker);
    let opts = AttackOptions {
        ignore_coord: Some(defender_king),
    };
    let horizon = compute_non_slider_horizon_independent(exit, direction, &attacker_pieces);
    for k in 1..=horizon {
        let square = coord(
            exit.x + direction.x * k as i64,
            exit.y + direction.y * k as i64,
        );
        if is_square_attacked_by(position, square, attacker, opts) {
            return false;
        }
    }

    let adjacent = add_coord(exit, direction);
    for piece in &attacker_pieces {
        let orthogonal_slider = matches!(piece.piece_type, PieceType::Rook | PieceType::Queen);
        let diagonal_slider = matches!(piece.piece_type, PieceType::Bishop | PieceType::Queen);
        if !orthogonal_slider && !diagonal_slider {
            continue;
        }
        if orthogonal_slider && attacks_square(position, piece, adjacent, opts) {
            return false;
        }
        if diagonal_slider
            && diagonal_intersections_independent(piece.coord, exit, direction)
                .into_iter()
                .any(|intersection| attacks_square(position, piece, intersection, opts))
        {
            return false;
        }
    }
    true
}

// ── Independent helper predicates ──────────────────────────────────────────

/// Static-topology safety of a king *destination*: every non-king piece is a
/// permanent obstacle, and attacks are computed with the defender king removed
/// as a blocker (X-ray conservative).
///
/// Callers exempt the defender king's own square from destination-safety when
/// it is the BFS root of a component or an intermediate escape-path square;
/// this function itself always answers for the given square as-is.
fn is_safe_destination(
    position: &Position,
    square: Coord,
    defender: Color,
    defender_king: Coord,
    attacker_king: Option<Coord>,
) -> bool {
    if let Some(ak) = attacker_king {
        if square == ak {
            return false;
        }
        if chebyshev_distance(square, ak) <= 1 {
            return false;
        }
    }
    // Static topology: all pieces are permanent obstacles (except the king's own square).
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
    true
}

/// Independently compute the non-slider horizon without calling the producer's
/// `compute_non_slider_horizon`.
fn compute_non_slider_horizon_independent(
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
            continue;
        }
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

/// Independently compute diagonal intersection points between a slider's
/// position and the escape ray, without calling the producer's
/// `diagonal_intersections_with_ray`.
fn diagonal_intersections_independent(slider: Coord, exit: Coord, direction: Coord) -> Vec<Coord> {
    let (sx, sy) = (slider.x, slider.y);
    let (ex, ey) = (exit.x, exit.y);

    if direction.x == 0 {
        // Vertical ray: x = ex
        // Diagonal y = x - sx + sy  (m=1)  → y = ex - sx + sy
        // Anti-diagonal y = -x + sx + sy  (m=-1) → y = -ex + sx + sy
        let y1 = ex + sy - sx;
        let y2 = -ex + sy + sx;
        [y1, y2]
            .into_iter()
            .filter(|&y| if direction.y > 0 { y > ey } else { y < ey })
            .map(|y| coord(ex, y))
            .collect()
    } else {
        // Horizontal ray: y = ey
        // Diagonal: x = ey - sy + sx  (m=1)
        // Anti-diagonal: x = sy + sx - ey  (m=-1)
        let x1 = ey - sy + sx;
        let x2 = sy + sx - ey;
        [x1, x2]
            .into_iter()
            .filter(|&x| if direction.x > 0 { x > ex } else { x < ex })
            .map(|x| coord(x, ey))
            .collect()
    }
}

// ── Tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::coord;
    use crate::escape_certificate::{
        EscapeCertificateConfig, ProofRule, TopologyModel, compute_escape_certificate,
    };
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

    fn cert(pos: &Position, defender: Color) -> EscapeCertificate {
        compute_escape_certificate(pos, defender, cfg()).unwrap()
    }

    fn verify(pos: &Position, defender: Color) -> VerificationOutcome {
        let c = cert(pos, defender);
        verify_escape_certificate(&c, pos, defender).unwrap()
    }

    fn verify_config(
        pos: &Position,
        defender: Color,
        config: EscapeCertificateConfig,
    ) -> VerificationOutcome {
        let c = compute_escape_certificate(pos, defender, config).unwrap();
        verify_escape_certificate(&c, pos, defender).unwrap()
    }

    #[test]
    fn finite_component_with_statically_checked_king_verifies() {
        // Regression: the BFS root (the defender king's own square) is exempt
        // from destination-safety. Here the black king on (0,0) is attacked
        // along the empty rank by the white queen at (-5,0); the produced
        // FiniteStaticComponent must still be verifiable.
        let pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (8, 8, PieceType::King, Color::White),
            (-5, 0, PieceType::Queen, Color::White),
            (2, -5, PieceType::Rook, Color::White),
            (-2, 5, PieceType::Rook, Color::White),
            (4, 4, PieceType::Bishop, Color::White),
        ]);
        let c = cert(&pos, Color::Black);
        assert!(matches!(c, EscapeCertificate::FiniteStaticComponent { .. }));
        let out = verify(&pos, Color::Black);
        assert!(out.valid, "details={:?}", out.details);
    }

    #[test]
    fn fabricated_finite_certificate_that_reaches_boundary_is_rejected() {
        let pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        let certificate = EscapeCertificate::FiniteStaticComponent {
            model: TopologyModel::StaticAttacksPermanentObstaclesV1,
            defender: Color::Black,
            king: coord(0, 0),
            proof_rule: ProofRule::ExhaustedBoundedComponent,
            component_size: 1,
            component_sample: vec![coord(0, 0)],
            boundary_squares: Vec::new(),
            critical_region: crate::coord::AnalysisWindow {
                min_x: -2,
                max_x: 2,
                min_y: -2,
                max_y: 2,
            },
        };
        let out = verify_escape_certificate(&certificate, &pos, Color::Black).unwrap();
        assert!(!out.valid, "details={:?}", out.details);
        assert!(
            out.details
                .iter()
                .any(|detail| { detail.contains("reaches the critical-region boundary") })
        );
    }

    #[test]
    fn non_root_attacked_sample_square_is_rejected() {
        // The exemption covers only the king's own square: an attacked
        // non-root sample square must still invalidate the certificate.
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let mut c = cert(&pos, Color::Black);
        assert!(matches!(c, EscapeCertificate::FiniteStaticComponent { .. }));
        // (3,0) is empty in this position but attacked along the empty rank
        // by both white rooks at (0,0) and (4,0).
        if let EscapeCertificate::FiniteStaticComponent {
            component_sample, ..
        } = &mut c
        {
            assert!(!component_sample.contains(&coord(3, 0)));
            component_sample.push(coord(3, 0));
        }
        let out = verify_escape_certificate(&c, &pos, Color::Black).unwrap();
        assert!(!out.valid, "attacked non-root sample must be rejected");
        assert!(
            out.details
                .iter()
                .any(|d| d.contains("not safe under static topology")),
            "details={:?}",
            out.details
        );
    }

    #[test]
    fn open_plane_verifies_as_escape() {
        let pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        let out = verify(&pos, Color::Black);
        assert!(out.valid, "{:?}", out.details);
    }

    #[test]
    fn four_rook_cage_verifies_as_finite() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let out = verify(&pos, Color::Black);
        assert!(out.valid, "{:?}", out.details);
    }

    #[test]
    fn single_rook_escape_verifies() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (5, 2, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let out = verify(&pos, Color::Black);
        assert!(out.valid, "{:?}", out.details);
    }

    #[test]
    fn queen_diagonal_escape_verifies() {
        let pos = kp(&[
            (3, 3, PieceType::King, Color::Black),
            (5, 5, PieceType::Queen, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let out = verify(&pos, Color::Black);
        assert!(out.valid, "{:?}", out.details);
    }

    #[test]
    fn blocked_ray_gap_escape_verifies() {
        let pos = kp(&[
            (3, 3, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (6, 6, PieceType::Rook, Color::White),
            (0, 3, PieceType::Pawn, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let out = verify(&pos, Color::Black);
        assert!(out.valid, "{:?}", out.details);
    }

    #[test]
    fn budget_exhausted_verifies_as_unknown() {
        let pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        let out = verify_config(
            &pos,
            Color::Black,
            EscapeCertificateConfig {
                margin: 3,
                node_budget: 1,
            },
        );
        assert!(out.valid, "{:?}", out.details);
    }

    #[test]
    fn translated_cage_verifies() {
        let base = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        for &(dx, dy) in &[(0i64, 0i64), (17, -23)] {
            let shifted = Position::from_pieces(base.all_pieces().into_iter().map(|p| {
                crate::piece::PlacedPiece {
                    coord: coord(p.coord.x + dx, p.coord.y + dy),
                    ..p
                }
            }));
            let out = verify(&shifted, Color::Black);
            assert!(out.valid, "translate({dx},{dy}): {:?}", out.details);
        }
    }

    #[test]
    fn large_coordinate_cage_verifies() {
        let pos = kp(&[
            (50000, 50000, PieceType::King, Color::Black),
            (49997, 49997, PieceType::Rook, Color::White),
            (50003, 49997, PieceType::Rook, Color::White),
            (49997, 50003, PieceType::Rook, Color::White),
            (50003, 50003, PieceType::Rook, Color::White),
            (99999, 99999, PieceType::King, Color::White),
        ]);
        let out = verify(&pos, Color::Black);
        assert!(out.valid, "{:?}", out.details);
    }

    #[test]
    fn wrong_king_is_rejected() {
        let pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        // Certificate for white on a black-king position.
        let c = cert(&pos, Color::Black);
        let out = verify_escape_certificate(&c, &pos, Color::White).unwrap();
        assert!(!out.valid, "Should reject wrong defender color");
    }

    #[test]
    fn certificate_verifier_is_deterministic() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let out1 = verify(&pos, Color::Black);
        let out2 = verify(&pos, Color::Black);
        assert_eq!(out1, out2);
    }

    #[test]
    fn serialized_certificate_round_trips_through_verifier() {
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
        let deserialized: EscapeCertificate = serde_json::from_str(&json).unwrap();
        let out = verify_escape_certificate(&deserialized, &pos, Color::Black).unwrap();
        assert!(out.valid, "{:?}", out.details);
    }

    #[test]
    fn static_topology_obstacle_semantic_contract_verified() {
        // Under static topology, undefended rooks are permanent obstacles.
        // The verifier should confirm the certificate is valid under this model.
        let pos = kp(&[
            (3, 3, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (6, 6, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let out = verify(&pos, Color::Black);
        assert!(out.valid, "{:?}", out.details);
    }

    // ========================================================================
    //  Serialized model identifier
    // ========================================================================

    #[test]
    fn serialized_json_contains_explicit_model_identifier() {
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
        assert!(
            json.contains("static-attacks-permanent-obstacles-v1"),
            "JSON must contain explicit model identifier: {json}"
        );
    }

    #[test]
    fn escape_certificate_json_also_contains_model_identifier() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (5, 2, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let c = cert(&pos, Color::Black);
        let json = serde_json::to_string(&c).unwrap();
        assert!(
            json.contains("static-attacks-permanent-obstacles-v1"),
            "Escape JSON must contain explicit model identifier: {json}"
        );
    }

    // ========================================================================
    //  Mutation tests — verifier must reject corrupted certificates
    // ========================================================================

    // --- FiniteStaticComponent mutations ---

    #[test]
    fn corrupted_component_size_plus_one_rejected() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let mut c = cert(&pos, Color::Black);
        if let EscapeCertificate::FiniteStaticComponent { component_size, .. } = &mut c {
            *component_size += 1;
        }
        let out = verify_escape_certificate(&c, &pos, Color::Black).unwrap();
        assert!(
            !out.valid,
            "Inflated component_size must be rejected: {:?}",
            out.details
        );
    }

    #[test]
    fn corrupted_component_size_minus_one_rejected() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let mut c = cert(&pos, Color::Black);
        if let EscapeCertificate::FiniteStaticComponent { component_size, .. } = &mut c {
            *component_size -= 1;
        }
        let out = verify_escape_certificate(&c, &pos, Color::Black).unwrap();
        assert!(
            !out.valid,
            "Deflated component_size must be rejected: {:?}",
            out.details
        );
    }

    #[test]
    fn corrupted_king_square_in_finite_component_rejected() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let mut c = cert(&pos, Color::Black);
        if let EscapeCertificate::FiniteStaticComponent { king, .. } = &mut c {
            king.x += 1;
        }
        let out = verify_escape_certificate(&c, &pos, Color::Black).unwrap();
        assert!(
            !out.valid,
            "Wrong king square must be rejected: {:?}",
            out.details
        );
    }

    #[test]
    fn corrupted_boundary_square_safe_rejected() {
        // Four-rook cage: boundary squares are attacked. If we remove the
        // rooks from the position, the boundary squares become safe and the
        // verifier should reject the certificate.
        let cage_pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let c = cert(&cage_pos, Color::Black);
        let open_pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        let out = verify_escape_certificate(&c, &open_pos, Color::Black).unwrap();
        assert!(
            !out.valid,
            "Certificate from cage must be rejected against open position: {:?}",
            out.details
        );
    }

    // --- InfiniteStaticRayEscape mutations ---

    #[test]
    fn corrupted_escape_path_non_adjacent_step_rejected() {
        let pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        let mut c = cert(&pos, Color::Black);
        if let EscapeCertificate::InfiniteStaticRayEscape { escape_path, .. } = &mut c {
            assert!(escape_path.len() >= 3, "test needs a path with >= 3 steps");
            // Replace the second step with a non-adjacent square.
            escape_path[1] = coord(999, 999);
        }
        let out = verify_escape_certificate(&c, &pos, Color::Black).unwrap();
        assert!(
            !out.valid,
            "Non-adjacent path step must be rejected: {:?}",
            out.details
        );
    }

    #[test]
    fn corrupted_escape_path_attacked_square_rejected() {
        // King at (2,2), rook at (5,2) attacks the entire row y=2.
        // The escape path avoids y=2 to the right of the king. Replace one
        // path square with (3,2) — which is king-adjacent to (2,2) but attacked.
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (5, 2, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let mut c = cert(&pos, Color::Black);
        if let EscapeCertificate::InfiniteStaticRayEscape { escape_path, .. } = &mut c {
            assert!(escape_path.len() >= 2, "test needs a path with >= 2 steps");
            // (3,2) is adjacent to king (2,2) but attacked by rook at (5,2).
            escape_path[1] = coord(3, 2);
        }
        let out = verify_escape_certificate(&c, &pos, Color::Black).unwrap();
        assert!(
            !out.valid,
            "Attacked path square must be rejected: {:?}",
            out.details
        );
    }

    #[test]
    fn corrupted_escape_direction_rejected() {
        let pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        let mut c = cert(&pos, Color::Black);
        if let EscapeCertificate::InfiniteStaticRayEscape {
            proof_rule: ProofRule::InfiniteSafeRay { direction, .. },
            ..
        } = &mut c
        {
            // Flip the direction so it points inward.
            direction.x = -direction.x;
            direction.y = -direction.y;
        }
        let out = verify_escape_certificate(&c, &pos, Color::Black).unwrap();
        assert!(
            !out.valid,
            "Flipped escape direction must be rejected: {:?}",
            out.details
        );
    }

    #[test]
    fn corrupted_non_slider_horizon_inflated_rejected() {
        let pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        let mut c = cert(&pos, Color::Black);
        if let EscapeCertificate::InfiniteStaticRayEscape {
            proof_rule:
                ProofRule::InfiniteSafeRay {
                    non_slider_horizon, ..
                },
            ..
        } = &mut c
        {
            *non_slider_horizon += 1;
        }
        let out = verify_escape_certificate(&c, &pos, Color::Black).unwrap();
        assert!(
            !out.valid,
            "Inflated non_slider_horizon must be rejected: {:?}",
            out.details
        );
    }

    #[test]
    fn corrupted_sliders_eliminated_inflated_rejected() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (5, 2, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let mut c = cert(&pos, Color::Black);
        if let EscapeCertificate::InfiniteStaticRayEscape {
            proof_rule:
                ProofRule::InfiniteSafeRay {
                    sliders_eliminated, ..
                },
            ..
        } = &mut c
        {
            *sliders_eliminated += 1;
        }
        let out = verify_escape_certificate(&c, &pos, Color::Black).unwrap();
        assert!(
            !out.valid,
            "Inflated sliders_eliminated must be rejected: {:?}",
            out.details
        );
    }

    #[test]
    fn corrupted_sliders_eliminated_deflated_rejected() {
        let pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (5, 2, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let mut c = cert(&pos, Color::Black);
        if let EscapeCertificate::InfiniteStaticRayEscape {
            proof_rule:
                ProofRule::InfiniteSafeRay {
                    sliders_eliminated, ..
                },
            ..
        } = &mut c
            && *sliders_eliminated > 0
        {
            *sliders_eliminated -= 1;
        }
        let out = verify_escape_certificate(&c, &pos, Color::Black).unwrap();
        assert!(
            !out.valid,
            "Deflated sliders_eliminated must be rejected: {:?}",
            out.details
        );
    }

    #[test]
    fn corrupted_proof_rule_mismatch_rejected() {
        // Replace InfiniteSafeRay with ExhaustedBoundedComponent on an escape.
        let pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        let mut c = cert(&pos, Color::Black);
        if let EscapeCertificate::InfiniteStaticRayEscape { proof_rule, .. } = &mut c {
            *proof_rule = ProofRule::ExhaustedBoundedComponent;
        }
        let out = verify_escape_certificate(&c, &pos, Color::Black).unwrap();
        assert!(
            !out.valid,
            "Wrong proof_rule on escape must be rejected: {:?}",
            out.details
        );
    }

    // --- Position mutations ---

    #[test]
    fn certificate_rejected_when_bishop_added_to_attack_escape_ray() {
        // Open position: king escapes along some cardinal direction.
        // Add a bishop whose diagonal intersects the escape ray.
        let open_pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        let c = cert(&open_pos, Color::Black);
        assert!(c.is_infinite_static_ray_escape());

        // Bishop at (-5, 2): its main diagonal x-y=-7 intersects y=3 at x=-4,
        // which is on the escape ray from exit (-3,3) going direction (-1,0).
        // Its anti-diagonal x+y=-3 intersects y=3 at x=-6, also on the ray.
        let modified_pos = kp(&[
            (0, 0, PieceType::King, Color::Black),
            (-5, 2, PieceType::Bishop, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let out = verify_escape_certificate(&c, &modified_pos, Color::Black).unwrap();
        assert!(
            !out.valid,
            "Bishop attacking escape ray must be rejected: {:?}",
            out.details
        );
    }

    #[test]
    fn certificate_rejected_against_superficially_similar_position() {
        // Certificate for a four-rook cage. Verify against a position with
        // a different king at the same coordinates but no cage walls.
        let cage_pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (0, 0, PieceType::Rook, Color::White),
            (4, 0, PieceType::Rook, Color::White),
            (0, 4, PieceType::Rook, Color::White),
            (4, 4, PieceType::Rook, Color::White),
            (100, 100, PieceType::King, Color::White),
        ]);
        let c = cert(&cage_pos, Color::Black);

        // Same king position, but no rooks — completely different topology.
        let similar_pos = kp(&[
            (2, 2, PieceType::King, Color::Black),
            (100, 100, PieceType::King, Color::White),
        ]);
        let out = verify_escape_certificate(&c, &similar_pos, Color::Black).unwrap();
        assert!(
            !out.valid,
            "Certificate against different position must be rejected: {:?}",
            out.details
        );
    }
}
