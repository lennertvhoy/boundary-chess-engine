//! Fixed-size transposition table for window-bounded search.
//!
//! The table is intentionally simple: a power-of-two array of slots,
//! overwrite-by-depth on collision, and no unsafe code. It stores
//! alpha-beta search results so repeated positions can reuse scores.

use crate::coord::AnalysisWindow;
use crate::evaluation::EvaluationMode;
use crate::piece::Color;
use crate::position::{CandidateMove, Position};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// Bound type for an alpha-beta score stored in the table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Bound {
    Exact,
    Lower,
    Upper,
}

/// A single transposition-table entry.
#[derive(Clone, Debug)]
pub struct TtEntry {
    pub key: u64,
    pub depth: u32,
    pub score: i32,
    pub bound: Bound,
    pub best_move: Option<CandidateMove>,
}

/// Statistics for transposition-table operations.
#[derive(Default, Clone, Copy, Debug)]
pub struct TtStats {
    pub hits: u64,
    pub stores: u64,
    pub overwrites: u64,
}

/// Fixed-size transposition table.
pub struct TranspositionTable {
    mask: usize,
    entries: Vec<Option<TtEntry>>,
    stats: TtStats,
}

impl TranspositionTable {
    /// Create a table with `2^size_log2` slots.
    pub fn new(size_log2: u32) -> Self {
        let size = 1usize << size_log2;
        Self {
            mask: size - 1,
            entries: (0..size).map(|_| None).collect(),
            stats: TtStats::default(),
        }
    }

    /// Current table statistics.
    pub fn stats(&self) -> TtStats {
        self.stats
    }

    /// Probe the table for a position key usable at the requested depth.
    pub fn probe(&mut self, key: u64, depth: u32) -> Option<&TtEntry> {
        let index = (key as usize) & self.mask;
        if let Some(ref entry) = self.entries[index]
            && entry.key == key
            && entry.depth >= depth
        {
            self.stats.hits += 1;
            return Some(entry);
        }
        None
    }

    /// Store a search result for a position key.
    pub fn store(
        &mut self,
        key: u64,
        depth: u32,
        score: i32,
        bound: Bound,
        best_move: Option<CandidateMove>,
    ) {
        let index = (key as usize) & self.mask;
        let mut overwrite = false;
        if let Some(ref existing) = self.entries[index] {
            if existing.key != key || depth >= existing.depth {
                overwrite = true;
            } else {
                return;
            }
        }
        self.entries[index] = Some(TtEntry {
            key,
            depth,
            score,
            bound,
            best_move,
        });
        self.stats.stores += 1;
        if overwrite {
            self.stats.overwrites += 1;
        }
    }
}

/// Build a configuration fingerprint that is mixed into every position key.
///
/// This prevents TT entries from one search setting (window/eval mode/fast-eval
/// threshold) being reused under a different setting.
pub fn tt_config_fingerprint(
    window: AnalysisWindow,
    mode: EvaluationMode,
    fast_eval_threshold: Option<u32>,
    learned_model_fingerprint: Option<u64>,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    window.min_x.hash(&mut hasher);
    window.max_x.hash(&mut hasher);
    window.min_y.hash(&mut hasher);
    window.max_y.hash(&mut hasher);
    mode.hash(&mut hasher);
    fast_eval_threshold.hash(&mut hasher);
    learned_model_fingerprint.hash(&mut hasher);
    hasher.finish()
}

/// Build a stable hash key for a sparse position plus side to move.
pub fn position_key(position: &Position, side: Color, config_hash: u64) -> u64 {
    let mut hasher = DefaultHasher::new();
    position.to_compact_icn().hash(&mut hasher);
    side.hash(&mut hasher);
    config_hash.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::{AnalysisWindow, coord};
    use crate::evaluation::EvaluationMode;
    use crate::learned_eval::test_helpers::write_tiny_model;
    use crate::piece::{Color, Piece, PieceType};
    use crate::position::Position;

    #[test]
    fn tt_stores_and_retrieves_exact_score() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
        ]);
        let mut tt = TranspositionTable::new(16);
        let key = position_key(
            &position,
            Color::White,
            tt_config_fingerprint(
                AnalysisWindow {
                    min_x: -3,
                    max_x: 3,
                    min_y: -3,
                    max_y: 3,
                },
                EvaluationMode::Combined,
                None,
                None,
            ),
        );
        tt.store(key, 2, 123, Bound::Exact, None);
        assert_eq!(tt.stats().hits, 0);
        let entry = tt.probe(key, 2).expect("should find entry");
        assert_eq!(entry.score, 123);
        assert_eq!(tt.stats().hits, 1);
        assert_eq!(tt.stats().stores, 1);
    }

    #[test]
    fn tt_config_fingerprint_differs_for_different_learned_models() {
        let temp_dir = tempfile::tempdir().unwrap();

        let model_a_path = temp_dir.path().join("model_a.json");
        write_tiny_model(&model_a_path);
        let model_a = crate::learned_eval::LearnedEvaluator::from_file(&model_a_path).unwrap();

        // Slightly perturb one weight to produce a different fingerprint.
        // The weights field is private, so write a second file and reload.
        let model_b_path = temp_dir.path().join("model_b.json");
        let mut json: crate::learned_eval::LearnedModelJson =
            serde_json::from_str(&std::fs::read_to_string(&model_a_path).unwrap()).unwrap();
        json.weights[0] += 0.0001;
        std::fs::write(&model_b_path, serde_json::to_string(&json).unwrap()).unwrap();
        let model_b = crate::learned_eval::LearnedEvaluator::from_file(&model_b_path).unwrap();

        let window = AnalysisWindow {
            min_x: -3,
            max_x: 3,
            min_y: -3,
            max_y: 3,
        };
        let fp_a = tt_config_fingerprint(
            window,
            EvaluationMode::Combined,
            None,
            Some(model_a.model_fingerprint()),
        );
        let fp_b = tt_config_fingerprint(
            window,
            EvaluationMode::Combined,
            None,
            Some(model_b.model_fingerprint()),
        );
        assert_ne!(fp_a, fp_b);
    }
}
