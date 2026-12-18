"""Scripted run of Oh My Notes against a throwaway library.

usage: python3 tools/harness/run.py <script.txt> [lib_dir] [work_dir]
  lib_dir  default: tools/harness/lib_clean  (copied fresh every run, never mutated)
  work_dir default: /tmp/fdl-run             (shots/*.png and `log` land here)
  FDL_BIN  default: target/release/oh_my_notes of this checkout
  FDL_LIB_NAME  default: lib (the copy's folder name, shown as its top-level folder's name)
  FDL_TIMEOUT   default: 120 (seconds before terminating a hung run; 0 disables)
Bench numbers: grep -a bench <work_dir>/log
"""
import os, shutil, subprocess, sys
here = os.path.dirname(os.path.abspath(__file__))
repo = os.path.dirname(os.path.dirname(here))
lib_src = os.path.abspath(sys.argv[2]) if len(sys.argv) > 2 else os.path.join(here, 'lib_clean')
work = os.path.abspath(sys.argv[3]) if len(sys.argv) > 3 else '/tmp/fdl-run'
os.makedirs(work, exist_ok=True)
script = os.path.join(work, 's.txt')
open(script, 'w').write(open(sys.argv[1]).read() + '\nquit\n')
lib = os.path.join(work, os.environ.get('FDL_LIB_NAME') or 'lib')
shutil.rmtree(lib, ignore_errors=True); shutil.copytree(lib_src, lib)
binary = os.environ.get('FDL_BIN') or os.path.join(repo, 'target', 'release', 'oh_my_notes')
# Release builds leave the script driver out and would just sit there.
if b'devtools: cannot read' not in open(binary, 'rb').read():
    sys.exit(f'{binary} has no script driver: build it with `cargo build --release --features devtools`')
log_dir = os.path.join(work, 'logs')
crash_dir = os.path.join(work, 'crash')
crash_ips_dir = os.path.join(work, 'crash-ips')
font_dir = os.path.join(work, 'fonts')
cloud_home = os.path.join(work, 'cloud')
for d in (log_dir, crash_dir, crash_ips_dir, font_dir, cloud_home):
    os.makedirs(d, exist_ok=True)
env = {
    'HOME': os.path.expanduser('~'),
    'OH_MY_NOTES_HOME': lib,
    'OH_MY_NOTES_LOG_DIR': log_dir,
    'OH_MY_NOTES_CRASH_DIR': crash_dir,
    'OH_MY_NOTES_CRASH_IPS_DIR': crash_ips_dir,
    'OH_MY_NOTES_FONT_DIR': font_dir,
    'OH_MY_NOTES_CLOUD_HOME': cloud_home,
    'OH_MY_NOTES_NO_TELEMETRY': '1',
    'DO_NOT_TRACK': '1',
    'FDL_SCRIPT': script,
    'FDL_SHOTS': work,
    'PATH': '/opt/homebrew/bin:/usr/bin:/bin',
}
# Note: OH_MY_NOTES_FOLDERS / OH_MY_NOTE_FOLDERS are intentionally never inherited so OH_MY_NOTES_HOME stays isolated.
for k in (
    'FDL_SEED', 'FDL_BOARD_PROF', 'FDL_BOARD_RENDER', 'FDL_BOARD_SCROLL_BARS', 'FDL_TRACE',
    'FDL_FRAMES', 'FDL_NOPARK', 'FDL_WINDOW_CAPTURE', 'FDL_NOBLINK', 'FDL_ANIMATE',
    'FDL_RECORD_FPS', 'FDL_RECORD_START', 'TMPDIR', 'OH_MY_NOTES_UPDATE_URL', 'OH_MY_NOTES_FONT_URL',
    'OH_MY_NOTES_FONT_DIR', 'OH_MY_NOTES_TRIAL_FONTS', 'OH_MY_NOTES_COMPONENTS', 'FDL_TREE_WRITE_DELAY',
    'OH_MY_NOTES_CLOUD_FAKE', 'OH_MY_NOTES_CLOUD_API', 'OH_MY_NOTES_CLOUD_HOME', 'OH_MY_NOTES_SELFHOST',
    'OH_MY_NOTES_LOG_DIR', 'OH_MY_NOTES_CRASH_DIR', 'OH_MY_NOTES_CRASH_IPS_DIR',
    'OH_MY_NOTE_UPDATE_URL', 'OH_MY_NOTE_FONT_URL', 'OH_MY_NOTE_FONT_DIR', 'OH_MY_NOTE_TRIAL_FONTS',
    'OH_MY_NOTE_COMPONENTS', 'OH_MY_NOTE_CLOUD_FAKE', 'OH_MY_NOTE_CLOUD_API', 'OH_MY_NOTE_CLOUD_HOME',
    'OH_MY_NOTE_SELFHOST', 'OH_MY_NOTE_LOG_DIR', 'OH_MY_NOTE_CRASH_DIR', 'OH_MY_NOTE_CRASH_IPS_DIR',
):
    if k in os.environ: env[k] = os.environ[k]
env.pop('OH_MY_NOTES_FOLDERS', None)
env.pop('OH_MY_NOTE_FOLDERS', None)
timeout_raw = int(os.environ.get('FDL_TIMEOUT') or '120')
timeout = timeout_raw if timeout_raw > 0 else None
log_path = os.path.join(work, 'log')
with open(log_path, 'w') as log_file:
    proc = subprocess.Popen([binary], env=env, cwd=work, stdout=log_file, stderr=subprocess.STDOUT)
    try:
        code = proc.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        sys.exit(f'oh_my_notes timed out after {timeout}s; see {log_path}')
# 3: a `row` / `anchor` step found nothing to click (the reason is in the log).
if code: sys.exit(f'oh_my_notes exited with {code}; see {log_path}')
