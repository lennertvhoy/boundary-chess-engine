#!/usr/bin/env python3
"""Overnight compute orchestrator for ICE-024A.

Runs bounded dataset generation, model training, evaluator comparison,
perft validation, HydroChess legal alignment, gauntlet/ladder/sweep
benchmarks, and writes timestamped evidence under a single evidence
directory.  Designed to be wrapped with `timeout` or `tmux` so it can run
until a target wall-clock time (default 07:00 Europe/Brussels next day).

GPU path:
- PyTorch is not installed for Python 3.14, so training falls back to
  NumPy CPU ridge regression.  This is intentional: it avoids a heavy
  dependency install and still produces a reproducible linear baseline.
- The script logs GPU/ROCm availability for audit purposes only.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from datetime import datetime, timedelta, timezone
from pathlib import Path


def now_utc() -> datetime:
    return datetime.now(timezone.utc)


def parse_stop_time(value: str | None) -> datetime:
    if value is None:
        # Default: tomorrow 07:00 Europe/Brussels.
        tz = timezone(timedelta(hours=2))  # CEST (valid for the target date)
        local_now = datetime.now(tz)
        local_target = local_now.replace(hour=7, minute=0, second=0, microsecond=0)
        if local_target <= local_now:
            local_target += timedelta(days=1)
        return local_target.astimezone(timezone.utc)
    # Accept ISO 8601; assume UTC if no zone.
    if value.endswith("Z"):
        value = value[:-1] + "+00:00"
    return datetime.fromisoformat(value)


def seconds_remaining(stop_time: datetime) -> float:
    return (stop_time - now_utc()).total_seconds()


def detect_compute_environment(log):
    log("compute_env", {"python": sys.version})
    # ROCm / GPU presence for audit only.
    for cmd in ("rocminfo", "rocm-smi"):
        exe = shutil.which(cmd)
        if exe:
            try:
                result = subprocess.run(
                    [exe, "--showproductname" if cmd == "rocm-smi" else ""],
                    capture_output=True,
                    text=True,
                    timeout=10,
                )
                log(f"compute_env/{cmd}", {"exe": exe, "status": result.returncode})
            except Exception as e:
                log(f"compute_env/{cmd}", {"error": str(e)})
    try:
        import torch  # type: ignore
        log("compute_env/torch", {"available": True, "version": torch.__version__})
    except ImportError:
        log(
            "compute_env/torch",
            {
                "available": False,
                "note": "Falling back to NumPy CPU ridge regression.",
            },
        )


def run_command(
    cmd: list[str],
    log,
    timeout: float | None = None,
    check: bool = True,
    cwd: str | None = None,
) -> subprocess.CompletedProcess:
    label = " ".join(cmd[:4]) + ("..." if len(cmd) > 4 else "")
    log(
        "run/start",
        {
            "cmd": cmd,
            "label": label,
            "timeout": timeout,
            "timestamp": now_utc().isoformat(),
        },
    )
    start = time.monotonic()
    try:
        result = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            timeout=timeout,
            cwd=cwd,
        )
    except subprocess.TimeoutExpired as e:
        log(
            "run/timeout",
            {
                "cmd": cmd,
                "label": label,
                "elapsed": time.monotonic() - start,
            },
        )
        raise
    elapsed = time.monotonic() - start
    log(
        "run/done",
        {
            "cmd": cmd,
            "label": label,
            "returncode": result.returncode,
            "elapsed": elapsed,
            "stdout_head": result.stdout[:500],
            "stderr_head": result.stderr[:500],
        },
    )
    if check and result.returncode != 0:
        raise RuntimeError(f"Command failed ({result.returncode}): {label}\n{result.stderr}")
    return result


def write_json(path: Path, data) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(data, f, indent=2, default=str)


def append_jsonl(path: Path, record) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "a", encoding="utf-8") as f:
        f.write(json.dumps(record, default=str) + "\n")


def list_fixtures(fixtures_dir: Path) -> list[Path]:
    files = []
    for root, _dirs, filenames in os.walk(fixtures_dir):
        for name in filenames:
            if name.endswith(".json"):
                files.append(Path(root) / name)
    return sorted(files)


def main() -> int:
    parser = argparse.ArgumentParser(description="ICE-024A overnight compute")
    parser.add_argument(
        "--evidence-dir",
        type=Path,
        required=True,
        help="Output directory for this run (e.g. runs/overnight-01).",
    )
    parser.add_argument(
        "--fixtures-dir",
        type=Path,
        default=Path("src/fixtures"),
        help="Root fixture directory.",
    )
    parser.add_argument(
        "--perft-dir",
        type=Path,
        default=Path("src/fixtures/perft"),
        help="Perft fixture directory.",
    )
    parser.add_argument(
        "--stop-time",
        type=str,
        default=None,
        help="ISO stop time (default: 07:00 Europe/Brussels tomorrow).",
    )
    parser.add_argument(
        "--max-seconds",
        type=float,
        default=None,
        help="Alternative to --stop-time: maximum runtime in seconds.",
    )
    parser.add_argument(
        "--depths",
        type=str,
        default="1,2",
        help="Comma-separated search depths for dataset generation.",
    )
    parser.add_argument(
        "--window-radius",
        type=int,
        default=8,
        help="Analysis window radius for dataset/eval.",
    )
    parser.add_argument(
        "--move-cap",
        type=int,
        default=200,
        help="Move cap for dataset generation and search.",
    )
    parser.add_argument(
        "--selfplay-plies",
        type=int,
        default=20,
        help="Self-play plies for dataset generation.",
    )
    parser.add_argument(
        "--l2",
        type=float,
        default=0.01,
        help="Ridge regularisation strength.",
    )
    parser.add_argument(
        "--seed",
        type=int,
        default=42,
        help="Deterministic seed.",
    )
    args = parser.parse_args()

    evidence_dir: Path = args.evidence_dir.resolve()
    dataset_dir = evidence_dir / "dataset"
    models_dir = evidence_dir / "models"
    reports_dir = evidence_dir / "reports"
    logs_dir = evidence_dir / "logs"
    for d in (dataset_dir, models_dir, reports_dir, logs_dir):
        d.mkdir(parents=True, exist_ok=True)

    if args.max_seconds is not None:
        stop_time = now_utc() + timedelta(seconds=args.max_seconds)
    else:
        stop_time = parse_stop_time(args.stop_time)

    log_path = logs_dir / "overnight.log"
    summary_path = evidence_dir / "summary.json"

    summary: dict = {
        "started_at": now_utc().isoformat(),
        "target_stop_time": stop_time.isoformat(),
        "evidence_dir": str(evidence_dir),
        "args": vars(args),
        "completed_steps": [],
        "skipped_steps": [],
        "failed_steps": [],
    }
    write_json(summary_path, summary)

    def log(kind: str, data: dict) -> None:
        record = {
            "timestamp": now_utc().isoformat(),
            "kind": kind,
            "data": data,
        }
        append_jsonl(log_path, record)

    log("start", summary)
    detect_compute_environment(log)

    def time_ok(buffer_seconds: float = 300.0) -> bool:
        return seconds_remaining(stop_time) > buffer_seconds

    def cargo_cli(*cmd_args: str) -> list[str]:
        return ["cargo", "run", "-q", "-p", "infinite-chess-cli", "--", *cmd_args]

    project_root = Path(__file__).resolve().parent.parent
    cwd = str(project_root)

    try:
        # --- 1. Dataset generation ------------------------------------------------
        if time_ok(600):
            log("step", {"name": "dataset-generate", "status": "starting"})
            dataset_cmd = cargo_cli(
                "dataset-generate",
                "--fixtures-dir",
                str(args.fixtures_dir),
                "--output-dir",
                str(dataset_dir),
                "--depths",
                args.depths,
                "--window-radius",
                str(args.window_radius),
                "--move-cap",
                str(args.move_cap),
                "--include-selfplay",
                "--selfplay-plies",
                str(args.selfplay_plies),
                "--train-fraction",
                "0.8",
                "--seed",
                str(args.seed),
                "--json",
            )
            run_command(dataset_cmd, log, timeout=seconds_remaining(stop_time) - 60, cwd=cwd)
            summary["completed_steps"].append("dataset-generate")
        else:
            summary["skipped_steps"].append("dataset-generate")

        manifest_path = dataset_dir / "manifest.json"
        if manifest_path.exists():
            with open(manifest_path, encoding="utf-8") as f:
                manifest = json.load(f)
            summary["dataset_manifest"] = manifest

        # --- 2. Train baseline linear model ---------------------------------------
        model_path = models_dir / "linear.json"
        if manifest_path.exists() and time_ok(600):
            log("step", {"name": "train-evaluator", "status": "starting"})
            train_cmd = cargo_cli(
                "train-evaluator",
                "--train",
                str(manifest["train_path"]),
                "--val",
                str(manifest["val_path"]),
                "--out",
                str(model_path),
                "--model-type",
                "linear",
                "--l2",
                str(args.l2),
                "--seed",
                str(args.seed),
                "--json",
            )
            run_command(train_cmd, log, timeout=seconds_remaining(stop_time) - 60, cwd=cwd)
            summary["completed_steps"].append("train-evaluator")
            if model_path.exists():
                with open(model_path, encoding="utf-8") as f:
                    summary["model"] = json.load(f)
        else:
            summary["skipped_steps"].append("train-evaluator")

        # --- 3. Perft validation --------------------------------------------------
        if time_ok(300):
            log("step", {"name": "perft-suite", "status": "starting"})
            perft_out = reports_dir / "perft_suite.json"
            result = run_command(
                cargo_cli(
                    "perft-suite",
                    "--fixtures-dir",
                    str(args.perft_dir),
                    "--json",
                ),
                log,
                timeout=seconds_remaining(stop_time) - 60,
                cwd=cwd,
            )
            try:
                perft_data = json.loads(result.stdout)
            except json.JSONDecodeError:
                perft_data = {"raw": result.stdout}
            write_json(perft_out, perft_data)
            summary["completed_steps"].append("perft-suite")
            summary["perft_suite_report"] = str(perft_out)
        else:
            summary["skipped_steps"].append("perft-suite")

        # --- 4. HydroChess finite-standard legal alignment ------------------------
        if time_ok(300):
            log("step", {"name": "hydrochess-legal-align", "status": "starting"})
            align_out = reports_dir / "hydrochess_legal_align.json"
            result = run_command(
                cargo_cli(
                    "hydrochess-legal-align",
                    "--fixtures-dir",
                    str(args.perft_dir),
                    "--json",
                ),
                log,
                timeout=seconds_remaining(stop_time) - 60,
                cwd=cwd,
                check=False,
            )
            try:
                align_data = json.loads(result.stdout)
            except json.JSONDecodeError:
                align_data = {"raw": result.stdout, "returncode": result.returncode}
            write_json(align_out, align_data)
            summary["completed_steps"].append("hydrochess-legal-align")
            summary["hydrochess_legal_align_report"] = str(align_out)
        else:
            summary["skipped_steps"].append("hydrochess-legal-align")

        # --- 5. Eval-compare across fixtures --------------------------------------
        if model_path.exists() and time_ok(300):
            log("step", {"name": "eval-compare", "status": "starting"})
            eval_out = reports_dir / "eval_compare.jsonl"
            fixtures = list_fixtures(args.fixtures_dir)
            for fixture in fixtures:
                if not time_ok(60):
                    summary["skipped_steps"].append(f"eval-compare-remaining-{len(fixtures)}")
                    break
                result = run_command(
                    cargo_cli(
                        "eval-compare",
                        str(fixture),
                        "--model",
                        str(model_path),
                        "--window",
                        str(args.window_radius),
                        "--json",
                    ),
                    log,
                    timeout=120,
                    cwd=cwd,
                    check=False,
                )
                try:
                    record = json.loads(result.stdout)
                except json.JSONDecodeError:
                    record = {
                        "fixture": str(fixture),
                        "error": "parse_failed",
                        "raw": result.stdout,
                    }
                append_jsonl(eval_out, record)
            summary["completed_steps"].append("eval-compare")
            summary["eval_compare_report"] = str(eval_out)
        else:
            summary["skipped_steps"].append("eval-compare")

        # --- 6. Features export ---------------------------------------------------
        if time_ok(300):
            log("step", {"name": "features-export", "status": "starting"})
            features_out = reports_dir / "features.jsonl"
            result = run_command(
                cargo_cli(
                    "features-export",
                    "--fixtures-dir",
                    str(args.fixtures_dir),
                    "--output",
                    str(features_out),
                    "--json",
                ),
                log,
                timeout=seconds_remaining(stop_time) - 60,
                cwd=cwd,
                check=False,
            )
            summary["completed_steps"].append("features-export")
            summary["features_export_report"] = str(features_out)
        else:
            summary["skipped_steps"].append("features-export")

        # --- 7. Gauntlet ----------------------------------------------------------
        if time_ok(600):
            log("step", {"name": "gauntlet", "status": "starting"})
            gauntlet_out = reports_dir / "gauntlet.json"
            result = run_command(
                cargo_cli(
                    "gauntlet",
                    "--fixtures-dir",
                    str(args.fixtures_dir),
                    "--depth",
                    "2",
                    "--window",
                    str(args.window_radius),
                    "--move-cap",
                    str(args.move_cap),
                    "--json",
                ),
                log,
                timeout=seconds_remaining(stop_time) - 60,
                cwd=cwd,
                check=False,
            )
            try:
                gauntlet_data = json.loads(result.stdout)
            except json.JSONDecodeError:
                gauntlet_data = {"raw": result.stdout, "returncode": result.returncode}
            write_json(gauntlet_out, gauntlet_data)
            summary["completed_steps"].append("gauntlet")
            summary["gauntlet_report"] = str(gauntlet_out)
        else:
            summary["skipped_steps"].append("gauntlet")

        # --- 8. Fast ladder -------------------------------------------------------
        if time_ok(600):
            log("step", {"name": "ladder-fast", "status": "starting"})
            ladder_out = reports_dir / "ladder_fast.json"
            result = run_command(
                cargo_cli(
                    "ladder",
                    "--fixtures-dir",
                    str(args.fixtures_dir),
                    "--window",
                    "4",
                    "--max-plies",
                    "5",
                    "--move-cap",
                    "50",
                    "--json",
                ),
                log,
                timeout=seconds_remaining(stop_time) - 60,
                cwd=cwd,
                check=False,
            )
            try:
                ladder_data = json.loads(result.stdout)
            except json.JSONDecodeError:
                ladder_data = {"raw": result.stdout, "returncode": result.returncode}
            write_json(ladder_out, ladder_data)
            summary["completed_steps"].append("ladder-fast")
            summary["ladder_fast_report"] = str(ladder_out)
        else:
            summary["skipped_steps"].append("ladder-fast")

        # --- 9. Move-cap / profile sweep ------------------------------------------
        if time_ok(900):
            log("step", {"name": "sweep", "status": "starting"})
            sweep_out = reports_dir / "sweep.json"
            result = run_command(
                cargo_cli(
                    "sweep",
                    "--fixtures-dir",
                    str(args.fixtures_dir),
                    "--window",
                    str(args.window_radius),
                    "--max-plies",
                    "20",
                    "--node-budget",
                    "50000",
                    "--profiles",
                    "combined_depth2,combined_depth2_q,iterative_depth3_budgeted",
                    "--move-caps",
                    "50,100,200,400",
                    "--json",
                ),
                log,
                timeout=seconds_remaining(stop_time) - 60,
                cwd=cwd,
                check=False,
            )
            try:
                sweep_data = json.loads(result.stdout)
            except json.JSONDecodeError:
                sweep_data = {"raw": result.stdout, "returncode": result.returncode}
            write_json(sweep_out, sweep_data)
            summary["completed_steps"].append("sweep")
            summary["sweep_report"] = str(sweep_out)
        else:
            summary["skipped_steps"].append("sweep")

    except Exception as e:
        log("fatal", {"error": str(e)})
        summary["failed_steps"].append(str(e))
    finally:
        summary["finished_at"] = now_utc().isoformat()
        summary["seconds_remaining_at_finish"] = seconds_remaining(stop_time)
        write_json(summary_path, summary)
        log("finish", summary)

    return 0 if not summary["failed_steps"] else 1


if __name__ == "__main__":
    sys.exit(main())
