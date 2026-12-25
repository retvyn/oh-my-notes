#!/usr/bin/env python3
"""Checks in three tiers for macOS arm64 and Windows x64; run inside the platform build environment.

  check.py --dev [FILTER]  while working: with FILTER, run matching tests directly without full-workspace
                           clippy (even on a clean tree); without FILTER, run lint.py + clippy on changed
                           crates only. Optional -p/--pkg restricts target crates.
  check.py [--base REV]    before pushing to main (scripts/hooks/pre-push runs this): always runs fast
                           static hygiene (scripts/lint.py), then crate-scoped clippy & tests in `quick`
                           profile for changed crates, guide round trips, vendor-sync, formal/z3, cloud,
                           and android-web. Pass --strict to fail if optional tools (z3, npm) are missing.
  check.py --full          before a release and on CI: full release tests, both release clippy passes,
                           guide round trips, vendor-sync, formal/z3, cloud, android-web,
                           FDL_FUZZ_SEEDS=2000 random_edits, and core perf budget gate
                           (tools/perf/check_core_budget.py).

Set OH_MY_NOTES_NEXTEST=1 to use `cargo nextest run` when cargo-nextest is installed.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time

os.chdir(Path(__file__).resolve().parent.parent)
ap = argparse.ArgumentParser()
ap.add_argument("--full", action="store_true")
ap.add_argument("--dev", nargs="?", const="", metavar="FILTER")
ap.add_argument("--base")
ap.add_argument("--strict", action="store_true")
ap.add_argument("-p", "--pkg", action="append", default=[], metavar="CRATE")
args = ap.parse_args()

failed, times = [], []
def run(cmd, env=None, cwd=None):
    start = time.monotonic()
    ok = subprocess.run(cmd, env=env, cwd=cwd).returncode == 0
    times.append((time.monotonic() - start, " ".join(cmd)))
    if not ok: failed.append(" ".join(cmd))
    return ok
def cargo(*a, env=None): return run(["cargo", *a], env=env)

def use_nextest():
    val = os.environ.get("OH_MY_NOTES_NEXTEST") or os.environ.get("OH_MY_NOTE_NEXTEST")
    return val == "1" and shutil.which("cargo-nextest") is not None

def cargo_test(profile_name, pkgs, extra=(), env=None, allow_nextest=True):
    if allow_nextest and use_nextest():
        prof = ["--release"] if profile_name == "release" else ["--cargo-profile", profile_name]
        return cargo("nextest", "run", *prof, "--locked", "--no-fail-fast", *pkgs, *extra, env=env)
    prof = ["--release"] if profile_name == "release" else ["--profile", profile_name]
    return cargo("test", *prof, "--locked", "--no-fail-fast", *pkgs, *extra, env=env)

def lint_hygiene():
    script = Path("scripts/lint.py")
    if script.is_file():
        run([sys.executable, str(script)])

def vendor_sync_check():
    if sys.platform != "win32" and Path("tools/vendor-sync/Cargo.toml").is_file():
        cargo("run", "--locked", "--manifest-path", "tools/vendor-sync/Cargo.toml", "--target-dir", "target/tools", "--", "check")

def vendor_sync_tests():
    if Path("tools/vendor-sync/Cargo.toml").is_file():
        cargo("test", "--locked", "--manifest-path", "tools/vendor-sync/Cargo.toml", "--target-dir", "target/tools", "--no-fail-fast")

def find_z3():
    env_z3 = os.environ.get("Z3_BIN")
    if env_z3 and os.access(env_z3, os.X_OK):
        return env_z3
    found = shutil.which("z3")
    if found:
        return found
    homebrew_z3 = Path("/opt/homebrew/bin/z3")
    if homebrew_z3.is_file() and os.access(homebrew_z3, os.X_OK):
        return str(homebrew_z3)
    return None

def formal_z3():
    script = Path("formal/z3/verify.sh")
    if not script.is_file():
        return
    z3_bin = find_z3()
    if not z3_bin:
        msg = "formal/z3/verify.sh skipped: z3 not found on PATH or /opt/homebrew/bin/z3"
        if args.strict:
            failed.append(msg)
        else:
            print(f"WARNING: {msg} (pass --strict to fail)", file=sys.stderr)
        return
    shell = shutil.which("bash") or shutil.which("sh")
    if not shell:
        msg = "formal/z3/verify.sh skipped: bash/sh not found"
        if args.strict:
            failed.append(msg)
        else:
            print(f"WARNING: {msg} (pass --strict to fail)", file=sys.stderr)
        return
    run([shell, str(script)], env={**os.environ, "Z3_BIN": z3_bin})

def run_cloud():
    if not Path("cloud/package.json").is_file():
        return
    npm = shutil.which("npm")
    if not npm:
        msg = "cloud tests skipped: npm not found"
        if args.strict:
            failed.append(msg)
        else:
            print(f"WARNING: {msg} (pass --strict to fail)", file=sys.stderr)
        return
    if Path("cloud/node_modules").is_dir() or run([npm, "ci", "--silent", "--no-audit", "--no-fund"], cwd="cloud"):
        run([npm, "test", "--silent"], cwd="cloud")

def run_android_web():
    pkg_path = Path("android-web/package.json")
    if not pkg_path.is_file():
        return
    npm = shutil.which("npm")
    if not npm:
        msg = "android-web build skipped: npm not found"
        if args.strict:
            failed.append(msg)
        else:
            print(f"WARNING: {msg} (pass --strict to fail)", file=sys.stderr)
        return
    if Path("android-web/node_modules").is_dir() or run([npm, "ci", "--silent", "--no-audit", "--no-fund"], cwd="android-web"):
        try:
            scripts = json.loads(pkg_path.read_text(encoding="utf-8")).get("scripts", {})
        except (OSError, json.JSONDecodeError):
            scripts = {}
        if "typecheck" in scripts and "tsc" not in str(scripts.get("build", "")):
            run([npm, "run", "typecheck", "--silent"], cwd="android-web")
        run([npm, "run", "build", "--silent"], cwd="android-web")

def core_perf_budget():
    script = Path("tools/perf/check_core_budget.py")
    if script.is_file():
        run([sys.executable, str(script)])

def guide_assets():
    source, bundled = Path("shared-mock/guides/assets"), Path("shared-mock/library/.assets/guides")
    if source.is_dir():
        for image in source.rglob("*"):
            if image.is_file():
                target = bundled / image.relative_to(source)
                if not target.is_file() or target.read_bytes() != image.read_bytes():
                    failed.append(f"Bundled guide asset is stale: {target}")

    builder = Path("shared-mock/guides/build.py")
    if not builder.is_file():
        return
    start = time.monotonic()
    with tempfile.TemporaryDirectory(prefix="omn-guides-check-") as td:
        td_path = Path(td)
        targets = [
            ("en", [sys.executable, str(builder), str(td_path / "en")], td_path / "en", Path("shared-mock/library")),
            ("zh", [sys.executable, str(builder), "--lang", "zh", str(td_path / "zh")], td_path / "zh", Path("shared-mock/library-zh")),
        ]
        for label, cmd, built_dir, repo_dir in targets:
            if not repo_dir.is_dir():
                continue
            proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", check=False)
            if proc.returncode != 0:
                failed.append(f"Bundled guides ({label}) build.py failed: {(proc.stderr or proc.stdout).strip()}")
                continue
            built_files = {
                p.relative_to(built_dir).as_posix(): p
                for p in built_dir.rglob("*")
                if p.is_file() and p.name != ".DS_Store"
            }
            repo_files = {
                p.relative_to(repo_dir).as_posix(): p
                for p in repo_dir.rglob("*")
                if p.is_file() and p.name != ".DS_Store"
            }
            only_built = sorted(set(built_files) - set(repo_files))
            only_repo = sorted(set(repo_files) - set(built_files))
            def file_matches(a: Path, b: Path) -> bool:
                if a.suffix == ".sqlite":
                    ca = sqlite3.connect(f"{a.resolve().as_uri()}?mode=ro", uri=True)
                    cb = sqlite3.connect(f"{b.resolve().as_uri()}?mode=ro", uri=True)
                    try:
                        return list(ca.iterdump()) == list(cb.iterdump())
                    finally:
                        ca.close()
                        cb.close()
                return a.read_bytes() == b.read_bytes()
            diffs = sorted(
                k for k in set(built_files) & set(repo_files)
                if not file_matches(built_files[k], repo_files[k])
            )
            if only_built or only_repo or diffs:
                parts = []
                if only_built: parts.append(f"missing={only_built[:3]}")
                if only_repo: parts.append(f"extra={only_repo[:3]}")
                if diffs: parts.append(f"diff={diffs[:3]}")
                failed.append(
                    f"Bundled guides ({label}) in {repo_dir} are stale ({', '.join(parts)}); rebuild with shared-mock/guides/build.py"
                )
    times.append((time.monotonic() - start, "shared-mock/guides/build.py deterministic check"))

def round_trips(profile_name):
    prof = ["--release"] if profile_name == "release" else ["--profile", profile_name]
    for library in ["shared-mock/library", "shared-mock/library-zh"]:
        if not Path(library).is_dir(): continue
        cargo("test", *prof, "--locked", "--no-fail-fast", "-p", "fdl_core", "--lib", "library_round_trips", "--", "--ignored",
              env={**os.environ, "FDL_ROUNDTRIP_DIR": str(Path(library).resolve())})

def report():
    for t, cmd in sorted(times, reverse=True)[:6]: print(f"  {t:6.1f}s  {cmd}", file=sys.stderr)
    if failed:
        print("\nFailed:\n" + "\n".join(f"  {f}" for f in failed), file=sys.stderr)
        sys.exit(1)
    print("All checks passed")
    sys.exit(0)

if args.full:
    lint_hygiene()
    vendor_sync_check()
    vendor_sync_tests()
    formal_z3()
    cargo_test("release", ["--workspace"])
    round_trips("release")
    guide_assets()
    cargo("clippy", "--release", "--workspace", "--locked", "--all-targets", "--", "-D", "warnings")
    cargo("clippy", "--release", "--workspace", "--locked", "--all-targets", "--features", "devtools", "--", "-D", "warnings")
    cargo("test", "--release", "--locked", "-p", "fdl_core", "--lib", "random_edits",
          env={**os.environ, "FDL_FUZZ_SEEDS": os.environ.get("FDL_FUZZ_SEEDS", "2000")})
    core_perf_budget()
    run_cloud()
    run_android_web()
    report()

def git(*a): return subprocess.run(["git", *a], capture_output=True, text=True, encoding="utf-8", errors="replace").stdout.strip()

ALL = ["fdl_core", "oh_my_notes", "oh_my_notes_cli", "oh_my_notes_cli_shim", "oh_my_notes_android"]

def pkg_args(crates_set):
    if set(ALL).issubset(crates_set): return ["--workspace"]
    return [arg for c in sorted(crates_set) for arg in ("-p", c)]

def clippy_features(pkgs, crates_set):
    if pkgs == ["--workspace"] or "oh_my_notes" in crates_set:
        return ["--features", "oh_my_notes/devtools"]
    return []

def detect_changes():
    base = args.base or git("merge-base", "HEAD", "origin/main") or git("merge-base", "HEAD", "main")
    if not base: return None, set(), set(), set(), False, False, False, False, False, False
    changed = set(git("diff", "--name-only", base).splitlines()) | set(git("ls-files", "--others", "--exclude-standard").splitlines())
    changed.discard("")
    direct, crates = set(), set()
    guides = cloud = android_web = vendor_sync = vendor_check = formal = False
    for f in changed:
        top = f.split("/")[0]
        if top == "shared-mock":
            crates |= {"oh_my_notes", "fdl_core"}; guides = True
            if f.startswith("shared-mock/library"): direct |= {"oh_my_notes", "fdl_core"}
        elif top == "formal":
            formal = True
        elif f.endswith(".md") or top in ("docs", "site", "services", ".github", "marketing", "skills"):
            pass
        elif top == "cloud":
            cloud = True
        elif top == "android-web":
            android_web = True
        elif top == "android":
            crates.add("oh_my_notes_android"); android_web = True
        elif f.startswith("crates/core/"):
            direct.add("fdl_core"); crates |= {"fdl_core", "oh_my_notes", "oh_my_notes_cli", "oh_my_notes_android"}; guides = True
        elif f.startswith("crates/cli/"):
            direct.add("oh_my_notes_cli"); crates.add("oh_my_notes_cli")
        elif f.startswith("crates/cli-shim/"):
            direct.add("oh_my_notes_cli_shim"); crates.add("oh_my_notes_cli_shim")
        elif f.startswith("crates/android/"):
            direct.add("oh_my_notes_android"); crates.add("oh_my_notes_android")
        elif top in ("src", "tests", "assets") or f == "build.rs":
            direct.add("oh_my_notes"); crates.add("oh_my_notes")
        elif f.startswith("tools/vendor-sync/"):
            vendor_sync = True
        elif top in ("tools", "scripts") and f not in ("scripts/check.py", "scripts/check.sh"):
            pass
        elif top == "vendor":
            direct |= set(ALL); crates |= set(ALL); guides = vendor_check = True
        elif top in ("Cargo.toml", "Cargo.lock", "clippy.toml", "rust-toolchain.toml", ".cargo", "scripts"):
            crates |= set(ALL); guides = True
        else:
            crates |= {"oh_my_notes", "fdl_core", "oh_my_notes_cli", "oh_my_notes_android"}
    return base, changed, direct, crates, guides, cloud, android_web, vendor_sync, vendor_check, formal

base, changed, direct, crates, guides, cloud, android_web, vendor_sync, vendor_check, formal = detect_changes()

if args.dev is not None:
    if args.dev:
        if args.pkg:
            target_pkgs = [arg for c in args.pkg for arg in ("-p", c)]
        elif direct:
            target_pkgs = pkg_args(direct)
        else:
            target_pkgs = ["--workspace"]
        print(f"check --dev: filter={args.dev!r} → {' '.join(target_pkgs)}", file=sys.stderr)
        cargo_test("quick", target_pkgs, [args.dev])
        report()
    lint_hygiene()
    target_set = set(args.pkg) if args.pkg else (direct or crates)
    if target_set:
        pkgs = pkg_args(target_set)
        print(f"check --dev: clippy → {' '.join(pkgs)}", file=sys.stderr)
        cargo("clippy", "--profile", "quick", "--locked", *pkgs, "--all-targets", *clippy_features(pkgs, target_set), "--", "-D", "warnings")
    else:
        print("check --dev: no Rust changes", file=sys.stderr)
    report()

if not base: sys.exit("check.py: no base to compare with (pass --base REV, or --full)")
print(f"check: {len(changed)} files changed since {base[:8]} → {', '.join(sorted(crates)) or 'no Rust'}"
      + (", guides" if guides else "") + (", vendor" if vendor_check else "")
      + (", formal" if formal else "") + (", cloud" if cloud else "")
      + (", android-web" if android_web else ""), file=sys.stderr)

lint_hygiene()
if args.pkg: crates = set(args.pkg)
if crates:
    pkgs = pkg_args(crates)
    cargo("clippy", "--profile", "quick", "--locked", *pkgs, "--all-targets", *clippy_features(pkgs, crates), "--", "-D", "warnings")
    cargo_test("quick", pkgs)
if guides: round_trips("quick")
guide_assets()
if vendor_check: vendor_sync_check()
if vendor_sync: vendor_sync_tests()
if formal or "fdl_core" in crates: formal_z3()
if cloud: run_cloud()
if android_web: run_android_web()
report()
