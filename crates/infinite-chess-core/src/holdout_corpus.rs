//! ICE-031C frozen, independently owned holdout corpus.
//!
//! The corpus is a data artifact (`authority/ice031c-holdout-corpus-v1.json`)
//! pinned by SHA-256 in `authority/ice031c-corpus-pin.json`. Both files are
//! embedded at compile time; the loader recomputes the hash over the embedded
//! corpus bytes and fails closed if it does not match the pinned value, so the
//! corpus cannot drift with implementation edits without breaking the pinned
//! authority. The corpus remains repository-resident; no external third-party
//! corpus authority is claimed.
//!
//! Strata rules (mirrored from the spec's `strata_rules` field):
//! identity transforms are `ConfirmatorySynthetic`, every non-identity
//! transform is an `InvarianceNegativeControl` excluded from the primary
//! metric population, and explicit protocol negative cases are
//! `ProtocolNegativeControl` probes that must fail closed as UNKNOWN.

use crate::coord::{Coord, coord};
use crate::piece::{Color, PieceType, PlacedPiece, opposite};
use crate::position::Position;
use crate::trusted_target::{
    HoldoutExpectation, HoldoutStratum, HoldoutTransform, SyntheticHoldoutCase,
};
use anyhow::{Context, bail, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

/// Frozen corpus spec bytes embedded at compile time.
pub const FROZEN_CORPUS_SPEC: &str =
    include_str!("../../../authority/ice031c-holdout-corpus-v1.json");
/// Frozen pin bytes embedded at compile time.
pub const FROZEN_CORPUS_PIN: &str = include_str!("../../../authority/ice031c-corpus-pin.json");

/// Authority provenance recorded in every holdout report.
pub const FROZEN_CORPUS_OWNERSHIP: &str = "frozen data artifact pinned by SHA-256 in authority/ice031c-corpus-pin.json; adversarially reviewed under ICE-031C; repository-resident, no external third-party corpus authority claimed";

#[derive(Clone, Debug, serde::Serialize)]
pub struct CorpusAuthority {
    pub corpus_id: String,
    pub corpus_sha256: String,
    pub pin_verified: bool,
    pub ownership: &'static str,
}

#[derive(Deserialize)]
struct CorpusSpec {
    corpus_id: String,
    bases: Vec<BaseSpec>,
    protocol_negative_cases: Vec<NegativeSpec>,
}

#[derive(Deserialize)]
struct BaseSpec {
    base_id: String,
    expectation: String,
    side_to_move: String,
    window_center: PointSpec,
    pieces: Vec<PieceSpec>,
    transforms: Vec<SpecTransform>,
}

#[derive(Deserialize)]
struct NegativeSpec {
    case_id: String,
    side_to_move: String,
    window_center: PointSpec,
    pieces: Vec<PieceSpec>,
}

#[derive(Deserialize)]
struct PointSpec {
    x: i64,
    y: i64,
}

#[derive(Deserialize)]
struct PieceSpec {
    #[serde(rename = "type")]
    piece_type: String,
    color: String,
    x: i64,
    y: i64,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SpecTransform {
    Named(String),
    Translation { translation: [i64; 2] },
}

/// SHA-256 over the embedded frozen corpus bytes, lowercase hex.
pub fn corpus_sha256() -> String {
    hash_hex(FROZEN_CORPUS_SPEC.as_bytes())
}

fn hash_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        write!(hex, "{byte:02x}").expect("writing to a String cannot fail");
    }
    hex
}

/// Verify a corpus spec against a pin document. Returns the pinned corpus id
/// and hash on success and fails closed on any mismatch or malformed input.
pub fn verify_corpus_pin(spec: &str, pin: &str) -> anyhow::Result<(String, String)> {
    let pin_doc: serde_json::Value =
        serde_json::from_str(pin).context("corpus pin document is not valid JSON")?;
    let algorithm = pin_doc
        .get("algorithm")
        .and_then(|value| value.as_str())
        .context("corpus pin is missing the algorithm field")?;
    ensure!(
        algorithm == "sha256",
        "corpus pin algorithm {algorithm:?} is not sha256"
    );
    let pinned_id = pin_doc
        .get("corpus_id")
        .and_then(|value| value.as_str())
        .context("corpus pin is missing corpus_id")?;
    let pinned_hash = pin_doc
        .get("corpus_sha256")
        .and_then(|value| value.as_str())
        .context("corpus pin is missing corpus_sha256")?;
    let computed = hash_hex(spec.as_bytes());
    ensure!(
        computed == pinned_hash,
        "frozen corpus sha256 {computed} does not match pinned hash {pinned_hash}; refusing to load a corpus whose bytes drifted from the frozen authority pin"
    );
    let spec_doc: serde_json::Value =
        serde_json::from_str(spec).context("frozen corpus spec is not valid JSON")?;
    let spec_id = spec_doc
        .get("corpus_id")
        .and_then(|value| value.as_str())
        .context("frozen corpus spec is missing corpus_id")?;
    ensure!(
        spec_id == pinned_id,
        "frozen corpus id {spec_id:?} does not match pinned id {pinned_id:?}"
    );
    Ok((pinned_id.to_string(), pinned_hash.to_string()))
}

fn parse_piece_type(raw: &str) -> anyhow::Result<PieceType> {
    match raw {
        "king" => Ok(PieceType::King),
        "queen" => Ok(PieceType::Queen),
        "rook" => Ok(PieceType::Rook),
        "bishop" => Ok(PieceType::Bishop),
        "knight" => Ok(PieceType::Knight),
        "pawn" => Ok(PieceType::Pawn),
        other => bail!("unknown piece type {other:?} in frozen corpus"),
    }
}

fn parse_color(raw: &str) -> anyhow::Result<Color> {
    match raw {
        "white" => Ok(Color::White),
        "black" => Ok(Color::Black),
        other => bail!("unknown color {other:?} in frozen corpus"),
    }
}

fn parse_expectation(raw: &str) -> anyhow::Result<HoldoutExpectation> {
    match raw {
        "neutral_control" => Ok(HoldoutExpectation::NeutralControl),
        "harmful_topology_hypothesis" => Ok(HoldoutExpectation::HarmfulTopologyHypothesis),
        "material_decisive_control" => Ok(HoldoutExpectation::MaterialDecisiveControl),
        other => bail!("unknown base expectation {other:?} in frozen corpus"),
    }
}

fn parse_transform(spec: &SpecTransform) -> anyhow::Result<HoldoutTransform> {
    match spec {
        SpecTransform::Named(name) => match name.as_str() {
            "identity" => Ok(HoldoutTransform::Identity),
            "reflection_x" => Ok(HoldoutTransform::ReflectionX),
            "reflection_y" => Ok(HoldoutTransform::ReflectionY),
            "color_swap" => Ok(HoldoutTransform::ColorSwap),
            other => bail!("unknown named transform {other:?} in frozen corpus"),
        },
        SpecTransform::Translation { translation } => Ok(HoldoutTransform::Translation {
            dx: translation[0],
            dy: translation[1],
        }),
    }
}

fn transform_point(value: Coord, transform: &HoldoutTransform) -> Coord {
    match transform {
        HoldoutTransform::Identity | HoldoutTransform::ColorSwap => value,
        HoldoutTransform::Translation { dx, dy } => coord(value.x + dx, value.y + dy),
        HoldoutTransform::ReflectionX => coord(-value.x, value.y),
        HoldoutTransform::ReflectionY => coord(value.x, -value.y),
    }
}

fn transform_label(transform: &HoldoutTransform) -> String {
    match transform {
        HoldoutTransform::Identity => "identity".to_string(),
        HoldoutTransform::Translation { dx, dy } => format!("translate_{dx}_{dy}"),
        HoldoutTransform::ReflectionX => "reflect_x".to_string(),
        HoldoutTransform::ReflectionY => "reflect_y".to_string(),
        HoldoutTransform::ColorSwap => "color_swap".to_string(),
    }
}

fn build_position(pieces: &[PieceSpec]) -> anyhow::Result<Position> {
    let placed_pieces = pieces
        .iter()
        .map(|piece| {
            Ok(PlacedPiece {
                piece_type: parse_piece_type(&piece.piece_type)?,
                color: parse_color(&piece.color)?,
                coord: coord(piece.x, piece.y),
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    // Position::from_pieces would silently overwrite duplicate coordinates
    // (BTreeMap keyed by coord); the corpus loader fails closed instead.
    let mut coords: Vec<_> = placed_pieces.iter().map(|piece| piece.coord).collect();
    coords.sort_unstable();
    coords.dedup();
    ensure!(
        coords.len() == placed_pieces.len(),
        "frozen corpus contains duplicate piece coordinates"
    );
    Ok(Position::from_pieces(placed_pieces))
}

/// Load the frozen corpus with pin verification and expand it into holdout
/// cases. Fails closed if the embedded corpus bytes drifted from the pin or
/// the spec is malformed.
pub fn frozen_corpus_cases() -> anyhow::Result<Vec<SyntheticHoldoutCase>> {
    let (corpus_id, _) = verify_corpus_pin(FROZEN_CORPUS_SPEC, FROZEN_CORPUS_PIN)?;
    let spec: CorpusSpec =
        serde_json::from_str(FROZEN_CORPUS_SPEC).context("frozen corpus spec is malformed")?;
    ensure!(
        spec.corpus_id == corpus_id,
        "parsed corpus id does not match the pinned corpus id"
    );

    let mut cases = Vec::new();
    for base in &spec.bases {
        let base_expectation = parse_expectation(&base.expectation)?;
        let base_position = build_position(&base.pieces)?;
        let base_side = parse_color(&base.side_to_move)?;
        for raw_transform in &base.transforms {
            let transform = parse_transform(raw_transform)?;
            let transformed = !matches!(transform, HoldoutTransform::Identity);
            let pieces = base_position
                .all_pieces()
                .into_iter()
                .map(|mut piece| {
                    piece.coord = transform_point(piece.coord, &transform);
                    if transform == HoldoutTransform::ColorSwap {
                        piece.color = opposite(piece.color);
                    }
                    piece
                })
                .collect::<Vec<_>>();
            let side_to_move = if transform == HoldoutTransform::ColorSwap {
                opposite(base_side)
            } else {
                base_side
            };
            let window_center = transform_point(
                coord(base.window_center.x, base.window_center.y),
                &transform,
            );
            let case_id = if transformed {
                format!("{}--{}", base.base_id, transform_label(&transform))
            } else {
                format!("{}--identity", base.base_id)
            };
            cases.push(SyntheticHoldoutCase {
                case_id,
                base_case_id: base.base_id.clone(),
                transform,
                stratum: if transformed {
                    HoldoutStratum::InvarianceNegativeControl
                } else {
                    HoldoutStratum::ConfirmatorySynthetic
                },
                expectation: if transformed {
                    HoldoutExpectation::NegativeControl
                } else {
                    base_expectation
                },
                position: Position::from_pieces(pieces),
                side_to_move,
                window_center,
            });
        }
    }

    for negative in &spec.protocol_negative_cases {
        cases.push(SyntheticHoldoutCase {
            case_id: negative.case_id.clone(),
            base_case_id: negative.case_id.clone(),
            transform: HoldoutTransform::Identity,
            stratum: HoldoutStratum::ProtocolNegativeControl,
            expectation: HoldoutExpectation::UnknownProtocolProbe,
            position: build_position(&negative.pieces)?,
            side_to_move: parse_color(&negative.side_to_move)?,
            window_center: coord(negative.window_center.x, negative.window_center.y),
        });
    }

    Ok(cases)
}

/// Pin-verified authority block embedded in every holdout report.
pub fn corpus_authority() -> anyhow::Result<CorpusAuthority> {
    let (corpus_id, corpus_sha256) = verify_corpus_pin(FROZEN_CORPUS_SPEC, FROZEN_CORPUS_PIN)?;
    Ok(CorpusAuthority {
        corpus_id,
        corpus_sha256,
        pin_verified: true,
        ownership: FROZEN_CORPUS_OWNERSHIP,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_corpus_pin_verifies_and_corpus_expands() {
        let authority = corpus_authority().unwrap();
        assert_eq!(authority.corpus_id, "ice031c_holdout_corpus_v1");
        assert_eq!(authority.corpus_sha256, corpus_sha256());
        assert_eq!(authority.corpus_sha256.len(), 64);
        let cases = frozen_corpus_cases().unwrap();
        assert_eq!(cases.len(), 31);
        assert_eq!(
            cases
                .iter()
                .filter(|case| case.stratum == HoldoutStratum::ConfirmatorySynthetic)
                .count(),
            5
        );
        assert_eq!(
            cases
                .iter()
                .filter(|case| case.stratum == HoldoutStratum::InvarianceNegativeControl)
                .count(),
            24
        );
        assert_eq!(
            cases
                .iter()
                .filter(|case| case.stratum == HoldoutStratum::ProtocolNegativeControl)
                .count(),
            2
        );
    }

    #[test]
    fn tampered_corpus_bytes_fail_closed_against_pin() {
        let tampered = FROZEN_CORPUS_SPEC.replace("neutral-material-tie", "neutral-material-tam");
        let error = verify_corpus_pin(&tampered, FROZEN_CORPUS_PIN).unwrap_err();
        assert!(
            error.to_string().contains("does not match pinned hash"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn tampered_pin_fails_closed() {
        let pin_with_wrong_hash = FROZEN_CORPUS_PIN.replace(
            "bff14cb5d7c8244bb9559b56269969de0727a16b7862c3696325186cc963c16e",
            "0000000000000000000000000000000000000000000000000000000000000000",
        );
        let error = verify_corpus_pin(FROZEN_CORPUS_SPEC, &pin_with_wrong_hash).unwrap_err();
        assert!(
            error.to_string().contains("does not match pinned hash"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn transformed_window_centers_follow_base_center() {
        let cases = frozen_corpus_cases().unwrap();
        let shifted = cases
            .iter()
            .find(|case| case.case_id == "pawn-capture-tactic--translate_3_1")
            .unwrap();
        assert_eq!(shifted.window_center, coord(3, 3));
        let reflected = cases
            .iter()
            .find(|case| case.case_id == "pawn-capture-tactic--reflect_x")
            .unwrap();
        assert_eq!(reflected.window_center, coord(0, 2));
        let identity = cases
            .iter()
            .find(|case| case.case_id == "pawn-capture-tactic--identity")
            .unwrap();
        assert_eq!(identity.window_center, coord(0, 2));
    }

    #[test]
    fn every_case_id_is_unique_and_nonempty() {
        let cases = frozen_corpus_cases().unwrap();
        let mut ids: Vec<_> = cases.iter().map(|case| case.case_id.clone()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), cases.len());
        assert!(cases.iter().all(|case| !case.case_id.is_empty()));
    }
}
