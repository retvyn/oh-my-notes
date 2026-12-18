#!/usr/bin/env python3
"""Headless 6-script UI harness smoke pack for Oh My Notes.

Runs 6 representative, non-destructive, zero-Pillow harness scripts against a
devtools-enabled build (`cargo build --release --features devtools` or
`--profile quick --features devtools`) with strict library/log isolation,
per-script timeouts, and stray-process verification restricted strictly to the
repository's own binary.
"""
import argparse
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent

SMOKE_SCRIPTS = (
    "sidebar_open.py",
    "sidebar_remembered.py",
    "pin_folder.py",
    "comment_draft_deleted.py",
    "comment_peek.py",
    "board_cursors.py",
)


def default_binary():
    name = "oh_my_notes.exe" if os.name == "nt" else "oh_my_notes"
    env_bin = os.environ.get("FDL_BIN")
    if env_bin:
        return Path(env_bin).resolve()
    candidates = [REPO / "target" / profile / name for profile in ("quick", "release")]
    for cand in candidates:
        if has_devtools(cand):
            return cand.resolve()
    for cand in candidates:
        if cand.is_file():
            return cand.resolve()
    return candidates[0].resolve()


def has_devtools(binary: Path) -> bool:
    if not binary.is_file():
        return False
    return b"devtools: cannot read" in binary.read_bytes()


def find_repo_binary_pids(binary: Path) -> list[int]:
    """Return PIDs executing this exact repository binary (never other apps)."""
    target = str(binary.resolve())
    pids = []
    if os.name == "nt":
        return pids
    try:
        out = subprocess.check_output(
            ["ps", "-axo", "pid=,command="],
            text=True,
            stderr=subprocess.DEVNULL,
        )
    except (OSError, subprocess.SubprocessError):
        return pids
    for line in out.splitlines():
        parts = line.strip().split(None, 1)
        if len(parts) != 2:
            continue
        pid_s, cmd = parts
        if not pid_s.isdigit():
            continue
        exe = cmd.split()[0]
        try:
            if exe == target or str(Path(exe).resolve()) == target:
                pid = int(pid_s)
                if pid != os.getpid():
                    pids.append(pid)
        except OSError:
            continue
    return pids


def terminate_repo_binaries(binary: Path) -> int:
    pids = find_repo_binary_pids(binary)
    for pid in pids:
        try:
            os.kill(pid, signal.SIGTERM)
        except OSError:
            pass
    if pids:
        time.sleep(0.4)
        for pid in find_repo_binary_pids(binary):
            try:
                os.kill(pid, signal.SIGKILL)
            except OSError:
                pass
    return len(pids)


def run_one(script_name: str, binary: Path, work_root: Path, timeout: int) -> dict:
    script = HERE / script_name
    if not script.is_file():
        return {
            "script": script_name,
            "status": "FAIL",
            "ms": 0,
            "exit_code": -1,
            "detail": f"missing script: {script}",
        }

    run_dir = work_root / script.stem
    lib_dir = run_dir / "home"
    log_dir = run_dir / "logs"
    tmp_dir = run_dir / "tmp"
    for d in (lib_dir, log_dir, tmp_dir):
        d.mkdir(parents=True, exist_ok=True)

    env = dict(os.environ)
    for drop in ("OH_MY_NOTES_FOLDERS", "OH_MY_NOTE_FOLDERS", "OH_MY_NOTE_HOME", "FDL_KEEP_OPEN", "OH_MY_NOTES_UPDATE_URL", "OH_MY_NOTE_UPDATE_URL"):
        env.pop(drop, None)
    env["FDL_BIN"] = str(binary)
    env["OH_MY_NOTES_HOME"] = str(lib_dir)
    env["OH_MY_NOTES_LOG_DIR"] = str(log_dir)
    env["OH_MY_NOTES_NO_TELEMETRY"] = "1"
    env["FDL_NOBLINK"] = "1"
    env.setdefault("PLACE", "80 80")
    env["TMPDIR"] = str(tmp_dir)

    start = time.monotonic()
    kwargs = {"env": env, "cwd": str(run_dir), "stdout": subprocess.PIPE, "stderr": subprocess.PIPE, "text": True}
    if os.name != "nt":
        kwargs["start_new_session"] = True

    proc = subprocess.Popen([sys.executable, str(script)], **kwargs)
    status = "PASS"
    detail = ""
    exit_code = 0
    try:
        stdout, stderr = proc.communicate(timeout=timeout)
        exit_code = proc.returncode
        if exit_code != 0:
            status = "FAIL"
            tail = (stderr or stdout or "").strip().splitlines()[-12:]
            detail = "\n".join(tail)
    except subprocess.TimeoutExpired:
        status = "TIMEOUT"
        exit_code = 124
        if os.name != "nt":
            try:
                os.killpg(proc.pid, signal.SIGTERM)
            except OSError:
                pass
        else:
            proc.terminate()
        try:
            proc.communicate(timeout=5)
        except subprocess.TimeoutExpired:
            if os.name != "nt":
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except OSError:
                    pass
            else:
                proc.kill()
            proc.communicate()
        detail = f"timed out after {timeout}s"

    strays = terminate_repo_binaries(binary)
    if strays > 0:
        status = "FAIL"
        extra = f"{strays} stray oh_my_notes process(es) left running"
        detail = f"{detail}\n{extra}".strip()

    ms = int((time.monotonic() - start) * 1000)
    return {
        "script": script_name,
        "status": status,
        "ms": ms,
        "exit_code": exit_code,
        "detail": detail,
    }


def parse_args(argv: list[str]) -> argparse.Namespace:
    p = argparse.ArgumentParser(description="Run the 6-script Oh My Notes UI harness smoke pack.")
    p.add_argument("--bin", dest="binary", type=Path, help="Path to devtools-enabled oh_my_notes binary (defaults to FDL_BIN or first devtools build in target/{quick,release})")
    p.add_argument("--timeout", type=int, default=120, help="Per-script timeout in seconds (default: 120)")
    p.add_argument("--only", help="Comma-separated subset of smoke scripts to run")
    p.add_argument("--list", action="store_true", help="List smoke scripts and exit")
    p.add_argument("--json", action="store_true", help="Print machine-readable JSON summary")
    p.add_argument("--keep-temp", action="store_true", help="Keep temporary work directory on exit")
    return p.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv if argv is not None else sys.argv[1:])
    if args.list:
        for s in SMOKE_SCRIPTS:
            print(s)
        return 0

    selected = list(SMOKE_SCRIPTS)
    if args.only:
        wanted = [x.strip() for x in args.only.split(",") if x.strip()]
        selected = [s if s.endswith(".py") else f"{s}.py" for s in wanted]
        unknown = [s for s in selected if s not in SMOKE_SCRIPTS]
        if unknown:
            print(f"smoke_pack: unknown script(s): {', '.join(unknown)}", file=sys.stderr)
            return 2

    binary = args.binary.resolve() if args.binary else default_binary()
    if not has_devtools(binary):
        print(
            f"smoke_pack: {binary} is missing or lacks the devtools driver.\n"
            "Build it first with: cargo build --profile quick --features devtools --bin oh_my_notes",
            file=sys.stderr,
        )
        return 2

    work_root = Path(tempfile.mkdtemp(prefix="omn-smoke-pack-"))
    results = []
    t0 = time.monotonic()
    try:
        for script_name in selected:
            res = run_one(script_name, binary, work_root, args.timeout)
            results.append(res)
            if not args.json:
                print(f"{res['status']:7s} {res['ms']:6d} ms  {res['script']}")
                if res["detail"]:
                    for line in res["detail"].splitlines():
                        print(f"    {line}")
    finally:
        leftover = terminate_repo_binaries(binary)
        if not args.keep_temp:
            shutil.rmtree(work_root, ignore_errors=True)
        elif not args.json:
            print(f"kept temp dir: {work_root}", file=sys.stderr)

    passed = sum(1 for r in results if r["status"] == "PASS")
    failed = len(results) - passed
    total_ms = int((time.monotonic() - t0) * 1000)
    ok = failed == 0 and leftover == 0

    if args.json:
        print(json.dumps({
            "ok": ok,
            "binary": str(binary),
            "passed": passed,
            "failed": failed,
            "leftover_processes": leftover,
            "ms": total_ms,
            "results": results,
        }, indent=2))
    else:
        print(f"\nsmoke_pack: {passed}/{len(results)} passed, {failed} failed in {total_ms} ms (stray processes: {leftover})")

    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
