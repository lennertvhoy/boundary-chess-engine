use crate::coord::{AnalysisWindow, Coord, coord_in_window, window_around};
use crate::piece::{Color, PieceType, PlacedPiece, opposite, piece_from_symbol};
use crate::position::{BoardCompatibilityMode, CandidateMove, CastlingRights, GameState, Position};
use crate::symbolic_moves::{
    CriticalEventKind, SymbolicCoverageReport, critical_events_for_family,
    symbolic_event_candidates,
};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Clone, Debug)]
pub struct BenchmarkFixture {
    pub name: String,
    pub category: String,
    pub side_to_analyze: Color,
    pub analysis_window: AnalysisWindow,
    pub position: Position,
    pub candidate_moves: Vec<CandidateMove>,
    pub expected: Option<FixtureExpected>,
    pub notes: Option<String>,
    pub source_path: Option<PathBuf>,
    pub compat_mode: BoardCompatibilityMode,
    pub castling_rights: CastlingRights,
    pub en_passant_target: Option<Coord>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureExpected {
    pub best_move_id: Option<String>,
    pub qualitative: Option<String>,
    pub perft_depth: Option<u32>,
    pub perft_nodes: Option<u64>,
    /// Horizon-stressing expectations verified against the symbolic
    /// critical-event layer (ICE-031A). Absent for ordinary fixtures.
    pub symbolic_events: Option<ExpectedSymbolicEvents>,
}

/// Verifiable expectations about the symbolic event layer, derived from the
/// `symbolic_moves` types themselves.
///
/// All expectations are evaluated against a defender-king-centered window at
/// `window_radius` (the same convention the search CLI uses) with an empty
/// prior-PV context, so they are deterministic and independent of CLI flags.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpectedSymbolicEvents {
    /// Search-window radius used for every check in this block.
    pub window_radius: i64,
    /// Legal event moves that must exist and whose destination must lie
    /// outside the declared window: exactly the moves the plain window-bounded
    /// generator would silently drop.
    #[serde(default)]
    pub beyond_window_event_moves: Vec<ExpectedEventMove>,
    /// Lower bound on legal beyond-window event moves overall.
    pub min_beyond_window_event_moves: Option<usize>,
    /// Lower bounds on family coverage tiers (`SymbolicCoverageReport`).
    pub min_certified_families: Option<usize>,
    pub min_bounded_with_reported_tail_families: Option<usize>,
    pub min_unresolved_unbounded_families: Option<usize>,
}

/// One expected beyond-window event move. `kind` is optional because the
/// event layer deduplicates proposals by destination: when two kinds coincide
/// (a far capture that also delivers check) the first pushed kind wins.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpectedEventMove {
    pub from: Coord,
    pub to: Coord,
    pub kind: Option<CriticalEventKind>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureCastlingRights {
    white_kingside: Option<bool>,
    white_queenside: Option<bool>,
    black_kingside: Option<bool>,
    black_queenside: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureFile {
    name: String,
    category: String,
    side_to_analyze: Color,
    analysis_window: Option<FixtureWindow>,
    #[serde(default)]
    compat_mode: Option<BoardCompatibilityMode>,
    #[serde(default)]
    castling_rights: Option<FixtureCastlingRights>,
    #[serde(default)]
    en_passant_target: Option<Coord>,
    position: FixturePosition,
    candidate_moves: Vec<JsonFixtureMove>,
    expected: Option<FixtureExpected>,
    notes: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FixtureWindow {
    center: Option<Coord>,
    radius: i64,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum FixturePosition {
    Compact { compact: String },
    Pieces { pieces: Vec<JsonFixturePiece> },
}

#[derive(Debug, Deserialize)]
struct JsonFixturePiece {
    piece: String,
    at: Coord,
}

#[derive(Debug, Deserialize)]
struct JsonFixtureMove {
    id: Option<String>,
    from: Coord,
    to: Coord,
    note: Option<String>,
}

pub fn parse_fixture_str(input: &str) -> anyhow::Result<BenchmarkFixture> {
    let raw: FixtureFile = serde_json::from_str(input)?;
    parse_fixture(raw)
}

fn parse_fixture(raw: FixtureFile) -> anyhow::Result<BenchmarkFixture> {
    let position = match raw.position {
        FixturePosition::Compact { compact } => Position::from_compact_icn(&compact)?,
        FixturePosition::Pieces { pieces } => {
            let mut placed = Vec::new();
            for piece in pieces {
                let parsed = piece_from_symbol(&piece.piece)?;
                placed.push(PlacedPiece {
                    piece_type: parsed.piece_type,
                    color: parsed.color,
                    coord: piece.at,
                });
            }
            Position::from_pieces(placed)
        }
    };

    let defender = crate::piece::opposite(raw.side_to_analyze);
    let defender_king = position.find_king(defender)?;
    let analysis_window = if let Some(window) = raw.analysis_window {
        window_around(window.center.unwrap_or(defender_king.coord), window.radius)?
    } else {
        window_around(defender_king.coord, 4)?
    };

    let compat_mode = raw
        .compat_mode
        .unwrap_or(BoardCompatibilityMode::InfiniteResearch);
    let castling_rights = raw.castling_rights.map_or_else(
        || default_castling_rights(compat_mode),
        |rights| CastlingRights {
            white_kingside: rights.white_kingside.unwrap_or(false),
            white_queenside: rights.white_queenside.unwrap_or(false),
            black_kingside: rights.black_kingside.unwrap_or(false),
            black_queenside: rights.black_queenside.unwrap_or(false),
        },
    );

    Ok(BenchmarkFixture {
        name: raw.name,
        category: raw.category,
        side_to_analyze: raw.side_to_analyze,
        analysis_window,
        position,
        candidate_moves: raw
            .candidate_moves
            .into_iter()
            .map(|move_| CandidateMove {
                id: move_.id,
                from: move_.from,
                to: move_.to,
                promotion: None,
                note: move_.note,
            })
            .collect(),
        expected: raw.expected,
        notes: raw.notes,
        source_path: None,
        compat_mode,
        castling_rights,
        en_passant_target: raw.en_passant_target,
    })
}

fn default_castling_rights(mode: BoardCompatibilityMode) -> CastlingRights {
    match mode {
        BoardCompatibilityMode::FiniteStandard => CastlingRights {
            white_kingside: true,
            white_queenside: true,
            black_kingside: true,
            black_queenside: true,
        },
        BoardCompatibilityMode::InfiniteResearch => CastlingRights::default(),
    }
}

pub fn load_fixture(path: impl AsRef<Path>) -> anyhow::Result<BenchmarkFixture> {
    let path = path.as_ref();
    let input = std::fs::read_to_string(path)?;
    let mut fixture = parse_fixture_str(&input)?;
    fixture.source_path = Some(path.to_path_buf());
    Ok(fixture)
}

/// Load every `*.json` fixture directly inside `path`, sorted by file name.
///
/// Fails closed: a directory that is missing, unreadable, or holds no JSON
/// fixture is an error, never an empty list. Gate commands (`perft-suite`,
/// `adjudicate`, `benchmark`, ...) iterate over the result, so an empty list
/// would let a mistyped `--fixtures-dir` pass with "0 fixtures" and exit 0.
pub fn load_fixture_dir(path: impl AsRef<Path>) -> anyhow::Result<Vec<BenchmarkFixture>> {
    let path = path.as_ref();
    let mut files = Vec::new();
    for entry in WalkDir::new(path).max_depth(1) {
        let entry = entry.map_err(|error| {
            anyhow::anyhow!("cannot read fixture directory {}: {error}", path.display())
        })?;
        if entry.file_type().is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "json")
        {
            files.push(entry.path().to_path_buf());
        }
    }
    anyhow::ensure!(
        !files.is_empty(),
        "no .json fixtures found in {}; refusing to report on zero fixtures",
        path.display()
    );
    files.sort();

    let mut fixtures = Vec::new();
    for file in files {
        fixtures.push(load_fixture(file)?);
    }
    Ok(fixtures)
}

pub fn make_piece(piece: PieceType, color: Color, at: Coord) -> PlacedPiece {
    PlacedPiece {
        piece_type: piece,
        color,
        coord: at,
    }
}

impl BenchmarkFixture {
    /// Convert this fixture into a [`GameState`] using `side_to_analyze` as the side to move.
    ///
    /// This is appropriate for perft fixtures where `side_to_analyze` is the side whose turn it is.
    /// Topology fixtures may use `side_to_analyze` differently; callers should document the intent.
    pub fn to_game_state(&self) -> GameState {
        GameState {
            position: self.position.clone(),
            side_to_move: self.side_to_analyze,
            castling_rights: self.castling_rights,
            en_passant_target: self.en_passant_target,
            compat_mode: self.compat_mode,
            halfmove_clock: 0,
            fullmove_number: 1,
        }
    }

    /// Verify the fixture's `expectedSymbolicEvents` block, if present.
    ///
    /// Recomputes families and event candidates exactly as
    /// [`symbolic_event_candidates`] does (empty prior-PV context), then checks:
    ///
    /// * every declared beyond-window move is among the legal event moves,
    ///   lands outside the window, and — when a kind is declared — is
    ///   materialized with that kind;
    /// * every declared count floor holds.
    ///
    /// Fixtures without the block trivially pass.
    pub fn verify_expected_symbolic_events(&self) -> Result<(), String> {
        let Some(expected) = self
            .expected
            .as_ref()
            .and_then(|e| e.symbolic_events.as_ref())
        else {
            return Ok(());
        };
        let defender = opposite(self.side_to_analyze);
        let king = self
            .position
            .find_king(defender)
            .map_err(|error| format!("defender king missing: {error}"))?;
        let window =
            window_around(king.coord, expected.window_radius).map_err(|e| e.to_string())?;
        let side = self.side_to_analyze;
        let (outcome, families) = symbolic_event_candidates(&self.position, side, window, &[]);

        for want in &expected.beyond_window_event_moves {
            let label = |coord: Coord| format!("[{},{}]", coord.x, coord.y);
            let described = format!(
                "{} -> {} ({})",
                label(want.from),
                label(want.to),
                want.kind
                    .as_ref()
                    .map_or("any kind".to_string(), |k| format!("{k:?}"))
            );
            if coord_in_window(want.to, window) {
                return Err(format!(
                    "declared beyond-window move {described} actually lies inside the window"
                ));
            }
            outcome
                .legal_event_moves
                .iter()
                .find(|m| m.from == want.from && m.to == want.to)
                .ok_or_else(|| {
                    format!(
                        "declared beyond-window move {described} is not among the legal event moves {:?}",
                        outcome
                            .legal_event_moves
                            .iter()
                            .map(|m| (m.from, m.to))
                            .collect::<Vec<_>>()
                    )
                })?;
            if let Some(kind) = &want.kind {
                let materialized = families
                    .iter()
                    .filter(|family| family.from == want.from)
                    .flat_map(|family| {
                        critical_events_for_family(&self.position, side, family, &[])
                    })
                    .any(|event| event.coord == want.to && event.kind == *kind);
                if !materialized {
                    return Err(format!(
                        "declared beyond-window move {described} is never materialized with that kind"
                    ));
                }
            }
        }

        let check_floor = |actual: usize, floor: Option<usize>, name: &str| -> Result<(), String> {
            match floor {
                Some(minimum) if actual < minimum => Err(format!(
                    "{name}: actual {actual} < expected floor {minimum}"
                )),
                _ => Ok(()),
            }
        };
        check_floor(
            outcome.beyond_window_legal,
            expected.min_beyond_window_event_moves,
            "beyond_window_legal",
        )?;
        let report = SymbolicCoverageReport::from_families(&families);
        check_floor(
            report.certified_families,
            expected.min_certified_families,
            "certified_families",
        )?;
        check_floor(
            report.bounded_with_reported_tail,
            expected.min_bounded_with_reported_tail_families,
            "bounded_with_reported_tail",
        )?;
        check_floor(
            report.unresolved_unbounded,
            expected.min_unresolved_unbounded_families,
            "unresolved_unbounded",
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_all_json_fixtures() {
        let fixtures =
            load_fixture_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/fixtures")).unwrap();
        assert!(fixtures.len() >= 11);
        for fixture in fixtures {
            assert!(fixture.position.find_king(Color::White).is_ok());
            assert!(fixture.position.find_king(Color::Black).is_ok());
            assert!(!fixture.candidate_moves.is_empty());
            assert!(fixture.analysis_window.min_x <= fixture.analysis_window.max_x);
        }
    }

    #[test]
    fn missing_fixture_directory_is_an_error_not_an_empty_list() {
        let missing = std::env::temp_dir().join("boundary-chess-engine-no-such-fixture-dir");
        let error = load_fixture_dir(&missing).expect_err("a missing directory must fail");
        assert!(
            error.to_string().contains("cannot read fixture directory"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn fixture_directory_without_json_files_is_an_error() {
        let directory = tempfile::tempdir().expect("temp dir");
        std::fs::write(directory.path().join("notes.txt"), "not a fixture").unwrap();
        let error = load_fixture_dir(directory.path()).expect_err("zero fixtures must fail");
        assert!(
            error.to_string().contains("no .json fixtures found"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn every_corpus_symbolic_event_expectation_holds() {
        let fixtures =
            load_fixture_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/fixtures")).unwrap();
        let horizon_fixtures: Vec<_> = fixtures
            .iter()
            .filter(|fixture| {
                fixture
                    .expected
                    .as_ref()
                    .and_then(|e| e.symbolic_events.as_ref())
                    .is_some()
            })
            .collect();
        assert!(
            horizon_fixtures.len() >= 4,
            "horizon-stressing fixtures must stay present for ICE-031: {}",
            horizon_fixtures.len()
        );
        for fixture in &fixtures {
            fixture
                .verify_expected_symbolic_events()
                .unwrap_or_else(|error| panic!("{}: {error}", fixture.name));
        }
    }

    #[test]
    fn wrong_beyond_window_expectation_fails_verification() {
        // Same geometry as horizon-deep-capture, but the expectation points at
        // an in-interval square the event layer never materializes. The
        // verifier must reject it.
        let input = r#"{
            "name": "Negative control",
            "category": "horizon-negative-control",
            "sideToAnalyze": "white",
            "position": {
                "pieces": [
                    { "piece": "k", "at": [0, 0] },
                    { "piece": "K", "at": [7, 7] },
                    { "piece": "R", "at": [0, -30] },
                    { "piece": "p", "at": [0, -12] }
                ]
            },
            "candidateMoves": [
                { "id": "deep-capture", "from": [0, -30], "to": [0, -12] }
            ],
            "expected": {
                "symbolicEvents": {
                    "windowRadius": 8,
                    "beyondWindowEventMoves": [
                        { "from": [0, -30], "to": [0, -40], "kind": "Capture" }
                    ]
                }
            }
        }"#;
        let fixture = parse_fixture_str(input).unwrap();
        let error = fixture
            .verify_expected_symbolic_events()
            .expect_err("a fabricated beyond-window move must fail verification");
        assert!(
            error.contains("not among the legal event moves"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn in_window_move_rejected_as_beyond_window() {
        // The king-contact square (0,-1) is legal but inside the window; a
        // block declaring it beyond-window must fail.
        let input = r#"{
            "name": "Negative control in-window",
            "category": "horizon-negative-control",
            "sideToAnalyze": "white",
            "position": {
                "pieces": [
                    { "piece": "k", "at": [0, 0] },
                    { "piece": "K", "at": [7, 7] },
                    { "piece": "R", "at": [0, -30] },
                    { "piece": "p", "at": [0, -12] }
                ]
            },
            "candidateMoves": [
                { "id": "deep-capture", "from": [0, -30], "to": [0, -12] }
            ],
            "expected": {
                "symbolicEvents": {
                    "windowRadius": 8,
                    "beyondWindowEventMoves": [
                        { "from": [0, -30], "to": [0, -1], "kind": "KingContact" }
                    ]
                }
            }
        }"#;
        let fixture = parse_fixture_str(input).unwrap();
        let error = fixture
            .verify_expected_symbolic_events()
            .expect_err("an in-window declaration must fail verification");
        assert!(
            error.contains("actually lies inside the window"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn count_floor_too_high_fails_verification() {
        let input = r#"{
            "name": "Negative control floor",
            "category": "horizon-negative-control",
            "sideToAnalyze": "white",
            "position": {
                "pieces": [
                    { "piece": "k", "at": [0, 0] },
                    { "piece": "K", "at": [7, 7] },
                    { "piece": "R", "at": [0, -30] },
                    { "piece": "p", "at": [0, -12] }
                ]
            },
            "candidateMoves": [
                { "id": "deep-capture", "from": [0, -30], "to": [0, -12] }
            ],
            "expected": {
                "symbolicEvents": {
                    "windowRadius": 8,
                    "minBeyondWindowEventMoves": 99
                }
            }
        }"#;
        let fixture = parse_fixture_str(input).unwrap();
        let error = fixture
            .verify_expected_symbolic_events()
            .expect_err("an impossible floor must fail verification");
        assert!(
            error.contains("beyond_window_legal: actual"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn symbolic_events_block_parses_kinds_from_symbolic_types() {
        let input = r#"{
            "name": "Parse probe",
            "category": "horizon-parse-probe",
            "sideToAnalyze": "white",
            "position": {
                "pieces": [
                    { "piece": "k", "at": [0, 0] },
                    { "piece": "K", "at": [7, 7] },
                    { "piece": "R", "at": [0, -30] },
                    { "piece": "p", "at": [0, -12] }
                ]
            },
            "candidateMoves": [
                { "id": "deep-capture", "from": [0, -30], "to": [0, -12] }
            ],
            "expected": {
                "symbolicEvents": {
                    "windowRadius": 8,
                    "beyondWindowEventMoves": [
                        { "from": [0, -30], "to": [0, -12], "kind": "Capture" }
                    ]
                }
            }
        }"#;
        let fixture = parse_fixture_str(input).unwrap();
        let expected = fixture.expected.as_ref().unwrap();
        let symbolic = expected.symbolic_events.as_ref().unwrap();
        assert_eq!(symbolic.window_radius, 8);
        assert_eq!(symbolic.beyond_window_event_moves.len(), 1);
        assert_eq!(
            symbolic.beyond_window_event_moves[0].kind,
            Some(CriticalEventKind::Capture)
        );
        fixture
            .verify_expected_symbolic_events()
            .expect("parse-probe expectations must hold");
    }
}
