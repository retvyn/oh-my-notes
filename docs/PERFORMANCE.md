# Editor performance benchmarks

## Automated core budget & 5-scenario GUI benchmark

Two reproducible suites guard the Stage 2A/2B O(1) editor hot paths (`HistoryEntry::BlockText`, 6 revision counters, `dirty_text_log`, `ItemsSync`, `PreparedCache`, `PlainMatcher`, `parse_file_with_gaps`):

1. **Deterministic core allocation & latency budget gate** (`crates/core/examples/core_perf_bench.rs` + `tools/perf/core_budget.json` + `tools/perf/check_core_budget.py`, executed in `scripts/check.sh --full`):
   ```sh
   python3 tools/perf/check_core_budget.py
   # or inspect raw JSON metrics directly:
   cargo run --release -p fdl_core --example core_perf_bench -- --json
   ```
   Checks strict zero-flake `alloc_p50` / `bytes_p50` ceilings (`0` allocs / `0 B` for head/tail insert, backspace, and IME preedit; bounded small allocs for `PlainMatcher` find and text undo/redo) plus CI-safe `us_p95` bounds.

2. **5-scenario ~1M-character GUI latency & allocation benchmark** (`tools/perf/oh_my_notes_bench.py`):
   Measures `typing`, `backspace`, `ime_preedit`, `find_input`, and `scroll_down` / `scroll_up` on a self-contained ~1M-character DocxXML document in an isolated temporary library, reporting P50/P95 frame time, editor render time, and per-frame allocations (`devtools` build). Supports alternating A/B comparisons (`--baseline` vs `--optimized`):
   ```sh
   cargo build --release --locked --features devtools --bin oh_my_notes
   python3 tools/perf/oh_my_notes_bench.py --bin target/release/oh_my_notes --rounds 3
   python3 tools/perf/oh_my_notes_bench.py --baseline /path/base --optimized /path/opt --rounds 3 --json /tmp/ab.json
   ```

Launch, opening, typing, and scrolling for any build (shipped binaries included) can also be measured with the scripts under `tools/perf/launch/`.

## Historical 1M-character editor benchmark (README baseline)

The README reports results from this procedure. Use the same scripts to reproduce it on your own machine.

## Environment

| Item | Value |
|---|---|
| Date | 2026-11-03 |
| Source | `0e92b51`, built with `cargo build --release --locked` |
| Machine | Apple M5 Pro, 48 GiB, macOS 26.5 |
| Window | 1280 × 800 pt at 2× scale, Craft theme |
| Document | 1,001,307 characters in 549 chapters with paragraphs, lists, tables and code, created by the [sample generator](../tools/perf/gen_library.py) |

## Method

The harness (`tools/harness/run.py`) replays [readme-performance.txt](../tools/harness/examples/readme-performance.txt). It opens the document, types 100 individual `x` characters at the end of the first paragraph, presses Backspace 100 times, then scrolls down 100 times.

After each operation, `bench` synchronously calls `window.draw` and records the frame processing time as `frame`. P50 is the median and P95 the 95th percentile. These figures measure in-app processing on one machine. End-to-end keyboard-to-screen latency also includes presentation time. No other apps were benchmarked.

## Results

| Operation | Frame P50 | Frame P95 | Maximum |
|---|---:|---:|---:|
| Typing | 5.06 ms | 5.78 ms | 6.94 ms |
| Backspacing | 4.99 ms | 5.55 ms | 5.69 ms |
| Scrolling | 2.08 ms | 4.14 ms | 9.23 ms |

Raw output in milliseconds:

```text
bench "type x" x100: step [p50 0.03 p95 0.05 max 5.29] frame [p50 5.06 p95 5.78 max 6.94] editor render [p50 3.77 p95 4.31 max 4.99] ms
bench "key backspace" x100: step [p50 0.02 p95 0.05 max 3.91] frame [p50 4.99 p95 5.55 max 5.69] editor render [p50 3.64 p95 4.12 max 4.24] ms
bench "wheel 900 500 40" x100: step [p50 0.01 p95 0.02 max 0.02] frame [p50 2.08 p95 4.14 max 9.23] editor render [p50 0.02 p95 0.03 max 1.83] ms
```

## Reproduce the benchmark

The test uses a temporary library and leaves the default library (`~/Documents/Oh My Notes`) untouched.

```sh
cargo build --release --locked --features devtools
python3 tools/perf/gen_library.py /tmp/omn-perf/library
printf '{"english":true,"theme":"craft"}\n' > /tmp/omn-perf/library/preferences.json
python3 tools/harness/run.py tools/harness/examples/readme-performance.txt /tmp/omn-perf/library /tmp/omn-perf/run
grep -a bench /tmp/omn-perf/run/log
```
