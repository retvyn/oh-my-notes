pub const LANGS: &[(&str, &str, &[&str])] = &[
    ("Plain Text", "plaintext", &["plain", "text", "txt"]),
    ("ABAP", "abap", &[]),
    ("Ada", "ada", &[]),
    ("Apache", "apache", &[]),
    ("Apex", "apex", &[]),
    ("Assembly language", "assembly", &["asm", "nasm", "s", "x86", "arm", "arm64", "riscv"]),
    ("Bash", "bash", &["ash", "csh", "sh", "tcsh", "zsh", "shellscript", "console"]),
    ("C#", "csharp", &["cs", "dotnet"]),
    ("C++", "cpp", &["cc", "hh", "cxx", "hpp", "hxx"]),
    ("C", "c", &["h"]),
    ("CMake", "cmake", &[]),
    ("COBOL", "cobol", &[]),
    ("CSS", "css", &["less"]),
    ("CoffeeScript", "coffeescript", &["coffee"]),
    ("D", "d", &[]),
    ("Dart", "dart", &[]),
    ("Delphi", "delphi", &["dfm", "dpr", "pas", "pascal"]),
    ("Diff", "diff", &["patch"]),
    ("Django", "django", &["jinja", "jinja2"]),
    ("Dockerfile", "dockerfile", &["docker"]),
    ("Erlang", "erlang", &["erl"]),
    ("Fortran", "fortran", &["f90", "f95"]),
    ("Gherkin", "gherkin", &["cucumber"]),
    ("Go", "go", &["golang"]),
    ("GraphQL", "graphql", &["gql"]),
    ("Groovy", "groovy", &[]),
    ("HTML", "html", &["htm", "xhtml", "vue", "svelte"]),
    ("HTMLBars", "htmlbars", &["hbs", "handlebars"]),
    ("HTTP", "http", &["https"]),
    ("Haskell", "haskell", &["hs"]),
    ("JSON", "json", &["jsonc", "json5", "jsonl", "ndjson"]),
    ("Java", "java", &["jsp"]),
    ("JavaScript", "javascript", &["js", "jsx", "mjs", "cjs", "node", "nodejs"]),
    ("Julia", "julia", &["jl"]),
    ("Kotlin", "kotlin", &["kt", "kts"]),
    ("LaTeX", "latex", &["math", "tex", "bibtex"]),
    ("Lisp", "lisp", &["elisp", "clojure", "clj"]),
    ("Lua", "lua", &[]),
    ("MATLAB", "matlab", &[]),
    ("Makefile", "makefile", &["mak", "mk", "make"]),
    ("Markdown", "markdown", &["md"]),
    ("Mermaid", "mermaid", &["mmd"]),
    ("Nginx", "nginx", &[]),
    ("Objective-C", "objectivec", &["oc", "objc", "m", "mm"]),
    ("OpenGL Shading Language", "glsl", &[]),
    ("PHP", "php", &[]),
    ("Perl", "perl", &["pl", "pm"]),
    ("PowerShell", "powershell", &["ps", "ps1", "pwsh"]),
    ("Prolog", "prolog", &[]),
    ("Properties", "properties", &["env", "dotenv", "conf", "cfg"]),
    ("ProtoBuf", "protobuf", &["proto"]),
    ("Python", "python", &["py", "py3", "python3"]),
    ("R", "r", &[]),
    ("Ruby", "ruby", &["rb"]),
    ("Rust", "rust", &["rs"]),
    ("SAS", "sas", &[]),
    ("SCSS", "scss", &["sass"]),
    ("SQL", "sql", &["mysql", "postgres", "postgresql", "pgsql", "sqlite", "plsql", "tsql"]),
    ("Scala", "scala", &[]),
    ("Scheme", "scheme", &["scm"]),
    ("Shell", "shell", &[]),
    ("Solidity", "solidity", &["sol"]),
    ("Swift", "swift", &[]),
    ("TOML", "toml", &["ini"]),
    ("Thrift", "thrift", &[]),
    ("TypeScript", "typescript", &["ts", "tsx", "mts", "cts"]),
    ("VBScript", "vbscript", &["vbs"]),
    ("VHDL", "vhdl", &[]),
    ("Verilog", "verilog", &["v"]),
    ("Visual Basic", "vb", &["visualbasic"]),
    ("XML", "xml", &["svg", "plist"]),
    ("YAML", "yaml", &["yml"]),
];

pub const PLAIN: &str = "Plain Text";

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace() && *c != '-' && *c != '_').flat_map(char::to_lowercase).collect()
}

pub fn exact(s: &str) -> Option<&'static str> {
    let q = squash(s);
    LANGS
        .iter()
        .find(|(name, token, aliases)| squash(name) == q || *token == q || aliases.contains(&q.as_str()))
        .map(|(name, ..)| *name)
}

pub fn from_token(token: &str) -> String {
    if token.trim().is_empty() {
        return PLAIN.into();
    }
    exact(token).map_or_else(|| token.to_string(), str::to_string)
}

pub fn to_token(name: &str) -> String {
    LANGS.iter().find(|(n, ..)| *n == name).map_or_else(|| name.to_string(), |(_, t, _)| t.to_string())
}

pub fn resolve(s: &str) -> &'static str {
    if squash(s) == "shell" {
        return "Bash";
    }
    if let Some(n) = exact(s) {
        return n;
    }
    let q = squash(s);
    if q.is_empty() {
        return PLAIN;
    }
    if let Some((n, ..)) = LANGS.iter().find(|(n, ..)| squash(n).starts_with(&q)) {
        return n;
    }
    let subseq = |hay: &str| {
        let mut it = hay.chars();
        q.chars().all(|c| it.any(|h| h == c))
    };
    LANGS.iter().find(|(n, ..)| subseq(&squash(n))).map_or(PLAIN, |(n, ..)| n)
}

const DETECT_MAX_BYTES: usize = 8192;
const DETECT_MAX_LINES: usize = 120;

const SHELL_TIER1: &[&str] = &[
    "git", "docker", "docker-compose", "podman", "kubectl", "curl", "wget", "sudo", "apt-get",
    "yum", "dnf", "pacman", "npm", "npx", "pnpm", "yarn", "rustup", "rustc", "pip", "pip3",
    "conda", "python3", "pytest", "mypy", "ruff", "deno", "cmake", "meson", "gcc", "clang",
    "ssh", "scp", "sftp", "rsync", "unzip", "gzip", "gunzip", "mkdir", "rmdir", "rm", "cp",
    "mv", "ln", "ls", "ll", "cd", "pwd", "chmod", "chown", "chgrp", "grep", "egrep", "fgrep",
    "rg", "sed", "awk", "xargs", "wc", "uniq", "sysctl", "systemctl", "journalctl", "launchctl",
    "nginx", "openssl", "jq", "yq", "fzf", "tmux", "nvim", "vim", "gh", "aws", "gcloud",
    "terraform", "ansible", "ffmpeg", "sqlite3", "psql", "mysql", "redis-cli", "mongosh", "nix",
    "mise", "asdf", "nvm", "pyenv", "rbenv", "shopt", "nohup", "pkill", "htop", "ifconfig",
    "netstat", "lsof", "nslookup", "traceroute", "xcode-select", "xcodebuild", "gradle", "mvn",
    "dotnet", "bazel", "wrangler", "vercel", "supabase", "prisma", "uvicorn", "gunicorn", "pm2",
    "crontab", "certbot", "tailscale",
];

const SHELL_TIER2: &[&str] = &[
    "echo", "printf", "export", "unset", "alias", "unalias", "source", "env", "which", "whoami", "cat", "head",
    "tail", "less", "touch", "find", "sort", "cut", "tee", "tr", "diff", "patch", "ps", "kill", "df", "du",
    "free", "uname", "uptime", "make", "go", "python", "ruby", "perl", "php", "java", "bash", "sh", "zsh",
    "set", "eval", "exec", "sleep", "date", "read", "trap", "exit", "local", "declare", "readonly", "shift",
    "open", "pbcopy", "pbpaste", "ping", "zip", "dig", "tar", "cargo", "node", "helm", "bun", "uv", "brew",
    "apt", "poetry", "ninja", "az",
];

const JS_EXPORT_NEXT: &[&str] = &[
    "default", "const", "let", "var", "function", "async", "class", "interface", "type", "enum", "abstract",
    "declare", "namespace", "{", "*",
];

fn bounded_slice(s: &str) -> &str {
    if s.len() <= DETECT_MAX_BYTES {
        return s;
    }
    let mut end = DETECT_MAX_BYTES;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn detect_shebang(first: &str) -> Option<&'static str> {
    let rest = first.strip_prefix("#!")?.trim();
    let lower = rest.to_ascii_lowercase();
    let mut parts = lower.split_whitespace();
    let bin = parts.next()?;
    let cmd = if bin.ends_with("/env") || bin == "env" {
        parts.find(|p| !p.starts_with('-'))?
    } else {
        bin.rsplit('/').next().unwrap_or(bin)
    };
    match cmd {
        "bash" | "sh" | "zsh" | "ash" | "dash" | "ksh" | "csh" | "tcsh" => Some("Bash"),
        "python" | "python3" | "python2" => Some("Python"),
        "node" | "nodejs" | "deno" | "bun" => Some("JavaScript"),
        "ts-node" | "tsx" => Some("TypeScript"),
        "ruby" => Some("Ruby"),
        "perl" => Some("Perl"),
        "php" => Some("PHP"),
        "pwsh" | "powershell" => Some("PowerShell"),
        "lua" => Some("Lua"),
        "rscript" => Some("R"),
        _ => None,
    }
}

fn looks_like_json(trimmed: &str, truncated: bool) -> bool {
    let open = trimmed.as_bytes().first().copied();
    let closed = (open == Some(b'{') && trimmed.ends_with('}'))
        || (open == Some(b'[') && trimmed.ends_with(']'));
    if (!closed && !(truncated && matches!(open, Some(b'{' | b'[')))) || trimmed.len() < 4 {
        return false;
    }
    if trimmed.contains("=>") || trimmed.contains("function ") || trimmed.contains("const ") || trimmed.contains("let ") {
        return false;
    }
    let inner = if closed { trimmed[1..trimmed.len() - 1].trim() } else { trimmed[1..].trim_start() };
    if inner.is_empty() {
        return false;
    }
    if open == Some(b'{') {
        return inner.starts_with('"') && inner.contains("\":");
    }
    inner.starts_with('{') && inner.contains("\":")
}

fn is_diff(lines: &[&str]) -> bool {
    lines.iter().any(|l| l.starts_with("diff --git "))
        || (lines.iter().any(|l| l.starts_with("--- "))
            && lines.iter().any(|l| l.starts_with("+++ "))
            && lines.iter().any(|l| l.starts_with("@@ -")))
}

fn is_mermaid_doc(lines: &[&str]) -> bool {
    const STRICT: &[&str] = &[
        "sequencediagram", "classdiagram", "statediagram", "statediagram-v2", "erdiagram",
        "gitgraph", "quadrantchart", "xychart-beta",
    ];
    let mut active = lines.iter().copied().filter(|l| {
        let t = l.trim();
        !t.is_empty() && !t.starts_with("%%")
    });
    let Some(first_raw) = active.next() else { return false };
    let lower = first_raw.trim().to_ascii_lowercase();
    if STRICT.iter().any(|k| lower == *k || lower.starts_with(&format!("{k} "))) {
        return true;
    }
    if let Some(rest) = lower.strip_prefix("flowchart ").or_else(|| lower.strip_prefix("graph ")) {
        let dir = rest.split_whitespace().next().unwrap_or("");
        return matches!(dir, "td" | "tb" | "bt" | "rl" | "lr");
    }
    let body: Vec<&str> = active.collect();
    if body.is_empty() {
        return false;
    }
    if lower == "pie" || lower == "pie showdata" || lower.starts_with("pie title ") || lower.starts_with("pie showdata title ") {
        return body.iter().any(|l| {
            let t = l.trim().to_ascii_lowercase();
            t.starts_with("title ") || (t.starts_with('"') && t.contains(':'))
        });
    }
    if matches!(lower.as_str(), "gantt" | "timeline" | "journey") {
        return body.iter().any(|l| {
            let t = l.trim().to_ascii_lowercase();
            t.starts_with("title ") || t.starts_with("section ") || t.starts_with("dateformat ") || t.contains(':')
        });
    }
    if lower == "mindmap" {
        return body.iter().any(|l| l.starts_with([' ', '\t']) || l.trim().to_ascii_lowercase().starts_with("root"));
    }
    false
}

fn is_dockerfile(lines: &[&str]) -> bool {
    let first = lines
        .iter()
        .map(|l| l.trim())
        .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("ARG "));
    let Some(from_line) = first else { return false };
    if !from_line.starts_with("FROM ") || from_line.split_whitespace().count() < 2 || from_line.ends_with(';') {
        return false;
    }
    lines.iter().any(|l| {
        let t = l.trim_start();
        ["RUN ", "COPY ", "ADD ", "WORKDIR ", "CMD ", "ENTRYPOINT ", "ENV ", "EXPOSE ", "ARG ", "USER "]
            .iter()
            .any(|k| t.starts_with(k))
    })
}

fn detect_exact_format(trimmed: &str, lines: &[&str], truncated: bool) -> Option<&'static str> {
    if is_diff(lines) {
        return Some("Diff");
    }
    if trimmed.starts_with("<?php") || lines.iter().any(|l| l.trim_start().starts_with("<?php")) {
        return Some("PHP");
    }
    if trimmed.starts_with("<?xml") {
        return Some("XML");
    }
    let low = trimmed.to_ascii_lowercase();
    if low.starts_with("<!doctype html") || low.starts_with("<html") {
        return Some("HTML");
    }
    if is_mermaid_doc(lines) {
        return Some("Mermaid");
    }
    if let Some(first) = lines.first().map(|l| l.trim()) {
        let is_req = ["GET ", "POST ", "PUT ", "DELETE ", "PATCH ", "HEAD ", "OPTIONS "]
            .iter()
            .any(|m| first.starts_with(m) && first.contains(" HTTP/"));
        let is_res = first.starts_with("HTTP/1.") || first.starts_with("HTTP/2 ");
        if (is_req || is_res) && lines.iter().skip(1).any(|l| {
            let t = l.trim();
            t.split_once(':').is_some_and(|(k, _)| !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        }) {
            return Some("HTTP");
        }
    }
    if looks_like_json(trimmed, truncated) {
        return Some("JSON");
    }
    if is_dockerfile(lines) {
        return Some("Dockerfile");
    }
    let latex_hits = ["\\documentclass", "\\begin{", "\\end{", "\\usepackage{", "\\section{", "\\frac{"]
        .iter()
        .filter(|k| trimmed.contains(**k))
        .count();
    if trimmed.contains("\\documentclass")
        || (((trimmed.contains("\\begin{") && trimmed.contains("\\end{")) || latex_hits >= 2)
            && score_markdown(lines, trimmed) == 0)
    {
        return Some("LaTeX");
    }
    None
}

fn is_shell_env_assign(tok: &str) -> bool {
    let Some((k, v)) = tok.split_once('=') else { return false };
    !k.is_empty()
        && k.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !v.starts_with('=')
}

fn has_shell_arg_signal(rest: &str) -> bool {
    rest.contains(" -")
        || rest.starts_with('-')
        || rest.contains("./")
        || rest.contains("~/")
        || rest.contains('/')
        || rest.contains('$')
        || rest.contains('|')
        || rest.contains("&&")
        || rest.contains("||")
        || rest.contains('>')
        || rest.contains('"')
        || rest.contains('\'')
        || rest.contains('=')
        || rest.ends_with('\\')
}

fn looks_like_prose_sentence(rest: &str) -> bool {
    let t = rest.trim();
    if t.is_empty() || has_shell_arg_signal(t) {
        return false;
    }
    let words: Vec<&str> = t.split_whitespace().collect();
    if words.len() >= 4 && (t.ends_with('.') || t.ends_with('?') || t.ends_with('!')) {
        return true;
    }
    const STOP: &[&str] = &["is", "are", "was", "were", "the", "a", "an", "that", "this", "your", "our", "should", "will", "can"];
    words.len() >= 3 && words.iter().filter(|w| STOP.contains(&w.to_ascii_lowercase().as_str())).count() >= 2
}

fn has_known_cli_subcommand(cmd: &str, rest: &str) -> bool {
    let sub = rest.split_whitespace().next().unwrap_or("");
    match cmd {
        "cargo" => matches!(sub, "build" | "test" | "run" | "check" | "clippy" | "fmt" | "add" | "remove" | "install" | "update" | "doc" | "bench" | "clean" | "new" | "init" | "publish" | "tree" | "nextest"),
        "brew" => matches!(sub, "install" | "uninstall" | "upgrade" | "update" | "list" | "info" | "search" | "tap" | "untap" | "services" | "doctor" | "cleanup"),
        "apt" => matches!(sub, "update" | "upgrade" | "install" | "remove" | "purge" | "autoremove" | "search" | "show" | "list"),
        "helm" => matches!(sub, "install" | "upgrade" | "uninstall" | "rollback" | "repo" | "template" | "lint" | "list" | "status" | "search"),
        "bun" => matches!(sub, "run" | "install" | "add" | "remove" | "test" | "build" | "create" | "init" | "x" | "upgrade"),
        "uv" => matches!(sub, "pip" | "venv" | "run" | "sync" | "add" | "remove" | "lock" | "init" | "tool" | "python"),
        "poetry" => matches!(sub, "install" | "add" | "remove" | "run" | "update" | "lock" | "build" | "publish" | "shell" | "env"),
        "node" => sub.ends_with(".js") || sub.ends_with(".mjs") || sub.ends_with(".cjs") || sub.ends_with(".ts"),
        "go" => matches!(sub, "build" | "test" | "run" | "get" | "mod" | "install" | "vet" | "fmt" | "generate" | "env"),
        "make" => matches!(sub, "all" | "build" | "test" | "clean" | "install" | "check" | "release" | "dev" | "lint"),
        _ => false,
    }
}

fn has_shell_path_token(rest: &str) -> bool {
    rest.split_whitespace().any(|tok| {
        let tok = tok.trim_matches(['"', '\'']);
        tok.starts_with("./")
            || tok.starts_with("~/")
            || (tok.starts_with('/') && tok.len() > 1 && !tok.starts_with("//"))
    })
}

fn has_strong_shell_flag(rest: &str) -> bool {
    rest.starts_with('-')
        || rest.contains(" -")
        || rest.contains(" > ")
        || rest.contains(" >> ")
        || rest.contains(" 2>")
        || rest.contains(" &> ")
        || rest.contains('$')
}

fn score_shell_segment(seg: &str, prompted: bool) -> u32 {
    let mut s = seg.trim();
    if s.is_empty() || s.starts_with('#') {
        return 0;
    }
    let mut score = 0u32;
    let mut saw_assign = false;
    while let Some((first, rest)) = s.split_once(char::is_whitespace).or(Some((s, ""))) {
        if is_shell_env_assign(first) {
            saw_assign = true;
            s = rest.trim_start();
            if s.is_empty() {
                let name = first.split_once('=').map_or("", |(k, _)| k);
                if name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') || first.contains('$') || first.contains('/') {
                    score += 3;
                } else {
                    score += 1;
                }
                return score;
            }
            continue;
        }
        break;
    }
    let (cmd, rest) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
    let rest = rest.trim();
    if cmd == "export" {
        let next = rest.split_whitespace().next().unwrap_or("");
        if JS_EXPORT_NEXT.contains(&next) {
            return 0;
        }
        if is_shell_env_assign(next) || next.starts_with('-') || (!next.is_empty() && next.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')) {
            return 5;
        }
        return 0;
    }
    if cmd == "if" && (rest.starts_with("[ ") || rest.starts_with("[[ ") || rest.ends_with("; then")) {
        return 6;
    }
    if cmd == "for" && rest.contains(" in ") && (rest.ends_with("; do") || rest.contains('*') || rest.contains('$')) {
        return 6;
    }
    if cmd == "while" && (rest.starts_with("[ ") || rest.starts_with("[[ ") || rest.starts_with("read ") || rest.ends_with("; do")) {
        return 6;
    }
    if matches!(cmd, "fi" | "done" | "esac" | "then" | "elif") && (rest.is_empty() || cmd == "elif") {
        return 4;
    }
    if SHELL_TIER1.contains(&cmd) {
        if looks_like_prose_sentence(rest) {
            return 0;
        }
        score += if prompted || saw_assign || has_shell_arg_signal(rest) { 6 } else { 5 };
    } else if SHELL_TIER2.contains(&cmd) {
        if looks_like_prose_sentence(rest) {
            return 0;
        }
        let quoted_echo = matches!(cmd, "echo" | "printf" | "alias") && (rest.starts_with('"') || rest.starts_with('\''));
        if has_known_cli_subcommand(cmd, rest)
            || prompted
            || saw_assign
            || has_strong_shell_flag(rest)
            || has_shell_path_token(rest)
            || quoted_echo
        {
            score += 5;
        } else if has_shell_arg_signal(rest) {
            score += 4;
        } else if matches!(cmd, "echo" | "source" | "alias" | "unset" | "which" | "whoami") && !rest.is_empty() {
            score += 3;
        }
    } else if cmd.starts_with("./") || cmd.starts_with("~/") || (cmd.starts_with('/') && cmd.len() > 2 && !cmd.starts_with("//")) {
        score += if has_shell_arg_signal(rest) || prompted { 5 } else { 3 };
    }
    score
}

fn score_bash(lines: &[&str]) -> u32 {
    let mut score = 0u32;
    let mut cmd_lines = 0u32;
    let mut non_empty = 0u32;
    let mut in_continuation = false;
    for &raw in lines {
        let t = raw.trim();
        if t.is_empty() {
            continue;
        }
        non_empty += 1;
        if t.starts_with('#') {
            continue;
        }
        if in_continuation {
            in_continuation = t.ends_with('\\');
            if t.starts_with('-') || has_shell_arg_signal(t) {
                score += 2;
            }
            continue;
        }
        in_continuation = t.ends_with('\\');
        let (prompted, body) = match t.strip_prefix("$ ") {
            Some(b) => (true, b.trim()),
            None => (false, t),
        };
        let body = body.trim_end_matches('\\').trim();
        let mut line_score = 0u32;
        for seg in body.split("&&").flat_map(|s| s.split("||")).flat_map(|s| s.split(" | ")) {
            line_score += score_shell_segment(seg, prompted);
        }
        if line_score > 0 {
            cmd_lines += 1;
            score += line_score;
            if body.contains(" && ") || body.contains(" || ") || body.contains(" | ") {
                score += 3;
            }
            if body.contains(" > ") || body.contains(" >> ") || body.contains(" 2>") || body.contains(" &> ") {
                score += 2;
            }
        }
        if body.contains("2>&1") || body.contains(">/dev/null") || body.contains("> /dev/null") || body.contains("$(") || body.contains("${") || body.contains("<<EOF") || body.contains("<<'EOF'") {
            score += 4;
        }
    }
    if cmd_lines >= 2 {
        score += 3;
    }
    if cmd_lines == 0 && non_empty > 0 {
        return 0;
    }
    score
}

fn score_rust(lines: &[&str], text: &str) -> u32 {
    let mut s = 0u32;
    for &l in lines {
        let t = l.trim();
        if t.starts_with("fn ") || t.starts_with("pub fn ") || t.starts_with("async fn ") || t.starts_with("pub async fn ") {
            s += 5;
        }
        if t.starts_with("pub struct ") || t.starts_with("struct ") || t.starts_with("pub enum ") || t.starts_with("impl ") || t.starts_with("impl<") || t.starts_with("trait ") {
            s += 4;
        }
        if t.starts_with("use std::") || t.starts_with("use crate::") || t.starts_with("use super::") || t.starts_with("#[derive(") || t.starts_with("#![") {
            s += 5;
        }
        if t.starts_with("let mut ") || (t.starts_with("let ") && t.ends_with(';')) {
            s += 3;
        }
    }
    for tok in ["println!(", "eprintln!(", "format!(", "vec![", "-> Result<", "-> Option<", "::new("] {
        if text.contains(tok) {
            s += 3;
        }
    }
    s
}

fn score_python(lines: &[&str], text: &str) -> u32 {
    let mut s = 0u32;
    for &l in lines {
        let t = l.trim();
        if (t.starts_with("def ") || t.starts_with("async def ")) && t.ends_with(':') {
            s += 6;
        } else if (t.starts_with("class ") && t.ends_with(':'))
            || (t.starts_with("from ") && t.contains(" import "))
            || (t.starts_with("elif ") && t.ends_with(':'))
        {
            s += 5;
        } else if (t.starts_with("import ") && !t.ends_with(';') && !t.contains('{') && !t.contains(" from "))
            || ((t.starts_with("if ") || t.starts_with("for ") || t.starts_with("with ") || t.starts_with("except")) && t.ends_with(':'))
        {
            s += 3;
        } else if t.starts_with('@') && t.len() > 2 && !t.contains(' ') {
            s += 2;
        }
    }
    if text.contains("if __name__ ==") || text.contains("self.") {
        s += 4;
    }
    if text.contains("print(") && !text.contains("println!(") && !text.contains("fmt.Print") {
        s += 2;
    }
    s
}

fn score_js_ts(lines: &[&str], text: &str) -> (u32, u32) {
    let mut js = 0u32;
    let mut ts = 0u32;
    for &l in lines {
        let t = l.trim();
        if t.starts_with("import ") && t.contains(" from ") {
            js += 5;
            ts += 5;
        }
        if t.starts_with("export default ") || t.starts_with("export const ") || t.starts_with("export function ") || t.starts_with("export async function ") {
            js += 5;
            ts += 5;
        }
        if t.starts_with("interface ") && t.contains('{') {
            ts += 7;
        }
        if t.starts_with("type ") && t.contains(" = ") {
            ts += 6;
        }
        if t.starts_with("const ") || t.starts_with("function ") || t.starts_with("async function ") {
            js += 4;
            ts += 4;
        }
    }
    for tok in ["console.log(", "document.querySelector", "window.", " => {", " => (", "module.exports", "require("] {
        if text.contains(tok) {
            js += 3;
            ts += 3;
        }
    }
    for tok in [": string", ": number", ": boolean", ": void", ": Promise<", ": Record<", "readonly ", " as const"] {
        if text.contains(tok) {
            ts += 4;
        }
    }
    (js, ts)
}

fn score_go(lines: &[&str], text: &str) -> u32 {
    let mut s = 0u32;
    for &l in lines {
        let t = l.trim();
        if t.starts_with("package ") && t.split_whitespace().count() == 2 && !t.ends_with(';') {
            s += 5;
        }
        if t.starts_with("func ") && t.contains('(') {
            s += 6;
        }
        if t == "import (" || t.starts_with("defer ") || t.starts_with("go func") {
            s += 4;
        }
    }
    for tok in ["fmt.Println", "fmt.Printf", "fmt.Errorf", " := ", "if err != nil"] {
        if text.contains(tok) {
            s += 4;
        }
    }
    s
}

fn score_c_family(lines: &[&str], text: &str) -> (u32, u32, u32) {
    let (mut c, mut cpp, mut java) = (0u32, 0u32, 0u32);
    for &l in lines {
        let t = l.trim();
        if t.starts_with("#include <") || t.starts_with("#include \"") {
            c += 6;
            cpp += 6;
        }
        if t.starts_with("import java.") || t.starts_with("public class ") || t.starts_with("private final ") {
            java += 6;
        }
        if t.starts_with("namespace ") || t.starts_with("template<") || t.starts_with("template <") || t.starts_with("using namespace ") {
            cpp += 6;
        }
    }
    if text.contains("std::") || text.contains("nullptr") || text.contains("cout <<") || text.contains("#include <vector>") || text.contains("#include <iostream>") {
        cpp += 6;
    }
    if text.contains("int main(") || text.contains("printf(") || text.contains("malloc(") {
        c += 4;
        cpp += 3;
    }
    if text.contains("System.out.println") || text.contains("public static void main") {
        java += 7;
    }
    (c, cpp, java)
}

fn score_sql(lines: &[&str], text: &str) -> u32 {
    let up = text.to_ascii_uppercase();
    let mut s = 0u32;
    let has_select = up.contains("SELECT ") && up.contains(" FROM ");
    if has_select {
        s += 6;
    }
    for kw in ["INSERT INTO ", "UPDATE ", "DELETE FROM ", "CREATE TABLE ", "ALTER TABLE ", "DROP TABLE ", "LEFT JOIN ", "INNER JOIN ", "GROUP BY ", "ORDER BY ", "WHERE "] {
        if up.contains(kw) {
            s += if kw == "WHERE " || kw == "UPDATE " { 2 } else { 5 };
        }
    }
    if s > 0 && lines.iter().any(|l| l.trim().ends_with(';')) {
        s += 2;
    }
    s
}

fn score_html(text: &str) -> u32 {
    let mut html = 0u32;
    for tag in ["<div", "<span", "<p>", "<section", "<header", "<footer", "<main", "<script", "<style", "<a ", "<ul", "<li", "<table", "<form", "<input", "<button"] {
        if text.contains(tag) {
            html += 3;
        }
    }
    if text.contains("</") && html > 0 {
        html += 3;
    }
    html
}

fn score_css(lines: &[&str]) -> u32 {
    let mut css = 0u32;
    let mut props = 0u32;
    for &l in lines {
        let t = l.trim();
        if (t.starts_with('.') || t.starts_with('#') || t.starts_with('@') || t.starts_with(":root")) && t.ends_with('{') {
            css += 4;
        }
        if t.ends_with(';')
            && let Some((k, _)) = t.split_once(": ")
            && matches!(
                k.trim(),
                "display" | "color" | "background" | "background-color" | "margin" | "padding" | "border"
                    | "border-radius" | "font-size" | "font-family" | "width" | "height" | "position"
                    | "flex" | "gap" | "align-items" | "justify-content"
            )
        {
            props += 1;
        }
    }
    if props >= 2 { css + 3 + props * 2 } else { css }
}

fn score_toml(lines: &[&str]) -> u32 {
    let mut sections = 0u32;
    let mut kv = 0u32;
    for &l in lines {
        let t = l.trim();
        if t.starts_with('[') && t.ends_with(']') && t.len() > 2 && !t.contains(' ') {
            sections += 1;
        } else if let Some((k, v)) = t.split_once(" = ") {
            let (k, v) = (k.trim(), v.trim());
            let key_ok = !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
            let val_ok = v.starts_with('"') || v.starts_with('[') || v == "true" || v == "false" || (!v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()));
            if key_ok && val_ok {
                kv += 1;
            }
        }
    }
    if sections >= 1 && kv >= 1 { 5 + sections * 2 + kv * 2 } else if kv >= 3 { 6 } else { 0 }
}

fn score_yaml(lines: &[&str]) -> u32 {
    let mut bonus = 0u32;
    let mut kv = 0u32;
    let mut nested = false;
    for &l in lines {
        let t = l.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t == "---" {
            bonus += 2;
            continue;
        }
        if l.starts_with("  ") && t.starts_with("- ") {
            nested = true;
            continue;
        }
        if let Some((k, v)) = t.split_once(':') {
            let valid_k = !k.is_empty()
                && k.len() <= 32
                && k.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                && k.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
            if valid_k && (v.is_empty() || v.starts_with(' ')) && !t.ends_with(';') && !t.ends_with('{') {
                kv += 1;
                if l.starts_with("  ") {
                    nested = true;
                }
            }
        }
    }
    if kv >= 3 || (kv >= 2 && nested) { bonus + 4 + kv * 2 } else { 0 }
}

fn score_markdown(lines: &[&str], text: &str) -> u32 {
    let mut features = 0u32;
    let mut score = 0u32;
    let has_atx = lines.iter().any(|l| {
        let t = l.trim_start();
        let n = t.bytes().take_while(|&b| b == b'#').count();
        (1..=6).contains(&n) && t.as_bytes().get(n) == Some(&b' ') && t.len() > n + 1
    });
    if has_atx {
        features += 1;
        score += 4;
    }
    if lines.iter().any(|l| {
        let t = l.trim_start();
        t.starts_with("```") || t.starts_with("~~~")
    }) {
        features += 1;
        score += 4;
    }
    if lines.iter().any(|l| {
        let t = l.trim_start();
        t.starts_with("- [ ] ") || t.starts_with("- [x] ") || t.starts_with("- [X] ")
    }) {
        features += 1;
        score += 4;
    }
    if text.contains("**") && text.matches("**").count() >= 2 {
        features += 1;
        score += 3;
    }
    if text.contains("](") && text.contains('[') {
        features += 1;
        score += 3;
    }
    let has_table_sep = lines.iter().any(|l| {
        let t = l.trim();
        t.contains('|') && t.contains("---") && t.bytes().all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
    });
    if has_table_sep {
        features += 1;
        score += 5;
    }
    if lines.iter().filter(|l| l.trim_start().starts_with("- ") || l.trim_start().starts_with("> ")).count() >= 2 {
        features += 1;
        score += 2;
    }
    if features >= 2 { score } else { 0 }
}

fn fence_marker(line: &str) -> Option<(u8, usize, &str)> {
    let t = line.trim_start();
    let b = *t.as_bytes().first()?;
    if b != b'`' && b != b'~' {
        return None;
    }
    let n = t.bytes().take_while(|&c| c == b).count();
    (n >= 3).then(|| (b, n, t[n..].trim()))
}

fn strip_paired_fences<'a>(lines: &[&'a str]) -> Option<Vec<&'a str>> {
    let mut out = Vec::with_capacity(lines.len());
    let mut fence: Option<(u8, usize)> = None;
    let mut pairs = 0usize;
    for &l in lines {
        if let Some((fc, flen)) = fence {
            if let Some((c2, n2, rest)) = fence_marker(l) && c2 == fc && n2 >= flen && rest.is_empty() {
                fence = None;
                pairs += 1;
            }
        } else if let Some((fc, flen, _)) = fence_marker(l) {
            fence = Some((fc, flen));
        } else {
            out.push(l);
        }
    }
    (pairs > 0).then_some(out)
}

pub fn detect(code: &str) -> Option<&'static str> {
    let truncated = code.len() > DETECT_MAX_BYTES;
    let sample = bounded_slice(code);
    let trimmed = sample.trim();
    if trimmed.len() < 2 {
        return None;
    }
    let lines: Vec<&str> = trimmed.lines().take(DETECT_MAX_LINES).collect();
    if lines.is_empty() {
        return None;
    }
    if let Some(lang) = detect_shebang(lines[0].trim_start()) {
        return Some(lang);
    }
    if let Some(lang) = detect_exact_format(trimmed, &lines, truncated) {
        return Some(lang);
    }
    let md_score = score_markdown(&lines, trimmed);
    let stripped = (md_score >= 5).then(|| strip_paired_fences(&lines)).flatten();
    let stripped_text = stripped.as_ref().map(|ls| ls.join("\n"));
    let code_lines: &[&str] = stripped.as_deref().unwrap_or(&lines);
    let code_text: &str = stripped_text.as_deref().unwrap_or(trimmed);
    let (js, ts) = score_js_ts(code_lines, code_text);
    let (c, cpp, java) = score_c_family(code_lines, code_text);
    let candidates = [
        ("Bash", score_bash(code_lines)),
        ("Rust", score_rust(code_lines, code_text)),
        ("Python", score_python(code_lines, code_text)),
        ("TypeScript", ts),
        ("JavaScript", js),
        ("Go", score_go(code_lines, code_text)),
        ("C++", cpp),
        ("C", c),
        ("Java", java),
        ("SQL", score_sql(code_lines, code_text)),
        ("HTML", score_html(code_text)),
        ("CSS", score_css(code_lines)),
        ("TOML", score_toml(code_lines)),
        ("YAML", score_yaml(code_lines)),
        ("Markdown", md_score),
    ];
    let (best_lang, best_score) = candidates.into_iter().max_by_key(|(_, sc)| *sc)?;
    if best_score >= 5 { Some(best_lang) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_round_trip() {
        for (name, token, _) in LANGS {
            assert_eq!(from_token(token), *name);
            assert_eq!(to_token(name), *token);
        }
        assert_eq!(from_token("brainfuck"), "brainfuck");
        assert_eq!(to_token("brainfuck"), "brainfuck");
    }

    #[test]
    fn resolve_info_strings() {
        assert_eq!(resolve(""), PLAIN);
        assert_eq!(resolve("rs"), "Rust");
        assert_eq!(resolve("zsh"), "Bash");
        assert_eq!(resolve("shell"), "Bash");
        assert_eq!(resolve("C++"), "C++");
        assert_eq!(resolve("type"), "TypeScript");
        assert_eq!(resolve("objective-c"), "Objective-C");
        assert_eq!(resolve("objc"), "Objective-C");
        assert_eq!(resolve("m"), "Objective-C");
        assert_eq!(from_token("objective-c"), "Objective-C");
        assert_eq!(from_token("m"), "Objective-C");
        assert_eq!(resolve("qqqq"), PLAIN);
    }

    #[test]
    fn detect_bash_commands_with_and_without_shebang() {
        assert_eq!(detect("#!/bin/bash\necho hi"), Some("Bash"));
        assert_eq!(detect("#!/usr/bin/env zsh\nset -e"), Some("Bash"));
        assert_eq!(detect("curl -fsSL https://example.com/install.sh | sh"), Some("Bash"));
        assert_eq!(detect("git checkout -b fix/codeblock && git push -u origin fix/codeblock"), Some("Bash"));
        assert_eq!(detect("docker compose up -d --build\ndocker ps"), Some("Bash"));
        assert_eq!(detect("mkdir -p build && cd build\ncmake .. && make -j4"), Some("Bash"));
        assert_eq!(detect("sudo apt-get update && sudo apt-get install -y nginx"), Some("Bash"));
        assert_eq!(detect("export PATH=\"$HOME/.cargo/bin:$PATH\"\ncargo test --workspace"), Some("Bash"));
        assert_eq!(detect("$ npm install\n$ npm run build"), Some("Bash"));
        assert_eq!(detect("if [ -f \"$FILE\" ]; then\n  echo \"ok\"\nfi"), Some("Bash"));
        assert_eq!(detect("for f in *.log; do\n  gzip \"$f\"\ndone"), Some("Bash"));
        assert_eq!(detect("git status"), Some("Bash"));
        assert_eq!(detect("chmod +x scripts/release.sh"), Some("Bash"));
        assert_eq!(detect("ls -la /tmp | grep foo > out.txt 2>&1"), Some("Bash"));
        assert_eq!(detect("echo \"hello\" > out.txt"), Some("Bash"));
        assert_eq!(detect("echo \"append\" >> app.log"), Some("Bash"));
        assert_eq!(detect("cargo test"), Some("Bash"));
        assert_eq!(detect("brew install ripgrep"), Some("Bash"));
        assert_eq!(detect("tar -xzf archive.tar.gz"), Some("Bash"));
        assert_eq!(detect("ping -c 4 1.1.1.1"), Some("Bash"));
        assert_eq!(detect("node server.js"), Some("Bash"));
    }

    #[test]
    fn detect_common_languages() {
        assert_eq!(detect("{\"name\": \"omn\", \"count\": 3, \"ok\": true}"), Some("JSON"));
        assert_eq!(detect("SELECT id, name FROM users WHERE active = 1 ORDER BY id DESC;"), Some("SQL"));
        assert_eq!(detect("def greet(name):\n    return f\"hi {name}\"\n\nif __name__ == '__main__':\n    print(greet('a'))"), Some("Python"));
        assert_eq!(detect("pub fn main() {\n    let mut v = vec![1, 2, 3];\n    println!(\"{:?}\", v);\n}"), Some("Rust"));
        assert_eq!(detect("interface User {\n  id: number;\n  name: string;\n}\nexport const run = (u: User): string => u.name;"), Some("TypeScript"));
        assert_eq!(detect("export const sum = (a, b) => {\n  console.log(a + b);\n  return a + b;\n};"), Some("JavaScript"));
        assert_eq!(detect("package main\nimport \"fmt\"\nfunc main() {\n  x := 1\n  fmt.Println(x)\n}"), Some("Go"));
        assert_eq!(detect("#include <stdio.h>\nint main() {\n  printf(\"hi\\n\");\n  return 0;\n}"), Some("C"));
        assert_eq!(detect("#include <vector>\n#include <iostream>\nint main() { std::vector<int> v; std::cout << v.size(); }"), Some("C++"));
        assert_eq!(detect("public class Main {\n  public static void main(String[] args) {\n    System.out.println(\"hi\");\n  }\n}"), Some("Java"));
        assert_eq!(detect("<?php\necho 'hello';\n?>"), Some("PHP"));
        assert_eq!(detect("name: app\nversion: 1.0\nservices:\n  web:\n    port: 8080"), Some("YAML"));
        assert_eq!(detect("[package]\nname = \"omn\"\nversion = \"0.1.0\"\n"), Some("TOML"));
        assert_eq!(detect("FROM rust:1.80\nWORKDIR /app\nCOPY . .\nRUN cargo build --release"), Some("Dockerfile"));
        assert_eq!(detect("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-a\n+b"), Some("Diff"));
        assert_eq!(detect("flowchart TD\n  A[Start] --> B[End]"), Some("Mermaid"));
        assert_eq!(detect("# Title\n\n- [x] **Done** with [link](https://example.com)"), Some("Markdown"));
        assert_eq!(detect("<div class=\"card\"><p>Hello</p></div>"), Some("HTML"));
        assert_eq!(detect(".card {\n  display: flex;\n  padding: 12px;\n  color: #333;\n}"), Some("CSS"));
        assert_eq!(detect("GET /api/v1/notes HTTP/1.1\nHost: example.com\nAccept: application/json"), Some("HTTP"));
        assert_eq!(detect("\\documentclass{article}\n\\begin{document}\n$E = mc^2$\n\\end{document}"), Some("LaTeX"));
    }

    #[test]
    fn detect_ignores_plain_prose() {
        assert_eq!(detect(""), None);
        assert_eq!(detect("hello world"), None);
        assert_eq!(detect("这是一段普通的中文笔记，用来记录今天的想法和安排。"), None);
        assert_eq!(detect("今天完成了三个任务：\n1. 修复代码块问题\n2. 补充单元测试\n3. 检查构建状态"), None);
        assert_eq!(detect("Run the checklist before shipping the release to users."), None);
        assert_eq!(detect("git is a distributed version control system for tracking changes."), None);
        assert_eq!(detect("Note: remember to call Alice at 3pm."), None);
        assert_eq!(detect("make sure the coffee is hot before serving."), None);
        assert_eq!(detect("ping me later"), None);
        assert_eq!(detect("zip code 94107"), None);
        assert_eq!(detect("cargo ship"), None);
        assert_eq!(detect("dig deeper"), None);
        assert_eq!(detect("node module"), None);
        assert_eq!(detect("brew coffee"), None);
        assert_eq!(detect("poetry collection"), None);
        assert_eq!(detect("helm of the ship"), None);
        assert_eq!(detect("Timeline of Q3 release"), None);
        assert_eq!(detect("Journey through Rust"), None);
        assert_eq!(detect("Pie chart notes for Q3"), None);
        assert_eq!(detect("Mindmap ideas for roadmap"), None);
        assert_eq!(detect("Gantt plan for sprint"), None);
    }

    #[test]
    fn detect_edge_cases_json_diff_sql_mermaid_markdown_bash() {
        let mut big_json = String::from("{\n");
        for i in 0..400 {
            big_json.push_str(&format!("  \"field_{i}\": \"value_{i}_padding_text\",\n"));
        }
        big_json.push_str("  \"done\": true\n}");
        assert!(big_json.len() > DETECT_MAX_BYTES);
        assert_eq!(detect(&big_json), Some("JSON"));

        let php_diff = "diff --git a/index.php b/index.php\n--- a/index.php\n+++ b/index.php\n@@ -1,3 +1,3 @@\n <?php\n-echo 1;\n+echo 2;\n";
        assert_eq!(detect(php_diff), Some("Diff"));

        let sql_alter = "ALTER TABLE orders\nADD COLUMN status TEXT;\nSELECT *\nFROM orders;";
        assert_eq!(detect(sql_alter), Some("SQL"));

        assert_eq!(detect("pie\n  \"Dogs\" : 386\n  \"Cats\" : 85"), Some("Mermaid"));
        assert_eq!(detect("timeline\n  title History\n  2024 : Launch"), Some("Mermaid"));
        assert_eq!(detect("mindmap\n  root((Root))\n    Child"), Some("Mermaid"));

        let md_with_bash = "# Setup\n\n```bash\ngit clone https://example.com/repo.git\ncd repo && cargo build --release\n```\n";
        assert_eq!(detect(md_with_bash), Some("Markdown"));

        let md_with_math = "# Linear Algebra\n\nSee **matrix** below:\n\n$$\n\\begin{bmatrix} 1 & 2 \\\\ 3 & 4 \\end{bmatrix}\n$$\n";
        assert_eq!(detect(md_with_math), Some("Markdown"));

        assert_eq!(detect("echo \"hello world\""), Some("Bash"));
        assert_eq!(detect("cat /etc/hosts"), Some("Bash"));
    }
}
