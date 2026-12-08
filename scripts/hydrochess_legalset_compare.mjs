#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

function parseArgs(argv) {
  const args = {
    batch: null,
    fixture: null,
    window: "8",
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
    } else if (arg === "--window" && next) {
      args.window = next;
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

function runBoundaryLegalMoves(fixturePath, window) {
  return runCargoJson(["legal-moves", fixturePath, "--window", String(window), "--json"]);
}

function runExportIcn(fixturePath) {
  return runCargoJson(["export-icn", fixturePath, "--json"]);
}

function moveToPair(moveObj) {
  if (!moveObj) return null;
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
  return x >= window.minX && x <= window.maxX && y >= window.minY && y <= window.maxY;
}

function isMoveInWindow(moveKey, window) {
  if (!moveKey || !window) return false;
  const [from, to] = moveKey.split(">");
  return isCoordInWindow(from, window) && isCoordInWindow(to, window);
}

async function runHydroChessLegalMoves(args, icnString) {
  const pkgDir = path.resolve(args.hydroDir, "pkg");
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
    legal_moves: legalMoves.map((m) => moveToPair(m)),
  };
}

function discoverCompatFixtures(dir) {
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

async function compareLegalSetsForFixture(args, fixturePath) {
  const fixture = JSON.parse(readFileSync(fixturePath, "utf8"));
  const icnExport = runExportIcn(fixturePath);
  if (icnExport.status !== "ok") {
    return {
      fixture: fixturePath,
      fixture_name: fixture.name ?? null,
      status: "icn_export_failed",
      blocker: icnExport.blocker || icnExport.stderr,
    };
  }

  const boundaryLegal = runBoundaryLegalMoves(fixturePath, args.window);
  const boundaryWindow =
    boundaryLegal.status === "ok" ? boundaryLegal.output.window : null;
  const boundaryMoves =
    boundaryLegal.status === "ok" ? boundaryLegal.output.moves.map((m) => m.key) : [];

  const hydro = await runHydroChessLegalMoves(args, icnExport.output.icn);
  const hydroMoves = hydro.status === "ok" ? hydro.legal_moves : [];

  const intersection = setIntersection(boundaryMoves, hydroMoves);
  const boundaryOnly = setDifference(boundaryMoves, hydroMoves);
  const hydroOnly = setDifference(hydroMoves, boundaryMoves);
  const hydroOnlyInsideWindow = hydroOnly.filter((m) => isMoveInWindow(m, boundaryWindow));
  const hydroOnlyOutsideWindow = hydroOnly.filter((m) => !isMoveInWindow(m, boundaryWindow));

  return {
    fixture: fixturePath,
    fixture_name: fixture.name ?? null,
    side_to_move: fixture.sideToAnalyze ?? null,
    status: "ok",
    icn: icnExport.output.icn,
    boundary: {
      status: boundaryLegal.status,
      legal_move_count: boundaryMoves.length,
      legal_moves: boundaryMoves,
      window: boundaryWindow,
    },
    hydrochess: {
      status: hydro.status,
      legal_move_count: hydroMoves.length,
      legal_moves: hydroMoves,
      blocker: hydro.blocker ?? null,
    },
    comparison: {
      intersection_count: intersection.length,
      boundary_only_count: boundaryOnly.length,
      hydrochess_only_count: hydroOnly.length,
      hydrochess_only_inside_window_count: hydroOnlyInsideWindow.length,
      hydrochess_only_outside_window_count: hydroOnlyOutsideWindow.length,
      intersection: intersection,
      boundary_only: boundaryOnly,
      hydrochess_only: hydroOnly,
      hydrochess_only_inside_window: hydroOnlyInsideWindow,
      hydrochess_only_outside_window: hydroOnlyOutsideWindow,
      sample_boundary_only: boundaryOnly.slice(0, 5),
      sample_hydrochess_only: hydroOnly.slice(0, 5),
    },
  };
}

function summarize(rows) {
  const ok = rows.filter((r) => r.status === "ok");
  return {
    total_fixtures: rows.length,
    ok_count: ok.length,
    icn_export_failed_count: rows.filter((r) => r.status === "icn_export_failed").length,
    average_intersection_count:
      ok.length > 0
        ? ok.reduce((sum, r) => sum + r.comparison.intersection_count, 0) / ok.length
        : 0,
    average_boundary_only_count:
      ok.length > 0
        ? ok.reduce((sum, r) => sum + r.comparison.boundary_only_count, 0) / ok.length
        : 0,
    average_hydrochess_only_count:
      ok.length > 0
        ? ok.reduce((sum, r) => sum + r.comparison.hydrochess_only_count, 0) / ok.length
        : 0,
    average_hydrochess_only_inside_window_count:
      ok.length > 0
        ? ok.reduce((sum, r) => sum + r.comparison.hydrochess_only_inside_window_count, 0) /
          ok.length
        : 0,
    average_hydrochess_only_outside_window_count:
      ok.length > 0
        ? ok.reduce((sum, r) => sum + r.comparison.hydrochess_only_outside_window_count, 0) /
          ok.length
        : 0,
  };
}

function formatBatchJson(rows) {
  return {
    rows,
    summary: summarize(rows),
  };
}

function formatBatchMarkdown(rows) {
  const summary = summarize(rows);
  const lines = [
    "# HydroChess Legal-Set Comparison",
    "",
    `Total fixtures: ${summary.total_fixtures} | OK: ${summary.ok_count} | ICN export failed: ${summary.icn_export_failed_count}`,
    "",
    "## Averages (OK fixtures only)",
    "",
    "| Metric | Average |",
    "|---|---|",
    `| intersection | ${summary.average_intersection_count.toFixed(2)} |`,
    `| Boundary-only | ${summary.average_boundary_only_count.toFixed(2)} |`,
    `| HydroChess-only | ${summary.average_hydrochess_only_count.toFixed(2)} |`,
    `| HydroChess-only inside window | ${summary.average_hydrochess_only_inside_window_count.toFixed(2)} |`,
    `| HydroChess-only outside window | ${summary.average_hydrochess_only_outside_window_count.toFixed(2)} |`,
    "",
    "## Per-fixture results",
    "",
    "| Fixture | Boundary | HydroChess | Intersection | Boundary-only | Hydro-only | Hydro-only in window | Hydro-only out window |",
    "|---|---|---|---|---|---|---|---|",
  ];
  for (const row of rows) {
    if (row.status !== "ok") {
      lines.push(
        `| ${row.fixture_name} | - | - | - | - | - | - | ${row.status}: ${row.blocker} |`
      );
      continue;
    }
    lines.push(
      `| ${row.fixture_name} | ${row.boundary.legal_move_count} | ${row.hydrochess.legal_move_count} | ${row.comparison.intersection_count} | ${row.comparison.boundary_only_count} | ${row.comparison.hydrochess_only_count} | ${row.comparison.hydrochess_only_inside_window_count} | ${row.comparison.hydrochess_only_outside_window_count} |`
    );
  }
  lines.push("");
  lines.push("Note: This compares window-bounded BoundaryChessEngine legal moves with HydroChess infinite-board legal moves.");
  return lines.join("\n");
}

async function runBatch(args) {
  const fixturePaths = args.batch
    ? discoverCompatFixtures(args.batch)
    : [args.fixture];
  const rows = [];
  for (const fixturePath of fixturePaths) {
    rows.push(await compareLegalSetsForFixture(args, fixturePath));
  }

  if (args.markdown) {
    console.log(formatBatchMarkdown(rows));
    return;
  }

  console.log(JSON.stringify(formatBatchJson(rows), null, 2));
}

const args = parseArgs(process.argv);

if (!args.batch && !args.fixture) {
  console.error(
    "Usage: node scripts/hydrochess_legalset_compare.mjs --batch <dir> | --fixture <path> [--window N] [--json|--markdown]"
  );
  process.exit(1);
}

await runBatch(args);
