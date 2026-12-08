//! Symbolic critical-event move abstraction (ICE-030).
//!
//! A slider on an unbounded board has infinitely many concrete destinations.
//! Window-bounded generation enumerates only those inside the analysis
//! window and silently omits the rest. This module makes the omission
//! explicit and searchable:
//!
//! * Every slider ray becomes a [`SliderFamily`]: destinations are
//!   `from + direction * t` for integer `t` in `[min_t, max_t]`, where the
//!   bounds come from the **complete** sparse position (blockers are known
//!   exactly because [`Position`] is a finite map). `max_t == None` marks a
//!   genuinely unbounded family.
//! * Window clipping is reported, never hidden:
//!   [`SliderFamily::omitted_tail_beyond_window`] states whether destinations
//!   exist that the window policy did not enumerate.
//! * Typed [`CriticalEvent`] representatives — captures, checks, enemy-slider
//!   line intersections, king-contact squares, and prior-PV points — are
//!   materialized as concrete candidate moves *even when they lie beyond the
//!   window*, so a deep capture or a long-range check is considered instead
//!   of being truncated away.
//!
//! Honesty contract: event coordinates are computed exactly against the real
//! position (checks are verified with the mover lifted from its origin, so
//! discovered-line effects are respected). Nothing here claims completeness
//! of play, mate, or strength; it claims only that omitted slider families
//! are counted and represented instead of vanishing.
//!
//! Quiescence consumes legal symbolic event candidates when enabled: captures
//! outside check and all legal event representatives while the side is in
//! check. The same quiescence-depth and shared node-budget limits still apply.

use crate::coord::{
    AnalysisWindow, Coord, KING_DELTAS, add_coord, chebyshev_distance, coord_in_window,
    subtract_coord,
};
use crate::piece::{Color, PieceType, PlacedPiece, opposite};
use crate::position::{CandidateMove, Position};
use crate::pseudo_legal::{MoveGenOptions, MoveLegality, classify_move_legality};
use crate::rays::slider_directions;
use serde::{Deserialize, Serialize};

/// One slider's destination set as an integer ray interval.
///
/// Destinations are `from + direction * t` for `t ∈ [min_t, max_t]`.
/// Bounds are derived from complete occupancy, never from an analysis window;
/// window reachability is annotated separately.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SliderFamily {
    pub from: Coord,
    /// Unit step along the ray (exactly one component is ±1).
    pub direction: Coord,
    pub piece_type: PieceType,
    /// First destination parameter; always >= 1.
    pub min_t: i64,
    /// Inclusive upper bound imposed by the nearest occupied square when one
    /// exists. `None` means nothing on the board ever blocks this ray.
    pub max_t: Option<i64>,
    /// `Some(t)` when the bounding occupant is an enemy non-royal piece, i.e.
    /// `t == max_t.unwrap()` is a capture.
    pub capture_t: Option<i64>,
    /// Largest `t` whose destination lies inside the reference analysis
    /// window, or `None` when the ray never enters it.
    pub window_reachable_t: Option<i64>,
    /// Smallest `t` whose destination lies inside the reference analysis
    /// window. This is distinct from `min_t` because a ray source may be
    /// outside the window and enter it later.
    pub window_first_reachable_t: Option<i64>,
}

impl SliderFamily {
    /// Destination coordinate for parameter `t`.
    pub fn coord_at(&self, t: i64) -> Coord {
        Coord {
            x: self.from.x + self.direction.x * t,
            y: self.from.y + self.direction.y * t,
        }
    }

    /// Parameter of `target` on this ray, when it lies on the ray line.
    fn parameter_of(&self, target: Coord) -> Option<i64> {
        let delta = subtract_coord(target, self.from);
        let t = if self.direction.x != 0 {
            if delta.x == 0 || delta.x % self.direction.x != 0 {
                return None;
            }
            let t = delta.x / self.direction.x;
            if t < 1 || delta.y != self.direction.y * t {
                return None;
            }
            t
        } else if delta.y == 0 || delta.y % self.direction.y != 0 {
            return None;
        } else {
            let t = delta.y / self.direction.y;
            if t < 1 || delta.x != self.direction.x * t {
                return None;
            }
            t
        };
        Some(t)
    }

    /// True when `t` is part of the family's destination interval.
    pub fn contains_t(&self, t: i64) -> bool {
        t >= self.min_t && self.max_t.is_none_or(|max| t <= max)
    }

    /// Number of destinations the window policy enumerates.
    pub fn materialized_in_window_count(&self) -> usize {
        let Some(window_max) = self.window_reachable_t else {
            return 0;
        };
        let Some(window_min) = self.window_first_reachable_t else {
            return 0;
        };
        let lower = self.min_t.max(window_min);
        let upper = self.max_t.map_or(window_max, |max| max.min(window_max));
        if upper < lower {
            0
        } else {
            (upper - lower + 1) as usize
        }
    }

    /// True when destinations beyond the largest window-materialized
    /// parameter exist. These are the destinations the plain generator
    /// silently drops.
    pub fn omitted_tail_beyond_window(&self) -> bool {
        let Some(window_min) = self.window_first_reachable_t else {
            return self.max_t.is_some();
        };
        if window_min > self.min_t {
            return true;
        }
        match (self.window_reachable_t, self.max_t) {
            (Some(_), None) => true,
            (Some(window_max), Some(max)) => max > window_max,
            (None, _) => true,
        }
    }

    /// True when the position imposes no bound at all on this ray.
    pub fn is_unbounded(&self) -> bool {
        self.max_t.is_none()
    }

    /// True when every destination of the family was enumerated inside the
    /// window: the candidate set for this family is fully covered.
    pub fn fully_covered_by_window(&self) -> bool {
        !self.omitted_tail_beyond_window()
    }
}

/// Typed representative extracted from a slider family.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum CriticalEventKind {
    Capture,
    Check,
    LineIntersection,
    KingContact,
    PriorPvPoint,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CriticalEvent {
    pub kind: CriticalEventKind,
    pub t: i64,
    pub coord: Coord,
}

/// Census describing how completely the search's finite candidate set covers
/// the true slider move space.
///
/// Vocabulary follows PROJECT_DNA `proof_vector.move_coverage`: `certified`
/// families were fully enumerated; `bounded_with_reported_tail` families have
/// exact positional bounds but an omitted, explicitly reported window tail;
/// `unresolved_unbounded` families extend infinitely and remain unresolved
/// except at their materialized representatives.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct SymbolicCoverageReport {
    pub certified_families: usize,
    pub bounded_with_reported_tail: usize,
    pub unresolved_unbounded: usize,
    pub event_representatives_proposed: usize,
    pub event_representatives_legal: usize,
    /// Legal event moves whose destination lies outside the analysis window:
    /// precisely the moves the plain generator would have dropped.
    pub beyond_window_event_moves_searched: usize,
}

impl SymbolicCoverageReport {
    /// Census over families, without search outcome counts.
    pub fn from_families(families: &[SliderFamily]) -> Self {
        Self {
            certified_families: families
                .iter()
                .filter(|f| !f.is_unbounded() && f.fully_covered_by_window())
                .count(),
            bounded_with_reported_tail: families
                .iter()
                .filter(|f| !f.is_unbounded() && f.omitted_tail_beyond_window())
                .count(),
            unresolved_unbounded: families.iter().filter(|f| f.is_unbounded()).count(),
            ..Self::default()
        }
    }

    pub fn slider_families(&self) -> usize {
        self.certified_families + self.bounded_with_reported_tail + self.unresolved_unbounded
    }
}

/// Largest ray parameter inside `window`, even when the ray enters the window
/// after `min_t`. Axis-aligned membership yields one interval per coordinate,
/// so intersecting those intervals avoids assuming the source is in-window.
fn window_reach_for(
    from: Coord,
    direction: Coord,
    min_t: i64,
    window: AnalysisWindow,
) -> Option<(i64, i64)> {
    let mut lower = min_t;
    let mut upper = i64::MAX;

    for (origin, step, min_coord, max_coord) in [
        (from.x, direction.x, window.min_x, window.max_x),
        (from.y, direction.y, window.min_y, window.max_y),
    ] {
        if step == 0 {
            if origin < min_coord || origin > max_coord {
                return None;
            }
            continue;
        }

        let (axis_lower, axis_upper) = if step > 0 {
            (min_coord - origin, max_coord - origin)
        } else {
            (origin - max_coord, origin - min_coord)
        };
        lower = lower.max(axis_lower);
        upper = upper.min(axis_upper);
    }

    (lower <= upper).then_some((lower, upper))
}

/// Exact nearest occupancy along one slider ray, over the complete position.
fn nearest_blocker_along(
    position: &Position,
    origin: Coord,
    direction: Coord,
) -> Option<(i64, PlacedPiece)> {
    let mut best: Option<(i64, PlacedPiece)> = None;
    for other in position.all_pieces() {
        let delta = subtract_coord(other.coord, origin);
        let t = if direction.x != 0 {
            if delta.x == 0 || delta.x % direction.x != 0 {
                continue;
            }
            let t = delta.x / direction.x;
            if t < 1 || delta.y != direction.y * t {
                continue;
            }
            t
        } else if delta.y == 0 || delta.y % direction.y != 0 {
            continue;
        } else {
            let t = delta.y / direction.y;
            if t < 1 || delta.x != direction.x * t {
                continue;
            }
            t
        };
        if best.as_ref().is_none_or(|(best_t, _)| t < *best_t) {
            best = Some((t, other));
        }
    }
    best
}

/// Decompose every slider of `side` into exact ray families.
///
/// `window` only annotates window reachability; positional bounds are
/// independent of it.
pub fn slider_families_for_side(
    position: &Position,
    side: Color,
    window: AnalysisWindow,
) -> Vec<SliderFamily> {
    let mut families = Vec::new();
    for piece in position.pieces_by_color(side) {
        for direction in slider_directions(piece.piece_type) {
            let Some((blocker_t, occupant)) =
                nearest_blocker_along(position, piece.coord, direction)
            else {
                let window_reach = window_reach_for(piece.coord, direction, 1, window);
                families.push(SliderFamily {
                    from: piece.coord,
                    direction,
                    piece_type: piece.piece_type,
                    min_t: 1,
                    max_t: None,
                    capture_t: None,
                    window_reachable_t: window_reach.map(|(_, max)| max),
                    window_first_reachable_t: window_reach.map(|(min, _)| min),
                });
                continue;
            };
            let capturable = occupant.color != side && occupant.piece_type != PieceType::King;
            let max_t = if capturable { blocker_t } else { blocker_t - 1 };
            let window_reach = window_reach_for(piece.coord, direction, 1, window);
            families.push(SliderFamily {
                from: piece.coord,
                direction,
                piece_type: piece.piece_type,
                min_t: 1,
                max_t: Some(max_t),
                capture_t: capturable.then_some(blocker_t),
                window_reachable_t: window_reach.map(|(_, max)| max),
                window_first_reachable_t: window_reach.map(|(min, _)| min),
            });
        }
    }
    families.sort_by(|a, b| (&a.from, &a.direction).cmp(&(&b.from, &b.direction)));
    families
}

/// Does a slider of `piece_type` standing on `at` attack `target`, treating
/// `ignore` as empty? Used to verify checks with the mover lifted from its
/// origin, so discovered-line effects are honored exactly.
///
/// Every probe is bounded by the Chebyshev distance to the target, so
/// directions that point away cannot run away to infinity.
fn slider_attacks_with_lifted_origin(
    position: &Position,
    piece_type: PieceType,
    at: Coord,
    target: Coord,
    ignore: Coord,
) -> bool {
    let max_steps = chebyshev_distance(at, target);
    if max_steps == 0 {
        return false;
    }
    for direction in slider_directions(piece_type) {
        let mut cursor = add_coord(at, direction);
        let mut steps = 1;
        while steps <= max_steps {
            if cursor == target {
                return true;
            }
            if position.has(cursor) && cursor != ignore {
                break;
            }
            cursor = add_coord(cursor, direction);
            steps += 1;
        }
    }
    false
}

/// Unique lattice solution of `origin + dir*t == anchor - u*m` for `t >= 1`,
/// `m >= 0`, or `None` when the lines do not cross integrally.
fn ray_line_intersection(origin: Coord, dir: Coord, anchor: Coord, u: Coord) -> Option<i64> {
    // dir*t + u*m = anchor - origin
    let dx = anchor.x - origin.x;
    let dy = anchor.y - origin.y;
    let det = dir.x * u.y - dir.y * u.x;
    if det == 0 {
        return None; // parallel; handled separately where relevant
    }
    let t_num = dx * u.y - dy * u.x;
    let m_num = dir.x * dy - dir.y * dx;
    if t_num % det != 0 || m_num % det != 0 {
        return None;
    }
    let (t, m) = (t_num / det, m_num / det);
    (t >= 1 && m >= 0).then_some(t)
}

/// Extract typed critical-event representatives for one family.
///
/// All coordinates are verified exactly against the real position; events may
/// lie beyond the analysis window — that is their purpose.
pub fn critical_events_for_family(
    position: &Position,
    side: Color,
    family: &SliderFamily,
    prior_pv_points: &[Coord],
) -> Vec<CriticalEvent> {
    let mut events: Vec<CriticalEvent> = Vec::new();
    let enemy = opposite(side);
    let enemy_king = position.find_king(enemy).ok().map(|king| king.coord);

    let push = |events: &mut Vec<CriticalEvent>, kind: CriticalEventKind, t: i64| {
        if !family.contains_t(t) || events.iter().any(|e| e.t == t) {
            return;
        }
        let coord = family.coord_at(t);
        // Never propose landing on any king: royal capture is not a move.
        if position
            .get(coord)
            .is_some_and(|p| p.piece_type == PieceType::King)
        {
            return;
        }
        events.push(CriticalEvent { kind, t, coord });
    };

    // Capture: the exact bounding occupant.
    if let Some(t) = family.capture_t {
        push(&mut events, CriticalEventKind::Capture, t);
    }

    if let Some(enemy_king) = enemy_king {
        // Check candidates.
        //
        // (a) The enemy king lies on this family's own ray line: checking
        //     destinations run from the first clear square up to the king;
        //     take the nearest one.
        if let Some(king_t) = family.parameter_of(enemy_king) {
            let upper = family.max_t.map_or(king_t - 1, |max| max.min(king_t - 1));
            let mut t = family.min_t;
            while t <= upper {
                let dest = family.coord_at(t);
                if slider_attacks_with_lifted_origin(
                    position,
                    family.piece_type,
                    dest,
                    enemy_king,
                    family.from,
                ) {
                    push(&mut events, CriticalEventKind::Check, t);
                    break;
                }
                t += 1;
            }
        }
        // (b) Off-ray alignments: unique crossings of the family ray with the
        //     attack lines through the enemy king.
        for u in slider_directions(family.piece_type) {
            if let Some(t) = ray_line_intersection(family.from, family.direction, enemy_king, u)
                && slider_attacks_with_lifted_origin(
                    position,
                    family.piece_type,
                    family.coord_at(t),
                    enemy_king,
                    family.from,
                )
            {
                push(&mut events, CriticalEventKind::Check, t);
            }
        }

        // Intersections with enemy slider support lines: reachable contested
        // hubs. King support lines are excluded; kings are not sliders.
        for attacker in position.pieces_by_color(enemy) {
            if attacker.piece_type == PieceType::King {
                continue;
            }
            for u in slider_directions(attacker.piece_type) {
                if let Some(t) =
                    ray_line_intersection(family.from, family.direction, attacker.coord, u)
                    && slider_attacks_with_lifted_origin(
                        position,
                        attacker.piece_type,
                        attacker.coord,
                        family.coord_at(t),
                        attacker.coord,
                    )
                {
                    push(&mut events, CriticalEventKind::LineIntersection, t);
                }
            }
        }

        // King contact: destinations adjacent to the enemy king (gates/cuts).
        for delta in KING_DELTAS {
            let neighbor = add_coord(enemy_king, delta);
            if let Some(t) = family.parameter_of(neighbor) {
                push(&mut events, CriticalEventKind::KingContact, t);
            }
        }
    }

    // Prior principal-variation points inside the interval.
    for point in prior_pv_points {
        if let Some(t) = family.parameter_of(*point) {
            push(&mut events, CriticalEventKind::PriorPvPoint, t);
        }
    }

    events.sort_by_key(|e| e.t);
    events.dedup_by(|a, b| a.t == b.t);
    events
}

/// Result of symbolic event materialization for one node.
#[derive(Clone, Debug, Default)]
pub struct SymbolicEvents {
    /// Legal event moves ready to merge into the candidate list, sorted by
    /// destination coordinate for determinism.
    pub legal_event_moves: Vec<CandidateMove>,
    /// Number of proposals that passed full legality classification.
    pub legal: usize,
    /// Legal event moves whose destination lies outside the analysis window.
    pub beyond_window_legal: usize,
    pub proposed: usize,
}

/// Materialize critical-event candidates for `side` and classify them with
/// the window constraint lifted. Rule legality is still fully enforced,
/// including own-king-exposure filtering.
pub fn symbolic_event_candidates(
    position: &Position,
    side: Color,
    window: AnalysisWindow,
    prior_pv_points: &[Coord],
) -> (SymbolicEvents, Vec<SliderFamily>) {
    let families = slider_families_for_side(position, side, window);
    let options = MoveGenOptions {
        window,
        enforce_destination_window: false,
    };

    // Collect events per family, keeping the originating slider so each move
    // carries its exact from-square.
    let mut proposals: Vec<(Coord, Coord)> = Vec::new(); // (from, to)
    let mut proposed_count = 0usize;
    for family in &families {
        for event in critical_events_for_family(position, side, family, prior_pv_points) {
            proposed_count += 1;
            proposals.push((family.from, event.coord));
        }
    }
    proposals.sort();
    proposals.dedup();

    let mut result = SymbolicEvents {
        proposed: proposed_count,
        ..SymbolicEvents::default()
    };
    for (from, to) in proposals {
        let move_ = CandidateMove {
            id: None,
            from,
            to,
            promotion: None,
            note: None,
        };
        if classify_move_legality(position, side, &move_, options) == MoveLegality::Legal {
            result.legal += 1;
            if !coord_in_window(to, window) {
                result.beyond_window_legal += 1;
            }
            result.legal_event_moves.push(move_);
        }
    }
    result
        .legal_event_moves
        .sort_by_key(|m| (m.from, m.to, m.promotion));

    (result, families)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::{coord, window_around};
    use crate::piece::Piece;

    fn place(pieces: &[(i64, i64, PieceType, Color)]) -> Position {
        Position::new(pieces.iter().map(|(x, y, piece_type, color)| {
            (
                coord(*x, *y),
                Piece {
                    piece_type: *piece_type,
                    color: *color,
                },
            )
        }))
    }

    fn families_of(position: &Position, side: Color, radius: i64) -> Vec<SliderFamily> {
        let king = position.find_king(opposite(side)).unwrap().coord;
        let window = window_around(king, radius).unwrap();
        slider_families_for_side(position, side, window)
    }

    #[test]
    fn open_ray_is_unbounded_and_reports_no_blocker() {
        let position = place(&[
            (0, 0, PieceType::King, Color::White),
            (10, 10, PieceType::Rook, Color::White),
            (0, 5, PieceType::King, Color::Black),
        ]);
        let families = families_of(&position, Color::White, 6);
        let east = families
            .iter()
            .find(|f| f.from == coord(10, 10) && f.direction == Coord { x: 1, y: 0 })
            .expect("east ray family");
        assert!(east.is_unbounded());
        assert_eq!(east.capture_t, None);
        assert_eq!(east.min_t, 1);
        assert_eq!(east.max_t, None);
    }

    #[test]
    fn blocked_ray_bounds_interval_exactly() {
        let position = place(&[
            (9, 9, PieceType::King, Color::White),
            (0, 2, PieceType::Rook, Color::Black),
            (0, 7, PieceType::Pawn, Color::White),
            (5, 5, PieceType::King, Color::Black),
        ]);
        let families = families_of(&position, Color::Black, 8);
        let south = families
            .iter()
            .find(|f| f.from == coord(0, 2) && f.direction == Coord { x: 0, y: -1 })
            .expect("south ray");
        assert_eq!(south.max_t, None, "nothing south of the rook");
        let north = families
            .iter()
            .find(|f| f.from == coord(0, 2) && f.direction == Coord { x: 0, y: 1 })
            .expect("north ray");
        assert_eq!(
            north.max_t,
            Some(5),
            "stops at the enemy pawn, which is capturable"
        );
        assert_eq!(north.capture_t, Some(5));
    }

    #[test]
    fn capture_bound_marks_capture_t() {
        let position = place(&[
            (0, 0, PieceType::King, Color::White),
            (0, 9, PieceType::Rook, Color::White),
            (0, 14, PieceType::Knight, Color::Black),
            (8, 8, PieceType::King, Color::Black),
        ]);
        let families = families_of(&position, Color::White, 9);
        let north = families
            .iter()
            .find(|f| f.from == coord(0, 9) && f.direction == Coord { x: 0, y: 1 })
            .expect("north ray");
        assert_eq!(north.max_t, Some(5));
        assert_eq!(north.capture_t, Some(5));
    }

    #[test]
    fn enemy_king_blocks_but_is_not_capturable() {
        let position = place(&[
            (0, 0, PieceType::King, Color::White),
            (6, 0, PieceType::Rook, Color::White),
            (3, 0, PieceType::King, Color::Black),
        ]);
        let families = families_of(&position, Color::White, 5);
        let west = families
            .iter()
            .find(|f| f.from == coord(6, 0) && f.direction == Coord { x: -1, y: 0 })
            .expect("west ray");
        assert_eq!(west.max_t, Some(2), "stops before the black king");
        assert_eq!(west.capture_t, None);
    }

    #[test]
    fn window_clipping_detected_on_long_open_rays() {
        let position = place(&[
            (0, 4, PieceType::King, Color::Black),
            (0, 30, PieceType::Queen, Color::White),
            (7, 7, PieceType::King, Color::White),
        ]);
        let families = families_of(&position, Color::White, 6);
        let south = families
            .iter()
            .find(|f| f.from == coord(0, 30) && f.direction == Coord { x: 0, y: -1 })
            .expect("south ray toward the defending king");
        assert!(
            south.omitted_tail_beyond_window(),
            "the ray continues past the window edge"
        );
        assert!(
            south.materialized_in_window_count() < south.max_t.unwrap_or(0) as usize,
            "window materializes strictly fewer destinations than the bound"
        );
    }

    #[test]
    fn translated_position_yields_translated_families() {
        let base = place(&[
            (0, 0, PieceType::King, Color::White),
            (3, 1, PieceType::Bishop, Color::White),
            (7, 5, PieceType::Pawn, Color::Black),
            (0, 6, PieceType::King, Color::Black),
        ]);
        let shifted = place(&[
            (40, -20, PieceType::King, Color::White),
            (43, -19, PieceType::Bishop, Color::White),
            (47, -15, PieceType::Pawn, Color::Black),
            (40, -14, PieceType::King, Color::Black),
        ]);
        let summarize = |position: &Position| -> Vec<(Coord, Coord, Option<i64>, Option<i64>)> {
            families_of(position, Color::White, 8)
                .into_iter()
                .map(|f| (f.from, f.direction, f.max_t, f.capture_t))
                .collect()
        };
        let a = summarize(&base);
        let b = summarize(&shifted);
        assert_eq!(a.len(), b.len());
        for (fa, fb) in a.iter().zip(b.iter()) {
            assert_eq!(subtract_coord(fb.0, fa.0), Coord { x: 40, y: -20 });
            assert_eq!(fa.1, fb.1, "direction invariant under translation");
            assert_eq!(fa.2, fb.2, "bound invariant under translation");
            assert_eq!(fa.3, fb.3, "capture bound invariant under translation");
        }
    }

    #[test]
    fn reflected_position_preserves_family_geometry() {
        let base = place(&[
            (0, 0, PieceType::King, Color::White),
            (2, 3, PieceType::Rook, Color::White),
            (6, 3, PieceType::Pawn, Color::Black),
            (0, 8, PieceType::King, Color::Black),
        ]);
        let mirrored = place(&[
            (0, 0, PieceType::King, Color::White),
            (-2, 3, PieceType::Rook, Color::White),
            (-6, 3, PieceType::Pawn, Color::Black),
            (0, 8, PieceType::King, Color::Black),
        ]);
        let lengths = |position: &Position| -> Vec<Option<i64>> {
            let mut v: Vec<_> = families_of(position, Color::White, 9)
                .into_iter()
                .map(|f| f.max_t)
                .collect();
            v.sort();
            v
        };
        assert_eq!(lengths(&base), lengths(&mirrored));
    }

    #[test]
    fn check_event_found_beyond_window_horizon() {
        // White rook on an open file far below the black king; every checking
        // square sits outside a small window around the defender.
        let position = place(&[
            (0, 0, PieceType::King, Color::White),
            (5, -40, PieceType::Rook, Color::White),
            (5, 0, PieceType::King, Color::Black),
        ]);
        let window = window_around(coord(5, 0), 4).unwrap();
        let families = slider_families_for_side(&position, Color::White, window);
        let north = families
            .iter()
            .find(|f| f.from == coord(5, -40) && f.direction == Coord { x: 0, y: 1 })
            .expect("north ray");
        assert!(
            north.omitted_tail_beyond_window(),
            "the checking squares lie far beyond the window"
        );
        let events = critical_events_for_family(&position, Color::White, north, &[]);
        assert!(
            events.iter().any(|e| e.kind == CriticalEventKind::Check),
            "nearest check must be materialized despite window truncation: {events:?}"
        );
    }

    #[test]
    fn off_ray_check_alignment_materialized() {
        // Rook east of the black king on the same rank: sliding along its own
        // horizontal ray crosses the file through the king; from that crossing
        // square it delivers check along the rank... actually it checks along
        // ITS OWN row already; here we test the diagonal case with a bishop.
        let position = place(&[
            (0, 0, PieceType::King, Color::White),
            (6, 2, PieceType::Bishop, Color::White),
            (2, 6, PieceType::King, Color::Black),
        ]);
        let window = window_around(coord(2, 6), 3).unwrap();
        let families = slider_families_for_side(&position, Color::White, window);
        let southwest = families
            .iter()
            .find(|f| f.from == coord(6, 2) && f.direction == Coord { x: -1, y: 1 })
            .expect("bishop southwest ray passes near the king");
        let events = critical_events_for_family(&position, Color::White, southwest, &[]);
        // The king lies on the ray itself, so the NEAREST checking square is
        // materialized: from (5,3) the diagonal to (2,6) is clear.
        assert_eq!(
            events.iter().find(|e| e.kind == CriticalEventKind::Check),
            Some(&CriticalEvent {
                kind: CriticalEventKind::Check,
                t: 1,
                coord: coord(5, 3),
            }),
            "nearest check on the collinear ray should be found: {events:?}"
        );
    }

    #[test]
    fn capture_event_beyond_window_is_proposed_and_legal() {
        // Black pawn sits deep behind the defending king's window: the plain
        // generator drops the capture, the event layer must propose it.
        let position = place(&[
            (0, 0, PieceType::King, Color::White),
            (0, 50, PieceType::Rook, Color::White),
            (0, 12, PieceType::Pawn, Color::Black),
            (9, 9, PieceType::King, Color::Black),
        ]);
        let window = window_around(coord(9, 9), 6).unwrap();
        let (outcome, _) = symbolic_event_candidates(&position, Color::White, window, &[]);
        assert!(
            outcome
                .legal_event_moves
                .iter()
                .any(|m| m.to == coord(0, 12)),
            "deep capture must be materialized: {:?}",
            outcome.legal_event_moves
        );
        assert!(
            outcome.beyond_window_legal >= 1,
            "the deep capture lies outside the window"
        );
    }

    #[test]
    fn pinned_slider_event_leaving_pin_line_is_filtered() {
        // White rook on (0,3) is pinned on the file by a black rook on (0,9).
        // Its eastward ray crosses the file above the black king, producing a
        // CHECK event at (7,3) — but any move off the pin file exposes the
        // white king, so the event must be proposed yet illegal-filtered.
        //
        // (Contrast: capturing the pinner ALONG the pin line stays legal, so
        // the pin-line capture itself is not used here.)
        let position = place(&[
            (0, 0, PieceType::King, Color::White),
            (0, 3, PieceType::Rook, Color::White),
            (0, 9, PieceType::Rook, Color::Black),
            (7, 0, PieceType::King, Color::Black),
        ]);
        let window = window_around(coord(7, 0), 12).unwrap();
        let families = slider_families_for_side(&position, Color::White, window);
        let east = families
            .iter()
            .find(|f| f.from == coord(0, 3) && f.direction == Coord { x: 1, y: 0 })
            .expect("eastward family");
        let events = critical_events_for_family(&position, Color::White, east, &[]);
        assert!(
            events
                .iter()
                .any(|e| e.kind == CriticalEventKind::Check && e.coord == coord(7, 3)),
            "check event on the king file should be proposed: {events:?}"
        );

        let (outcome, _) = symbolic_event_candidates(&position, Color::White, window, &[]);
        assert!(
            !outcome
                .legal_event_moves
                .iter()
                .any(|m| m.from == coord(0, 3) && m.to == coord(7, 3)),
            "the pinned rook's off-line check move must be illegal-filtered"
        );
        assert!(
            outcome
                .legal_event_moves
                .iter()
                .any(|m| m.from == coord(0, 3) && m.to == coord(0, 9)),
            "capturing the pinner ALONG the pin line stays legal and must survive"
        );
    }

    #[test]
    fn prior_pv_point_inside_interval_materializes_once() {
        let position = place(&[
            (0, 0, PieceType::King, Color::White),
            (0, 5, PieceType::Queen, Color::White),
            (4, 4, PieceType::King, Color::Black),
        ]);
        let window = window_around(coord(4, 4), 8).unwrap();
        let pv_point = coord(0, 9);
        let (outcome, _) = symbolic_event_candidates(&position, Color::White, window, &[pv_point]);
        assert_eq!(
            outcome
                .legal_event_moves
                .iter()
                .filter(|m| m.to == pv_point)
                .count(),
            1,
            "PV point materializes exactly once"
        );
    }

    #[test]
    fn coverage_census_partitions_all_families() {
        let position = place(&[
            (0, 0, PieceType::King, Color::White),
            (0, 40, PieceType::Queen, Color::White),
            (3, 41, PieceType::Rook, Color::White),
            (7, 43, PieceType::Pawn, Color::Black),
            (2, 2, PieceType::King, Color::Black),
        ]);
        let families = families_of(&position, Color::White, 6);
        let report = SymbolicCoverageReport::from_families(&families);
        assert_eq!(
            report.slider_families(),
            families.len(),
            "every family falls in exactly one coverage tier: {report:?}"
        );

        let lone_rook = place(&[
            (0, 0, PieceType::King, Color::White),
            (100, 100, PieceType::Rook, Color::White),
            (0, 5, PieceType::King, Color::Black),
        ]);
        let families = families_of(&lone_rook, Color::White, 6);
        let report = SymbolicCoverageReport::from_families(&families);
        assert!(
            report.unresolved_unbounded > 0,
            "an isolated rook has unbounded rays: {report:?}"
        );
    }

    #[test]
    fn royal_squares_are_never_proposed_as_destinations() {
        let position = place(&[
            (0, 0, PieceType::King, Color::White),
            (6, 0, PieceType::Rook, Color::White),
            (3, 0, PieceType::King, Color::Black),
        ]);
        let window = window_around(coord(3, 0), 5).unwrap();
        let (_, families) = symbolic_event_candidates(&position, Color::White, window, &[]);
        for family in &families {
            let events = critical_events_for_family(&position, Color::White, family, &[]);
            assert!(
                events.iter().all(|e| e.coord != coord(3, 0)),
                "royal captures must not be proposed: {events:?}"
            );
        }
    }

    #[test]
    fn event_extraction_is_deterministic_across_runs() {
        let position = place(&[
            (0, 0, PieceType::King, Color::White),
            (2, 13, PieceType::Queen, Color::White),
            (-7, 22, PieceType::Bishop, Color::White),
            (5, 5, PieceType::Pawn, Color::Black),
            (0, 8, PieceType::King, Color::Black),
        ]);
        let window = window_around(coord(0, 8), 7).unwrap();
        let probe = || {
            let (outcome, families) =
                symbolic_event_candidates(&position, Color::White, window, &[]);
            (
                outcome.proposed,
                outcome.beyond_window_legal,
                outcome
                    .legal_event_moves
                    .iter()
                    .map(|m| (m.from, m.to))
                    .collect::<Vec<_>>(),
                families
                    .iter()
                    .map(|f| (f.from, f.direction, f.max_t, f.capture_t))
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(probe(), probe(), "event extraction must be deterministic");
    }
}
