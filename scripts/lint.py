#!/usr/bin/env python3
"""Static hygiene, architectural boundary, and config-syntax gate for Oh My Notes.

Python 3 stdlib only; runs in <1s across macOS, Windows, and Linux.
"""
from __future__ import annotations

import argparse
import ast
import json
import re
import shutil
import subprocess
import sys
import time
import tomllib
import urllib.parse
import xml.etree.ElementTree as ET
from concurrent.futures import ThreadPoolExecutor
from functools import lru_cache
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

SKIP_DIRS = {
    ".git",
    "target",
    "node_modules",
    ".wrangler",
    "dist",
    "dist-preview",
    "__pycache__",
}

BINARY_SUFFIXES = {
    ".png", ".jpg", ".jpeg", ".webp", ".gif", ".icns", ".ico", ".bmp", ".tiff",
    ".woff", ".woff2", ".ttf", ".otf", ".sqlite", ".db", ".wasm", ".br", ".gz",
    ".zip", ".dmg", ".exe", ".dll", ".dylib", ".so", ".a", ".lib", ".pdb",
    ".pdf", ".mp4", ".mov", ".m4v", ".zlib", ".bin",
}

# Build brand tokens dynamically so this linter itself carries zero literal matches.
BRAND_TERMS = (
    "quiet" + "-md",
    "quiet" + ".md",
    "quiet" + "md",
    "quiet" + "_md",
    "s1" + "dashu",
    "si" + "dashu",
    "nu" + "cleo",
    "arc" + "md",
    "arc" + "-md",
    "arc" + "_md",
    "arc" + " md",
    "shu" + "dong",
)
BRAND_RE = re.compile("|".join(re.escape(t) for t in BRAND_TERMS), re.IGNORECASE)
SINGULAR_REPO_SLUG = "ret" + "vyn/" + "oh-my-note"
SINGULAR_REPO_SLUG_RE = re.compile(re.escape(SINGULAR_REPO_SLUG) + r"(?![sS])", re.IGNORECASE)
FORBIDDEN_LICENSE_PREFIX = "license-" + "nu" + "cleo"


# Single-pass C-level regex Rust tokenizer for strings, chars, raw strings, and comments.
# Matches in lexical precedence order so comments inside strings/chars never false-positive.
_RUST_TOK_RE = re.compile(
    r"//[^\n]*"                                         # 1. line comment
    r"|/\*"                                             # 2. block comment start (handled for nesting)
    r'|(?<![A-Za-z0-9_])(?:b|c)?r#*"'                   # 3. raw string start (handled for matching # count)
    r'|(?<![A-Za-z0-9_])(?:b|c)?"(?:\\.|[^"\\])*"'      # 4. normal/byte/c string
    r"|(?<![A-Za-z0-9_])b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^'\\\n])'",  # 5. char/byte literal
    re.DOTALL,
)


def rust_scan(text: str) -> tuple[str, list[tuple[int, str]]]:
    """Lexer-aware Rust scanner returning (code_without_comments_and_strings, comments)."""
    n = len(text)
    pos = 0
    line = 1
    out: list[str] = []
    comments: list[tuple[int, str]] = []

    while pos < n:
        m = _RUST_TOK_RE.search(text, pos)
        if m is None:
            out.append(text[pos:])
            break
        start, end = m.span()
        if start > pos:
            chunk = text[pos:start]
            out.append(chunk)
            line += chunk.count("\n")

        tok = m.group(0)
        if tok.startswith("//"):
            comments.append((line, tok.strip()[:80]))
            pos = end
        elif tok == "/*":
            start_line = line
            depth = 1
            i = end
            while i < n and depth > 0:
                if text[i] == "/" and i + 1 < n and text[i + 1] == "*":
                    depth += 1
                    i += 2
                elif text[i] == "*" and i + 1 < n and text[i + 1] == "/":
                    depth -= 1
                    i += 2
                else:
                    if text[i] == "\n":
                        line += 1
                        out.append("\n")
                    i += 1
            comments.append((start_line, "/* ... */"))
            pos = i
        elif tok.endswith('"') and tok.startswith(("r", "br", "cr")):
            hashes = tok.count("#")
            end_seq = '"' + "#" * hashes
            close = text.find(end_seq, end)
            if close == -1:
                body = text[end:]
                pos = n
            else:
                body = text[end:close]
                pos = close + len(end_seq)
            nl = body.count("\n")
            line += nl
            out.append('""' + ("\n" * nl))
        elif tok.endswith('"'):
            nl = tok.count("\n")
            line += nl
            out.append('""' + ("\n" * nl))
            pos = end
        else:
            out.append("' '")
            pos = end

    return "".join(out), comments


@lru_cache(maxsize=1)
def git_tracked_files() -> tuple[Path, ...]:
    try:
        out = subprocess.check_output(
            ["git", "ls-files", "-z"],
            cwd=ROOT,
            stderr=subprocess.DEVNULL,
        )
        paths = []
        for raw in out.decode("utf-8", errors="replace").split("\0"):
            if not raw:
                continue
            p = ROOT / raw
            if p.is_file():
                paths.append(p)
        return tuple(paths)
    except (OSError, subprocess.SubprocessError):
        paths = []
        for p in ROOT.rglob("*"):
            if any(part in SKIP_DIRS for part in p.relative_to(ROOT).parts):
                continue
            if p.is_file():
                paths.append(p)
        return tuple(sorted(paths))


@lru_cache(maxsize=1)
def iter_first_party_rs() -> tuple[Path, ...]:
    roots = [
        ROOT / "src",
        ROOT / "crates",
        ROOT / "tests",
        ROOT / "build.rs",
        ROOT / "tools" / "vendor-sync" / "src",
    ]
    out: list[Path] = []
    for base in roots:
        if base.is_file():
            out.append(base)
        elif base.is_dir():
            out.extend(sorted(base.rglob("*.rs")))
    return tuple(out)


@lru_cache(maxsize=1)
def iter_src_rs() -> tuple[Path, ...]:
    src_dir = ROOT / "src"
    if not src_dir.is_dir():
        return ()
    return tuple(sorted(src_dir.rglob("*.rs")))


@lru_cache(maxsize=2048)
def cached_read_text(path: Path) -> str:
    return path.read_text(encoding="utf-8", errors="replace")


@lru_cache(maxsize=1024)
def cached_rust_scan(path: Path) -> tuple[str, list[tuple[int, str]]]:
    txt = cached_read_text(path)
    if "//" not in txt and "/*" not in txt:
        return txt, []
    return rust_scan(txt)


@lru_cache(maxsize=1024)
def cached_rust_code(path: Path) -> str:
    """Always strips comments, strings, and char literals while preserving line numbers."""
    return rust_scan(cached_read_text(path))[0]


_CFG_START_RE = re.compile(r"#\[\s*cfg\s*\(")


def _split_cfg_args(expr: str) -> list[str]:
    args: list[str] = []
    depth = 0
    start = 0
    for idx, ch in enumerate(expr):
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
        elif ch == "," and depth == 0:
            part = expr[start:idx].strip()
            if part:
                args.append(part)
            start = idx + 1
    tail = expr[start:].strip()
    if tail:
        args.append(tail)
    return args


def _is_test_only_cfg(expr: str) -> bool:
    s = expr.strip()
    if s == "test":
        return True
    for op in ("all", "any"):
        if s.startswith(op) and s.endswith(")"):
            rest = s[len(op):].lstrip()
            if rest.startswith("("):
                depth = 0
                matched_end = -1
                for idx, ch in enumerate(rest):
                    if ch == "(":
                        depth += 1
                    elif ch == ")":
                        depth -= 1
                        if depth == 0:
                            matched_end = idx
                            break
                if matched_end == len(rest) - 1:
                    parts = _split_cfg_args(rest[1:-1])
                    if not parts:
                        return False
                    if op == "all":
                        return any(_is_test_only_cfg(p) for p in parts)
                    return all(_is_test_only_cfg(p) for p in parts)
    return False


def strip_cfg_test(code: str) -> str:
    """Blank out #[cfg(test)] (including nested cfg(all(test, ...))) item bodies from string/comment-stripped Rust code, preserving line numbers."""
    if "cfg" not in code or "test" not in code:
        return code
    n = len(code)
    out: list[str] = []
    pos = 0
    while pos < n:
        m = _CFG_START_RE.search(code, pos)
        if m is None:
            out.append(code[pos:])
            break
        depth = 1
        p = m.end()
        while p < n and depth > 0:
            ch = code[p]
            if ch == "(":
                depth += 1
            elif ch == ")":
                depth -= 1
            p += 1
        if depth != 0:
            out.append(code[pos:m.end()])
            pos = m.end()
            continue
        expr = code[m.end():p - 1]
        q = p
        while q < n and code[q].isspace():
            q += 1
        if q >= n or code[q] != "]" or not _is_test_only_cfg(expr):
            out.append(code[pos:q])
            pos = q
            continue
        out.append(code[pos:m.start()])
        i = q + 1
        # Skip whitespace and stacked attributes before the item itself.
        while i < n:
            if code[i].isspace():
                i += 1
            elif code[i] == "#" and i + 1 < n and code[i + 1] == "[":
                bdepth = 1
                bi = i + 2
                while bi < n and bdepth > 0:
                    if code[bi] == "[":
                        bdepth += 1
                    elif code[bi] == "]":
                        bdepth -= 1
                    bi += 1
                if bdepth != 0:
                    break
                i = bi
            else:
                break
        # Find the opening brace or terminating semicolon of the attributed item.
        brace = -1
        hit_close_brace = False
        j = i
        while j < n:
            ch = code[j]
            if ch == "{":
                brace = j
                break
            if ch == ";":
                break
            if ch == "}":
                hit_close_brace = True
                break
            j += 1
        if brace == -1:
            end_pos = j if hit_close_brace else j + (1 if j < n else 0)
            out.append("\n" * code[m.start():end_pos].count("\n"))
            pos = end_pos
            continue
        depth = 1
        k = brace + 1
        while k < n and depth > 0:
            if code[k] == "{":
                depth += 1
            elif code[k] == "}":
                depth -= 1
            k += 1
        out.append("\n" * code[m.start():k].count("\n"))
        pos = k
    return "".join(out)


def extract_fn_body(code: str, fn_name: str) -> tuple[int, str] | None:
    """Extract (1-based start line, body) for a concrete fn definition in stripped Rust code."""
    m = re.search(rf"\bfn\s+{re.escape(fn_name)}\b", code)
    if m is None:
        return None
    n = len(code)
    i = m.end()
    while i < n and code[i] != "{":
        if code[i] == ";":
            return None
        i += 1
    if i >= n:
        return None
    start_line = code.count("\n", 0, i) + 1
    depth = 1
    j = i + 1
    while j < n and depth > 0:
        if code[j] == "{":
            depth += 1
        elif code[j] == "}":
            depth -= 1
        j += 1
    return start_line, code[i:j]


def gate_version_lockstep() -> tuple[bool, list[str]]:
    versions: dict[str, str] = {}
    errors: list[str] = []

    for rel in ("Cargo.toml", "crates/core/Cargo.toml", "crates/cli/Cargo.toml", "crates/android/Cargo.toml"):
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"missing {rel}")
            continue
        data = tomllib.loads(p.read_text(encoding="utf-8"))
        ver = data.get("package", {}).get("version")
        if not isinstance(ver, str) or not ver:
            errors.append(f"{rel}: missing [package].version")
        else:
            versions[rel] = ver

    iss = ROOT / "packaging/windows/oh-my-notes.iss"
    if not iss.is_file():
        errors.append("missing packaging/windows/oh-my-notes.iss")
    else:
        txt = iss.read_text(encoding="utf-8")
        m = re.search(r'^\s*#define\s+(?:My)?AppVersion\s+"([^"]+)"', txt, re.MULTILINE)
        if not m:
            errors.append("packaging/windows/oh-my-notes.iss: missing #define AppVersion/MyAppVersion")
        else:
            versions["packaging/windows/oh-my-notes.iss"] = m.group(1)

    for rel in (
        "android-web/package.json",
        "integrations/web-clipper/manifest.json",
        "integrations/claude/plugins/oh-my-notes/.claude-plugin/plugin.json",
        "integrations/codex/plugins/oh-my-notes/.codex-plugin/plugin.json",
    ):
        p = ROOT / rel
        if not p.is_file():
            errors.append(f"missing {rel}")
            continue
        try:
            data = json.loads(p.read_text(encoding="utf-8"))
        except (json.JSONDecodeError, OSError, UnicodeDecodeError) as exc:
            errors.append(f"{rel}: JSON parse error ({exc})")
            continue
        ver = data.get("version") if isinstance(data, dict) else None
        if not isinstance(ver, str) or not ver:
            errors.append(f"{rel}: missing version")
        else:
            versions[rel] = ver

    if len(set(versions.values())) > 1:
        summary = ", ".join(f"{k}={v}" for k, v in versions.items())
        errors.append(f"version mismatch: {summary}")

    return not errors, errors


def gate_core_boundary() -> tuple[bool, list[str]]:
    errors: list[str] = []
    manifest = ROOT / "crates/core/Cargo.toml"
    if not manifest.is_file():
        return False, ["missing crates/core/Cargo.toml"]

    data = tomllib.loads(manifest.read_text(encoding="utf-8"))

    def check_dep_table(tbl: object, section: str) -> None:
        if not isinstance(tbl, dict):
            return
        for key, spec in tbl.items():
            pkg = spec.get("package", key) if isinstance(spec, dict) else key
            if key.lower().startswith("gpui") or str(pkg).lower().startswith("gpui"):
                errors.append(f"crates/core/Cargo.toml [{section}] depends on {key}")

    check_dep_table(data.get("dependencies"), "dependencies")
    check_dep_table(data.get("dev-dependencies"), "dev-dependencies")
    check_dep_table(data.get("build-dependencies"), "build-dependencies")
    for tgt, tdata in (data.get("target") or {}).items():
        if isinstance(tdata, dict):
            check_dep_table(tdata.get("dependencies"), f"target.{tgt}.dependencies")
            check_dep_table(tdata.get("dev-dependencies"), f"target.{tgt}.dev-dependencies")
            check_dep_table(tdata.get("build-dependencies"), f"target.{tgt}.build-dependencies")

    # Transitive dependency closure check via Cargo.lock
    lock_path = ROOT / "Cargo.lock"
    if lock_path.is_file():
        lock = tomllib.loads(lock_path.read_text(encoding="utf-8"))
        by_name: dict[str, list[list[str]]] = {}
        for pkg in lock.get("package", []):
            deps = [d.split()[0] for d in pkg.get("dependencies", [])]
            by_name.setdefault(pkg["name"], []).append(deps)
        seen: set[str] = set()
        stack = ["fdl_core"]
        while stack:
            cur = stack.pop()
            if cur in seen:
                continue
            seen.add(cur)
            if cur != "fdl_core" and cur.lower().startswith("gpui"):
                errors.append(f"Cargo.lock: fdl_core transitively depends on {cur}")
            for dep_list in by_name.get(cur, ()):
                for d in dep_list:
                    if d not in seen:
                        stack.append(d)

    # Source import scan across crates/core/src
    gpui_import_re = re.compile(r"\b(?:use|extern\s+crate)\s+gpui(?:_[a-z0-9_]+)?\b|\bgpui(?:_[a-z0-9_]+)?::")
    core_src = ROOT / "crates/core/src"
    if core_src.is_dir():
        for p in sorted(core_src.rglob("*.rs")):
            raw = p.read_text(encoding="utf-8", errors="replace")
            if "gpui" not in raw.lower():
                continue
            code, _ = cached_rust_scan(p)
            for idx, line in enumerate(code.splitlines(), 1):
                if gpui_import_re.search(line):
                    rel = p.relative_to(ROOT).as_posix()
                    errors.append(f"{rel}:{idx}: forbidden gpui reference in fdl_core")

    return not errors, errors


def is_brand_allowlisted(rel_posix: str) -> bool:
    if rel_posix.startswith("vendor/"):
        name = Path(rel_posix).name.upper()
        if any(tok in name for tok in ("LICENSE", "LICENCE", "NOTICE", "COPYING", "COPYRIGHT")):
            return True
    return False


def _repo_rel_paths() -> list[str]:
    if shutil.which("git") is not None:
        proc = subprocess.run(
            ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
            cwd=ROOT,
            capture_output=True,
            check=False,
        )
        if proc.returncode == 0:
            out: list[str] = []
            for raw in proc.stdout.decode("utf-8", errors="replace").split("\0"):
                if not raw:
                    continue
                if (ROOT / raw).exists():
                    out.append(raw)
            return out
    rels: list[str] = []
    for p in ROOT.rglob("*"):
        rel = p.relative_to(ROOT)
        if any(part in SKIP_DIRS for part in rel.parts):
            continue
        if p.is_file():
            rels.append(rel.as_posix())
    return sorted(rels)


def gate_brand_hygiene() -> tuple[bool, list[str]]:
    errors: list[str] = []
    for rel in _repo_rel_paths():
        if is_brand_allowlisted(rel):
            continue
        pm = BRAND_RE.search(rel) or SINGULAR_REPO_SLUG_RE.search(rel)
        if pm:
            errors.append(f"{rel}: forbidden brand token '{pm.group(0)}' in path")
            if len(errors) >= 50:
                errors.append("... truncated at 50 hits")
                return False, errors

    pattern = "|".join(re.escape(t) for t in BRAND_TERMS) + "|" + re.escape(SINGULAR_REPO_SLUG)
    if shutil.which("git") is not None:
        proc = subprocess.run(
            ["git", "grep", "-i", "-I", "-n", "-E", "--untracked", pattern],
            cwd=ROOT,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
        )
        if proc.returncode in (0, 1):
            for row in proc.stdout.splitlines():
                rel, sep, rest = row.partition(":")
                if not sep or is_brand_allowlisted(rel):
                    continue
                line_no, _, text = rest.partition(":")
                bm = BRAND_RE.search(text)
                sm = SINGULAR_REPO_SLUG_RE.search(text)
                if bm:
                    errors.append(f"{rel}:{line_no}: forbidden brand token '{bm.group(0)}'")
                elif sm:
                    errors.append(f"{rel}:{line_no}: forbidden singular repo slug '{sm.group(0)}'")
                else:
                    continue
                if len(errors) >= 50:
                    errors.append("... truncated at 50 hits")
                    break
            return not errors, errors

    for rel in _repo_rel_paths():
        if is_brand_allowlisted(rel):
            continue
        p = ROOT / rel
        if p.suffix.lower() in BINARY_SUFFIXES:
            continue
        try:
            txt = p.read_text(encoding="utf-8", errors="ignore")
        except OSError:
            continue
        if not BRAND_RE.search(txt) and not SINGULAR_REPO_SLUG_RE.search(txt):
            continue
        for idx, line in enumerate(txt.splitlines(), 1):
            bm = BRAND_RE.search(line)
            sm = SINGULAR_REPO_SLUG_RE.search(line)
            if bm:
                errors.append(f"{rel}:{idx}: forbidden brand token '{bm.group(0)}'")
            elif sm:
                errors.append(f"{rel}:{idx}: forbidden singular repo slug '{sm.group(0)}'")
            else:
                continue
            if len(errors) >= 50:
                errors.append("... truncated at 50 hits")
                return False, errors
    return not errors, errors


def gate_svg_integrity() -> tuple[bool, list[str]]:
    errors: list[str] = []
    assets_dir = ROOT / "assets"
    icons_dir = assets_dir / "icons"
    editor_icons_dir = assets_dir / "editor-icons"
    excalidraw_dir = icons_dir / "excalidraw"
    lucide_license = editor_icons_dir / "LICENSE-lucide"

    view_box_typo_re = re.compile(r"\bview-box\s*=", re.IGNORECASE)
    lead_comment_re = re.compile(r"<!--(.*?)-->", re.DOTALL)
    viewbox_24_re = re.compile(r'\bviewBox\s*=\s*["\']0\s+0\s+24\s+24["\']')

    if assets_dir.is_dir():
        for p in sorted(assets_dir.rglob("*.svg")):
            rel = p.relative_to(ROOT).as_posix()
            try:
                txt = p.read_text(encoding="utf-8")
            except (OSError, UnicodeDecodeError) as exc:
                errors.append(f"{rel}: read error ({exc})")
                continue
            try:
                root = ET.fromstring(txt)
                tag = root.tag.rsplit("}", 1)[-1].lower()
                if tag != "svg":
                    errors.append(f"{rel}: root element is <{tag}>, expected <svg>")
            except ET.ParseError as exc:
                errors.append(f"{rel}: invalid XML ({exc})")
                continue

            if view_box_typo_re.search(txt):
                errors.append(f"{rel}: invalid SVG attribute 'view-box' (use 'viewBox')")

            lead = txt.lstrip("\ufeff \t\r\n")
            cm = lead_comment_re.match(lead)
            comment = cm.group(1) if cm else ""

            parent = p.parent
            if parent == icons_dir:
                if not cm or "mit" not in comment.lower():
                    errors.append(f"{rel}: missing leading MIT provenance comment")
            elif parent == excalidraw_dir:
                if not cm:
                    errors.append(f"{rel}: missing leading provenance comment")
            elif parent == editor_icons_dir:
                has_header = bool(cm and ("mit" in comment.lower() or "lucide" in comment.lower()))
                is_lucide_24 = bool(viewbox_24_re.search(txt)) and lucide_license.is_file()
                if not has_header and not is_lucide_24:
                    errors.append(
                        f"{rel}: missing MIT/Lucide provenance comment (or 24x24 Lucide icon with LICENSE-lucide)"
                    )

    # Confirm no legacy forbidden icon license file exists anywhere in tracked/repo tree
    for p in git_tracked_files():
        if p.name.lower().startswith(FORBIDDEN_LICENSE_PREFIX):
            errors.append(f"{p.relative_to(ROOT).as_posix()}: forbidden legacy license file")
    if assets_dir.is_dir():
        for p in assets_dir.rglob("*"):
            if p.is_file() and p.name.lower().startswith(FORBIDDEN_LICENSE_PREFIX):
                rel = p.relative_to(ROOT).as_posix()
                msg = f"{rel}: forbidden legacy license file"
                if msg not in errors:
                    errors.append(msg)

    return not errors, errors


def gate_rs_comment_policy(warn_only: bool = False) -> tuple[bool, list[str]]:
    findings: list[str] = []
    for p in iter_first_party_rs():
        _, comments = cached_rust_scan(p)
        if comments:
            rel = p.relative_to(ROOT).as_posix()
            for line_no, snippet in comments[:5]:
                findings.append(f"{rel}:{line_no}: comment ({snippet})")
            if len(comments) > 5:
                findings.append(f"{rel}: ... +{len(comments) - 5} more comment(s)")
    if warn_only:
        return True, findings
    return not findings, findings


_JSONC_TOK_RE = re.compile(
    r'"(?:\\.|[^"\\])*"'       # 1. JSON string literal (keep verbatim)
    r"|//[^\n]*"               # 2. line comment (strip)
    r"|/\*.*?\*/",             # 3. block comment (strip, preserving newlines)
    re.DOTALL,
)


def strip_jsonc_comments(text: str) -> str:
    """Strip // and /* */ comments from JSONC outside string literals while preserving line numbers."""
    def repl(m: re.Match[str]) -> str:
        tok = m.group(0)
        if tok.startswith('"'):
            return tok
        return "\n" * tok.count("\n")

    return _JSONC_TOK_RE.sub(repl, text)


def gate_config_syntax() -> tuple[bool, list[str]]:
    errors: list[str] = []
    files = list(git_tracked_files())
    # Include untracked new scripts/configs in standard first-party dirs as well
    extra_dirs = (ROOT / "scripts", ROOT / "tools", ROOT / "packaging", ROOT / ".github", ROOT / "cloud")
    seen: set[Path] = set(files)
    for d in extra_dirs:
        if d.is_dir():
            for p in d.rglob("*"):
                if any(part in SKIP_DIRS for part in p.relative_to(ROOT).parts):
                    continue
                if p.is_file() and p not in seen:
                    files.append(p)
                    seen.add(p)
    for top_name in ("Cargo.toml", "clippy.toml", "deny.toml", "rust-toolchain.toml"):
        p = ROOT / top_name
        if p.is_file() and p not in seen:
            files.append(p)
            seen.add(p)

    shell_jobs: list[tuple[str, str, Path]] = []

    for p in sorted(files):
        rel = p.relative_to(ROOT).as_posix()
        parts = p.relative_to(ROOT).parts
        if any(part in SKIP_DIRS for part in parts) or (parts and parts[0] == "vendor"):
            continue
        suf = p.suffix.lower()

        if suf == ".toml":
            try:
                tomllib.loads(p.read_text(encoding="utf-8"))
            except (tomllib.TOMLDecodeError, OSError, UnicodeDecodeError) as exc:
                errors.append(f"{rel}: TOML parse error ({exc})")

        elif suf == ".json":
            try:
                json.loads(p.read_text(encoding="utf-8"))
            except (json.JSONDecodeError, OSError, UnicodeDecodeError) as exc:
                errors.append(f"{rel}: JSON parse error ({exc})")

        elif suf == ".jsonc":
            try:
                json.loads(strip_jsonc_comments(p.read_text(encoding="utf-8")))
            except (json.JSONDecodeError, OSError, UnicodeDecodeError) as exc:
                errors.append(f"{rel}: JSONC parse error ({exc})")

        elif suf == ".py":
            try:
                ast.parse(p.read_text(encoding="utf-8"), filename=rel)
            except SyntaxError as exc:
                errors.append(f"{rel}:{exc.lineno}: Python syntax error ({exc.msg})")

        elif suf == ".sh" or (len(parts) >= 3 and parts[0] == "scripts" and parts[1] == "hooks"):
            if sys.platform == "win32":
                continue
            try:
                first_line = p.read_text(encoding="utf-8", errors="ignore").splitlines()[:1]
            except OSError:
                continue
            shebang = first_line[0] if first_line else ""
            if "zsh" in shebang:
                shell = "zsh"
            elif "bash" in shebang:
                shell = "bash"
            else:
                shell = "sh"
            if shutil.which(shell) is None:
                continue
            shell_jobs.append((rel, shell, p))

    if shell_jobs:
        def check_shell(job: tuple[str, str, Path]) -> str | None:
            rel, shell, path = job
            proc = subprocess.run([shell, "-n", str(path)], capture_output=True, text=True, encoding="utf-8", errors="replace", check=False)
            if proc.returncode != 0:
                msg = (proc.stderr or proc.stdout).strip().splitlines()[0]
                return f"{rel}: {shell} -n failed ({msg})"
            return None

        with ThreadPoolExecutor(max_workers=min(8, len(shell_jobs))) as pool:
            for err in pool.map(check_shell, shell_jobs):
                if err:
                    errors.append(err)

    return not errors, errors


# Allowed low-level environment/window hooks inside src/design/ (not legacy UI components or palettes).
ALLOWED_DESIGN_THEME_HELPERS = {
    "dark",
    "with_dark",
    "rgbaf",
    "ui_family",
    "windows_build",
}

# Fully migrated pure-chrome modules that must never regress to legacy Theme:: tokens.
PURE_CHROME_FILES = {
    "src/docmenu.rs",
    "src/docinfo.rs",
    "src/modes.rs",
    "src/transfer.rs",
}

# Ratchet allowlist for legacy craft:: tokens (document body / legacy helpers only).
ALLOWED_CRAFT_FILES = {
    "src/devtools.rs",
    "src/editor/button.rs",
    "src/editor/countdown.rs",
    "src/editor/file.rs",
    "src/editor/grid.rs",
    "src/editor/image.rs",
    "src/editor/reminder.rs",
    "src/editor/render.rs",
    "src/editor/text.rs",
    "src/feishu_theme.rs",
    "src/folder_card.rs",
    "src/folder_page.rs",
    "src/html.rs",
    "src/table/style.rs",
    "src/theme.rs",
    "src/ui.rs",
}

# Allowed direct core.block_mut() leaf-property view modules (all structural edits go through Core).
ALLOWED_BLOCK_MUT_FILES = {
    "src/editor/caption.rs",
    "src/editor/countdown.rs",
    "src/editor/image.rs",
    "src/editor/render.rs",
    "src/editor/view.rs",
}

# Non-widget helper/enum re-exports in src/design/mod.rs excluded from gallery coverage.
GALLERY_EXEMPT_EXPORTS = {
    "Align",
    "ButtonSize",
    "ButtonVariant",
    "DialogFocus",
    "FieldSize",
    "ScrollBar",
    "ToastTone",
    "ToggleSize",
}

# Gallery pages may exercise these design components via their table::style wrapper functions.
GALLERY_WRAPPER_ALIASES = {
    "Checkbox": "checkbox",
    "Swatch": "swatch",
}


def gate_design_ratchet() -> tuple[bool, list[str]]:
    errors: list[str] = []
    src_dir = ROOT / "src"
    if not src_dir.is_dir():
        return True, []

    banned_global_re = re.compile(
        r"\bui::(?:popover|menu_row)\b"
        r"|\btheme::shadow_(?:button|menu|panel|dialog|s4_down)\b"
    )
    banned_design_re = re.compile(
        r"\b(?:crate::)?(?:feishu_theme|editor_theme)\b"
        r"|\b(?:crate::theme::|theme::)?craft::"
        r"|\bui::(?:popover|menu_row)\b"
    )
    theme_path_re = re.compile(r"\bcrate::theme::([A-Za-z_][A-Za-z0-9_]*|\{[^}]+\})")
    raw_color_re = re.compile(r"\b0x[0-9a-fA-F]{6}\b|\brgb\s*\(|\brgba\s*\(|\brgbaf\s*\(")
    theme_use_re = re.compile(r"\bTheme::")
    craft_re = re.compile(r"\bcraft::")
    cursor_pointer_re = re.compile(r"\.cursor_pointer\s*\(")

    for p in iter_src_rs():
        rel = p.relative_to(ROOT).as_posix()
        is_design = rel.startswith("src/design/")
        is_pure_chrome = rel in PURE_CHROME_FILES or rel.startswith("src/board/chrome/")
        raw = cached_read_text(p)

        needs_scan = (
            is_design
            or is_pure_chrome
            or "cursor_pointer" in raw
            or ("craft::" in raw and rel not in ALLOWED_CRAFT_FILES)
            or bool(banned_global_re.search(raw))
        )
        if not needs_scan:
            continue

        code = cached_rust_code(p)
        prod = strip_cfg_test(code)

        for idx, line in enumerate(prod.splitlines(), 1):
            m = banned_global_re.search(line)
            if m:
                errors.append(f"{rel}:{idx}: deleted legacy UI API '{m.group(0)}'")

            if cursor_pointer_re.search(line):
                errors.append(f"{rel}:{idx}: use .cursor_control() instead of .cursor_pointer()")

            if rel not in ALLOWED_CRAFT_FILES and craft_re.search(line):
                errors.append(f"{rel}:{idx}: forbidden legacy craft:: token outside allowlist")

            if is_pure_chrome and theme_use_re.search(line):
                errors.append(f"{rel}:{idx}: forbidden legacy Theme:: reference in migrated chrome module")

            if not is_design:
                continue

            if rel != "src/design/mod.rs":
                cm = raw_color_re.search(line)
                if cm:
                    errors.append(
                        f"{rel}:{idx}: raw color constructor '{cm.group(0)}' in src/design/ component (define token in mod.rs)"
                    )

            dm = banned_design_re.search(line)
            if dm:
                errors.append(f"{rel}:{idx}: forbidden legacy theme/UI reference '{dm.group(0)}' in src/design/")

            for tm in theme_path_re.finditer(line):
                target = tm.group(1)
                if target.startswith("{"):
                    items = [x.strip().split(" as ")[0].strip() for x in target[1:-1].split(",") if x.strip()]
                else:
                    items = [target]
                for item in items:
                    if item in ALLOWED_DESIGN_THEME_HELPERS:
                        continue
                    # Only src/design/mod.rs may bridge color::background() -> Theme::bg_body().
                    if item == "Theme" and rel == "src/design/mod.rs" and "crate::theme::Theme::bg_body()" in line:
                        continue
                    errors.append(
                        f"{rel}:{idx}: forbidden crate::theme::{item} import/use in src/design/"
                    )

    # Verify design::G radius fields derive from R (or fixed checkbox_r = 4. / radius::PILL).
    design_mod = src_dir / "design" / "mod.rs"
    if design_mod.is_file():
        mod_code = cached_rust_code(design_mod)
        gm = re.search(r"pub\s+const\s+G\s*:\s*Geo\s*=\s*Geo\s*\{([^}]+)\};", mod_code, re.DOTALL)
        if not gm:
            errors.append("src/design/mod.rs: missing pub const G: Geo definition")
        else:
            valid_r_re = re.compile(r"^(?:R(?:\s*[+-]\s*\d+(?:\.\d*)?)?|radius::PILL|4\.0?)$")
            for field, val in re.findall(r"\b(\w+_r)\s*:\s*([^,\n]+)", gm.group(1)):
                v = val.strip()
                if not valid_r_re.match(v):
                    errors.append(
                        f"src/design/mod.rs: G.{field} = '{v}' must derive from R (or radius::PILL / 4.)"
                    )

    return not errors, errors


def gate_committed_doc_boundary() -> tuple[bool, list[str]]:
    errors: list[str] = []
    src_dir = ROOT / "src"
    if not src_dir.is_dir():
        return True, []

    raw_doc_re = re.compile(r"\.core\.doc\b")
    sink_re = re.compile(
        r"\b(?:save_editor|save_now|save_editor_naming_later|save_editor_naming_later_since"
        r"|recover_later|keep_unsaved|markdown::export|html::render|write_file)\b"
    )

    for rel in (
        "src/transfer.rs",
        "src/html.rs",
        "src/printing.rs",
        "src/docinfo.rs",
        "src/docmenu.rs",
        "src/templates.rs",
        "src/folder_zip.rs",
        "src/app_backup.rs",
    ):
        p = ROOT / rel
        if not p.is_file():
            continue
        prod = strip_cfg_test(cached_rust_code(p))
        for idx, line in enumerate(prod.splitlines(), 1):
            if raw_doc_re.search(line):
                errors.append(f"{rel}:{idx}: use core.committed_doc() instead of raw core.doc in export/stats/save path")

    for rel, fn_name in (("src/table/notes.rs", "save"),):
        p = ROOT / rel
        if not p.is_file():
            continue
        prod = strip_cfg_test(cached_rust_code(p))
        extracted = extract_fn_body(prod, fn_name)
        if extracted is None:
            continue
        start_line, body = extracted
        for off, line in enumerate(body.splitlines()):
            if raw_doc_re.search(line):
                errors.append(
                    f"{rel}:{start_line + off}: fn {fn_name} must use core.committed_doc() instead of raw core.doc"
                )

    for p in iter_src_rs():
        raw = cached_read_text(p)
        if "core.doc" not in raw or not sink_re.search(raw):
            continue
        rel = p.relative_to(ROOT).as_posix()
        prod = strip_cfg_test(cached_rust_code(p))
        for idx, line in enumerate(prod.splitlines(), 1):
            if raw_doc_re.search(line) and sink_re.search(line):
                errors.append(f"{rel}:{idx}: raw core.doc passed to persistence/export sink (use committed_doc())")

    return not errors, errors


def gate_guides_hygiene() -> tuple[bool, list[str]]:
    errors: list[str] = []
    guides_src = ROOT / "shared-mock" / "guides" / "src"
    guides_zh = guides_src / "zh"

    if guides_src.is_dir() and guides_zh.is_dir():
        en_files = {
            p.relative_to(guides_src).as_posix()
            for p in guides_src.rglob("*")
            if p.is_file()
            and not p.name.startswith(".")
            and p.relative_to(guides_src).parts[0] != "zh"
        }
        zh_files = {
            p.relative_to(guides_zh).as_posix()
            for p in guides_zh.rglob("*")
            if p.is_file() and not p.name.startswith(".")
        }
        for missing in sorted(en_files - zh_files):
            errors.append(f"shared-mock/guides/src/zh/{missing}: missing Chinese counterpart for EN guide")
        for extra in sorted(zh_files - en_files):
            errors.append(f"shared-mock/guides/src/{extra}: missing English counterpart for ZH guide")

    emoji_re = re.compile(r"[\U0001F300-\U0001FAFF\u2600-\u27BF]")
    xml_title_re = re.compile(r"<title[^>]*>(.*?)</title>", re.DOTALL)

    for sub in ("shared-mock/guides/src", "shared-mock/library", "shared-mock/library-zh"):
        base = ROOT / sub
        if not base.is_dir():
            continue
        for p in sorted(base.rglob("*")):
            if not p.is_file():
                continue
            rel_parts = p.relative_to(base).parts
            if any(part.startswith(".") for part in rel_parts):
                continue
            rel = p.relative_to(ROOT).as_posix()
            if emoji_re.search(p.name):
                errors.append(f"{rel}: emoji forbidden in guide filename")
            if p.suffix == ".xml":
                txt = p.read_text(encoding="utf-8", errors="ignore")
                m = xml_title_re.search(txt)
                if m and emoji_re.search(m.group(1)):
                    errors.append(f"{rel}: emoji forbidden in guide <title>")
            elif p.suffix == ".md":
                for idx, line in enumerate(p.read_text(encoding="utf-8", errors="ignore").splitlines(), 1):
                    if line.startswith("# ") and emoji_re.search(line):
                        errors.append(f"{rel}:{idx}: emoji forbidden in guide H1 title")

    return not errors, errors


def gate_secret_and_userdata_hygiene() -> tuple[bool, list[str]]:
    errors: list[str] = []
    forbidden_exts = {".key", ".pem", ".p12", ".pfx", ".jks", ".keystore"}
    forbidden_names = {".env", ".env.local", "id_rsa", "id_ed25519"}

    for p in git_tracked_files():
        rel = p.relative_to(ROOT).as_posix()
        if p.suffix.lower() in forbidden_exts or p.name in forbidden_names:
            errors.append(f"{rel}: forbidden secret/key/certificate file tracked in git")

    # Scan tracked non-binary files for PEM private-key blocks (build pattern dynamically so lint.py has no literal match).
    pem_pattern = "-" * 5 + r"BEGIN [A-Z0-9 ]*PRIVATE KEY" + "-" * 5
    pem_key_re = re.compile(pem_pattern)
    pem_helper_files = {"cloud/api/src/apple.ts", "cloud/selfhost/worker.js"}

    pem_body_re = re.compile(pem_pattern + r"[\r\n]+[A-Za-z0-9+/=]{32,}")

    def is_pem_helper_line(rel: str, line_no: int, line_text: str) -> bool:
        if rel not in pem_helper_files:
            return False
        try:
            return pem_body_re.search(cached_read_text(ROOT / rel)) is None
        except OSError:
            return False

    pem_scanned_via_git = False
    if shutil.which("git") is not None:
        proc = subprocess.run(
            ["git", "grep", "-n", "-I", "-E", "-e", pem_pattern],
            cwd=ROOT,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
        )
        if proc.returncode in (0, 1):
            pem_scanned_via_git = True
            for row in proc.stdout.splitlines():
                rel, sep, rest = row.partition(":")
                if not sep or rel == "scripts/lint.py" or Path(rel).suffix.lower() in BINARY_SUFFIXES:
                    continue
                line_no_s, _, line_text = rest.partition(":")
                try:
                    line_no = int(line_no_s)
                except ValueError:
                    line_no = 0
                m = pem_key_re.search(line_text)
                if m and not is_pem_helper_line(rel, line_no, line_text):
                    errors.append(f"{rel}:{line_no}: forbidden PEM private key material '{m.group(0)}'")

    if not pem_scanned_via_git:
        for p in git_tracked_files():
            rel = p.relative_to(ROOT).as_posix()
            if rel == "scripts/lint.py" or p.suffix.lower() in BINARY_SUFFIXES:
                continue
            try:
                txt = p.read_text(encoding="utf-8", errors="ignore")
            except OSError:
                continue
            if not pem_key_re.search(txt):
                continue
            for idx, line in enumerate(txt.splitlines(), 1):
                m = pem_key_re.search(line)
                if m and not is_pem_helper_line(rel, idx, line):
                    errors.append(f"{rel}:{idx}: forbidden PEM private key material '{m.group(0)}'")

    # Build path regex dynamically so lint.py itself never trips literal scans.
    real_lib_pat = re.compile(
        r"Documents/Oh" + r" My Note" + r"|/Users/[A-Za-z0-9_-]+"
    )
    scan_roots = (
        ROOT / "tests",
        ROOT / "crates" / "core" / "tests",
        ROOT / "crates" / "cli" / "tests",
        ROOT / "tools" / "harness",
        ROOT / "tools" / "perf",
        ROOT / "scripts",
    )
    allow_rel = {"scripts/preview.sh", "scripts/lint.py"}

    for base in scan_roots:
        if not base.is_dir():
            continue
        for p in sorted(base.rglob("*")):
            if not p.is_file():
                continue
            rel = p.relative_to(ROOT).as_posix()
            if rel in allow_rel or any(part in SKIP_DIRS for part in p.relative_to(ROOT).parts):
                continue
            suf = p.suffix.lower()
            if suf in BINARY_SUFFIXES or suf == ".md":
                continue
            try:
                txt = p.read_text(encoding="utf-8", errors="ignore")
            except OSError:
                continue
            if not real_lib_pat.search(txt):
                continue
            for idx, line in enumerate(txt.splitlines(), 1):
                m = real_lib_pat.search(line)
                if m:
                    errors.append(f"{rel}:{idx}: hardcoded user/library path '{m.group(0)}' (use OH_MY_NOTES_HOME / temp dir)")

    return not errors, errors


def gate_core_edit_and_privacy_boundaries() -> tuple[bool, list[str]]:
    errors: list[str] = []
    src_dir = ROOT / "src"
    if not src_dir.is_dir():
        return True, []

    block_mut_re = re.compile(r"\.block_mut\s*\(")
    for p in iter_src_rs():
        rel = p.relative_to(ROOT).as_posix()
        if rel in ALLOWED_BLOCK_MUT_FILES:
            continue
        raw = cached_read_text(p)
        if "block_mut" not in raw:
            continue
        prod = strip_cfg_test(cached_rust_code(p))
        for idx, line in enumerate(prod.splitlines(), 1):
            if block_mut_re.search(line):
                errors.append(
                    f"{rel}:{idx}: direct block_mut() outside allowlisted leaf-property modules (route structural edits through Core)"
                )

    crash_rs = src_dir / "crash.rs"
    if crash_rs.is_file():
        # Strip #[cfg(test)] on raw text too so literal URLs in prod strings are caught.
        raw_crash = crash_rs.read_text(encoding="utf-8", errors="replace")
        prod_raw = raw_crash.split("#[cfg(test)]", 1)[0]
        net_re = re.compile(r"\b(?:ureq|curl|reqwest|TcpStream|HttpClient)\b|https?://")
        for idx, line in enumerate(prod_raw.splitlines(), 1):
            m = net_re.search(line)
            if m:
                errors.append(f"src/crash.rs:{idx}: forbidden network reference '{m.group(0)}' in local-only crash handler")

    # Root Cargo.toml must never set panic = "abort" (KaTeX/Mermaid/JPEG decoding rely on catch_unwind).
    root_cargo = ROOT / "Cargo.toml"
    if root_cargo.is_file():
        cdata = tomllib.loads(root_cargo.read_text(encoding="utf-8"))
        for prof_name, prof_cfg in (cdata.get("profile") or {}).items():
            if isinstance(prof_cfg, dict) and prof_cfg.get("panic") == "abort":
                errors.append(
                    f"Cargo.toml: [profile.{prof_name}] must not set panic = \"abort\" (breaks catch_unwind)"
                )

    # Release bundle must register ohmynotes + ohmynote URL schemes.
    release_sh = ROOT / "scripts" / "release.sh"
    if release_sh.is_file():
        rel_txt = release_sh.read_text(encoding="utf-8", errors="replace")
        if "CFBundleURLTypes" not in rel_txt or "<string>ohmynotes</string>" not in rel_txt or "<string>ohmynote</string>" not in rel_txt:
            errors.append("scripts/release.sh: Info.plist must declare CFBundleURLTypes for ohmynotes and ohmynote")

    # CLI must carry zero telemetry endpoints or usage.rs phone-home module.
    cli_src = ROOT / "crates" / "cli" / "src"
    if cli_src.is_dir():
        if (cli_src / "usage.rs").exists():
            errors.append("crates/cli/src/usage.rs: forbidden CLI telemetry module")
        cli_tel_re = re.compile(r"telemetry\.|stats\.ohmynote|\bmod\s+usage\b", re.IGNORECASE)
        for p in sorted(cli_src.rglob("*.rs")):
            rel = p.relative_to(ROOT).as_posix()
            raw = p.read_text(encoding="utf-8", errors="replace")
            if not cli_tel_re.search(raw):
                continue
            for idx, line in enumerate(raw.splitlines(), 1):
                m = cli_tel_re.search(line)
                if m:
                    errors.append(f"{rel}:{idx}: forbidden CLI telemetry reference '{m.group(0)}'")

    return not errors, errors


def gate_web_clipper_security() -> tuple[bool, list[str]]:
    errors: list[str] = []
    rel = "integrations/web-clipper/manifest.json"
    p = ROOT / rel
    if not p.is_file():
        return False, [f"missing {rel}"]

    try:
        data = json.loads(p.read_text(encoding="utf-8"))
    except (json.JSONDecodeError, OSError, UnicodeDecodeError) as exc:
        return False, [f"{rel}: JSON parse error ({exc})"]

    if not isinstance(data, dict):
        return False, [f"{rel}: manifest root must be a JSON object"]

    mv = data.get("manifest_version")
    if type(mv) is not int or mv != 3:
        errors.append(f"{rel}: manifest_version must be 3 (got {mv!r})")

    for forbidden_key in ("background", "host_permissions", "content_scripts"):
        if forbidden_key in data:
            errors.append(f"{rel}: forbidden MV3 key '{forbidden_key}'")

    allowed_perms = {"activeTab", "scripting", "clipboardWrite"}
    perms = data.get("permissions", [])
    if not isinstance(perms, list) or not all(isinstance(x, str) for x in perms):
        errors.append(f"{rel}: 'permissions' must be a list of strings")
    else:
        disallowed = sorted(set(perms) - allowed_perms)
        if disallowed:
            errors.append(
                f"{rel}: disallowed permissions {disallowed} (allowed: {sorted(allowed_perms)})"
            )

    return not errors, errors


def gate_gallery_coverage() -> tuple[bool, list[str]]:
    errors: list[str] = []
    design_mod = ROOT / "src" / "design" / "mod.rs"
    gallery_dir = ROOT / "src" / "gallery"
    if not design_mod.is_file() or not gallery_dir.is_dir():
        return True, []

    mod_code = cached_rust_code(design_mod)
    exports: list[str] = []
    for grp, single in re.findall(r"\bpub\s+use\s+\w+::(?:\{([^}]+)\}|(\w+))\s*;", mod_code):
        if grp:
            for item in grp.split(","):
                name = item.strip().split(" as ")[-1].strip()
                if name:
                    exports.append(name)
        elif single:
            exports.append(single.strip())

    components = sorted(
        {
            name
            for name in exports
            if name and name[0].isupper() and name not in GALLERY_EXEMPT_EXPORTS
        }
    )
    gallery_code = "\n".join(
        cached_rust_code(p) for p in sorted(gallery_dir.rglob("*.rs"))
    )
    for comp in components:
        alias = GALLERY_WRAPPER_ALIASES.get(comp)
        pat = rf"\b(?:{re.escape(comp)}|{re.escape(alias)})\b" if alias else rf"\b{re.escape(comp)}\b"
        if not re.search(pat, gallery_code):
            errors.append(f"src/gallery/: missing live demo for design component '{comp}'")

    return not errors, errors


def gate_harness_safety() -> tuple[bool, list[str]]:
    errors: list[str] = []
    harness_dir = ROOT / "tools" / "harness"
    if not harness_dir.is_dir():
        return True, []

    unsafe_cmd_re = re.compile(r"^\s*(activate|open)\b")
    for p in sorted(harness_dir.rglob("*.txt")):
        rel = p.relative_to(ROOT).as_posix()
        for idx, line in enumerate(p.read_text(encoding="utf-8", errors="ignore").splitlines(), 1):
            m = unsafe_cmd_re.match(line)
            if m:
                errors.append(f"{rel}:{idx}: unsafe harness command '{m.group(1)}' (use 'pick')")

    return not errors, errors


def gate_doc_links() -> tuple[bool, list[str]]:
    errors: list[str] = []
    skip_prefixes = ("vendor/", "shared-mock/", "crates/core/tests/fixtures/", "tests/fixtures/")
    removed_docs = {"agents.md", "claude.md", "third_party.md"}
    md_files: list[Path] = []
    for rel in sorted(_repo_rel_paths()):
        if not rel.lower().endswith(".md"):
            continue
        if rel.startswith(skip_prefixes):
            continue
        p = ROOT / rel
        if p.is_file():
            md_files.append(p)

    link_re = re.compile(r"!?\[[^\]]*\]\(([^)\n]+)\)")
    inline_code_re = re.compile(r"`[^`\n]*`")
    scheme_re = re.compile(r"^[A-Za-z][A-Za-z0-9+.-]*:")

    for p in md_files:
        rel = p.relative_to(ROOT).as_posix()
        in_fence = False
        for idx, line in enumerate(p.read_text(encoding="utf-8", errors="ignore").splitlines(), 1):
            stripped = line.lstrip()
            if stripped.startswith("```") or stripped.startswith("~~~"):
                in_fence = not in_fence
                continue
            if in_fence:
                continue
            clean = inline_code_re.sub("", line)
            for m in link_re.finditer(clean):
                raw = m.group(1).strip()
                if raw.startswith("<") and ">" in raw:
                    target = raw[1:raw.index(">")]
                else:
                    target = raw.split()[0] if raw else ""
                if not target or target.startswith("#") or target.startswith("//"):
                    continue
                target_path = urllib.parse.unquote(target.split("#", 1)[0].split("?", 1)[0])
                if not target_path:
                    continue
                if Path(target_path).name.lower() in removed_docs:
                    errors.append(f"{rel}:{idx}: link to removed doc '{target}'")
                    continue
                if scheme_re.match(target):
                    continue
                resolved = (p.parent / target_path).resolve()
                if not resolved.exists():
                    errors.append(f"{rel}:{idx}: broken relative link '{target}'")

    return not errors, errors


def main() -> int:
    ap = argparse.ArgumentParser(description="Oh My Notes static hygiene & boundary gate")
    ap.add_argument("--json", action="store_true", help="emit machine-readable JSON report")
    ap.add_argument("--warn-comments", action="store_true", help="report .rs comments as warnings without failing")
    ap.add_argument("--gate", action="append", default=[], help="run only specified gate(s)")
    args = ap.parse_args()

    gates = [
        ("version-lockstep", gate_version_lockstep),
        ("core-boundary", gate_core_boundary),
        ("brand-hygiene", gate_brand_hygiene),
        ("svg-integrity", gate_svg_integrity),
        ("rs-comment-policy", lambda: gate_rs_comment_policy(warn_only=args.warn_comments)),
        ("config-syntax", gate_config_syntax),
        ("design-ratchet", gate_design_ratchet),
        ("committed-doc-boundary", gate_committed_doc_boundary),
        ("guides-hygiene", gate_guides_hygiene),
        ("secret-userdata-hygiene", gate_secret_and_userdata_hygiene),
        ("core-edit-privacy", gate_core_edit_and_privacy_boundaries),
        ("web-clipper-security", gate_web_clipper_security),
        ("gallery-coverage", gate_gallery_coverage),
        ("harness-safety", gate_harness_safety),
        ("doc-links", gate_doc_links),
    ]

    selected = set(args.gate)
    if selected:
        unknown = selected - {name for name, _ in gates}
        if unknown:
            print(f"unknown gate(s): {', '.join(sorted(unknown))}", file=sys.stderr)
            return 2
        gates = [(name, fn) for name, fn in gates if name in selected]

    t_all = time.monotonic()

    # Pre-warm tracked file list and src/*.rs list once so parallel gates share caches without contention.
    git_tracked_files()
    iter_src_rs()

    def run_gate(item: tuple[str, object]) -> dict:
        name, fn = item
        t0 = time.monotonic()
        ok, details = fn()  # type: ignore[operator]
        ms = round((time.monotonic() - t0) * 1000.0, 1)
        return {"gate": name, "ok": ok, "ms": ms, "details": details}

    # Schedule slower gates first so wall time stays bounded by the slowest single gate.
    ordered_idx = sorted(range(len(gates)), key=lambda i: 0 if gates[i][0] in ("config-syntax", "rs-comment-policy", "svg-integrity") else 1)
    ordered_gates = [gates[i] for i in ordered_idx]
    with ThreadPoolExecutor(max_workers=min(8, len(ordered_gates))) as pool:
        ordered_results = list(pool.map(run_gate, ordered_gates))
    by_name = {r["gate"]: r for r in ordered_results}
    results = [by_name[name] for name, _ in gates]

    all_ok = all(r["ok"] for r in results)
    total_ms = round((time.monotonic() - t_all) * 1000.0, 1)

    if args.json:
        print(json.dumps({"ok": all_ok, "elapsed_ms": total_ms, "gates": results}, indent=2))
    else:
        for r in results:
            status = "PASS" if r["ok"] else "FAIL"
            warn_tag = " (warn)" if r["ok"] and r["details"] else ""
            print(f"  [{status}{warn_tag}] {r['gate']:24s} ({r['ms']:6.1f} ms)")
            for d in r["details"]:
                print(f"           - {d}")
        summary = "ALL GATES PASSED" if all_ok else "LINT FAILED"
        print(f"{summary} ({len(results)} gates in {total_ms:.1f} ms)")

    return 0 if all_ok else 1


if __name__ == "__main__":
    sys.exit(main())
