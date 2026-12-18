#!/usr/bin/env python3
"""Deterministic performance budget gate for fdl_core (core_perf_bench).

Runs `cargo run --release --locked -p fdl_core --example core_perf_bench -- --json`
and enforces allocation, byte, and CI-safe p95 latency budgets from core_budget.json.
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
DEFAULT_BUDGET = Path(__file__).resolve().parent / "core_budget.json"


def run_bench() -> dict:
    cmd = [
        "cargo",
        "run",
        "--release",
        "--locked",
        "-p",
        "fdl_core",
        "--example",
        "core_perf_bench",
        "--",
        "--json",
    ]
    proc = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace", check=False)
    if proc.returncode != 0:
        sys.stderr.write(proc.stderr)
        raise RuntimeError(f"core_perf_bench exited with status {proc.returncode}")
    lines = [ln.strip() for ln in proc.stdout.splitlines() if ln.strip()]
    if not lines:
        raise RuntimeError("core_perf_bench produced empty stdout")
    return json.loads(lines[-1])


def check_budgets(data: dict, budget: dict, alloc_only: bool) -> tuple[bool, list[dict], list[str]]:
    errors: list[str] = []
    rows: list[dict] = []

    sanity = budget.get("sanity", {})
    blocks = data.get("blocks", 0)
    total_bytes = data.get("bytes", 0)
    if blocks < sanity.get("min_blocks", 0):
        errors.append(f"sanity: blocks={blocks} < min_blocks={sanity['min_blocks']}")
    if total_bytes < sanity.get("min_bytes", 0):
        errors.append(f"sanity: bytes={total_bytes} < min_bytes={sanity['min_bytes']}")
    for hit_key in ("ascii_hits", "cjk_hits"):
        if hit_key in sanity and data.get(hit_key) != sanity[hit_key]:
            errors.append(f"sanity: {hit_key}={data.get(hit_key)} != expected {sanity[hit_key]}")

    benches = data.get("benchmarks", {})
    for name, limits in budget.get("benchmarks", {}).items():
        if name not in benches:
            errors.append(f"{name}: missing from benchmark output")
            rows.append({"name": name, "ok": False, "reason": "missing"})
            continue

        m = benches[name]
        row_errs: list[str] = []

        alloc_p50 = m["alloc_p50"]
        bytes_p50 = m["bytes_p50"]
        us_p95 = m["us_p95"]

        if alloc_p50 > limits["alloc_p50_max"]:
            row_errs.append(f"alloc_p50={alloc_p50} > {limits['alloc_p50_max']}")
        if bytes_p50 > limits["bytes_p50_max"]:
            row_errs.append(f"bytes_p50={bytes_p50} > {limits['bytes_p50_max']}")
        if not alloc_only and "us_p95_max" in limits and us_p95 > limits["us_p95_max"]:
            row_errs.append(f"us_p95={us_p95:.2f} > {limits['us_p95_max']:.2f}")

        if row_errs:
            errors.append(f"{name}: " + "; ".join(row_errs))

        rows.append(
            {
                "name": name,
                "ok": not row_errs,
                "alloc_p50": alloc_p50,
                "alloc_p50_max": limits["alloc_p50_max"],
                "bytes_p50": bytes_p50,
                "bytes_p50_max": limits["bytes_p50_max"],
                "us_p50": m["us_p50"],
                "us_p95": us_p95,
                "us_p95_max": limits.get("us_p95_max"),
                "errors": row_errs,
            }
        )

    return not errors, rows, errors


def main() -> int:
    ap = argparse.ArgumentParser(description="Check fdl_core core_perf_bench against deterministic budgets")
    ap.add_argument("--budget", type=Path, default=DEFAULT_BUDGET, help="path to budget JSON")
    ap.add_argument("--input", type=Path, help="read pre-captured benchmark JSON instead of running cargo")
    ap.add_argument("--alloc-only", action="store_true", help="skip us_p95 latency ceilings; enforce alloc/bytes only")
    ap.add_argument("--json", action="store_true", help="emit machine-readable JSON result")
    args = ap.parse_args()

    budget = json.loads(args.budget.read_text(encoding="utf-8"))
    t0 = time.monotonic()
    data = json.loads(args.input.read_text(encoding="utf-8")) if args.input else run_bench()
    elapsed_s = round(time.monotonic() - t0, 2)

    ok, rows, errors = check_budgets(data, budget, alloc_only=args.alloc_only)

    if args.json:
        print(
            json.dumps(
                {
                    "ok": ok,
                    "elapsed_s": elapsed_s,
                    "blocks": data.get("blocks"),
                    "bytes": data.get("bytes"),
                    "rows": rows,
                    "errors": errors,
                },
                indent=2,
            )
        )
    else:
        print(
            f"core_perf_bench budget check ({data.get('blocks')} blocks, "
            f"{data.get('bytes', 0) / (1024 * 1024):.2f} MB, {elapsed_s:.2f}s):"
        )
        print(f"  {'benchmark':<18} {'alloc_p50':>12} {'bytes_p50':>14} {'us_p95':>18}  status")
        for r in rows:
            if "alloc_p50" not in r:
                print(f"  {r['name']:<18} {'MISSING':>46}  FAIL")
                continue
            alloc_s = f"{r['alloc_p50']}/{r['alloc_p50_max']}"
            bytes_s = f"{r['bytes_p50']}/{r['bytes_p50_max']} B"
            lat_s = (
                f"{r['us_p95']:.2f}/{r['us_p95_max']:.1f} us"
                if r["us_p95_max"] is not None
                else f"{r['us_p95']:.2f} us"
            )
            st = "PASS" if r["ok"] else "FAIL"
            print(f"  {r['name']:<18} {alloc_s:>12} {bytes_s:>14} {lat_s:>18}  {st}")
        if errors:
            print("\nBudget violations:")
            for e in errors:
                print(f"  - {e}")
        else:
            print("ALL CORE PERF BUDGETS PASSED")

    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
