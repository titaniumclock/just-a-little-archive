#!/usr/bin/env python3
"""CLI runner for the 4-tier Blockheads Classic (v1.6.x) opaque-box E2E suite."""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import signal
import sys
import time
import unittest

SUITE_DIR = Path(__file__).resolve().parent
REPO_ROOT = SUITE_DIR.parents[1]
if str(REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(REPO_ROOT))

from tests.blockheads_e2e.harness import ArchiveServerProcess, E2EConfig

TIER_MODULES: dict[str, tuple[str, ...]] = {
    "1": ("tests.blockheads_e2e.test_tier1_features",),
    "2": ("tests.blockheads_e2e.test_tier2_boundaries",),
    "3": ("tests.blockheads_e2e.test_tier3_interactions",),
    "4": ("tests.blockheads_e2e.test_tier4_scenarios",),
    "5": ("tests.blockheads_e2e.test_tier5_hardening",),
    "all": (
        "tests.blockheads_e2e.test_tier1_features",
        "tests.blockheads_e2e.test_tier2_boundaries",
        "tests.blockheads_e2e.test_tier3_interactions",
        "tests.blockheads_e2e.test_tier4_scenarios",
        "tests.blockheads_e2e.test_tier5_hardening",
    ),
}


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Run the opaque-box Blockheads Classic v1.6.x E2E suite (Tiers 1-5)."
    )
    parser.add_argument(
        "--tier",
        choices=("1", "2", "3", "4", "5", "all"),
        default="all",
        help="Tier to execute (default: all).",
    )
    parser.add_argument(
        "--screenshots-dir",
        type=Path,
        default=None,
        help="Directory for Tier 4 screenshots and design_rules_5_1_report.json.",
    )
    parser.add_argument(
        "--server-bin",
        type=Path,
        default=None,
        help="Explicit path to the archive-server binary.",
    )
    parser.add_argument(
        "--base-url",
        type=str,
        default=None,
        help="Reuse an already running archive-server URL instead of spawning one.",
    )
    parser.add_argument(
        "-v",
        "--verbose",
        action="store_true",
        help="Enable verbose unittest output and print server log tail.",
    )
    return parser.parse_args(argv)


def _load_tier_suite(tier: str) -> unittest.TestSuite:
    loader = unittest.TestLoader()
    suite = unittest.TestSuite()
    for module_name in TIER_MODULES[tier]:
        suite.addTests(loader.loadTestsFromName(module_name))
    return suite


class _SigtermInterrupt(KeyboardInterrupt):
    """Signal-driven interrupt that unwinds unittest instead of being caught as SystemExit."""

    def __init__(self, signum: int) -> None:
        super().__init__(f"received signal {signum}")
        self.signum = signum


def _handle_sigterm(signum: int, _frame: object) -> None:
    raise _SigtermInterrupt(signum)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)

    if args.screenshots_dir is not None:
        args.screenshots_dir.mkdir(parents=True, exist_ok=True)
        os.environ["E2E_SCREENSHOTS_DIR"] = str(args.screenshots_dir.resolve())

    if args.server_bin is not None:
        os.environ["E2E_SERVER_BIN"] = str(args.server_bin.resolve())

    managed_server: ArchiveServerProcess | None = None
    started_at = time.monotonic()
    prev_sigterm = signal.signal(signal.SIGTERM, _handle_sigterm)

    try:
        if args.base_url:
            os.environ["E2E_BASE_URL"] = args.base_url.rstrip("/")
        else:
            config = E2EConfig.from_env()
            if config.base_url:
                os.environ["E2E_BASE_URL"] = config.base_url
            else:
                managed_server = ArchiveServerProcess(config)
                base_url = managed_server.start()
                os.environ["E2E_BASE_URL"] = base_url

        suite = _load_tier_suite(args.tier)
        runner = unittest.TextTestRunner(
            verbosity=2 if args.verbose else 1,
            stream=sys.stdout,
        )
        result = runner.run(suite)
        elapsed = time.monotonic() - started_at

        total = result.testsRun
        assertion_failures = len(result.failures)
        errors = len(result.errors)
        skipped = len(result.skipped)
        passed = max(0, total - assertion_failures - errors - skipped)

        print(
            "\n=== Blockheads E2E Summary ===\n"
            f"tier={args.tier} total={total} passed={passed} skipped={skipped} "
            f"assertion_failures={assertion_failures} errors={errors} "
            f"elapsed={elapsed:.2f}s"
        )

        if managed_server is not None and (errors > 0 or args.verbose):
            tail = managed_server.read_log_tail()
            if tail:
                print("\n--- archive-server log tail ---")
                print(tail.rstrip())

        return 0 if (result.wasSuccessful() and total > 0) else 1
    except _SigtermInterrupt as exc:
        return 128 + exc.signum
    finally:
        try:
            if managed_server is not None:
                managed_server.stop()
        finally:
            signal.signal(signal.SIGTERM, prev_sigterm)


if __name__ == "__main__":
    raise SystemExit(main())
