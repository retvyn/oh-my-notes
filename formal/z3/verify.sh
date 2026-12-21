#!/usr/bin/env bash
set -euo pipefail

DIR="$(cd "$(dirname "$0")" && pwd)"
Z3_BIN="${Z3_BIN:-$(command -v z3 || true)}"
if [ -z "$Z3_BIN" ] && [ -x /opt/homebrew/bin/z3 ]; then
  Z3_BIN=/opt/homebrew/bin/z3
fi
if [ -z "$Z3_BIN" ]; then
  echo "error: z3 not found on PATH (install with: brew install z3)" >&2
  exit 127
fi

echo "Using $("$Z3_BIN" --version)"

python3 - "$Z3_BIN" "$DIR" <<'PY'
import pathlib, subprocess, sys, time

z3_bin = sys.argv[1]
z3_dir = pathlib.Path(sys.argv[2])
files = sorted(z3_dir.glob("*.smt2"))
required = {"core_invariants.smt2", "find_splice.smt2", "system_invariants.smt2"}
found = {p.name for p in files}
missing = sorted(required - found)
if missing:
    print(f"error: missing required .smt2 files: {', '.join(missing)}", file=sys.stderr)
    sys.exit(1)

total = 0
failed = 0

for path in files:
    t0 = time.monotonic()
    proc = subprocess.run(
        [z3_bin, "-smt2", str(path)],
        capture_output=True,
        text=True,
    )
    dt_ms = (time.monotonic() - t0) * 1000.0
    if proc.returncode != 0:
        print(f"FAIL {path.name}: z3 exited {proc.returncode}", file=sys.stderr)
        if proc.stdout:
            print(proc.stdout, file=sys.stderr)
        if proc.stderr:
            print(proc.stderr, file=sys.stderr)
        sys.exit(1)

    lines = [ln.strip() for ln in proc.stdout.splitlines() if ln.strip()]
    file_checks = 0
    i = 0
    print(f"\n=== {path.name} ({dt_ms:.1f} ms) ===")
    while i < len(lines):
        line = lines[i]
        if not line.startswith("CHECK "):
            print(f"FAIL {path.name}: unexpected output line: {line}", file=sys.stderr)
            failed += 1
            i += 1
            continue
        parts = line.split()
        if len(parts) != 4 or parts[2] != "EXPECT" or parts[3] not in ("sat", "unsat"):
            print(f"FAIL {path.name}: malformed marker: {line}", file=sys.stderr)
            failed += 1
            i += 1
            continue
        name, expect = parts[1], parts[3]
        if i + 1 >= len(lines):
            print(f"FAIL {path.name}: missing verdict for {name}", file=sys.stderr)
            failed += 1
            break
        actual = lines[i + 1]
        i += 2
        total += 1
        file_checks += 1
        if actual == expect:
            print(f"  PASS  {name:<64} ({actual})")
        else:
            print(f"  FAIL  {name:<64} expected={expect} actual={actual}", file=sys.stderr)
            failed += 1

    if file_checks == 0:
        print(f"FAIL {path.name}: 0 checks executed", file=sys.stderr)
        failed += 1

print(f"\nSummary: {total - failed}/{total} Z3 checks passed.")
sys.exit(0 if failed == 0 else 1)
PY
