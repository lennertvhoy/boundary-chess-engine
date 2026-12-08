#!/usr/bin/env python3
"""Train a simple linear evaluator for BoundaryChessEngine ICE-024A.

This script uses only NumPy for CPU-based linear regression. It reads
JSONL datasets produced by the engine, trains a linear model to predict
search_score from the 40 stable features, and exports a JSON model that
the Rust `LearnedEvaluator` can load.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import random
import sys
from pathlib import Path
from typing import Any

import numpy as np

FEATURE_COUNT = 40
FEATURE_NAMES = [
    "side_white",
    "side_black",
    "material_balance_pawn",
    "material_balance_knight",
    "material_balance_bishop",
    "material_balance_rook",
    "material_balance_queen",
    "side_pawn_count",
    "side_knight_count",
    "side_bishop_count",
    "side_rook_count",
    "side_queen_count",
    "side_king_count",
    "opponent_pawn_count",
    "opponent_knight_count",
    "opponent_bishop_count",
    "opponent_rook_count",
    "opponent_queen_count",
    "opponent_king_count",
    "total_material_balance",
    "mobility_side",
    "mobility_opponent",
    "king_safety_safe_adjacent_side",
    "king_safety_safe_adjacent_opponent",
    "king_safety_king_attackers_side",
    "king_safety_king_attackers_opponent",
    "attacked_pieces_side",
    "attacked_pieces_opponent",
    "undefended_attacked_pieces_side",
    "undefended_attacked_pieces_opponent",
    "static_exchange_opponent_gains",
    "static_exchange_side_gains",
    "topology_king_reachable_safe_count",
    "topology_king_escape_port_count",
    "topology_king_reachable_boundary_count",
    "topology_total_safe_square_count",
    "king_distance",
    "window_radius",
    "window_area",
    "finite_standard_flag",
]


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Train a linear evaluator from synthetic search-score datasets."
    )
    parser.add_argument("--train", type=str, help="Path to train.jsonl")
    parser.add_argument("--val", type=str, help="Path to val.jsonl")
    parser.add_argument("--out", type=str, help="Output model JSON path")
    parser.add_argument(
        "--model-type", type=str, choices=["linear"], default="linear"
    )
    parser.add_argument("--epochs", type=int, default=1000)
    parser.add_argument("--lr", type=float, default=0.01)
    parser.add_argument("--l2", type=float, default=0.0)
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument(
        "--smoke",
        action="store_true",
        help="Generate synthetic data and train a smoke-test model.",
    )
    return parser.parse_args()


def load_rows(path: str) -> tuple[list[dict[str, Any]], int]:
    """Return valid rows and the total number of lines read."""
    rows: list[dict[str, Any]] = []
    if not os.path.exists(path):
        return rows, 0
    with open(path, "r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            try:
                obj = json.loads(line)
            except json.JSONDecodeError:
                continue
            rows.append(obj)
    total = len(rows)
    valid_rows = []
    for row in rows:
        features = row.get("features")
        if not isinstance(features, dict):
            continue
        values = features.get("values")
        if not isinstance(values, list) or len(values) != FEATURE_COUNT:
            continue
        score = row.get("search_score")
        if score is None:
            continue
        try:
            _ = float(score)
        except (TypeError, ValueError):
            continue
        valid_rows.append(row)
    return valid_rows, total


def rows_to_arrays(rows: list[dict[str, Any]]) -> tuple[np.ndarray, np.ndarray]:
    X = np.zeros((len(rows), FEATURE_COUNT), dtype=np.float64)
    y = np.zeros(len(rows), dtype=np.float64)
    for i, row in enumerate(rows):
        X[i, :] = row["features"]["values"]
        y[i] = float(row["search_score"])
    return X, y


def train_linear(
    X: np.ndarray,
    y: np.ndarray,
    l2: float,
    epochs: int,
    lr: float,
    seed: int,
) -> tuple[np.ndarray, float]:
    """Return (weights, bias) using closed-form ridge regression.

    The --epochs and --lr arguments are accepted for CLI compatibility with
    future SGD variants but are not used by the closed-form linear solver.
    """
    _ = seed  # Deterministic; seed kept for provenance.
    n_samples, n_features = X.shape
    # Append a column of ones to learn the bias jointly.
    X_aug = np.concatenate([X, np.ones((n_samples, 1), dtype=np.float64)], axis=1)
    I = np.eye(n_features + 1, dtype=np.float64)
    # Do not regularize the bias column.
    if l2 > 0:
        reg = np.eye(n_features + 1, dtype=np.float64)
        reg[-1, -1] = 0.0
        coeffs = np.linalg.solve(X_aug.T @ X_aug + l2 * reg, X_aug.T @ y)
    else:
        coeffs = np.linalg.lstsq(X_aug, y, rcond=None)[0]
    weights = coeffs[:-1]
    bias = float(coeffs[-1])
    return weights, bias


def compute_metrics(y_true: np.ndarray, y_pred: np.ndarray) -> dict[str, float]:
    mse = float(np.mean((y_true - y_pred) ** 2))
    mae = float(np.mean(np.abs(y_true - y_pred)))
    return {"mse": mse, "mae": mae}


def export_model(
    out_path: str,
    weights: np.ndarray,
    bias: float,
    metrics: dict[str, dict[str, float]],
    training_args: dict[str, Any],
) -> None:
    model = {
        "schema_version": 1,
        "model_type": "linear",
        "feature_names": FEATURE_NAMES,
        "weights": [float(w) for w in weights],
        "bias": bias,
        "metrics": {
            "train_mse": metrics["train"]["mse"],
            "val_mse": metrics["val"]["mse"],
            "train_mae": metrics["train"]["mae"],
            "val_mae": metrics["val"]["mae"],
        },
        "provenance": "Trained on synthetic BoundaryChessEngine search scores. No external/community data.",
        "training_args": training_args,
    }
    Path(out_path).parent.mkdir(parents=True, exist_ok=True)
    with open(out_path, "w", encoding="utf-8") as f:
        json.dump(model, f, indent=2)


def smoke_test(args: argparse.Namespace) -> int:
    rng = np.random.default_rng(args.seed)
    n = 200
    n_train = 160
    true_weights = rng.standard_normal(FEATURE_COUNT)
    true_bias = 3.0
    X = rng.standard_normal((n, FEATURE_COUNT))
    y = X @ true_weights + true_bias + rng.normal(0.0, 0.1, size=n)

    X_train, y_train = X[:n_train], y[:n_train]
    X_val, y_val = X[n_train:], y[n_train:]

    weights, bias = train_linear(
        X_train, y_train, args.l2, args.epochs, args.lr, args.seed
    )
    train_pred = X_train @ weights + bias
    val_pred = X_val @ weights + bias
    metrics = {
        "train": compute_metrics(y_train, train_pred),
        "val": compute_metrics(y_val, val_pred),
    }

    out_path = "/tmp/ice024a_smoke_model.json"
    training_args = {
        "model_type": args.model_type,
        "epochs": args.epochs,
        "lr": args.lr,
        "l2": args.l2,
        "seed": args.seed,
        "train_rows": n_train,
        "val_rows": n - n_train,
    }
    export_model(out_path, weights, bias, metrics, training_args)

    print("Smoke test complete.")
    print(f"  Rows loaded: train={n_train}, val={n - n_train}")
    print(f"  Train MSE: {metrics['train']['mse']:.4f}  MAE: {metrics['train']['mae']:.4f}")
    print(f"  Val   MSE: {metrics['val']['mse']:.4f}  MAE: {metrics['val']['mae']:.4f}")
    print(f"  Weight norm: {float(np.linalg.norm(weights)):.4f}")
    print(f"  Output path: {out_path}")
    return 0


def main() -> int:
    args = parse_args()

    if args.smoke:
        return smoke_test(args)

    if not args.train or not args.val or not args.out:
        print("Error: --train, --val, and --out are required (unless --smoke).", file=sys.stderr)
        return 1

    for path, label in [(args.train, "train"), (args.val, "val")]:
        if not os.path.exists(path):
            print(f"Error: {label} file not found: {path}", file=sys.stderr)
            return 1

    train_rows, train_total = load_rows(args.train)
    val_rows, val_total = load_rows(args.val)

    if not train_rows:
        print("Error: no valid training rows found.", file=sys.stderr)
        return 1
    if not val_rows:
        print("Error: no valid validation rows found.", file=sys.stderr)
        return 1

    X_train, y_train = rows_to_arrays(train_rows)
    X_val, y_val = rows_to_arrays(val_rows)

    weights, bias = train_linear(
        X_train, y_train, args.l2, args.epochs, args.lr, args.seed
    )

    train_pred = X_train @ weights + bias
    val_pred = X_val @ weights + bias
    metrics = {
        "train": compute_metrics(y_train, train_pred),
        "val": compute_metrics(y_val, val_pred),
    }

    training_args = {
        "model_type": args.model_type,
        "epochs": args.epochs,
        "lr": args.lr,
        "l2": args.l2,
        "seed": args.seed,
        "train_total_lines": train_total,
        "train_valid_rows": len(train_rows),
        "val_total_lines": val_total,
        "val_valid_rows": len(val_rows),
    }
    export_model(args.out, weights, bias, metrics, training_args)

    print("Training complete.")
    print(f"  Rows loaded: train={len(train_rows)} (of {train_total}), val={len(val_rows)} (of {val_total})")
    print(f"  Train MSE: {metrics['train']['mse']:.4f}  MAE: {metrics['train']['mae']:.4f}")
    print(f"  Val   MSE: {metrics['val']['mse']:.4f}  MAE: {metrics['val']['mae']:.4f}")
    print(f"  Weight norm: {float(np.linalg.norm(weights)):.4f}")
    print(f"  Output path: {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
