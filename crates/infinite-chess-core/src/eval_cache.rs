//! Position-keyed evaluation cache.
//!
//! Memoizes `evaluate_position` results by (position, side, analysis_window,
//! evaluation_mode). This is separate from the transposition table because the
//! TT stores search bounds, while the eval cache stores full heuristic scores.

use crate::coord::AnalysisWindow;
use crate::evaluation::{EvalScore, EvaluationMode, evaluate_position};
use crate::piece::Color;
use crate::position::Position;
use crate::transposition_table::{position_key, tt_config_fingerprint};
use serde::{Deserialize, Serialize};

/// Statistics for evaluation-cache operations.
#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize)]
pub struct EvalCacheStats {
    pub calls: u64,
    pub hits: u64,
    pub misses: u64,
}

/// Simple hash-map cache keyed by (position, side, window, mode).
#[derive(Default)]
pub struct EvalCache {
    map: std::collections::HashMap<u64, EvalScore>,
    stats: EvalCacheStats,
}

impl EvalCache {
    pub fn new() -> Self {
        Self {
            map: std::collections::HashMap::new(),
            stats: EvalCacheStats::default(),
        }
    }

    pub fn stats(&self) -> EvalCacheStats {
        self.stats
    }

    // NOTE: learned-evaluator paths bypass EvalCache in search.rs/quiescence.rs,
    // so the cache key does not need to include a learned-model fingerprint.
    fn cache_key(
        position: &Position,
        side: Color,
        window: AnalysisWindow,
        mode: EvaluationMode,
        fast_eval_threshold: Option<u32>,
    ) -> u64 {
        let config_hash = tt_config_fingerprint(window, mode, fast_eval_threshold, None);
        position_key(position, side, config_hash)
    }

    /// Return the cached score if present; otherwise evaluate and store.
    pub fn evaluate(
        &mut self,
        position: &Position,
        side: Color,
        window: AnalysisWindow,
        mode: EvaluationMode,
        fast_eval_threshold: Option<u32>,
    ) -> Option<EvalScore> {
        self.stats.calls += 1;
        let key = Self::cache_key(position, side, window, mode, fast_eval_threshold);
        if let Some(score) = self.map.get(&key) {
            self.stats.hits += 1;
            return Some(score.clone());
        }
        self.stats.misses += 1;
        match evaluate_position(position, side, window, mode) {
            Ok(score) => {
                self.map.insert(key, score.clone());
                Some(score)
            }
            Err(_) => None,
        }
    }
}
