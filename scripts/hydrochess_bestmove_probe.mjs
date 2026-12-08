#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

function parseArgs(argv) {
  const args = {
    fixture: null,
    batch: null,
    depth: "2",
    window: "8",
    moveCap: "200",
    hydroDir: "external/hydrochess",
    icn: null,
    hydroTimeMs: 100,
    repeat: 1,
    json: false,
    markdown: false,
  };

  for (let i = 2; i < argv.length; i += 1) {
    const arg = argv[i];
    const next = argv[i + 1];
    if (arg === "--fixture" && next) {
      args.fixture = next;
      i += 1;
    } else if (arg === "--depth" && next) {
      args.depth = next;
      i += 1;
    } else if (arg === "--window" && next) {
      args.window = next;
      i += 1;
    } else if (arg === "--move-cap" && next) {
      args.moveCap = next;
      i += 1;
    } else if (arg === "--hydro-dir" && next) {
      args.hydroDir = next;
      i += 1;
    } else if (arg === "--icn" && next) {
      args.icn = next;
      i += 1;
    } else if (arg === "--hydro-time-ms" && next) {
      args.hydroTimeMs = Number(next);
      i += 1;
    } else if (arg === "--repeat" && next) {
      args.repeat = Number(next);
      i += 1;
    } else if (arg === "--batch" && next) {
      args.batch = next;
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

function runBoundarySearch(args) {
  return runCargoJson([
    "search",
    args.fixture,
    "--depth",
    args.depth,
    "--window",
    args.window,
    "--move-cap",
    args.moveCap,
    "--json",
  ]);
}

function runBoundaryLegalMoves(args) {
  return runCargoJson([
    "legal-moves",
    args.fixture,
    "--window",
    args.window,
    "--json",
  ]);
}

function runExportIcn(args) {
  if (args.icn) {
    return { status: "ok", output: { icn: args.icn } };
  }
  if (!args.fixture) {
    return {
      status: "icn_export_failed",
      blocker: "No --fixture or --icn provided.",
    };
  }
  return runCargoJson(["export-icn", args.fixture, "--json"]);
}

function moveToPair(moveObj) {
  if (!moveObj) {
    return null;
  }
  if (typeof moveObj.from === "string" && typeof moveObj.to === "string") {
    return `${moveObj.from}>${moveObj.to}`;
  }
  return `${moveObj.from.x},${moveObj.from.y}>${moveObj.to.x},${moveObj.to.y}`;
}

function pairToObject(pair) {
  const [from, to] = pair.split(">");
  return { from, to };
}

function parseCoordKey(key) {
  const [x, y] = key.split(",").map(Number);
  return { x, y };
}

function isCoordInWindow(key, window) {
  if (!key || !window) return false;
  const { x, y } = parseCoordKey(key);
  return (
    x >= window.minX &&
    x <= window.maxX &&
    y >= window.minY &&
    y <= window.maxY
  );
}

function isMoveInWindow(moveKey, window) {
  if (!moveKey || !window) return false;
  const [from, to] = moveKey.split(">");
  return isCoordInWindow(from, window) && isCoordInWindow(to, window);
}

function isKingCapture(position, movePair) {
  if (!movePair || !position) return false;
  const { to } = pairToObject(movePair);
  const toCoord = to;
  for (const piece of position.pieces || []) {
    const at = `${piece.at[0]},${piece.at[1]}`;
    if (at === toCoord && piece.piece.toLowerCase() === "k") {
      return true;
    }
  }
  return false;
}

async function runHydroChess(args, icnString) {
  const pkgDir = path.resolve(args.hydroDir, "pkg");
  const modulePath = path.join(pkgDir, "hydrochess_wasm.js");
  const wasmPath = path.join(pkgDir, "hydrochess_wasm_bg.wasm");

  if (!existsSync(modulePath) || !existsSync(wasmPath)) {
    return {
      status: "interface_unavailable",
      blocker: `Missing WASM artifacts under ${pkgDir}. Run scripts/setup_hydrochess_reference.sh and ensure wasm-pack succeeds.`,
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

  // HydroChess prints search info via console.info. Suppress it so the
  // probe's JSON output remains the only thing on stdout.
  const originalInfo = console.info;
  const originalLog = console.log;
  console.info = () => {};
  console.log = () => {};

  const repeatCount = Math.max(1, Number(args.repeat) || 1);
  const rawMoves = [];
  for (let i = 0; i < repeatCount; i += 1) {
    try {
      rawMoves.push(engine.get_best_move_with_time(args.hydroTimeMs));
    } catch (error) {
      console.info = originalInfo;
      console.log = originalLog;
      return {
        status: "hydrochess_rejected_icn",
        blocker: `get_best_move_with_time failed: ${error.message}`,
        icn: icnString,
      };
    }
  }

  let legalMoves = [];
  try {
    legalMoves = engine.get_legal_moves_js();
  } catch (_error) {
    // Legal moves are optional for categorization.
  }

  console.info = originalInfo;
  console.log = originalLog;

  const moveKeys = rawMoves.map((m) => moveToPair(m));
  const counts = new Map();
  for (const key of moveKeys) {
    counts.set(key, (counts.get(key) || 0) + 1);
  }
  let majorityMove = moveKeys[0];
  let majorityCount = 0;
  for (const [key, count] of counts) {
    if (count > majorityCount) {
      majorityCount = count;
      majorityMove = key;
    }
  }
  const instabilityCount = moveKeys.length - majorityCount;
  const isNondeterministic = counts.size > 1;

  // The representative best move is the majority move (ties keep the first
  // encountered majority). The caller compares against this stable move.
  const bestMove = rawMoves.find((m) => moveToPair(m) === majorityMove) || rawMoves[0];

  return {
    status: "ok",
    result: bestMove,
    legal_move_count: legalMoves.length,
    legal_moves: legalMoves.map((m) => moveToPair(m)),
    repeat: {
      count: repeatCount,
      moves: moveKeys,
      majority_move: majorityMove,
      majority_count: majorityCount,
      instability_count: instabilityCount,
      nondeterministic: isNondeterministic,
    },
  };
}

function discoverCompatFixtures(dir) {
  const entries = readdirSync(dir, { withFileTypes: true });
  return entries
    .filter((entry) => entry.isFile() && entry.name.endsWith(".json"))
    .map((entry) => path.join(dir, entry.name))
    .sort();
}

async function runProbeForFixture(args, fixturePath) {
  const fixture = JSON.parse(readFileSync(fixturePath, "utf8"));
  const icnExport = runExportIcn({ ...args, fixture: fixturePath });
  if (icnExport.status !== "ok") {
    return {
      fixture: fixturePath,
      fixture_name: fixture.name ?? null,
      exported_icn: null,
      side_to_move: fixture.sideToAnalyze ?? null,
      boundary: { status: icnExport.status, error: icnExport.blocker || icnExport.stderr },
      hydrochess: { status: "not_attempted" },
      comparison: {
        category: "icn_export_failed",
        note: icnExport.blocker || icnExport.stderr,
      },
      warnings: [],
    };
  }

  const exportedIcn = icnExport.output.icn;
  const boundarySearch = runBoundarySearch({ ...args, fixture: fixturePath });
  const boundaryLegal = runBoundaryLegalMoves({ ...args, fixture: fixturePath });
  const boundaryMove =
    boundarySearch.status === "ok" ? boundarySearch.output.result.best_move : null;
  const boundaryLegalMoves =
    boundaryLegal.status === "ok" ? boundaryLegal.output.moves.map((m) => m.key) : [];
  const boundaryWindow =
    boundaryLegal.status === "ok" ? boundaryLegal.output.window : null;
  const hydrochess = await runHydroChess(args, exportedIcn);

  const comparison = categorize(
    args,
    fixture,
    { best_move: boundaryMove },
    hydrochess,
    boundaryLegalMoves,
    boundaryWindow
  );

  return {
    fixture: fixturePath,
    fixture_name: fixture.name ?? null,
    exported_icn: exportedIcn,
    side_to_move: fixture.sideToAnalyze ?? null,
    boundary: {
      status: boundarySearch.status,
      best_move: boundaryMove,
      move_key: moveToPair(boundaryMove),
      legal_move_count: boundaryLegalMoves.length,
      settings: {
        depth: Number(args.depth),
        window: Number(args.window),
        move_cap: Number(args.moveCap),
      },
    },
    hydrochess: {
      status: hydrochess.status,
      best_move: hydrochess.status === "ok" ? hydrochess.result : null,
      move_key: hydrochess.status === "ok" ? moveToPair(hydrochess.result) : null,
      legal_move_count: hydrochess.legal_move_count ?? null,
      time_ms: args.hydroTimeMs,
      repeat: hydrochess.repeat ?? null,
      blocker: hydrochess.blocker ?? null,
    },
    comparison,
    warnings: [],
  };
}

function summarizeCategories(rows) {
  const counts = {
    total_fixtures: rows.length,
    agreement_count: 0,
    disagreement_count: 0,
    hydrochess_move_outside_window_count: 0,
    boundary_move_outside_hydrochess_legal_set_count: 0,
    hydrochess_move_unsupported_by_boundarychess_count: 0,
    boundarychess_move_unsupported_by_hydrochess_count: 0,
    infrastructure_failure_count: 0,
  };
  for (const row of rows) {
    const cat = row.comparison.category;
    switch (cat) {
      case "agreement":
        counts.agreement_count += 1;
        break;
      case "disagreement":
        counts.disagreement_count += 1;
        break;
      case "hydrochess_move_outside_window":
        counts.hydrochess_move_outside_window_count += 1;
        break;
      case "boundary_move_outside_hydrochess_legal_set":
        counts.boundary_move_outside_hydrochess_legal_set_count += 1;
        break;
      case "hydrochess_move_unsupported_by_boundarychess":
        counts.hydrochess_move_unsupported_by_boundarychess_count += 1;
        break;
      case "boundarychess_move_unsupported_by_hydrochess":
        counts.boundarychess_move_unsupported_by_hydrochess_count += 1;
        break;
      default:
        counts.infrastructure_failure_count += 1;
    }
  }
  return counts;
}

function formatBatchJson(rows) {
  return {
    rows,
    summary: summarizeCategories(rows),
  };
}

function formatBatchMarkdown(rows) {
  const summary = summarizeCategories(rows);
  const lines = [
    "# HydroChess Compat Batch Probe Summary",
    "",
    `Total fixtures: ${summary.total_fixtures}`,
    "",
    "| Category | Count |",
    "|---|---|",
    `| agreement | ${summary.agreement_count} |`,
    `| disagreement | ${summary.disagreement_count} |`,
    `| hydrochess_move_outside_window | ${summary.hydrochess_move_outside_window_count} |`,
    `| boundary_move_outside_hydrochess_legal_set | ${summary.boundary_move_outside_hydrochess_legal_set_count} |`,
    `| hydrochess_move_unsupported_by_boundarychess | ${summary.hydrochess_move_unsupported_by_boundarychess_count} |`,
    `| boundarychess_move_unsupported_by_hydrochess | ${summary.boundarychess_move_unsupported_by_hydrochess_count} |`,
    `| infrastructure_failure | ${summary.infrastructure_failure_count} |`,
    "",
    "## Per-fixture results",
    "",
    "| Fixture | Side | Boundary | HydroChess | Boundary legal | Hydro legal | Category | Repeat | Instability |",
    "|---|---|---|---|---|---|---|---|---|",
  ];
  for (const row of rows) {
    const repeatInfo = row.hydrochess.repeat;
    const repeatLabel = repeatInfo
      ? `${repeatInfo.count} (${repeatInfo.nondeterministic ? "unstable" : "stable"})`
      : "-";
    const instabilityLabel = repeatInfo ? repeatInfo.instability_count : "-";
    lines.push(
      `| ${row.fixture_name} | ${row.side_to_move ?? "-"} | ${
        row.boundary.move_key ?? "-"
      } | ${row.hydrochess.move_key ?? "-"} | ${
        row.boundary.legal_move_count ?? "-"
      } | ${row.hydrochess.legal_move_count ?? "-"} | ${row.comparison.category} | ${repeatLabel} | ${instabilityLabel} |`
    );
  }
  return lines.join("\n");
}

async function runBatch(args) {
  const fixturePaths = discoverCompatFixtures(args.batch);
  const rows = [];
  for (const fixturePath of fixturePaths) {
    rows.push(await runProbeForFixture(args, fixturePath));
  }

  if (args.markdown) {
    console.log(formatBatchMarkdown(rows));
    return;
  }

  console.log(JSON.stringify(formatBatchJson(rows), null, 2));
}

function categorize(args, fixture, boundary, hydro, boundaryLegal, window) {
  const boundaryMove = boundary.best_move;
  const hydroMove = hydro.status === "ok" ? hydro.result : null;
  const boundaryKey = moveToPair(boundaryMove);
  const hydroKey = moveToPair(hydroMove);

  const hydroMoveInBoundaryLegal =
    hydro.status === "ok" && boundaryKey && boundaryLegal.includes(hydroKey);
  const boundaryMoveInHydroLegal =
    hydro.status === "ok" && hydro.legal_moves && boundaryKey
      ? hydro.legal_moves.includes(boundaryKey)
      : null;

  const hydroMoveInWindow = isMoveInWindow(hydroKey, window);

  let category;
  let note;

  if (hydro.status !== "ok") {
    category = hydro.status;
    note = hydro.blocker || hydro.status;
  } else if (boundaryKey && hydroKey && boundaryKey === hydroKey) {
    category = "agreement";
    note = "Both engines selected the same move.";
  } else if (!boundaryKey) {
    // Internal category when BoundaryChessEngine does not produce a comparable best move.
    category = "bounded_unknown";
    note = "BoundaryChessEngine did not produce a comparable best move.";
  } else if (!hydroMoveInWindow) {
    category = "hydrochess_move_outside_window";
    note =
      "HydroChess's move lies outside BoundaryChessEngine's configured analysis window.";
  } else if (boundaryMoveInHydroLegal === null) {
    category = "boundary_move_outside_hydrochess_legal_set";
    note =
      "BoundaryChessEngine's move is not in HydroChess's reported legal-move set (legal moves unavailable).";
  } else if (isKingCapture(fixture, hydroKey)) {
    category = "hydrochess_move_unsupported_by_boundarychess";
    note = "HydroChess selected a royal-capture move that BoundaryChessEngine rejects.";
  } else if (!boundaryLegal.includes(hydroKey)) {
    category = "hydrochess_move_unsupported_by_boundarychess";
    note =
      "HydroChess's move is inside the window but not in BoundaryChessEngine's legal-move set.";
  } else if (boundaryMoveInHydroLegal === false) {
    category = "boundarychess_move_unsupported_by_hydrochess";
    note =
      "BoundaryChessEngine's move is inside the window but not in HydroChess's legal-move set.";
  } else {
    category = "disagreement";
    note = "Engines selected different moves that are both supported by the other engine.";
  }

  return {
    category,
    boundary_move_key: boundaryKey,
    hydrochess_move_key: hydroKey,
    hydrochess_move_in_boundary_legal_set:
      hydro.status === "ok" ? boundaryLegal.includes(hydroKey) : null,
    boundary_move_in_hydrochess_legal_set: boundaryMoveInHydroLegal,
    hydrochess_move_in_window: hydro.status === "ok" ? hydroMoveInWindow : null,
    note,
  };
}

const args = parseArgs(process.argv);

if (args.batch) {
  await runBatch(args);
  process.exit(0);
}

if (!args.fixture && !args.icn) {
  console.error(
    "Usage: node scripts/hydrochess_bestmove_probe.mjs --fixture <path> [--icn <string>] | --batch <dir> [--json|--markdown]"
  );
  process.exit(1);
}

let fixture = null;
if (args.fixture) {
  fixture = JSON.parse(readFileSync(args.fixture, "utf8"));
}

const icnExport = runExportIcn(args);
if (icnExport.status !== "ok") {
  console.log(
    JSON.stringify(
      {
        fixture: args.fixture,
        fixture_name: fixture?.name ?? null,
        category: "icn_export_failed",
        boundary: { status: icnExport.status, error: icnExport.blocker || icnExport.stderr },
        hydrochess: { status: "not_attempted" },
        comparison: {
          category: "icn_export_failed",
          note: icnExport.blocker || icnExport.stderr,
        },
      },
      null,
      2,
    ),
  );
  process.exit(0);
}

const exportedIcn = icnExport.output.icn;

const boundarySearch = args.fixture ? runBoundarySearch(args) : { status: "no_fixture" };
const boundaryLegal = args.fixture ? runBoundaryLegalMoves(args) : { status: "no_fixture" };

const boundaryMove =
  boundarySearch.status === "ok" ? boundarySearch.output.result.best_move : null;
const boundaryLegalMoves =
  boundaryLegal.status === "ok" ? boundaryLegal.output.moves.map((m) => m.key) : [];
const boundaryWindow =
  boundaryLegal.status === "ok" ? boundaryLegal.output.window : null;
const hydrochess = await runHydroChess(args, exportedIcn);

const comparison = categorize(
  args,
  fixture,
  { best_move: boundaryMove },
  hydrochess,
  boundaryLegalMoves,
  boundaryWindow
);

// Window-outside and unsupported categories are assigned inside categorize().

const output = {
  fixture: args.fixture,
  fixture_name: fixture?.name ?? null,
  exported_icn: exportedIcn,
  side_to_move: fixture?.sideToAnalyze ?? null,
  boundary: {
    status: boundarySearch.status,
    best_move: boundaryMove,
    move_key: moveToPair(boundaryMove),
    legal_move_count: boundaryLegalMoves.length,
    settings: {
      depth: Number(args.depth),
      window: Number(args.window),
      move_cap: Number(args.moveCap),
    },
  },
  hydrochess: {
    status: hydrochess.status,
    best_move: hydrochess.status === "ok" ? hydrochess.result : null,
    move_key: hydrochess.status === "ok" ? moveToPair(hydrochess.result) : null,
    legal_move_count: hydrochess.legal_move_count ?? null,
    time_ms: args.hydroTimeMs,
    repeat: hydrochess.repeat ?? null,
    blocker: hydrochess.blocker ?? null,
  },
  comparison,
  warnings: [],
};

console.log(JSON.stringify(output, null, 2));
