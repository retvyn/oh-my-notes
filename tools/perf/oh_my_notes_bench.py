#!/usr/bin/env python3
"""Reproducible 5-scenario latency & allocation benchmark for Oh My Notes (oh_my_notes).

Measures all 5 core interaction scenarios on a ~1M-character document:
  1. typing      - large document body typing (`bench 100 type x`)
  2. backspace   - large document backspace deletion (`bench 100 key backspace`)
  3. ime_preedit - continuous IME candidate/preedit updates (`bench 60 preedit`)
  4. find_input  - find box query updates & highlighting (`bench 50 findtype`)
  5. scroll_down / scroll_up - long document scroll down & back up (`bench 100 wheel ...`)

Each round runs in a fresh process against a fresh copy of the test library.
In comparison mode (`--baseline` + `--optimized`), rounds alternate A/B/A/B...
Per-round quantiles are aggregated via median across rounds (non-pooled).

Usage:
  python3 tools/perf/oh_my_notes_bench.py --bin target/release/oh_my_notes
  python3 tools/perf/oh_my_notes_bench.py --baseline /path/base --optimized /path/opt --rounds 3 --json out.json
"""
import argparse
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

DOC_TITLE = "产品知识库 · 合订本（100 万字）"
DOC_FILENAME = "big-1m-bench.xml"

BENCH_RE = re.compile(
    r'^bench "(?P<step>[^"]+)" x(?P<count>\d+): '
    r'frame mean (?P<frame_mean>[0-9.]+) drops (?P<drops>\d+) over 8\.3 (?P<over83>\d+): '
    r'step \[p50 (?P<step_p50>[0-9.]+) p95 (?P<step_p95>[0-9.]+) max (?P<step_max>[0-9.]+)\] '
    r'frame \[p50 (?P<frame_p50>[0-9.]+) p95 (?P<frame_p95>[0-9.]+) max (?P<frame_max>[0-9.]+)\] '
    r'editor render \[p50 (?P<render_p50>[0-9.]+) p95 (?P<render_p95>[0-9.]+) max (?P<render_max>[0-9.]+)\] ms'
    r'(?: \| allocs \[p50 (?P<alloc_p50>[0-9.]+) p95 (?P<alloc_p95>[0-9.]+) mean (?P<alloc_mean>[0-9.]+)\] '
    r'bytes \[p50 (?P<bytes_p50>[0-9.]+) p95 (?P<bytes_p95>[0-9.]+) mean (?P<bytes_mean>[0-9.]+) KB\])?$'
)

def generate_synthetic_library(dest: Path, target_chars: int = 1_000_000) -> str:
    """Create a self-contained ~1M-char DocxXML library without external dependencies."""
    dest.mkdir(parents=True, exist_ok=True)
    para_a = (
        "产品知识库系统在大型文档编辑与长文本排版场景下需要保持稳定帧率与极低内存分配。"
        "This paragraph mixes English text and 中文内容 to exercise both ASCII and Unicode "
        "paths in search, grapheme navigation, and rich text layout caching."
    )
    para_b = (
        "在实际协作中，研发团队需要频繁在合订本中进行正文输入、退格删除、连续中文输入法候选切换以及全文查找高亮。"
        "Continuous typing, backspace, IME composition, and find matching must remain smooth "
        "regardless of document length."
    )
    parts = [f"<title>{DOC_TITLE}</title>\n"]
    chars = len(DOC_TITLE)
    sec = 0
    while chars < target_chars:
        sec += 1
        lvl = 1 if sec % 5 == 1 else 2
        h = f"第 {sec} 章：产品知识库与高性能编辑架构概览 Section {sec}"
        parts.append(f"<h{lvl}>{h}</h{lvl}>\n")
        chars += len(h)
        for k in range(12):
            if chars >= target_chars:
                break
            body = f"{para_a if k % 2 == 0 else para_b} [S{sec}-P{k}]"
            chars += len(body)
            if k == 3:
                parts.append(f"<bullet>{body}</bullet>\n")
            elif k == 7:
                parts.append(f"<ordered>{body}</ordered>\n")
            elif k == 11:
                code = f"fn section_{sec}(n: usize) -&gt; usize {{\n    let text = \"product knowledge\";\n    n + text.len()\n}}"
                parts.append(f"<code lang=\"Rust\">{code}</code>\n")
            elif k % 4 == 0:
                mid = len(body) // 2
                parts.append(f"<p>{body[:mid]}<b>{body[mid:]}</b></p>\n")
            else:
                parts.append(f"<p>{body}</p>\n")
    (dest / DOC_FILENAME).write_text("".join(parts), encoding="utf-8")
    return DOC_TITLE

def build_script(doc_title: str, scenarios: list[str], quick: bool) -> str:
    find_key = "cmd-f" if sys.platform == "darwin" else "ctrl-f"
    n_type = 40 if quick else 100
    n_bs = 40 if quick else 100
    n_ime = 30 if quick else 60
    n_find = 24 if quick else 50
    n_scroll = 40 if quick else 100

    lines = [
        "resize 1280 800",
        "wait 900",
        f"row {doc_title}",
        "wait 900",
        f"showing {doc_title}",
        "click 700 248",
        "key end",
        "wait 250",
        "type warmup",
        "wait 150",
    ]
    if "typing" in scenarios:
        lines.append(f"bench {n_type} type x")
    if "backspace" in scenarios:
        lines.append(f"bench {n_bs} key backspace")
    if "ime_preedit" in scenarios:
        lines.append(f"bench {n_ime} preedit")
        lines.append("key escape")
        lines.append("wait 100")
    if "find_input" in scenarios:
        lines.append(f"key {find_key}")
        lines.append("wait 150")
        lines.append(f"bench {n_find} findtype")
        lines.append("key escape")
        lines.append("wait 150")
    if "scroll" in scenarios:
        lines.append(f"bench {n_scroll} wheel 900 500 40")
        lines.append(f"bench {n_scroll} wheel 900 500 -40")
    lines.extend(["wait 200", "quit"])
    return "\n".join(lines) + "\n"

def classify_step(step: str) -> str:
    if step.startswith("type "):
        return "typing"
    if step == "key backspace":
        return "backspace"
    if step.startswith("preedit"):
        return "ime_preedit"
    if step.startswith("findtype"):
        return "find_input"
    if step.startswith("wheel ") and step.rstrip().endswith("-40"):
        return "scroll_up"
    if step.startswith("wheel "):
        return "scroll_down"
    return step

def run_single_round(binary: Path, library_src: Path, script_text: str, timeout_s: int) -> dict:
    with tempfile.TemporaryDirectory(prefix="omn-bench-") as tmp:
        root = Path(tmp)
        lib = root / "library"
        shutil.copytree(library_src, lib)
        script = root / "steps.txt"
        script.write_text(script_text, encoding="utf-8")
        env = dict(os.environ)
        env["OH_MY_NOTES_HOME"] = str(lib)
        env["FDL_SCRIPT"] = str(script)
        env["OH_MY_NOTES_NO_TELEMETRY"] = "1"
        env.pop("OH_MY_NOTES_FOLDERS", None)
        env.pop("OH_MY_NOTE_FOLDERS", None)
        env.pop("OH_MY_NOTE_HOME", None)
        proc = subprocess.Popen(
            [str(binary)],
            env=env,
            cwd=root,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        try:
            out, _ = proc.communicate(timeout=timeout_s)
        except subprocess.TimeoutExpired:
            proc.terminate()
            try:
                out, _ = proc.communicate(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                out, _ = proc.communicate()
            raise RuntimeError(f"Benchmark timed out after {timeout_s}s.\nOutput tail:\n{out[-1500:]}")
        if proc.returncode != 0:
            raise RuntimeError(f"Binary exited with {proc.returncode}.\nOutput tail:\n{out[-1500:]}")

        parsed = {}
        for line in out.splitlines():
            m = BENCH_RE.match(line.strip())
            if not m:
                continue
            d = m.groupdict()
            key = classify_step(d["step"])
            entry = {
                "step_cmd": d["step"],
                "count": int(d["count"]),
                "step_p50_ms": float(d["step_p50"]),
                "step_p95_ms": float(d["step_p95"]),
                "step_max_ms": float(d["step_max"]),
                "frame_p50_ms": float(d["frame_p50"]),
                "frame_p95_ms": float(d["frame_p95"]),
                "frame_max_ms": float(d["frame_max"]),
                "frame_mean_ms": float(d["frame_mean"]),
                "render_p50_ms": float(d["render_p50"]),
                "render_p95_ms": float(d["render_p95"]),
                "drops_60": int(d["drops"]),
                "over_8_3": int(d["over83"]),
            }
            if d["alloc_p50"] is not None:
                entry.update(
                    {
                        "alloc_p50": float(d["alloc_p50"]),
                        "alloc_p95": float(d["alloc_p95"]),
                        "alloc_mean": float(d["alloc_mean"]),
                        "bytes_p50_kb": float(d["bytes_p50"]),
                        "bytes_p95_kb": float(d["bytes_p95"]),
                        "bytes_mean_kb": float(d["bytes_mean"]),
                    }
                )
            parsed[key] = entry
        if not parsed:
            raise RuntimeError(f"No bench lines found in output.\nOutput tail:\n{out[-1500:]}")
        return parsed

def aggregate_rounds(rounds: list[dict]) -> dict:
    keys = list(rounds[0].keys())
    agg = {}
    metric_fields = [
        "step_p50_ms",
        "step_p95_ms",
        "frame_p50_ms",
        "frame_p95_ms",
        "render_p50_ms",
        "render_p95_ms",
        "drops_60",
        "over_8_3",
        "alloc_p50",
        "alloc_p95",
        "bytes_p50_kb",
        "bytes_p95_kb",
    ]
    for k in keys:
        samples = [r[k] for r in rounds if k in r]
        out = {"rounds": len(samples), "step_cmd": samples[0]["step_cmd"], "count": samples[0]["count"]}
        for mf in metric_fields:
            vals = [s[mf] for s in samples if mf in s]
            if vals:
                out[mf] = round(statistics.median(vals), 2)
        agg[k] = out
    return agg

def format_single_md(label: str, agg: dict) -> str:
    rows = [
        f"### {label}",
        "",
        "| Scenario | Step P50 (ms) | Step P95 (ms) | Frame P50 (ms) | Frame P95 (ms) | Render P50 (ms) | Allocs P50 | Bytes P50 (KB) |",
        "|---|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for name, m in agg.items():
        ap = f"{m['alloc_p50']:.0f}" if "alloc_p50" in m else "-"
        bp = f"{m['bytes_p50_kb']:.1f}" if "bytes_p50_kb" in m else "-"
        rows.append(
            f"| `{name}` | {m['step_p50_ms']:.2f} | {m['step_p95_ms']:.2f} | "
            f"{m['frame_p50_ms']:.2f} | {m['frame_p95_ms']:.2f} | {m['render_p50_ms']:.2f} | {ap} | {bp} |"
        )
    return "\n".join(rows) + "\n"

def format_compare_md(base: dict, opt: dict) -> str:
    rows = [
        "| Scenario | Base Total P50 (ms) | Opt Total P50 (ms) | Speedup | Base Frame P95 (ms) | Opt Frame P95 (ms) | Base Allocs P50 | Opt Allocs P50 | Base KB P50 | Opt KB P50 |",
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for name in opt:
        o = opt[name]
        b = base.get(name)
        o_tot = o["step_p50_ms"] + o["frame_p50_ms"]
        if b:
            b_tot = b["step_p50_ms"] + b["frame_p50_ms"]
            spd = f"{b_tot / o_tot:.2f}x" if o_tot > 0 else "-"
            ba = f"{b['alloc_p50']:.0f}" if "alloc_p50" in b else "-"
            bb = f"{b['bytes_p50_kb']:.1f}" if "bytes_p50_kb" in b else "-"
            bf95 = f"{b['frame_p95_ms']:.2f}"
            bt = f"{b_tot:.2f}"
        else:
            bt = spd = bf95 = ba = bb = "-"
        oa = f"{o['alloc_p50']:.0f}" if "alloc_p50" in o else "-"
        ob = f"{o['bytes_p50_kb']:.1f}" if "bytes_p50_kb" in o else "-"
        rows.append(
            f"| `{name}` | {bt} | {o_tot:.2f} | {spd} | {bf95} | {o['frame_p95_ms']:.2f} | {ba} | {oa} | {bb} | {ob} |"
        )
    return "\n".join(rows) + "\n"

def check_devtools_binary(binary: Path) -> None:
    if not binary.is_file():
        sys.exit(f"Binary not found: {binary}")
    if b"devtools: cannot read" not in binary.read_bytes():
        sys.exit(f"Binary {binary} was not built with --features devtools.")

def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--bin", type=Path, help="Single devtools-enabled oh_my_notes binary to benchmark")
    p.add_argument("--baseline", type=Path, help="Baseline devtools-enabled binary (A/B compare mode)")
    p.add_argument("--optimized", type=Path, help="Optimized devtools-enabled binary (A/B compare mode)")
    p.add_argument("--library", type=Path, help="Existing library directory containing the 1M-char document")
    p.add_argument("--doc-title", default=DOC_TITLE, help="Document title in --library (default: 1M-char title)")
    p.add_argument("--rounds", type=int, default=3, help="Fresh-process rounds per binary (default: 3)")
    p.add_argument("--scenarios", default="typing,backspace,ime_preedit,find_input,scroll", help="Comma-separated scenarios")
    p.add_argument("--quick", action="store_true", help="Shorter iteration counts for smoke runs")
    p.add_argument("--timeout", type=int, default=180, help="Per-round timeout in seconds")
    p.add_argument("--json", type=Path, help="Write full JSON results to this file")
    p.add_argument("--md", type=Path, help="Write Markdown summary table to this file")
    args = p.parse_args()

    if args.bin and (args.baseline or args.optimized):
        sys.exit("Use either --bin OR (--baseline and --optimized).")
    if not args.bin and not (args.baseline and args.optimized):
        sys.exit("Specify --bin <path> or both --baseline <path> and --optimized <path>.")

    scenarios = [s.strip() for s in args.scenarios.split(",") if s.strip()]
    temp_lib_ctx = None
    try:
        if args.library:
            lib_src = args.library.resolve(strict=True)
            doc_title = args.doc_title
        else:
            temp_lib_ctx = tempfile.TemporaryDirectory(prefix="omn-bench-src-")
            lib_src = Path(temp_lib_ctx.name)
            doc_title = generate_synthetic_library(lib_src)
        script_text = build_script(doc_title, scenarios, args.quick)

        if args.bin:
            binary = args.bin.resolve(strict=True)
            check_devtools_binary(binary)
            rounds = []
            for r in range(args.rounds):
                print(f"[round {r + 1}/{args.rounds}] running {binary.name}...", file=sys.stderr, flush=True)
                rounds.append(run_single_round(binary, lib_src, script_text, args.timeout))
            agg = aggregate_rounds(rounds)
            payload = {"mode": "single", "binary": str(binary), "rounds": rounds, "median": agg}
            md = format_single_md(binary.name, agg)
        else:
            base_bin = args.baseline.resolve(strict=True)
            opt_bin = args.optimized.resolve(strict=True)
            check_devtools_binary(base_bin)
            check_devtools_binary(opt_bin)
            base_rounds, opt_rounds = [], []
            for r in range(args.rounds):
                order = [("baseline", base_bin, base_rounds), ("optimized", opt_bin, opt_rounds)]
                if r % 2 == 1:
                    order.reverse()
                for tag, b, bucket in order:
                    print(f"[round {r + 1}/{args.rounds}] running {tag} ({b.name})...", file=sys.stderr, flush=True)
                    bucket.append(run_single_round(b, lib_src, script_text, args.timeout))
            base_agg = aggregate_rounds(base_rounds)
            opt_agg = aggregate_rounds(opt_rounds)
            payload = {
                "mode": "compare",
                "baseline": {"binary": str(base_bin), "rounds": base_rounds, "median": base_agg},
                "optimized": {"binary": str(opt_bin), "rounds": opt_rounds, "median": opt_agg},
            }
            md = format_compare_md(base_agg, opt_agg)

        if args.json:
            args.json.write_text(json.dumps(payload, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        if args.md:
            args.md.write_text(md, encoding="utf-8")
        print(md)
    finally:
        if temp_lib_ctx is not None:
            temp_lib_ctx.cleanup()

if __name__ == "__main__":
    main()
