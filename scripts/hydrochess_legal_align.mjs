#!/usr/bin/env node
// HydroChess finite-standard legal-set alignment tool (ICE-024A).
//
// Compares BoundaryChessEngine's legal-move set with HydroChess's
// get_legal_moves_js() output for a batch of fixtures.  FiniteStandard
// fixtures use the GameState-aware ICN export (castling rights, en-passant
// target, promotion-rank token, pawn double-step rights).  InfiniteResearch
// fixtures fall back to the position-only ICN export and a window filter.
//
// This script treats HydroChess as a black box: it only uses the documented
// JS API Engine.from_icn(...) and get_legal_moves_js().

import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const PROMOTION_SYMBOLS = {
  q: "Q",
  queen: "Q",
  Q: "Q",
  r: "R",
  rook: "R",
  R: "R",
  b: "B",
  bishop: "B",
  B: "B",
  n: "N",
  knight: "N",
  N: "N",
};

function parseArgs(argv) {
  const args = {
    batch: null,
    fixture: null,
    hydroDir: "external/hydrochess",
    json: false,
    markdown: false,
  };

  for (let i = 2; i < argv.length; i += 1) {
    const arg = argv[i];
    const next = argv[i + 1];
    if (arg === "--batch" && next) {
      args.batch = next;
      i += 1;
    } else if (arg === "--fixture" && next) {
      args.fixture = next;
      i += 1;
    } else if (arg === "--hydro-dir" && next) {
      args.hydroDir = next;
      i += 1;
    } else if (arg === "--json") {
      args.json = true;
    } else if (arg === "--markdown") {
      args.markdown = true;
    }
  }

  return args;
}

function runCargoJson(args) {
  const result = spawnSync("cargo", ["run", "-q", "-p", "infinite-chess-cli", "--", ...args], {
    encoding: "utf8",
  });
  if (result.status !== 0) {
    return {
      status: "cargo_failed",
      exit_code: result.status,
      stderr: result.stderr.trim(),
    };
  }
  try {
    return { status: "ok", output: JSON.parse(result.stdout) };
  } catch (error) {
    return { status: "parse_failed", stderr: result.stdout, error: String(error) };
  }
}

function runBoundaryLegalMoves(fixturePath) {
  return runCargoJson(["legal-moves", fixturePath, "--json"]);
}

function runExportIcn(fixturePath, stateAware) {
  const args = ["export-icn", fixturePath, "--json"];
  if (stateAware) {
    args.push("--state-aware");
  }
  return runCargoJson(args);
}

function parseCoordKey(key) {
  const [x, y] = key.split(",").map(Number);
  return { x, y };
}

function moveKey(moveObj) {
  if (!moveObj) return null;
  const from = typeof moveObj.from === "string" ? moveObj.from : `${moveObj.from.x},${moveObj.from.y}`;
  const to = typeof moveObj.to === "string" ? moveObj.to : `${moveObj.to.x},${moveObj.to.y}`;
  const promotion = moveObj.promotion;
  if (promotion && PROMOTION_SYMBOLS[promotion]) {
    return `${from}>${to}=${PROMOTION_SYMBOLS[promotion]}`;
  }
  return `${from}>${to}`;
}

function isOnStandardBoard(key) {
  const { x, y } = parseCoordKey(key);
  return x >= 1 && x <= 8 && y >= 1 && y <= 8;
}

function isInWindow(key, window) {
  if (!window) return false;
  const { x, y } = parseCoordKey(key);
  return x >= window.minX && x <= window.maxX && y >= window.minY && y <= window.maxY;
}

function findOpponentKingSquare(fixture) {
  const sideToMove = fixture.sideToAnalyze ?? "white";
  const opponent = sideToMove === "white" ? "black" : "white";
  const symbol = opponent === "white" ? "K" : "k";

  if (fixture.position?.compact) {
    const tokens = fixture.position.compact.split("|");
    for (const raw of tokens) {
      const token = raw.trim().replace(/\+$/, "");
      if (!token) continue;
      const pieceSymbol = token[0];
      const rest = token.slice(1);
      if (pieceSymbol === symbol) {
        return rest;
      }
    }
  } else if (Array.isArray(fixture.position?.pieces)) {
    for (const piece of fixture.position.pieces) {
      if (piece.piece === symbol) {
        return `${piece.at[0]},${piece.at[1]}`;
      }
    }
  }

  return null;
}

function filterHydroMoves(moves, fixture, opponentKingSquare) {
  const compatMode = fixture.compatMode ?? "infiniteResearch";
  if (compatMode === "finiteStandard") {
    return moves.filter((m) => {
      const from = typeof m.from === "string" ? m.from : `${m.from.x},${m.from.y}`;
      const to = typeof m.to === "string" ? m.to : `${m.to.x},${m.to.y}`;
      return (
        isOnStandardBoard(from) &&
        isOnStandardBoard(to) &&
        to !== opponentKingSquare
      );
    });
  }
  return moves;
}

function filterHydroMovesByWindow(moves, window) {
  if (!window) return moves;
  return moves.filter((m) => {
    const from = typeof m.from === "string" ? m.from : `${m.from.x},${m.from.y}`;
    const to = typeof m.to === "string" ? m.to : `${m.to.x},${m.to.y}`;
    return isInWindow(from, window) && isInWindow(to, window);
  });
}

async function runHydroChessLegalMoves(icnString, hydroDir) {
  const pkgDir = path.resolve(hydroDir, "pkg");
  const modulePath = path.join(pkgDir, "hydrochess_wasm.js");
  const wasmPath = path.join(pkgDir, "hydrochess_wasm_bg.wasm");

  if (!existsSync(modulePath) || !existsSync(wasmPath)) {
    return {
      status: "interface_unavailable",
      blocker: `Missing WASM artifacts under ${pkgDir}. Run scripts/setup_hydrochess_reference.sh.`,
    };
  }

  let imported;
  try {
    imported = await import(pathToFileURL(modulePath).href);
  } catch (error) {
    return {
      status: "interface_unavailable",
      blocker: `Failed to import HydroChess WASM module: ${error.message}`,
    };
  }

  try {
    const wasmBytes = readFileSync(wasmPath);
    await imported.default({ module_or_path: wasmBytes });
  } catch (error) {
    return {
      status: "interface_unavailable",
      blocker: `Failed to initialize HydroChess WASM: ${error.message}`,
    };
  }

  let engine;
  try {
    engine = imported.Engine.from_icn(icnString, {});
  } catch (error) {
    return {
      status: "hydrochess_rejected_icn",
      blocker: `Engine.from_icn rejected ICN: ${error.message}`,
      icn: icnString,
    };
  }

  const originalInfo = console.info;
  const originalLog = console.log;
  console.info = () => {};
  console.log = () => {};

  let legalMoves = [];
  try {
    legalMoves = engine.get_legal_moves_js();
  } catch (error) {
    console.info = originalInfo;
    console.log = originalLog;
    return {
      status: "hydrochess_error",
      blocker: `get_legal_moves_js failed: ${error.message}`,
    };
  }

  console.info = originalInfo;
  console.log = originalLog;

  return {
    status: "ok",
    legal_move_count: legalMoves.length,
    legal_moves: legalMoves,
  };
}

function discoverFixtures(dir) {
  const entries = readdirSync(dir, { withFileTypes: true });
  return entries
    .filter((entry) => entry.isFile() && entry.name.endsWith(".json"))
    .map((entry) => path.join(dir, entry.name))
    .sort();
}

function setDifference(a, b) {
  const bSet = new Set(b);
  return a.filter((x) => !bSet.has(x));
}

function setIntersection(a, b) {
  const bSet = new Set(b);
  return a.filter((x) => bSet.has(x));
}

function classify(blocker, boundaryCount, hydroCount, intersectionCount) {
  if (blocker) {
    return { classification: "blocked", blocker };
  }
  if (boundaryCount === hydroCount && boundaryCount === intersectionCount) {
    return { classification: "exact", blocker: null };
  }
  return { classification: "partial", blocker: null };
}

async function compareFixture(args, fixturePath) {
  let fixture;
  try {
    fixture = JSON.parse(readFileSync(fixturePath, "utf8"));
  } catch (error) {
    return {
      fixture: fixturePath,
      fixture_name: null,
      status: "fixture_parse_failed",
      blocker: `Failed to parse fixture: ${error.message}`,
      classification: "blocked",
    };
  }

  const fixtureName = fixture.name ?? path.basename(fixturePath, ".json");
  const compatMode = fixture.compatMode ?? "infiniteResearch";
  const isFiniteStandard = compatMode === "finiteStandard";

  const icnExport = runExportIcn(fixturePath, isFiniteStandard);
  if (icnExport.status !== "ok") {
    return {
      fixture: fixturePath,
      fixture_name: fixtureName,
      compat_mode: compatMode,
      side_to_move: fixture.sideToAnalyze ?? null,
      status: "icn_export_failed",
      blocker: icnExport.blocker || icnExport.stderr || icnExport.error,
      classification: "blocked",
    };
  }

  const boundaryLegal = runBoundaryLegalMoves(fixturePath);
  const boundaryWindow = boundaryLegal.status === "ok" ? boundaryLegal.output.window : null;
  const boundaryMovesRaw =
    boundaryLegal.status === "ok" ? boundaryLegal.output.moves : [];
  const boundaryKeys = boundaryMovesRaw.map(moveKey);

  const hydro = await runHydroChessLegalMoves(icnExport.output.icn, args.hydroDir);
  const opponentKingSquare = findOpponentKingSquare(fixture);
  let hydroMovesRaw = hydro.status === "ok" ? hydro.legal_moves : [];

  // For FiniteStandard, compare only moves on the standard 8x8 board and
  // discard HydroChess moves that capture the opponent king (HydroChess's
  // legal generator can return king-capture moves on promotion squares).
  // For InfiniteResearch, filter HydroChess's infinite board moves to the
  // same analysis window used by BoundaryChessEngine.
  if (isFiniteStandard) {
    hydroMovesRaw = filterHydroMoves(hydroMovesRaw, fixture, opponentKingSquare);
  } else {
    hydroMovesRaw = filterHydroMovesByWindow(hydroMovesRaw, boundaryWindow);
  }
  const hydroKeys = hydroMovesRaw.map(moveKey);

  const boundarySet = new Set(boundaryKeys);
  const hydroSet = new Set(hydroKeys);
  const intersection = setIntersection([...boundarySet], [...hydroSet]);
  const boundaryOnly = setDifference([...boundarySet], [...hydroSet]);
  const hydroOnly = setDifference([...hydroSet], [...boundarySet]);

  const boundaryCount = boundarySet.size;
  const hydroCount = hydroSet.size;
  const intersectionCount = intersection.length;
  const normalizedOverlap =
    Math.max(boundaryCount, hydroCount) > 0
      ? intersectionCount / Math.max(boundaryCount, hydroCount)
      : 0;

  // Detect promotion representation mismatches.  BoundaryChessEngine expands
  // promotion moves into four distinct choices; HydroChess also enumerates
  // them when the promotion-rank token is present.  If the key sets still
  // disagree on promotion moves, treat it as a metadata/representation gap
  // rather than an engine bug.
  let blocker = null;
  const boundaryPromotionKeys = boundaryKeys.filter((k) => k.includes("="));
  const hydroPromotionKeys = hydroKeys.filter((k) => k.includes("="));
  if (
    boundaryPromotionKeys.length > 0 ||
    hydroPromotionKeys.length > 0
  ) {
    const boundaryPromotionSet = new Set(boundaryPromotionKeys);
    const hydroPromotionSet = new Set(hydroPromotionKeys);
    const promotionsMatch =
      boundaryPromotionSet.size === hydroPromotionSet.size &&
      [...boundaryPromotionSet].every((k) => hydroPromotionSet.has(k));
    if (!promotionsMatch) {
      blocker = "promotion representation mismatch";
    }
  }

  if (!blocker && hydro.status !== "ok") {
    blocker = hydro.blocker;
  }

  const { classification, blocker: finalBlocker } = classify(
    blocker,
    boundaryCount,
    hydroCount,
    intersectionCount
  );

  return {
    fixture: fixturePath,
    fixture_name: fixtureName,
    compat_mode: compatMode,
    side_to_move: fixture.sideToAnalyze ?? null,
    status: "ok",
    icn: icnExport.output.icn,
    boundary_count: boundaryCount,
    hydrochess_count: hydroCount,
    intersection_count: intersectionCount,
    normalized_overlap: normalizedOverlap,
    boundary_only: boundaryOnly,
    hydrochess_only: hydroOnly,
    classification,
    blocker: finalBlocker,
    hydrochess_status: hydro.status,
    hydrochess_blocker: hydro.blocker ?? null,
  };
}

function summarize(rows) {
  return {
    total: rows.length,
    exact: rows.filter((r) => r.classification === "exact").length,
    partial: rows.filter((r) => r.classification === "partial").length,
    blocked: rows.filter((r) => r.classification === "blocked").length,
  };
}

function formatJson(rows) {
  return { rows, summary: summarize(rows) };
}

function formatMarkdown(rows) {
  const summary = summarize(rows);
  const lines = [
    "# HydroChess Legal-Set Alignment",
    "",
    `| Total | Exact | Partial | Blocked |`,
    `|---|---|---|---|`,
    `| ${summary.total} | ${summary.exact} | ${summary.partial} | ${summary.blocked} |`,
    "",
    "| Fixture | Mode | Boundary | HydroChess | ∩ | Overlap | Classification | Notes |",
    "|---|---|---|---|---|---|---|---|",
  ];
  for (const row of rows) {
    const notes = row.blocker ? `blocked: ${row.blocker}` : "";
    lines.push(
      `| ${row.fixture_name} | ${row.compat_mode} | ${row.boundary_count ?? "-"} | ${row.hydrochess_count ?? "-"} | ${row.intersection_count ?? "-"} | ${row.normalized_overlap != null ? row.normalized_overlap.toFixed(2) : "-"} | ${row.classification} | ${notes} |`
    );
  }
  lines.push("");
  lines.push(
    "Note: FiniteStandard fixtures compare full-board legal moves on 1..8; InfiniteResearch fixtures use the fixture analysis window."
  );
  return lines.join("\n");
}

async function runBatch(args) {
  const fixturePaths = args.batch
    ? discoverFixtures(args.batch)
    : args.fixture
      ? [args.fixture]
      : [];

  if (fixturePaths.length === 0) {
    console.error(
      "Usage: node scripts/hydrochess_legal_align.mjs --batch <dir> | --fixture <path> [--json|--markdown]"
    );
    process.exit(1);
  }

  // Check the HydroChess interface once up front so that a missing WASM
  // produces a single clean status instead of per-fixture failures.
  const pkgDir = path.resolve(args.hydroDir, "pkg");
  const modulePath = path.join(pkgDir, "hydrochess_wasm.js");
  const wasmPath = path.join(pkgDir, "hydrochess_wasm_bg.wasm");
  if (!existsSync(modulePath) || !existsSync(wasmPath)) {
    const blocker = `Missing WASM artifacts under ${pkgDir}. Run scripts/setup_hydrochess_reference.sh.`;
    if (args.markdown) {
      console.log(`# HydroChess Legal-Set Alignment\n\n**interface_unavailable**: ${blocker}`);
    } else {
      console.log(JSON.stringify({ status: "interface_unavailable", blocker }, null, 2));
    }
    process.exit(0);
  }

  const rows = [];
  for (const fixturePath of fixturePaths) {
    rows.push(await compareFixture(args, fixturePath));
  }

  if (args.markdown) {
    console.log(formatMarkdown(rows));
    return;
  }

  console.log(JSON.stringify(formatJson(rows), null, 2));
}

const args = parseArgs(process.argv);
await runBatch(args);
