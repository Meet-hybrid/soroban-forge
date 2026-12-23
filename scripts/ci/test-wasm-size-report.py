#!/usr/bin/env python3
"""Regression tests for the WASM size budget report script.

Usage:
    python3 scripts/ci/test-wasm-size-report.py
"""

from __future__ import annotations

import contextlib
import importlib.util
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True

REPO_ROOT = Path(__file__).resolve().parents[2]
SCRIPT_PATH = REPO_ROOT / "scripts" / "wasm-size-report.py"

spec = importlib.util.spec_from_file_location("wasm_size_report", SCRIPT_PATH)
assert spec is not None and spec.loader is not None
reporter = importlib.util.module_from_spec(spec)
sys.modules["wasm_size_report"] = reporter
spec.loader.exec_module(reporter)

CONTRACTS = reporter.CONTRACTS


class WasmSizeReportTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)
        self.wasm_dir = self.tmp / "wasm"
        self.wasm_dir.mkdir()
        self.budgets_path = self.tmp / "budgets.json"
        self.json_path = self.tmp / "report.json"
        self.markdown_path = self.tmp / "report.md"

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def _write_budgets(
        self,
        *,
        baseline: int = 1000,
        budget: int = 1200,
        max_regression: float = 5,
        drop: str | None = None,
    ) -> None:
        contracts = {
            package: {
                "artifact": artifact,
                "baseline_bytes": baseline,
                "budget_bytes": budget,
            }
            for package, artifact in CONTRACTS.items()
            if package != drop
        }
        self.budgets_path.write_text(
            json.dumps(
                {
                    "schema": reporter.BUDGET_SCHEMA,
                    "max_regression_percent": max_regression,
                    "contracts": contracts,
                }
            ),
            encoding="utf-8",
        )

    def _write_artifacts(self, sizes: dict[str, int]) -> None:
        for package, size in sizes.items():
            (self.wasm_dir / CONTRACTS[package]).write_bytes(b"\0" * size)

    def _run(self, *extra: str) -> tuple[int, str]:
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(io.StringIO()):
            code = reporter.main(
                [
                    "--budgets",
                    str(self.budgets_path),
                    "--wasm-dir",
                    str(self.wasm_dir),
                    "--json-output",
                    str(self.json_path),
                    "--markdown-output",
                    str(self.markdown_path),
                    *extra,
                ]
            )
        return code, output.getvalue()

    def test_all_contracts_within_budget_pass_and_report_deltas(self) -> None:
        self._write_budgets()
        sizes = {package: 1000 for package in CONTRACTS}
        sizes["soroban-forge-escrow"] = 1020
        self._write_artifacts(sizes)

        code, stdout = self._run()

        self.assertEqual(code, 0)
        report = json.loads(self.json_path.read_text(encoding="utf-8"))
        self.assertTrue(report["passed"])
        self.assertEqual(len(report["contracts"]), 6)
        escrow = report["contracts"]["soroban-forge-escrow"]
        self.assertEqual(escrow["size_bytes"], 1020)
        self.assertEqual(escrow["delta_bytes"], 20)
        self.assertEqual(escrow["delta_percent"], 2.0)
        self.assertEqual(escrow["status"], "pass")
        markdown = self.markdown_path.read_text(encoding="utf-8")
        self.assertEqual(markdown, stdout)
        self.assertIn(reporter.COMMENT_MARKER, markdown)
        self.assertIn(
            "| `soroban-forge-escrow` | 1,020 | 1,000 | 1,200 | +20 (+2.00%) | pass |",
            markdown,
        )
        self.assertIn("**Result: PASS**", markdown)

    def test_budget_exceedance_fails(self) -> None:
        self._write_budgets()
        sizes = {package: 1000 for package in CONTRACTS}
        sizes["soroban-forge-vesting"] = 1201
        self._write_artifacts(sizes)

        code, _ = self._run()

        self.assertEqual(code, 1)
        report = json.loads(self.json_path.read_text(encoding="utf-8"))
        self.assertFalse(report["passed"])
        vesting = report["contracts"]["soroban-forge-vesting"]
        self.assertEqual(vesting["status"], "over_budget")
        self.assertEqual(vesting["result"], "fail (over budget)")
        self.assertIn("**Result: FAIL**", self.markdown_path.read_text(encoding="utf-8"))

    def test_regression_past_threshold_fails_even_within_budget(self) -> None:
        self._write_budgets(baseline=1000, budget=1500, max_regression=5)
        sizes = {package: 1000 for package in CONTRACTS}
        sizes["soroban-forge-dao-governance"] = 1051
        self._write_artifacts(sizes)

        code, _ = self._run()

        self.assertEqual(code, 1)
        report = json.loads(self.json_path.read_text(encoding="utf-8"))
        dao = report["contracts"]["soroban-forge-dao-governance"]
        self.assertEqual(dao["status"], "regression")
        self.assertEqual(dao["result"], "fail (regression)")

    def test_missing_artifact_fails(self) -> None:
        self._write_budgets()
        sizes = {package: 1000 for package in CONTRACTS}
        del sizes["soroban-forge-multi-sig-wallet"]
        self._write_artifacts(sizes)

        code, _ = self._run()

        self.assertEqual(code, 1)
        report = json.loads(self.json_path.read_text(encoding="utf-8"))
        wallet = report["contracts"]["soroban-forge-multi-sig-wallet"]
        self.assertEqual(wallet["status"], "missing")
        self.assertIsNone(wallet["size_bytes"])
        self.assertIn("| `soroban-forge-multi-sig-wallet` | missing |", self.markdown_path.read_text(encoding="utf-8"))

    def test_unbudgeted_artifact_fails(self) -> None:
        self._write_budgets()
        self._write_artifacts({package: 1000 for package in CONTRACTS})
        (self.wasm_dir / "soroban_forge_new_contract.wasm").write_bytes(b"\0" * 10)

        code, _ = self._run()

        self.assertEqual(code, 1)
        report = json.loads(self.json_path.read_text(encoding="utf-8"))
        self.assertEqual(report["unbudgeted_artifacts"], ["soroban_forge_new_contract.wasm"])
        self.assertIn("unbudgeted artifact", self.markdown_path.read_text(encoding="utf-8"))

    def test_dry_run_reports_failure_but_exits_zero(self) -> None:
        self._write_budgets()
        sizes = {package: 1000 for package in CONTRACTS}
        sizes["soroban-forge-escrow"] = 5000
        self._write_artifacts(sizes)

        code, _ = self._run("--dry-run")

        self.assertEqual(code, 0)
        report = json.loads(self.json_path.read_text(encoding="utf-8"))
        self.assertFalse(report["passed"])

    def test_budget_file_missing_contract_is_rejected(self) -> None:
        self._write_budgets(drop="soroban-forge-escrow")

        with self.assertRaises(SystemExit) as raised:
            reporter.load_budgets(self.budgets_path)
        self.assertIn("missing: ['soroban-forge-escrow']", str(raised.exception))

    def test_budget_file_rejects_swapped_artifact_and_inverted_budget(self) -> None:
        self._write_budgets()
        payload = json.loads(self.budgets_path.read_text(encoding="utf-8"))
        payload["contracts"]["soroban-forge-escrow"]["artifact"] = "other.wasm"
        self.budgets_path.write_text(json.dumps(payload), encoding="utf-8")
        with self.assertRaises(SystemExit):
            reporter.load_budgets(self.budgets_path)

        self._write_budgets(baseline=2000, budget=1000)
        with self.assertRaises(SystemExit):
            reporter.load_budgets(self.budgets_path)

    def test_repository_budget_file_covers_every_contract_crate(self) -> None:
        budgets = reporter.load_budgets(reporter.DEFAULT_BUDGETS)
        self.assertEqual(set(budgets["contracts"]), set(CONTRACTS))
        for package, entry in budgets["contracts"].items():
            self.assertEqual(entry["artifact"], CONTRACTS[package])
            self.assertGreater(entry["baseline_bytes"], 0)
            self.assertGreaterEqual(entry["budget_bytes"], entry["baseline_bytes"])
            self.assertLessEqual(entry["budget_bytes"], 150_000)


if __name__ == "__main__":
    unittest.main(verbosity=2)
