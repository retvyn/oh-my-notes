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
}
