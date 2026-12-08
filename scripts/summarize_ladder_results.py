#!/usr/bin/env python3
"""Summarize overnight ladder/gauntlet/search JSON artifacts into CSV/Markdown."""
import json
import sys
from pathlib import Path
from collections import defaultdict


def load_json(path):
    try:
        with open(path) as f:
            return json.load(f)
    except Exception as e:
        print(f"WARN: could not load {path}: {e}", file=sys.stderr)
        return None


def summarize_ladder(rows):
    by_profile = defaultdict(lambda: {
        "count": 0, "white_adv": 0, "black_adv": 0, "draws": 0,
        "max_plies": 0, "budget_hits": 0, "move_cap_hits": 0,
        "total_time_ms": 0, "total_nodes": 0,
    })
    by_fixture = defaultdict(lambda: {
        "count": 0, "budget_hits": 0, "move_cap_hits": 0,
        "categories": defaultdict(int), "repeated": 0,
    })

    for r in rows:
        wp = r.get("white_profile", "?")
        bp = r.get("black_profile", "?")
        cat = r.get("category", "?")
        fixture = r.get("fixture_id", "?")

        # Aggregate by white profile (the primary profile in the ladder row).
        key = wp
        by_profile[key]["count"] += 1
        by_profile[key]["total_time_ms"] += r.get("total_time_ms", 0)
        by_profile[key]["total_nodes"] += r.get("total_nodes", 0)
        if r.get("budget_hit"):
            by_profile[key]["budget_hits"] += 1
            by_fixture[fixture]["budget_hits"] += 1
        if r.get("move_cap_hit"):
            by_profile[key]["move_cap_hits"] += 1
            by_fixture[fixture]["move_cap_hits"] += 1
        if cat == "WhiteBoundedAdvantage" or cat == "WhiteWin":
            by_profile[key]["white_adv"] += 1
        elif cat == "BlackBoundedAdvantage" or cat == "BlackWin":
            by_profile[key]["black_adv"] += 1
        elif cat == "BoundedDraw" or cat == "Draw":
            by_profile[key]["draws"] += 1
        elif cat == "MaxPliesReached":
            by_profile[key]["max_plies"] += 1

        by_fixture[fixture]["count"] += 1
        by_fixture[fixture]["categories"][cat] += 1
        if r.get("stop_reason") == "repetition":
            by_fixture[fixture]["repeated"] += 1

    return by_profile, by_fixture


def write_profile_csv(by_profile, out_path):
    with open(out_path, "w") as f:
        f.write("profile,count,white_adv,black_adv,draws,max_plies,budget_hits,move_cap_hits,total_time_ms,total_nodes,avg_ms_per_run\n")
        for p, s in sorted(by_profile.items()):
            avg = s["total_time_ms"] / s["count"] if s["count"] else 0
            f.write(f"{p},{s['count']},{s['white_adv']},{s['black_adv']},{s['draws']},{s['max_plies']},{s['budget_hits']},{s['move_cap_hits']},{s['total_time_ms']},{s['total_nodes']},{avg:.1f}\n")


def write_fixture_csv(by_fixture, out_path):
    with open(out_path, "w") as f:
        f.write("fixture,count,budget_hits,move_cap_hits,repeated,category_breakdown\n")
        for fx, s in sorted(by_fixture.items()):
            cats = ";".join(f"{k}={v}" for k, v in sorted(s["categories"].items()))
            f.write(f"{fx},{s['count']},{s['budget_hits']},{s['move_cap_hits']},{s['repeated']},{cats}\n")


def write_markdown(run_dir, ladders, gauntlet, searches, out_path):
    with open(out_path, "w") as f:
        f.write("# Overnight Ladder Sweep Summary\n\n")
        f.write(f"Run directory: `{run_dir}`\n\n")

        f.write("## Ladder runs\n\n")
        for name, rows in ladders.items():
            by_profile, by_fixture = summarize_ladder(rows)
            f.write(f"### {name}\n\n")
            f.write("| profile | count | white_adv | black_adv | draws | max_plies | budget_hits | move_cap_hits | avg_ms |\n")
            f.write("|---------|-------|-----------|-----------|-------|-----------|-------------|---------------|--------|\n")
            for p, s in sorted(by_profile.items()):
                avg = s["total_time_ms"] / s["count"] if s["count"] else 0
                f.write(f"| {p} | {s['count']} | {s['white_adv']} | {s['black_adv']} | {s['draws']} | {s['max_plies']} | {s['budget_hits']} | {s['move_cap_hits']} | {avg:.1f} |\n")
            f.write("\n")

        if gauntlet:
            f.write("## Gauntlet\n\n")
            f.write(f"- Records: {len(gauntlet)}\n")
            verdicts = defaultdict(int)
            for r in gauntlet:
                verdicts[r.get("verdict", "?")] += 1
            f.write("| verdict | count |\n|---------|-------|\n")
            for v, c in sorted(verdicts.items()):
                f.write(f"| {v} | {c} |\n")
            f.write("\n")

        if searches:
            f.write("## Search probes\n\n")
            f.write("| fixture | depth | nodes | q_nodes | best_move | score |\n")
            f.write("|---------|-------|-------|---------|-----------|-------|\n")
            for name, r in searches.items():
                depth = r.get("depth", r.get("max_depth", "?"))
                res = r.get("result", r)
                nodes = res.get("nodes_searched", "?")
                q_nodes = res.get("q_nodes", "?")
                score = res.get("score", "?")
                best = res.get("best_move", "?")
                if isinstance(best, dict):
                    frm = best.get("from", {})
                    to = best.get("to", {})
                    best = f"({frm.get('x','?')},{frm.get('y','?')})->({to.get('x','?')},{to.get('y','?')})"
                f.write(f"| {name} | {depth} | {nodes} | {q_nodes} | {best} | {score} |\n")
            f.write("\n")


def main():
    run_dir = Path(sys.argv[1] if len(sys.argv) > 1 else "runs/overnight-2026-06-17-ladder-sweep")
    if not run_dir.exists():
        print(f"Run directory not found: {run_dir}", file=sys.stderr)
        sys.exit(1)

    ladders = {}
    gauntlet = None
    searches = {}

    for path in sorted(run_dir.glob("*.json")):
        name = path.stem
        data = load_json(path)
        if data is None:
            continue
        if name.startswith("ladder-"):
            ladders[name] = data if isinstance(data, list) else []
        elif name.startswith("gauntlet-"):
            gauntlet = data if isinstance(data, list) else []
        elif name.startswith("search-"):
            searches[name] = data if isinstance(data, dict) else {}
        elif name.startswith("match-"):
            # Match files are individual; aggregate them as a pseudo-ladder
            key = "match-profiles"
            ladders.setdefault(key, []).append(data) if isinstance(data, dict) else None

    # Summarize each ladder
    for name, rows in ladders.items():
        by_profile, by_fixture = summarize_ladder(rows)
        write_profile_csv(by_profile, run_dir / f"{name}.profile-summary.csv")
        write_fixture_csv(by_fixture, run_dir / f"{name}.fixture-summary.csv")

    write_markdown(run_dir, ladders, gauntlet, searches, run_dir / "SUMMARY.md")
    print(f"Summaries written to {run_dir}")


if __name__ == "__main__":
    main()
