//! Learned evaluator for data-driven evaluation (ICE-024A).
//!
//! This module wraps a small linear model produced by the Python training
//! script. The model is loaded from JSON and scores positions by taking the
//! dot product of learned weights with the stable 40-dimensional feature
//! vector produced by [`crate::features::extract_features`].

use crate::coord::AnalysisWindow;
use crate::features::{FEATURE_COUNT, FEATURE_NAMES, FeatureVector, extract_features};
use crate::piece::Color;
use crate::position::GameState;
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

/// On-disk representation of a trained linear model.
///
/// This schema is emitted by `scripts/train_evaluator.py` and consumed by
/// [`LearnedEvaluator::from_file`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LearnedModelJson {
    pub schema_version: u32,
    pub model_type: String,
    pub feature_names: Vec<String>,
    pub weights: Vec<f64>,
    pub bias: f64,
    #[serde(default)]
    pub metrics: serde_json::Value,
    #[serde(default)]
    pub provenance: String,
    #[serde(default)]
    pub training_args: serde_json::Value,
}

/// Lightweight metadata about a loaded learned model.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LearnedModelInfo {
    pub schema_version: u32,
    pub model_type: String,
    pub feature_count: usize,
}

/// A loaded learned evaluator ready to score positions.
#[derive(Clone, Debug)]
pub struct LearnedEvaluator {
    pub feature_names: Vec<String>,
    pub weights: Vec<f64>,
    pub bias: f64,
    pub model_type: String,
    schema_version: u32,
    model_fingerprint: u64,
}

fn compute_model_fingerprint(weights: &[f64], bias: f64, schema_version: u32) -> u64 {
    let mut h: u64 = 0x9e3779b97f4a7c15;
    for w in weights {
        h = h.wrapping_mul(31).wrapping_add(w.to_bits());
    }
    h = h.wrapping_mul(31).wrapping_add(bias.to_bits());
    h = h.wrapping_mul(31).wrapping_add(schema_version as u64);
    h
}

impl LearnedEvaluator {
    /// Load a learned evaluator from a JSON model file.
    ///
    /// Validates that the model has exactly [`FEATURE_COUNT`] weights and
    /// feature names. The on-disk feature names must match the canonical
    /// [`FEATURE_NAMES`] order.
    pub fn from_file(path: impl AsRef<Path>) -> anyhow::Result<Self> {
        let path = path.as_ref();
        let contents = fs::read_to_string(path)
            .with_context(|| format!("Failed to read learned model from {}", path.display()))?;
        let model: LearnedModelJson = serde_json::from_str(&contents).with_context(|| {
            format!("Failed to parse learned model JSON from {}", path.display())
        })?;

        if model.weights.len() != FEATURE_COUNT {
            anyhow::bail!(
                "Model weight count {} does not match expected feature count {}",
                model.weights.len(),
                FEATURE_COUNT
            );
        }
        if model.feature_names.len() != FEATURE_COUNT {
            anyhow::bail!(
                "Model feature name count {} does not match expected feature count {}",
                model.feature_names.len(),
                FEATURE_COUNT
            );
        }
        for (i, (expected, actual)) in FEATURE_NAMES
            .iter()
            .zip(model.feature_names.iter())
            .enumerate()
        {
            if *expected != actual.as_str() {
                anyhow::bail!(
                    "Model feature name mismatch at index {}: expected '{}', got '{}'",
                    i,
                    expected,
                    actual
                );
            }
        }

        let model_fingerprint =
            compute_model_fingerprint(&model.weights, model.bias, model.schema_version);

        Ok(Self {
            feature_names: model.feature_names,
            weights: model.weights,
            bias: model.bias,
            model_type: model.model_type,
            schema_version: model.schema_version,
            model_fingerprint,
        })
    }

    /// Score a pre-extracted feature vector.
    pub fn score(&self, features: &FeatureVector) -> f64 {
        assert_eq!(self.weights.len(), features.values.len());
        self.weights
            .iter()
            .zip(features.values.iter())
            .map(|(w, v)| w * v)
            .sum::<f64>()
            + self.bias
    }

    /// Extract features for `side` from `position` and score them.
    pub fn score_position(
        &self,
        position: &crate::position::Position,
        side: Color,
        window: AnalysisWindow,
        state: Option<&GameState>,
    ) -> anyhow::Result<f64> {
        let features = extract_features(position, side, window, state)?;
        Ok(self.score(&features))
    }

    /// Return lightweight model metadata.
    pub fn model_info(&self) -> LearnedModelInfo {
        LearnedModelInfo {
            schema_version: self.schema_version,
            model_type: self.model_type.clone(),
            feature_count: self.weights.len(),
        }
    }

    /// Return a stable fingerprint for this model.
    ///
    /// Used to keep transposition-table keys distinct when different learned
    /// models are loaded in the same process.
    pub fn model_fingerprint(&self) -> u64 {
        self.model_fingerprint
    }
}

#[cfg(test)]
pub mod test_helpers {
    use super::*;
    use std::io::Write;
    use std::path::Path;

    pub fn write_tiny_model(path: &Path) {
        let model = LearnedModelJson {
            schema_version: 1,
            model_type: "linear".to_string(),
            feature_names: FEATURE_NAMES.iter().map(|n| n.to_string()).collect(),
            weights: (0..FEATURE_COUNT)
                .map(|i| if i == 19 { 1.0 } else { 0.0 })
                .collect(),
            bias: 0.5,
            metrics: serde_json::json!({}),
            provenance: "test".to_string(),
            training_args: serde_json::json!({}),
        };
        let mut file = fs::File::create(path).unwrap();
        file.write_all(serde_json::to_string(&model).unwrap().as_bytes())
            .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::{coord, window_around};
    use crate::piece::{Color, Piece, PieceType};
    use crate::position::Position;

    #[test]
    fn loads_hand_written_model_and_scores_dot_product_plus_bias() {
        let temp_dir = tempfile::tempdir().unwrap();
        let model_path = temp_dir.path().join("model.json");
        test_helpers::write_tiny_model(&model_path);

        let evaluator = LearnedEvaluator::from_file(&model_path).unwrap();
        assert_eq!(evaluator.model_info().feature_count, FEATURE_COUNT);
        assert_eq!(evaluator.model_info().model_type, "linear");

        let mut values = vec![0.0; FEATURE_COUNT];
        values[19] = 123.0;
        let features = FeatureVector {
            schema_version: 1,
            feature_names: evaluator.feature_names.clone(),
            values,
            side: Color::White,
            compat_mode: crate::position::BoardCompatibilityMode::InfiniteResearch,
        };

        assert!((evaluator.score(&features) - 123.5).abs() < 1e-9);
    }

    #[test]
    fn mismatched_feature_count_returns_error() {
        let temp_dir = tempfile::tempdir().unwrap();
        let model_path = temp_dir.path().join("bad.json");
        let model = LearnedModelJson {
            schema_version: 1,
            model_type: "linear".to_string(),
            feature_names: vec!["a".to_string()],
            weights: vec![1.0],
            bias: 0.0,
            metrics: serde_json::json!({}),
            provenance: "test".to_string(),
            training_args: serde_json::json!({}),
        };
        fs::write(&model_path, serde_json::to_string(&model).unwrap()).unwrap();

        let result = LearnedEvaluator::from_file(&model_path);
        assert!(result.is_err());
    }

    #[test]
    fn scoring_known_position_is_deterministic() {
        let temp_dir = tempfile::tempdir().unwrap();
        let model_path = temp_dir.path().join("model.json");
        test_helpers::write_tiny_model(&model_path);
        let evaluator = LearnedEvaluator::from_file(&model_path).unwrap();

        let position = Position::new([
            (
                coord(5, 1),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(5, 8),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(4, 1),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(5, 5), 4).unwrap();
        let score1 = evaluator
            .score_position(&position, Color::White, window, None)
            .unwrap();
        let score2 = evaluator
            .score_position(&position, Color::White, window, None)
            .unwrap();
        assert!((score1 - score2).abs() < 1e-9);
        // The total_material_balance feature (index 19) is +900 for Q vs nothing.
        let expected = 900.0 + 0.5;
        assert!(
            (score1 - expected).abs() < 1e-6,
            "score {score1} != {expected}"
        );
    }
}
