#!/usr/bin/env python3
"""Compare release contract WASM sizes against the committed size budgets.

Every contract crate in the workspace must have an artifact in the budget file
and a matching `.wasm` file in the artifact directory. The report fails when a
contract is missing, exceeds its hard budget, or grows past the allowed
regression threshold relative to its recorded baseline.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_WASM_DIR = ROOT / "target" / "wasm32v1-none" / "release"
DEFAULT_BUDGETS = ROOT / "reports" / "wasm-size-budgets.json"
BUDGET_SCHEMA = "soroban-forge/wasm-size-budgets@1"
REPORT_SCHEMA = "soroban-forge/wasm-size-report@1"
COMMENT_MARKER = "<!-- wasm-size-report -->"

# Keep in sync with the workspace's cdylib contract crates.
CONTRACTS = {
    "soroban-forge-dao-governance": "soroban_forge_dao_governance.wasm",
    "soroban-forge-escrow": "soroban_forge_escrow.wasm",
    "soroban-forge-marketplace-royalties": "soroban_forge_marketplace_royalties.wasm",
    "soroban-forge-multi-sig-wallet": "soroban_forge_multi_sig_wallet.wasm",
    "soroban-forge-subscription-payments": "soroban_forge_subscription_payments.wasm",
    "soroban-forge-vesting": "soroban_forge_vesting.wasm",
}


def fail(message: str) -> None:
    raise SystemExit(message)


def load_budgets(path: Path) -> dict[str, Any]:
    try:
        budgets = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        fail(f"cannot read WASM size budget file {path}: {error}")
    if not isinstance(budgets, dict) or budgets.get("schema") != BUDGET_SCHEMA:
        fail(f"{path} has a missing or unsupported schema (expected {BUDGET_SCHEMA})")

    max_regression = budgets.get("max_regression_percent")
    if isinstance(max_regression, bool) or not isinstance(max_regression, (int, float)):
        fail(f"{path}: max_regression_percent must be a non-negative number")
    if max_regression < 0:
        fail(f"{path}: max_regression_percent must be a non-negative number")

    contracts = budgets.get("contracts")
    if not isinstance(contracts, dict):
        fail(f"{path}: contracts must be an object keyed by contract package")
    missing = sorted(set(CONTRACTS) - set(contracts))
    unexpected = sorted(set(contracts) - set(CONTRACTS))
    if missing or unexpected:
        fail(
            f"{path}: contracts must match the workspace contract crates "
            f"(missing: {missing}; unexpected: {unexpected})"
        )

    for package, artifact in CONTRACTS.items():
        entry = contracts[package]
        if not isinstance(entry, dict):
            fail(f"{path}: {package} budget entry must be an object")
        if entry.get("artifact") != artifact:
            fail(
                f"{path}: {package}.artifact must be {artifact!r}, "
                f"got {entry.get('artifact')!r}"
            )
        for field in ("baseline_bytes", "budget_bytes"):
            value = entry.get(field)
            if type(value) is not int or value < 0:
                fail(f"{path}: {package}.{field} must be a non-negative integer")
        if entry["budget_bytes"] < entry["baseline_bytes"]:
            fail(f"{path}: {package}.budget_bytes must be >= baseline_bytes")
    return budgets


def measure_artifacts(
    wasm_dir: Path, contracts: dict[str, Any]
) -> tuple[dict[str, int | None], list[str]]:
    sizes: dict[str, int | None] = {}
    for package, entry in contracts.items():
        artifact = wasm_dir / entry["artifact"]
        sizes[package] = artifact.stat().st_size if artifact.is_file() else None

    budgeted = {entry["artifact"] for entry in contracts.values()}
    if wasm_dir.is_dir():
        unbudgeted = sorted(
            path.name for path in wasm_dir.glob("*.wasm") if path.name not in budgeted
        )
    else:
        unbudgeted = []
    return sizes, unbudgeted


def _classify(
    size: int | None,
    baseline: int,
    budget: int,
    max_regression_percent: float,
) -> tuple[str, str]:
    if size is None:
        return "missing", "missing artifact"
    if size > budget:
        return "over_budget", "fail (over budget)"
    if baseline == 0:
        regressed = size > 0
    else:
        regressed = size * 100 > baseline * (100 + max_regression_percent)
    if regressed:
        return "regression", "fail (regression)"
    return "pass", "pass"


def evaluate(
    budgets: dict[str, Any],
    sizes: dict[str, int | None],
    unbudgeted: list[str] | None = None,
) -> dict[str, Any]:
    max_regression = budgets["max_regression_percent"]
    results: dict[str, Any] = {}
    failed = False
    for package in sorted(CONTRACTS):
        entry = budgets["contracts"][package]
        baseline = entry["baseline_bytes"]
        budget = entry["budget_bytes"]
        size = sizes.get(package)
        status, label = _classify(size, baseline, budget, max_regression)
        failed = failed or status != "pass"
        delta = None if size is None else size - baseline
        if delta is None or baseline == 0:
            delta_percent = None
        else:
            delta_percent = round(delta * 100 / baseline, 2)
        results[package] = {
            "artifact": entry["artifact"],
            "size_bytes": size,
            "baseline_bytes": baseline,
            "budget_bytes": budget,
            "delta_bytes": delta,
            "delta_percent": delta_percent,
            "max_regression_percent": max_regression,
            "status": status,
            "result": label,
            "passed": status == "pass",
        }
    if unbudgeted:
        failed = True
    return {
        "schema": REPORT_SCHEMA,
        "max_regression_percent": max_regression,
        "contracts": results,
        "unbudgeted_artifacts": list(unbudgeted or []),
        "passed": not failed,
    }


def _format_delta(delta: int | None, delta_percent: float | None) -> str:
    if delta is None:
        return "n/a"
    if delta == 0:
        return "0 (0.00%)"
    if delta_percent is None:
        return f"{delta:+d} (new)"
    return f"{delta:+d} ({delta_percent:+.2f}%)"


def render_markdown(report: dict[str, Any]) -> str:
    lines = [
        COMMENT_MARKER,
        "## WASM size report",
        "",
        "| Contract | Size (bytes) | Baseline (bytes) | Budget (bytes) | Delta vs baseline | Status |",
        "|---|---:|---:|---:|---:|---|",
    ]
    for package, result in report["contracts"].items():
        size = result["size_bytes"]
        size_display = "missing" if size is None else f"{size:,}"
        lines.append(
            f"| `{package}` | {size_display} | {result['baseline_bytes']:,} | "
            f"{result['budget_bytes']:,} | "
            f"{_format_delta(result['delta_bytes'], result['delta_percent'])} | "
            f"{result['result']} |"
        )
    for artifact in report["unbudgeted_artifacts"]:
        lines.append(f"| `{artifact}` | n/a | n/a | n/a | n/a | fail (unbudgeted artifact) |")
    lines.append("")
    if report["passed"]:
        lines.append(
            "**Result: PASS** — every contract is within its budget and "
            f"{report['max_regression_percent']}% regression threshold."
        )
    else:
        failed = sum(
            1 for result in report["contracts"].values() if not result["passed"]
        ) + len(report["unbudgeted_artifacts"])
        lines.append(
            f"**Result: FAIL** — {failed} contract(s) missing an artifact, "
            "over budget, regressed past the threshold, or unbudgeted. "
            "See [docs/WASM-SIZE-BUDGETS.md](docs/WASM-SIZE-BUDGETS.md) for the "
            "budget update process."
        )
    return "\n".join(lines) + "\n"


def write_outputs(report: dict[str, Any], markdown: str, args: argparse.Namespace) -> None:
    if args.json_output:
        args.json_output.parent.mkdir(parents=True, exist_ok=True)
        args.json_output.write_text(
            json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )
    if args.markdown_output:
        args.markdown_output.parent.mkdir(parents=True, exist_ok=True)
        args.markdown_output.write_text(markdown, encoding="utf-8")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with Path(summary).open("a", encoding="utf-8") as output:
            output.write(markdown + "\n")


def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--budgets",
        type=Path,
        default=DEFAULT_BUDGETS,
        help="committed WASM size budget JSON file",
    )
    parser.add_argument(
        "--wasm-dir",
        type=Path,
        default=DEFAULT_WASM_DIR,
        help="directory containing release contract .wasm artifacts",
    )
    parser.add_argument("--json-output", type=Path, help="write the machine-readable report")
    parser.add_argument("--markdown-output", type=Path, help="write the Markdown report")
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="report sizes and statuses but exit 0 even when a budget is exceeded",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    budgets = load_budgets(args.budgets)
    sizes, unbudgeted = measure_artifacts(args.wasm_dir, budgets["contracts"])
    report = evaluate(budgets, sizes, unbudgeted)
    markdown = render_markdown(report)
    print(markdown, end="")
    write_outputs(report, markdown, args)

    if report["passed"]:
        return 0
    if args.dry_run:
        print("dry-run: size check failed but exiting 0", file=sys.stderr)
        return 0
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
