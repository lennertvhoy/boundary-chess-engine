use crate::coord::{AnalysisWindow, Coord, KING_DELTAS, add_coord, coord_in_window, coord_key};
use crate::king_safety::{KingSafetyMap, calculate_king_safety_map};
use crate::piece::Color;
use crate::position::Position;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EscapeComponent {
    pub id: usize,
    pub size: usize,
    pub touches_boundary: bool,
    pub boundary_square_count: usize,
    pub sample_squares: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EscapeTopology {
    pub safety: KingSafetyMap,
    pub components: Vec<EscapeComponent>,
    pub component_by_square: BTreeMap<String, usize>,
    pub king_reachable_component_ids: Vec<usize>,
    pub king_reachable_safe_count: usize,
    pub king_reachable_boundary_count: usize,
    pub king_escape_port_count: usize,
}

fn neighbors(square: Coord, window: AnalysisWindow) -> Vec<Coord> {
    KING_DELTAS
        .iter()
        .map(|delta| add_coord(square, *delta))
        .filter(|next| coord_in_window(*next, window))
        .collect()
}

pub fn compute_escape_topology(
    position: &Position,
    defender: Color,
    window: AnalysisWindow,
) -> anyhow::Result<EscapeTopology> {
    let safety = calculate_king_safety_map(position, defender, window)?;
    let mut visited = BTreeSet::new();
    let mut component_by_square = BTreeMap::new();
    let mut components = Vec::new();

    for safe_square in safety.safe_squares.values() {
        if visited.contains(&safe_square.key) {
            continue;
        }

        let mut queue = VecDeque::from([safe_square.coord]);
        let mut keys = Vec::new();
        let mut boundary_square_count = 0;
        visited.insert(safe_square.key.clone());

        while let Some(current) = queue.pop_front() {
            let key = coord_key(current);
            keys.push(key.clone());
            if safety
                .safe_squares
                .get(&key)
                .is_some_and(|safe| safe.boundary)
            {
                boundary_square_count += 1;
            }

            for next in neighbors(current, window) {
                let next_key = coord_key(next);
                if !safety.safe_squares.contains_key(&next_key) || visited.contains(&next_key) {
                    continue;
                }
                visited.insert(next_key);
                queue.push_back(next);
            }
        }

        let component_id = components.len();
        keys.sort();
        for key in &keys {
            component_by_square.insert(key.clone(), component_id);
        }
        components.push(EscapeComponent {
            id: component_id,
            size: keys.len(),
            touches_boundary: boundary_square_count > 0,
            boundary_square_count,
            sample_squares: keys.iter().take(12).cloned().collect(),
        });
    }

    let mut reachable_ids = BTreeSet::new();
    if let Some(current_component) = component_by_square.get(&coord_key(safety.king)) {
        reachable_ids.insert(*current_component);
    }
    for escape_square in &safety.immediate_escape_squares {
        if let Some(id) = component_by_square.get(&escape_square.key) {
            reachable_ids.insert(*id);
        }
    }
    let king_reachable_component_ids = reachable_ids.iter().copied().collect::<Vec<_>>();
    let reachable_components = king_reachable_component_ids
        .iter()
        .map(|id| &components[*id])
        .collect::<Vec<_>>();

    Ok(EscapeTopology {
        king_reachable_safe_count: reachable_components
            .iter()
            .map(|component| component.size)
            .sum(),
        king_reachable_boundary_count: reachable_components
            .iter()
            .map(|component| component.boundary_square_count)
            .sum(),
        king_escape_port_count: safety.immediate_escape_squares.len(),
        safety,
        components,
        component_by_square,
        king_reachable_component_ids,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::load_fixture;

    #[test]
    fn computes_connected_components_and_boundary_leaks() {
        let fixture = load_fixture(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../src/fixtures/example-containment.json"
        ))
        .unwrap();
        let topology =
            compute_escape_topology(&fixture.position, Color::Black, fixture.analysis_window)
                .unwrap();
        assert!(topology.safety.safe_square_count > 0);
        assert!(topology.components.len() > 1);
        assert!(topology.king_reachable_safe_count > 0);
        assert!(topology.king_reachable_boundary_count > 0);
    }
}
