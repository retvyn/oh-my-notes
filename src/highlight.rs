use crate::theme::c;
use gpui::Hsla;
use std::ops::Range;

pub type Span = (Range<usize>, Hsla, bool);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpanStyle {
    pub italic: bool,
    pub bold: bool,
    pub strike: bool,
}

pub type StyledSpan = (Range<usize>, Hsla, SpanStyle);

#[derive(Clone, Copy, PartialEq)]
enum Tok {
    Comment,
    Keyword,
    Literal,
    String,
    Number,
    BuiltIn,
    Type,
    Title,
    Tag,
    Attr,
}

fn color(t: Tok) -> Hsla {
    let key = match t {
        Tok::Comment => "syntax.comment",
        Tok::Keyword => "syntax.keyword",
        Tok::Tag => "syntax.tag",
        Tok::Literal => "syntax.literal",
        Tok::Number => "syntax.number",
        Tok::String => "syntax.string",
        Tok::Type => "syntax.type",
        Tok::Attr => "syntax.attr",
        Tok::BuiltIn | Tok::Title => "syntax.function",
    };
    crate::editor_theme::style().color(key).unwrap_or_else(|| c(0x8d9096))
}

#[derive(Default)]
struct Syntax {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static str,
    keywords: &'static [&'static str],
    literals: &'static [&'static str],
    builtins: &'static [&'static str],
    types: &'static [&'static str],
    defs: &'static [&'static str],
    bang_macros: bool,
    sigil_vars: &'static str,
    caps_types: bool,
    case_insensitive: bool,
    py_strings: bool,
    directives: bool,
    decorators: bool,
    calls: bool,
    rust_attrs: bool,
}

const C_LIKE_LITERALS: &[&str] = &["true", "false", "null", "nullptr", "NULL", "undefined", "nil", "None", "True", "False"];

fn syntax(lang: &str) -> Option<Syntax> {
    let s = match lang {
        "Rust" => Syntax {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: "\"'",
            keywords: &[
                "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "fn", "for", "if",
                "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static",
                "struct", "super", "trait", "type", "unsafe", "use", "where", "while", "union", "macro_rules",
            ],
            literals: &["true", "false", "Some", "None", "Ok", "Err"],
            types: &[
                "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "str",
                "char", "bool", "Box", "Option", "Result", "String", "Vec", "Arc", "Rc", "HashMap", "HashSet", "BTreeMap",
                "Path", "PathBuf", "Cow", "Pin", "Future",
            ],
            defs: &["fn", "struct", "enum", "trait", "mod", "type", "union"],
            bang_macros: true,
            caps_types: true,
            calls: true,
            rust_attrs: true,
            ..Default::default()
        },
        "JavaScript" | "TypeScript" | "CoffeeScript" => Syntax {
            line_comments: if lang == "CoffeeScript" { &["#"] } else { &["//"] },
            block_comment: if lang == "CoffeeScript" { Some(("###", "###")) } else { Some(("/*", "*/")) },
            quotes: "\"'`",
            keywords: &[
                "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete",
                "do", "else", "enum", "export", "extends", "finally", "for", "from", "function", "get", "if", "implements",
                "import", "in", "instanceof", "interface", "let", "new", "of", "private", "protected", "public", "readonly",
                "return", "set", "static", "super", "switch", "this", "throw", "try", "type", "typeof", "var", "void", "while",
                "with", "yield", "declare", "namespace", "abstract", "keyof", "infer", "satisfies", "is", "override", "unless",
                "then", "until", "loop", "when",
            ],
            literals: &["true", "false", "null", "undefined", "NaN", "Infinity"],
            builtins: &[
                "console", "window", "document", "Math", "JSON", "Promise", "Object", "Array", "String", "Number", "Boolean",
                "Symbol", "Map", "Set", "Date", "Error", "RegExp", "require", "module", "exports", "parseInt", "parseFloat",
                "fetch", "setTimeout", "setInterval", "clearTimeout", "clearInterval", "URL", "Buffer", "process", "globalThis",
            ],
            types: &[
                "string", "number", "boolean", "any", "unknown", "never", "object", "bigint", "symbol", "Record", "Partial",
                "Required", "Readonly", "Pick", "Omit", "Exclude", "Extract", "ReturnType", "Awaited",
            ],
            defs: &["function", "class", "interface"],
            caps_types: true,
            decorators: true,
            calls: true,
            ..Default::default()
        },
        "Python" => Syntax {
            line_comments: &["#"],
            quotes: "\"'",
            keywords: &[
                "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except",
                "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass",
                "raise", "return", "try", "while", "with", "yield", "match", "case",
            ],
            literals: &["True", "False", "None"],
            builtins: &[
                "print", "len", "range", "int", "str", "float", "bool", "bytes", "list", "dict", "set", "tuple", "open", "super",
                "isinstance", "issubclass", "enumerate", "zip", "map", "filter", "sorted", "reversed", "sum", "min", "max", "abs",
                "type", "object", "self", "cls", "any", "all", "next", "iter", "getattr", "setattr", "hasattr", "id", "repr",
                "input", "round", "pow", "divmod", "chr", "ord", "hex", "bin", "oct", "staticmethod", "classmethod", "property",
            ],
            defs: &["def", "class"],
            py_strings: true,
            decorators: true,
            calls: true,
            ..Default::default()
        },
        "Go" => Syntax {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: "\"'`",
            keywords: &[
                "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go",
                "goto", "if", "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type",
                "var",
            ],
            literals: &["true", "false", "nil", "iota"],
            builtins: &[
                "append", "cap", "clear", "close", "complex", "copy", "delete", "imag", "len", "make", "max", "min", "new",
                "panic", "print", "println", "real", "recover",
            ],
            types: &[
                "bool", "byte", "comparable", "complex64", "complex128", "error", "float32", "float64", "int", "int8", "int16",
                "int32", "int64", "rune", "string", "uint", "uint8", "uint16", "uint32", "uint64", "uintptr", "any",
            ],
            defs: &["func"],
            calls: true,
            ..Default::default()
        },
        "Objective-C" => Syntax {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: "\"'",
            keywords: &[
                "auto", "break", "case", "const", "continue", "default", "do", "else", "enum", "extern", "for", "goto", "if",
                "inline", "register", "return", "sizeof", "static", "struct", "switch", "typedef", "union", "volatile", "while",
                "self", "super", "in", "out", "inout", "bycopy", "byref", "oneway", "nonatomic", "atomic", "strong", "weak",
                "copy", "assign", "retain", "readonly", "readwrite", "nullable", "nonnull", "getter", "setter", "__weak",
                "__strong", "__block", "__unsafe_unretained", "__kindof", "typeof",
            ],
            literals: &["YES", "NO", "nil", "Nil", "NULL", "true", "false"],
            types: &[
                "void", "int", "long", "short", "char", "float", "double", "unsigned", "signed", "bool", "BOOL", "id",
                "instancetype", "SEL", "IMP", "Class", "size_t", "uint8_t", "uint32_t", "int32_t", "int64_t", "uint64_t",
            ],
            builtins: &["NSLog", "NSAssert", "NSLocalizedString", "NSStringFromClass", "NSStringFromSelector", "dispatch_async", "dispatch_once"],
            defs: &["@interface", "@implementation", "@protocol", "@class"],
            caps_types: true,
            directives: true,
            calls: true,
            ..Default::default()
        },
        "C" | "C++" => Syntax {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: "\"'",
            keywords: &[
                "alignas", "alignof", "and", "asm", "auto", "break", "case", "catch", "class", "co_await", "co_return",
                "co_yield", "concept", "const", "consteval", "constexpr", "constinit", "const_cast", "continue", "decltype",
                "default", "delete", "do", "dynamic_cast", "else", "enum", "explicit", "export", "extern", "final", "for",
                "friend", "goto", "if", "inline", "mutable", "namespace", "new", "noexcept", "not", "operator", "or", "override",
                "private", "protected", "public", "register", "reinterpret_cast", "requires", "restrict", "return", "sizeof",
                "static", "static_assert", "static_cast", "struct", "switch", "template", "this", "thread_local", "throw", "try",
                "typedef", "typeid", "typename", "union", "using", "virtual", "volatile", "while",
            ],
            literals: &["true", "false", "nullptr", "NULL"],
            builtins: &["printf", "fprintf", "sprintf", "snprintf", "scanf", "malloc", "calloc", "realloc", "free", "memcpy", "memset", "strlen", "std"],
            types: &[
                "void", "bool", "char", "wchar_t", "char8_t", "char16_t", "char32_t", "short", "int", "long", "signed",
                "unsigned", "float", "double", "size_t", "ssize_t", "ptrdiff_t", "intptr_t", "uintptr_t", "int8_t", "int16_t",
                "int32_t", "int64_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "FILE", "string", "vector", "map", "set",
                "unordered_map", "unordered_set", "optional", "variant", "unique_ptr", "shared_ptr", "string_view", "span",
            ],
            defs: &["class", "struct", "enum", "union", "namespace"],
            directives: true,
            calls: true,
            ..Default::default()
        },
        "Java" | "Kotlin" | "C#" | "Swift" | "Dart" | "Scala" | "Groovy" | "D" | "Apex"
        | "Solidity" | "OpenGL Shading Language" | "ProtoBuf" | "Thrift" | "PHP" => Syntax {
            line_comments: if matches!(lang, "PHP" | "Thrift") { &["//", "#"] } else { &["//"] },
            block_comment: Some(("/*", "*/")),
            quotes: "\"'",
            keywords: &[
                "abstract", "as", "async", "await", "break", "case", "catch", "class", "companion", "const", "continue",
                "contract", "data", "default", "defer", "delegate", "delete", "do", "echo", "else", "enum", "event", "explicit",
                "export", "extends", "extension", "extern", "fallthrough", "fileprivate", "final", "finally", "fn", "for",
                "foreach", "from", "fun", "func", "function", "get", "goto", "guard", "if", "implements", "import", "in",
                "include", "infix", "init", "inline", "inout", "interface", "internal", "is", "late", "lateinit", "let", "lock",
                "mapping", "match", "memory", "message", "mixin", "modifier", "mutating", "namespace", "new", "object", "oneof",
                "open", "operator", "optional", "out", "override", "package", "params", "payable", "pragma", "private",
                "protected", "protocol", "public", "pure", "readonly", "record", "ref", "repeat", "repeated", "require",
                "required", "return", "returns", "rpc", "sealed", "select", "self", "service", "set", "sizeof", "static",
                "storage", "struct", "super", "suspend", "switch", "synchronized", "syntax", "template", "this", "throw",
                "throws", "trait", "try", "typealias", "typedef", "typeof", "unchecked", "union", "unsafe", "use", "using",
                "val", "var", "view", "virtual", "volatile", "when", "where", "while", "with", "yield",
            ],
            literals: C_LIKE_LITERALS,
            types: &[
                "int", "long", "short", "char", "float", "double", "void", "bool", "boolean", "byte", "decimal", "unsigned",
                "signed", "string", "String", "Int", "Long", "Double", "Float", "Bool", "Boolean", "Unit", "Any", "Void",
                "Object", "List", "Map", "Set", "Array", "Future", "Stream", "Task", "Result", "Option", "Optional", "size_t",
                "uint", "uint8", "uint16", "uint32", "uint64", "uint256", "int8", "int16", "int32", "int64", "int256", "bytes",
                "bytes32", "address", "vec2", "vec3", "vec4", "ivec2", "ivec3", "ivec4", "mat2", "mat3", "mat4", "sampler2D",
            ],
            defs: &["class", "struct", "interface", "enum", "protocol", "trait", "fun", "func", "function", "message", "service", "contract", "record"],
            sigil_vars: if lang == "PHP" { "$" } else { "" },
            caps_types: !matches!(lang, "OpenGL Shading Language" | "Solidity"),
            directives: matches!(lang, "C#" | "OpenGL Shading Language"),
            decorators: !matches!(lang, "C#" | "OpenGL Shading Language" | "ProtoBuf" | "Thrift"),
            calls: true,
            ..Default::default()
        },
        "PowerShell" => Syntax {
            line_comments: &["#"],
            block_comment: Some(("<#", "#>")),
            quotes: "\"'",
            keywords: &[
                "begin", "break", "catch", "class", "continue", "data", "define", "do", "dynamicparam", "else", "elseif", "end",
                "enum", "exit", "filter", "finally", "for", "foreach", "from", "function", "hidden", "if", "in", "inlinescript",
                "parallel", "param", "process", "return", "sequence", "static", "switch", "throw", "trap", "try", "until",
                "using", "var", "while", "workflow",
            ],
            literals: &["$true", "$false", "$null", "true", "false", "null"],
            builtins: &[
                "write-host", "write-output", "write-error", "write-warning", "get-childitem", "get-content", "set-content",
                "get-item", "set-item", "new-item", "remove-item", "copy-item", "move-item", "test-path", "set-location",
                "get-location", "get-process", "stop-process", "get-service", "start-service", "stop-service", "where-object",
                "foreach-object", "select-object", "sort-object", "format-table", "format-list", "invoke-webrequest",
                "invoke-restmethod", "convertto-json", "convertfrom-json", "import-module", "get-help", "get-command",
                "echo", "cd", "ls", "dir", "cat", "rm", "cp", "mv", "pwd", "cls", "clear",
            ],
            sigil_vars: "$",
            case_insensitive: true,
            calls: true,
            ..Default::default()
        },
        "Dockerfile" => Syntax {
            line_comments: &["#"],
            quotes: "\"'",
            keywords: &[
                "from", "run", "cmd", "label", "maintainer", "expose", "env", "add", "copy", "entrypoint", "volume", "user",
                "workdir", "arg", "onbuild", "stopsignal", "healthcheck", "shell", "as",
            ],
            literals: &["true", "false", "none"],
            sigil_vars: "$",
            case_insensitive: true,
            ..Default::default()
        },
        "Makefile" => Syntax {
            line_comments: &["#"],
            quotes: "\"'",
            keywords: &[
                "ifeq", "ifneq", "ifdef", "ifndef", "else", "endif", "include", "sinclude", "define", "endef", "undefine",
                "export", "unexport", "override", "private", "vpath",
            ],
            builtins: &[
                "subst", "patsubst", "strip", "findstring", "filter", "sort", "word", "wordlist", "words", "firstword",
                "lastword", "dir", "notdir", "suffix", "basename", "addsuffix", "addprefix", "join", "wildcard", "realpath",
                "abspath", "if", "or", "and", "foreach", "call", "value", "eval", "origin", "flavor", "shell", "error",
                "warning", "info", "phony",
            ],
            sigil_vars: "$",
            ..Default::default()
        },
        "CMake" => Syntax {
            line_comments: &["#"],
            block_comment: Some(("#[[", "]]")),
            quotes: "\"",
            keywords: &[
                "if", "elseif", "else", "endif", "foreach", "endforeach", "while", "endwhile", "break", "continue", "function",
                "endfunction", "macro", "endmacro", "return", "block", "endblock", "and", "or", "not", "in", "matches",
                "exists", "defined", "target", "public", "private", "interface", "required", "quiet", "version", "languages",
                "static", "shared", "module", "object", "imported", "alias", "cache", "force", "parent_scope",
            ],
            literals: &["on", "off", "true", "false", "yes", "no", "notfound"],
            builtins: &[
                "cmake_minimum_required", "project", "set", "unset", "option", "message", "include", "find_package",
                "find_library", "find_path", "find_program", "add_executable", "add_library", "add_subdirectory",
                "add_custom_command", "add_custom_target", "add_definitions", "add_compile_options", "target_link_libraries",
                "target_include_directories", "target_compile_definitions", "target_compile_options",
                "target_compile_features", "target_sources", "set_target_properties", "include_directories",
                "link_directories", "install", "enable_testing", "add_test", "file", "string", "list", "math", "configure_file",
            ],
            sigil_vars: "$",
            case_insensitive: true,
            calls: true,
            ..Default::default()
        },
        "Nginx" => Syntax {
            line_comments: &["#"],
            quotes: "\"'",
            keywords: &[
                "events", "http", "stream", "mail", "server", "location", "upstream", "types", "map", "geo", "limit_except",
                "if", "set", "return", "rewrite", "break", "include", "listen", "server_name", "root", "index", "try_files",
                "proxy_pass", "proxy_set_header", "proxy_redirect", "proxy_http_version", "proxy_buffering", "proxy_cache",
                "proxy_read_timeout", "proxy_connect_timeout", "fastcgi_pass", "fastcgi_param", "uwsgi_pass", "add_header",
                "expires", "error_page", "access_log", "error_log", "log_format", "worker_processes", "worker_connections",
                "pid", "user", "sendfile", "tcp_nopush", "tcp_nodelay", "keepalive_timeout", "default_type", "gzip",
                "gzip_types", "client_max_body_size", "ssl_certificate", "ssl_certificate_key", "ssl_protocols", "ssl_ciphers",
                "allow", "deny", "auth_basic", "resolver", "alias", "internal", "autoindex",
            ],
            literals: &["on", "off", "auto", "default_server", "permanent", "redirect", "last", "ssl", "http2"],
            sigil_vars: "$",
            ..Default::default()
        },
        "Apache" => Syntax {
            line_comments: &["#"],
            quotes: "\"'",
            keywords: &[
                "virtualhost", "directory", "directorymatch", "files", "filesmatch", "location", "locationmatch", "ifmodule",
                "ifdefine", "if", "else", "elseif", "limit", "limitexcept", "proxy", "servername", "serveralias", "serveradmin",
                "documentroot", "directoryindex", "options", "allowoverride", "require", "order", "allow", "deny", "satisfy",
                "listen", "loadmodule", "include", "includeoptional", "errorlog", "customlog", "loglevel", "errordocument",
                "redirect", "redirectmatch", "alias", "scriptalias", "proxypass", "proxypassreverse", "proxypreservehost",
                "rewriteengine", "rewritebase", "rewritecond", "rewriterule", "header", "requestheader", "setenv", "setenvif",
                "sslengine", "sslcertificatefile", "sslcertificatekeyfile", "sslprotocol", "addtype", "addhandler", "sethandler",
            ],
            literals: &["on", "off", "all", "none", "granted", "denied", "from"],
            case_insensitive: true,
            ..Default::default()
        },
        "Perl" => Syntax {
            line_comments: &["#"],
            quotes: "\"'`",
            keywords: &[
                "if", "elsif", "else", "unless", "while", "until", "for", "foreach", "do", "next", "last", "redo", "goto",
                "sub", "return", "my", "our", "local", "state", "use", "no", "require", "package", "BEGIN", "END", "eval",
                "die", "warn", "and", "or", "not", "xor", "eq", "ne", "lt", "gt", "le", "ge", "cmp", "defined", "undef",
                "exists", "delete", "bless", "ref",
            ],
            literals: &["undef"],
            builtins: &["print", "printf", "say", "chomp", "chop", "split", "join", "push", "pop", "shift", "unshift", "map", "grep", "sort", "keys", "values", "each", "length", "substr", "open", "close", "scalar"],
            defs: &["sub", "package"],
            sigil_vars: "$@%",
            calls: true,
            ..Default::default()
        },
        "SQL" => Syntax {
            line_comments: &["--"],
            block_comment: Some(("/*", "*/")),
            quotes: "'\"`",
            keywords: &[
                "select", "from", "where", "and", "or", "not", "insert", "into", "values", "update", "set", "delete", "create",
                "table", "database", "schema", "view", "trigger", "procedure", "function", "replace", "temp", "temporary",
                "drop", "truncate", "alter", "add", "column", "rename", "index", "unique", "join", "left", "right", "inner",
                "outer", "full", "cross", "natural", "using", "on", "group", "by", "order", "having", "limit", "offset", "fetch",
                "first", "next", "rows", "only", "as", "distinct", "union", "intersect", "except", "all", "case", "when", "then",
                "else", "end", "in", "is", "like", "ilike", "similar", "between", "exists", "any", "some", "primary", "key",
                "foreign", "references", "constraint", "check", "default", "auto_increment", "serial", "asc", "desc", "nulls",
                "with", "recursive", "over", "partition", "window", "begin", "commit", "rollback", "transaction", "grant",
                "revoke", "explain", "analyze", "returning", "conflict", "nothing", "cascade", "restrict", "if",
            ],
            literals: &["null", "true", "false", "current_timestamp", "current_date", "current_time"],
            builtins: &[
                "count", "sum", "avg", "min", "max", "coalesce", "nullif", "now", "concat", "substring", "substr", "trim",
                "lower", "upper", "length", "cast", "convert", "round", "floor", "ceil", "abs", "row_number", "rank",
                "dense_rank", "lag", "lead", "json_extract", "jsonb_extract_path", "string_agg", "group_concat", "date_trunc",
            ],
            types: &[
                "int", "integer", "smallint", "tinyint", "mediumint", "bigint", "varchar", "nvarchar", "text", "clob", "blob",
                "char", "nchar", "date", "time", "datetime", "timestamp", "timestamptz", "interval", "bool", "boolean",
                "decimal", "numeric", "float", "real", "double", "json", "jsonb", "uuid", "bytea", "enum",
            ],
            case_insensitive: true,
            calls: true,
            ..Default::default()
        },
        "Ruby" => Syntax {
            line_comments: &["#"],
            quotes: "\"'`",
            keywords: &[
                "alias", "and", "begin", "break", "case", "class", "def", "defined?", "do", "else", "elsif", "end", "ensure",
                "for", "if", "in", "module", "next", "not", "or", "redo", "rescue", "retry", "return", "self", "super", "then",
                "undef", "unless", "until", "when", "while", "yield", "require", "require_relative", "include", "extend",
                "prepend", "attr_reader", "attr_writer", "attr_accessor", "private", "protected", "public", "raise", "lambda",
                "proc",
            ],
            literals: &["true", "false", "nil"],
            builtins: &["puts", "print", "p", "pp", "gets", "loop", "each", "map", "select", "reject", "reduce", "inject"],
            defs: &["def", "class", "module"],
            sigil_vars: "@$",
            caps_types: true,
            calls: true,
            ..Default::default()
        },
        "Lua" => Syntax {
            line_comments: &["--"],
            block_comment: Some(("--[[", "]]")),
            quotes: "\"'",
            keywords: &[
                "and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in", "local", "not", "or",
                "repeat", "return", "then", "until", "while",
            ],
            literals: &["true", "false", "nil"],
            builtins: &[
                "print", "pairs", "ipairs", "next", "require", "table", "string", "math", "io", "os", "coroutine", "debug",
                "type", "tostring", "tonumber", "pcall", "xpcall", "error", "assert", "select", "setmetatable", "getmetatable",
                "rawget", "rawset",
            ],
            defs: &["function"],
            calls: true,
            ..Default::default()
        },
        "GraphQL" => Syntax {
            line_comments: &["#"],
            quotes: "\"",
            keywords: &[
                "query", "mutation", "subscription", "fragment", "on", "type", "interface", "union", "enum", "input", "scalar",
                "schema", "extend", "implements", "directive", "repeatable",
            ],
            literals: &["true", "false", "null"],
            types: &["Int", "Float", "String", "Boolean", "ID"],
            defs: &["query", "mutation", "subscription", "fragment", "type", "interface", "union", "enum", "input", "scalar"],
            caps_types: true,
            decorators: true,
            ..Default::default()
        },
        "R" => Syntax {
            line_comments: &["#"],
            quotes: "\"'",
            keywords: &["if", "else", "repeat", "while", "function", "for", "in", "next", "break", "return"],
            literals: &["TRUE", "FALSE", "T", "F", "NULL", "NA", "NaN", "Inf"],
            builtins: &["library", "require", "c", "list", "data.frame", "matrix", "vector", "factor", "print", "cat", "paste", "paste0", "sprintf", "length", "nrow", "ncol", "sum", "mean", "sd", "min", "max", "seq", "rep", "apply", "lapply", "sapply", "summary", "str", "head", "tail", "plot", "ggplot"],
            calls: true,
            ..Default::default()
        },
        "Julia" => Syntax {
            line_comments: &["#"],
            block_comment: Some(("#=", "=#")),
            quotes: "\"'",
            keywords: &[
                "abstract", "baremodule", "begin", "break", "catch", "const", "continue", "do", "else", "elseif", "end",
                "export", "finally", "for", "function", "global", "if", "import", "in", "isa", "let", "local", "macro", "module",
                "mutable", "primitive", "quote", "return", "struct", "try", "type", "using", "where", "while",
            ],
            literals: &["true", "false", "nothing", "missing", "Inf", "NaN"],
            builtins: &["println", "print", "push!", "pop!", "length", "size", "collect", "map", "filter", "sum", "zeros", "ones", "range"],
            defs: &["function", "struct", "module", "macro"],
            caps_types: true,
            calls: true,
            ..Default::default()
        },
        "MATLAB" => Syntax {
            line_comments: &["%"],
            block_comment: Some(("%{", "%}")),
            quotes: "'\"",
            keywords: &[
                "break", "case", "catch", "classdef", "continue", "else", "elseif", "end", "for", "function", "global", "if",
                "methods", "otherwise", "parfor", "persistent", "properties", "return", "spmd", "switch", "try", "while",
            ],
            literals: &["true", "false", "inf", "Inf", "nan", "NaN", "pi", "eps"],
            builtins: &["disp", "fprintf", "sprintf", "plot", "figure", "zeros", "ones", "eye", "linspace", "length", "size", "sum", "mean", "max", "min", "abs", "sqrt", "sin", "cos", "exp", "log"],
            defs: &["function", "classdef"],
            calls: true,
            ..Default::default()
        },
        "Haskell" => Syntax {
            line_comments: &["--"],
            block_comment: Some(("{-", "-}")),
            quotes: "\"'",
            keywords: &[
                "case", "class", "data", "default", "deriving", "do", "else", "forall", "foreign", "hiding", "if", "import",
                "in", "infix", "infixl", "infixr", "instance", "let", "module", "newtype", "of", "qualified", "then", "type",
                "where",
            ],
            literals: &["True", "False", "Nothing", "Just", "Left", "Right"],
            types: &["Int", "Integer", "Float", "Double", "Bool", "Char", "String", "IO", "Maybe", "Either", "Ordering", "Eq", "Ord", "Show", "Read", "Functor", "Applicative", "Monad"],
            caps_types: true,
            ..Default::default()
        },
        "Erlang" | "Elixir" => Syntax {
            line_comments: if lang == "Erlang" { &["%"] } else { &["#"] },
            quotes: "\"'",
            keywords: &[
                "after", "and", "andalso", "band", "begin", "bnot", "bor", "bsl", "bsr", "bxor", "case", "catch", "cond", "div",
                "end", "fun", "if", "let", "not", "of", "or", "orelse", "receive", "rem", "try", "when", "xor", "def", "defp",
                "defmodule", "defstruct", "defprotocol", "defimpl", "defmacro", "do", "else", "fn", "for", "import", "in",
                "alias", "require", "use", "with", "raise", "rescue", "unless", "quote", "unquote",
            ],
            literals: &["true", "false", "nil", "ok", "error"],
            defs: &["def", "defp", "defmodule", "defmacro"],
            caps_types: true,
            calls: true,
            ..Default::default()
        },
        "Lisp" | "Scheme" => Syntax {
            line_comments: &[";"],
            block_comment: Some(("#|", "|#")),
            quotes: "\"",
            keywords: &[
                "define", "defun", "defmacro", "defvar", "defparameter", "defconstant", "defstruct", "defclass", "lambda", "fn",
                "let", "let*", "letrec", "if", "cond", "case", "when", "unless", "begin", "progn", "do", "and", "or", "not",
                "set!", "setq", "setf", "quote", "quasiquote", "unquote", "require", "import", "export", "library", "module",
                "loop", "return", "values", "apply", "funcall", "eval", "defn", "ns",
            ],
            literals: &["true", "false", "nil", "t", "#t", "#f"],
            builtins: &["car", "cdr", "cons", "list", "append", "map", "filter", "reduce", "length", "display", "newline", "print", "format", "eq?", "equal?", "null?", "pair?"],
            defs: &["define", "defun", "defmacro", "defn"],
            ..Default::default()
        },
        "Fortran" => Syntax {
            line_comments: &["!"],
            quotes: "\"'",
            keywords: &[
                "program", "end", "module", "use", "implicit", "none", "subroutine", "function", "call", "return", "contains",
                "if", "then", "else", "elseif", "endif", "select", "case", "default", "do", "enddo", "while", "exit", "cycle",
                "where", "elsewhere", "allocate", "deallocate", "intent", "in", "out", "inout", "parameter", "dimension",
                "allocatable", "pointer", "target", "optional", "save", "public", "private", "interface", "type", "print",
                "write", "read", "open", "close", "stop", "only", "result",
            ],
            literals: &[".true.", ".false.", "true", "false"],
            types: &["integer", "real", "double", "precision", "complex", "logical", "character"],
            defs: &["program", "module", "subroutine", "function", "type"],
            case_insensitive: true,
            calls: true,
            ..Default::default()
        },
        "SAS" => Syntax {
            line_comments: &[],
            block_comment: Some(("/*", "*/")),
            quotes: "\"'",
            keywords: &[
                "data", "proc", "run", "quit", "set", "merge", "by", "where", "if", "then", "else", "do", "end", "output",
                "keep", "drop", "rename", "retain", "length", "format", "informat", "label", "array", "libname", "filename",
                "title", "footnote", "options", "var", "class", "model", "tables", "input", "cards", "datalines", "and", "or",
                "not", "in", "eq", "ne", "lt", "le", "gt", "ge", "sql", "select", "from", "create", "table", "as", "group",
                "order", "join", "on", "macro", "mend",
            ],
            case_insensitive: true,
            ..Default::default()
        },
        "VBScript" | "Visual Basic" => Syntax {
            line_comments: &["'"],
            quotes: "\"",
            keywords: &[
                "dim", "redim", "const", "as", "sub", "function", "property", "class", "module", "namespace", "imports", "end",
                "if", "then", "else", "elseif", "select", "case", "for", "to", "step", "each", "in", "next", "do", "while",
                "until", "loop", "wend", "with", "exit", "return", "call", "set", "let", "new", "public", "private", "protected",
                "friend", "shared", "static", "readonly", "overrides", "overloads", "mustoverride", "byval", "byref", "optional",
                "try", "catch", "finally", "throw", "on", "error", "resume", "goto", "and", "or", "not", "xor", "andalso",
                "orelse", "mod", "is", "like", "me", "mybase", "option", "explicit", "strict",
            ],
            literals: &["true", "false", "nothing", "null", "empty"],
            types: &["integer", "long", "short", "single", "double", "decimal", "boolean", "string", "char", "byte", "date", "object", "variant"],
            defs: &["sub", "function", "class", "module", "property"],
            case_insensitive: true,
            calls: true,
            ..Default::default()
        },
        "Delphi" => Syntax {
            line_comments: &["//"],
            block_comment: Some(("{", "}")),
            quotes: "'",
            keywords: &[
                "program", "unit", "uses", "interface", "implementation", "initialization", "finalization", "begin", "end",
                "var", "const", "type", "record", "class", "object", "array", "of", "set", "file", "procedure", "function",
                "constructor", "destructor", "property", "read", "write", "public", "private", "protected", "published", "if",
                "then", "else", "case", "for", "to", "downto", "do", "while", "repeat", "until", "with", "try", "except",
                "finally", "raise", "and", "or", "not", "xor", "div", "mod", "in", "is", "as", "inherited", "override",
                "virtual", "abstract", "nil", "out", "self", "result",
            ],
            literals: &["true", "false", "nil"],
            types: &["integer", "cardinal", "int64", "byte", "word", "boolean", "char", "string", "ansistring", "single", "double", "extended", "pointer", "variant"],
            defs: &["program", "unit", "procedure", "function", "constructor", "destructor"],
            case_insensitive: true,
            calls: true,
            ..Default::default()
        },
        "Ada" => Syntax {
            line_comments: &["--"],
            quotes: "\"",
            keywords: &[
                "abort", "abs", "abstract", "accept", "access", "aliased", "all", "and", "array", "at", "begin", "body", "case",
                "constant", "declare", "delay", "delta", "digits", "do", "else", "elsif", "end", "entry", "exception", "exit",
                "for", "function", "generic", "goto", "if", "in", "interface", "is", "limited", "loop", "mod", "new", "not",
                "null", "of", "or", "others", "out", "overriding", "package", "pragma", "private", "procedure", "protected",
                "raise", "range", "record", "rem", "renames", "requeue", "return", "reverse", "select", "separate", "some",
                "subtype", "synchronized", "tagged", "task", "terminate", "then", "type", "until", "use", "when", "while",
                "with", "xor",
            ],
            literals: &["true", "false", "null"],
            types: &["integer", "natural", "positive", "float", "boolean", "character", "string"],
            defs: &["procedure", "function", "package", "type", "subtype"],
            case_insensitive: true,
            ..Default::default()
        },
        "COBOL" => Syntax {
            line_comments: &["*>"],
            quotes: "\"'",
            keywords: &[
                "identification", "environment", "data", "procedure", "division", "section", "working-storage", "linkage",
                "file", "program-id", "author", "select", "assign", "to", "fd", "pic", "picture", "value", "occurs", "times",
                "redefines", "comp", "display", "accept", "move", "add", "subtract", "multiply", "divide", "compute", "giving",
                "if", "then", "else", "end-if", "evaluate", "when", "other", "end-evaluate", "perform", "until", "varying",
                "from", "by", "end-perform", "call", "using", "returning", "open", "close", "read", "write", "rewrite", "delete",
                "start", "at", "end", "not", "and", "or", "stop", "run", "goback", "exit", "paragraph", "initialize", "string",
                "unstring", "inspect", "search",
            ],
            literals: &["zeros", "zeroes", "zero", "spaces", "space", "high-values", "low-values", "true", "false"],
            case_insensitive: true,
            ..Default::default()
        },
        "Prolog" => Syntax {
            line_comments: &["%"],
            block_comment: Some(("/*", "*/")),
            quotes: "\"'",
            keywords: &["is", "mod", "rem", "div", "not", "true", "fail", "false", "repeat", "cut", "dynamic", "module", "use_module"],
            builtins: &["write", "writeln", "nl", "read", "assert", "asserta", "assertz", "retract", "findall", "bagof", "setof", "member", "append", "length", "sort", "atom", "number", "var", "nonvar", "functor", "arg", "halt"],
            caps_types: true,
            calls: true,
            ..Default::default()
        },
        "VHDL" | "Verilog" => Syntax {
            line_comments: if lang == "VHDL" { &["--"] } else { &["//"] },
            block_comment: if lang == "Verilog" { Some(("/*", "*/")) } else { None },
            quotes: "\"",
            keywords: &[
                "library", "use", "entity", "is", "port", "generic", "in", "out", "inout", "buffer", "end", "architecture",
                "of", "begin", "signal", "variable", "constant", "type", "subtype", "component", "process", "if", "then",
                "elsif", "else", "case", "when", "others", "for", "loop", "while", "generate", "wait", "until", "map", "and",
                "or", "not", "xor", "nand", "nor", "downto", "to", "module", "endmodule", "input", "output", "wire", "reg",
                "logic", "bit", "byte", "int", "integer", "parameter", "localparam", "assign", "always", "always_ff",
                "always_comb", "initial", "posedge", "negedge", "function", "endfunction", "task", "endtask", "default",
                "endcase", "begin", "typedef", "enum", "struct", "package", "endpackage", "import",
            ],
            types: &["std_logic", "std_logic_vector", "unsigned", "signed", "boolean", "natural", "positive"],
            defs: &["entity", "architecture", "module", "function", "task", "package"],
            case_insensitive: lang == "VHDL",
            ..Default::default()
        },
        "ABAP" => Syntax {
            line_comments: &["\""],
            quotes: "'`",
            keywords: &[
                "report", "program", "include", "data", "types", "constants", "field-symbols", "tables", "parameters",
                "select-options", "type", "like", "table", "of", "standard", "sorted", "hashed", "with", "key", "value",
                "begin", "end", "select", "single", "from", "into", "corresponding", "fields", "where", "order", "group", "by",
                "up", "to", "rows", "endselect", "loop", "at", "assigning", "endloop", "if", "elseif", "else", "endif", "case",
                "when", "others", "endcase", "do", "times", "enddo", "while", "endwhile", "check", "exit", "continue", "return",
                "form", "using", "changing", "endform", "perform", "call", "function", "method", "class", "definition",
                "implementation", "public", "protected", "private", "section", "methods", "class-methods", "endmethod",
                "endclass", "interface", "endinterface", "try", "catch", "cleanup", "endtry", "raise", "write", "append",
                "insert", "modify", "delete", "read", "clear", "refresh", "free", "move", "and", "or", "not", "eq", "ne", "lt",
                "le", "gt", "ge", "is", "initial", "bound", "abap_true", "abap_false",
            ],
            literals: &["abap_true", "abap_false", "space"],
            case_insensitive: true,
            ..Default::default()
        },
        _ => return None,
    };
    Some(s)
}

fn is_ident_start(ch: char) -> bool {
    ch.is_alphabetic() || ch == '_'
}

fn is_ident(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

pub fn spans(lang: &str, text: &str) -> Vec<Span> {
    let lang = lang.trim();
    if text.is_empty() || lang.is_empty() {
        return vec![];
    }
    let lang = fdl_core::lang::exact(lang).unwrap_or(lang);
    if lang.eq_ignore_ascii_case(fdl_core::lang::PLAIN) {
        return vec![];
    }
    match lang {
        "HTML" | "XML" | "HTMLBars" | "Django" => markup(text, matches!(lang, "HTMLBars" | "Django")),
        "CSS" | "SCSS" => css(text),
        "Diff" => diff(text),
        "Markdown" => markdown_styled(text).into_iter().map(|(r, c, st)| (r, c, st.italic)).collect(),
        "JSON" => json(text),
        "YAML" => yaml(text),
        "TOML" | "Properties" => kv_config(text, lang == "Properties"),
        "Bash" | "Shell" => shell(text),
        "HTTP" => http(text),
        "LaTeX" => latex(text),
        "Assembly language" => assembly(text),
        "Gherkin" => gherkin(text),
        "Mermaid" => mermaid(text),
        _ => match syntax(lang) {
            Some(s) => code(&s, text),
            None => vec![],
        },
    }
}

pub fn styled_spans(lang: &str, text: &str) -> Vec<StyledSpan> {
    let lang = lang.trim();
    if text.is_empty() || lang.is_empty() {
        return vec![];
    }
    let lang = fdl_core::lang::exact(lang).unwrap_or(lang);
    if lang.eq_ignore_ascii_case(fdl_core::lang::PLAIN) {
        return vec![];
    }
    if lang == "Markdown" {
        return markdown_styled(text);
    }
    spans(lang, text)
        .into_iter()
        .map(|(r, c, italic)| (r, c, SpanStyle { italic, bold: false, strike: false }))
        .collect()
}

fn push(out: &mut Vec<Span>, r: Range<usize>, t: Tok) {
    if r.start < r.end {
        out.push((r, color(t), t == Tok::Comment));
    }
}

fn string_end(text: &str, i: usize, q: char) -> usize {
    let mut esc = false;
    for (k, ch) in text[i + q.len_utf8()..].char_indices() {
        let at = i + q.len_utf8() + k;
        if esc {
            esc = false;
        } else if ch == '\\' {
            esc = true;
        } else if ch == q {
            return at + ch.len_utf8();
        } else if ch == '\n' && q != '`' {
            return at;
        }
    }
    text.len()
}

fn number_end(text: &str, i: usize) -> usize {
    let b = text.as_bytes();
    let mut j = i;
    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || (b[j] == b'.' && j + 1 < b.len() && b[j + 1].is_ascii_digit())) {
        j += 1;
    }
    j
}

fn code(s: &Syntax, text: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut i = 0;
    let mut prev_word: Option<&str> = None;
    let has = |list: &[&str], w: &str| {
        if s.case_insensitive { list.iter().any(|k| k.eq_ignore_ascii_case(w)) } else { list.contains(&w) }
    };
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if let Some(lc) = s.line_comments.iter().find(|lc| rest.starts_with(**lc)) {
            let _ = lc;
            let end = rest.find('\n').map_or(text.len(), |k| i + k);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if let Some((open, close)) = s.block_comment
            && rest.starts_with(open)
        {
            let end = rest[open.len()..].find(close).map_or(text.len(), |k| i + open.len() + k + close.len());
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if s.rust_attrs && (rest.starts_with("#[") || rest.starts_with("#![")) {
            let open = if rest.starts_with("#![") { 3 } else { 2 };
            let mut depth = 1usize;
            let mut j = i + open;
            while j < text.len() && depth > 0 {
                let c2 = text[j..].chars().next().unwrap();
                if c2 == '[' { depth += 1; } else if c2 == ']' { depth -= 1; } else if c2 == '\n' { break; }
                j += c2.len_utf8();
            }
            push(&mut out, i..j, Tok::Attr);
            i = j;
            prev_word = None;
            continue;
        }
        if s.directives && (ch == '@' || ch == '#') {
            if ch == '@' && rest[1..].starts_with('"') {
                let end = string_end(text, i + 1, '"');
                push(&mut out, i..end, Tok::String);
                i = end;
                prev_word = None;
                continue;
            }
            let mut j = i + 1;
            while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c)) {
                j += c2.len_utf8();
            }
            if j > i + 1 {
                let w = &text[i..j];
                push(&mut out, i..j, Tok::Keyword);
                i = j;
                if matches!(w, "#import" | "#include") {
                    let gap = text[i..].len() - text[i..].trim_start_matches([' ', '\t']).len();
                    if text[i + gap..].starts_with('<') && let Some(k) = text[i + gap..].find(['>', '\n']).filter(|k| text[i + gap + k..].starts_with('>')) {
                        push(&mut out, i + gap..i + gap + k + 1, Tok::String);
                        i += gap + k + 1;
                    }
                }
                prev_word = Some(w);
                continue;
            }
        }
        if s.decorators && ch == '@' && rest[1..].chars().next().is_some_and(is_ident_start) {
            let mut j = i + 1;
            while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c) || *c == '.') {
                j += c2.len_utf8();
            }
            push(&mut out, i..j, Tok::Attr);
            i = j;
            prev_word = None;
            continue;
        }
        if s.py_strings && s.quotes.contains(ch) {
            let triple = if ch == '"' { "\"\"\"" } else { "'''" };
            if rest.starts_with(triple) {
                let end = rest[3..].find(triple).map_or(text.len(), |k| i + 3 + k + 3);
                push(&mut out, i..end, Tok::String);
                i = end;
                prev_word = None;
                continue;
            }
        }
        if s.quotes.contains(ch) {
            let lifetime = ch == '\'' && s.bang_macros && {
                let mut after = rest[1..].chars();
                let first = after.next();
                let second = after.next();
                !(first == Some('\\') || second == Some('\''))
            };
            if lifetime {
                let mut j = i + 1;
                while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c)) {
                    j += c2.len_utf8();
                }
                if j > i + 1 {
                    push(&mut out, i..j, Tok::Type);
                    i = j;
                    prev_word = None;
                    continue;
                }
            } else {
                let end = string_end(text, i, ch);
                push(&mut out, i..end, Tok::String);
                i = end;
                prev_word = None;
                continue;
            }
        }
        if !s.sigil_vars.is_empty() && s.sigil_vars.contains(ch) {
            let mut j = i + ch.len_utf8();
            if text[j..].starts_with('{') || text[j..].starts_with('(') {
                let close = if text[j..].starts_with('{') { '}' } else { ')' };
                j = text[j..].find([close, '\n']).map_or(text.len(), |k| if text[j + k..].starts_with(close) { j + k + 1 } else { j + k });
            } else {
                while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c) || *c == ':') {
                    j += c2.len_utf8();
                }
            }
            if j > i + 1 {
                let w = &text[i..j];
                let tok = if has(s.literals, w) { Tok::Literal } else { Tok::Type };
                push(&mut out, i..j, tok);
                i = j;
                continue;
            }
        }
        if ch.is_ascii_digit() {
            let end = number_end(text, i);
            push(&mut out, i..end, Tok::Number);
            i = end;
            prev_word = None;
            continue;
        }
        if is_ident_start(ch) {
            let mut j = i;
            let hyphen = s.case_insensitive && (has(s.builtins, "write-host") || has(s.keywords, "working-storage") || has(s.keywords, "field-symbols"));
            while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c) || (hyphen && *c == '-')) {
                j += c2.len_utf8();
            }
            let w = &text[i..j];
            let next = text[j..].chars().next();
            if s.py_strings
                && w.len() <= 2
                && w.chars().all(|c| "fFrRbBuU".contains(c))
                && let Some(q) = next.filter(|q| s.quotes.contains(*q))
            {
                let triple = if q == '"' { "\"\"\"" } else { "'''" };
                let end = if text[j..].starts_with(triple) {
                    text[j + 3..].find(triple).map_or(text.len(), |k| j + 3 + k + 3)
                } else {
                    string_end(text, j, q)
                };
                push(&mut out, i..end, Tok::String);
                i = end;
                prev_word = None;
                continue;
            }
            let tok = if prev_word.is_some_and(|p| has(s.defs, p)) {
                Some(Tok::Title)
            } else if s.bang_macros && next == Some('!') {
                j += 1;
                Some(Tok::BuiltIn)
            } else if has(s.keywords, w) {
                Some(Tok::Keyword)
            } else if has(s.literals, w) {
                Some(Tok::Literal)
            } else if has(s.types, w) {
                Some(Tok::Type)
            } else if has(s.builtins, w) {
                Some(Tok::BuiltIn)
            } else if s.calls && next == Some('(') && w.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_') {
                Some(Tok::Title)
            } else if s.caps_types && w.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && w.chars().any(|c| c.is_ascii_lowercase()) {
                Some(Tok::Type)
            } else {
                None
            };
            if let Some(t) = tok {
                push(&mut out, i..j, t);
            }
            prev_word = Some(w);
            i = j;
            continue;
        }
        if !ch.is_whitespace() {
            prev_word = None;
        }
        i += ch.len_utf8();
    }
    out
}

fn json(text: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if rest.starts_with("//") {
            let end = rest.find('\n').map_or(text.len(), |k| i + k);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if let Some(after) = rest.strip_prefix("/*") {
            let end = after.find("*/").map_or(text.len(), |k| i + 2 + k + 2);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if ch == '"' || ch == '\'' {
            let end = string_end(text, i, ch);
            let is_key = text[end..].trim_start_matches([' ', '\t']).starts_with(':');
            push(&mut out, i..end, if is_key { Tok::Attr } else { Tok::String });
            i = end;
            continue;
        }
        if ch.is_ascii_digit() || (ch == '-' && rest.as_bytes().get(1).is_some_and(u8::is_ascii_digit)) {
            let mut j = i + if ch == '-' { 1 } else { 0 };
            j = number_end(text, j);
            if matches!(text.as_bytes().get(j), Some(b'e' | b'E')) {
                j += 1;
                if matches!(text.as_bytes().get(j), Some(b'+' | b'-')) { j += 1; }
                while j < text.len() && text.as_bytes()[j].is_ascii_digit() { j += 1; }
            }
            push(&mut out, i..j, Tok::Number);
            i = j;
            continue;
        }
        if is_ident_start(ch) {
            let mut j = i;
            while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c)) { j += c2.len_utf8(); }
            let w = &text[i..j];
            if matches!(w, "true" | "false" | "null" | "NaN" | "Infinity") {
                push(&mut out, i..j, Tok::Literal);
            } else if text[j..].trim_start_matches([' ', '\t']).starts_with(':') {
                push(&mut out, i..j, Tok::Attr);
            }
            i = j;
            continue;
        }
        i += ch.len_utf8();
    }
    out
}

fn yaml_scalar(text: &str, base: usize, out: &mut Vec<Span>) {
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if ch == '#' && (i == 0 || text[..i].ends_with([' ', '\t'])) {
            push(out, base + i..base + text.len(), Tok::Comment);
            return;
        }
        if ch == '"' || ch == '\'' {
            let end = string_end(text, i, ch);
            push(out, base + i..base + end, Tok::String);
            i = end;
            continue;
        }
        if matches!(ch, '&' | '*' | '!') && rest[1..].chars().next().is_some_and(|c| !c.is_whitespace()) {
            let mut j = i + 1;
            while let Some(c2) = text[j..].chars().next().filter(|c| !c.is_whitespace() && !matches!(c, ',' | ']' | '}')) {
                j += c2.len_utf8();
            }
            push(out, base + i..base + j, Tok::Type);
            i = j;
            continue;
        }
        let boundary = i == 0 || text[..i].ends_with([' ', '\t', '[', '{', ',']);
        if boundary && (ch.is_ascii_digit() || (ch == '-' && rest.as_bytes().get(1).is_some_and(u8::is_ascii_digit))) {
            let end = number_end(text, i + if ch == '-' { 1 } else { 0 });
            let ok = text[end..].is_empty() || text[end..].starts_with([' ', '\t', ',', ']', '}', '#']);
            if ok {
                push(out, base + i..base + end, Tok::Number);
                i = end;
                continue;
            }
        }
        if boundary && (is_ident_start(ch) || ch == '~') {
            let mut j = i;
            while let Some(c2) = text[j..].chars().next().filter(|c| !c.is_whitespace() && !matches!(c, ',' | ']' | '}' | ':')) {
                j += c2.len_utf8();
            }
            let w = &text[i..j];
            if text[j..].starts_with(':') && (text[j + 1..].is_empty() || text[j + 1..].starts_with([' ', '\t'])) {
                push(out, base + i..base + j, Tok::Attr);
                i = j + 1;
                continue;
            }
            if matches!(w.to_ascii_lowercase().as_str(), "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~")
                && (text[j..].is_empty() || text[j..].starts_with([' ', '\t', ',', ']', '}', '#']))
            {
                push(out, base + i..base + j, Tok::Literal);
            }
            i = j;
            continue;
        }
        i += ch.len_utf8();
    }
}

fn yaml(text: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut at = 0;
    for line in text.split('\n') {
        let trimmed = line.trim_start_matches([' ', '\t']);
        let lead = line.len() - trimmed.len();
        if trimmed.starts_with('#') {
            push(&mut out, at + lead..at + line.len(), Tok::Comment);
        } else if matches!(trimmed.trim_end(), "---" | "...") {
            push(&mut out, at + lead..at + lead + 3, Tok::Keyword);
        } else {
            let mut off = lead;
            if let Some(after) = line[off..].strip_prefix("- ") {
                let _ = after;
                push(&mut out, at + off..at + off + 1, Tok::Keyword);
                off += 2;
                let sp = line[off..].len() - line[off..].trim_start_matches([' ', '\t']).len();
                off += sp;
            }
            let body = &line[off..];
            if let Some(colon) = find_yaml_colon(body) {
                let key_end = body[..colon].trim_end_matches([' ', '\t']).len();
                if key_end > 0 {
                    push(&mut out, at + off..at + off + key_end, Tok::Attr);
                }
                yaml_scalar(&body[colon + 1..], at + off + colon + 1, &mut out);
            } else {
                yaml_scalar(body, at + off, &mut out);
            }
        }
        at += line.len() + 1;
    }
    out
}

fn find_yaml_colon(s: &str) -> Option<usize> {
    let mut quote = None;
    let mut esc = false;
    for (i, ch) in s.char_indices() {
        if let Some(q) = quote {
            if esc { esc = false; }
            else if ch == '\\' && q == '"' { esc = true; }
            else if ch == q { quote = None; }
            continue;
        }
        match ch {
            '"' | '\'' if i == 0 => quote = Some(ch),
            '#' if i == 0 || s[..i].ends_with([' ', '\t']) => return None,
            ':' if s[i + 1..].is_empty() || s[i + 1..].starts_with([' ', '\t']) => return Some(i),
            _ => {}
        }
    }
    None
}

fn kv_config(text: &str, properties: bool) -> Vec<Span> {
    let mut out = vec![];
    let mut at = 0;
    for line in text.split('\n') {
        let trimmed = line.trim_start_matches([' ', '\t']);
        let lead = line.len() - trimmed.len();
        if trimmed.starts_with('#') || trimmed.starts_with(';') || (properties && trimmed.starts_with('!')) {
            push(&mut out, at + lead..at + line.len(), Tok::Comment);
        } else if trimmed.starts_with('[') && let Some(close) = trimmed.rfind(']') {
            push(&mut out, at + lead..at + lead + close + 1, Tok::Tag);
            let tail = &trimmed[close + 1..];
            if let Some(c) = tail.find('#') {
                push(&mut out, at + lead + close + 1 + c..at + line.len(), Tok::Comment);
            }
        } else {
            let sep = if properties {
                trimmed.find(['=', ':'])
            } else {
                trimmed.find('=')
            };
            if let Some(k) = sep {
                let key_end = trimmed[..k].trim_end_matches([' ', '\t']).len();
                if key_end > 0 {
                    push(&mut out, at + lead..at + lead + key_end, Tok::Attr);
                }
                yaml_scalar(&trimmed[k + 1..], at + lead + k + 1, &mut out);
            } else {
                yaml_scalar(trimmed, at + lead, &mut out);
            }
        }
        at += line.len() + 1;
    }
    out
}

fn shell(text: &str) -> Vec<Span> {
    const KW: &[&str] = &[
        "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function",
        "return", "local", "export", "select", "readonly", "declare", "typeset", "unset", "shift", "break", "continue",
        "trap", "eval", "exec", "source", "time", "set", "alias", "unalias",
    ];
    const PREFIX_CMDS: &[&str] = &["sudo", "env", "nohup", "time", "xargs", "command", "builtin", "exec"];
    let mut out = vec![];
    let mut i = 0;
    let mut cmd_pos = true;
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if ch == '\n' {
            cmd_pos = true;
            i += 1;
            continue;
        }
        if ch == ' ' || ch == '\t' {
            i += 1;
            continue;
        }
        if ch == '#' && (i == 0 || text[..i].ends_with([' ', '\t', '\n', ';', '(', '{'])) {
            let end = rest.find('\n').map_or(text.len(), |k| i + k);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if matches!(ch, '"' | '\'' | '`') {
            let end = string_end(text, i, ch);
            push(&mut out, i..end, Tok::String);
            i = end;
            cmd_pos = false;
            continue;
        }
        if ch == '$' {
            let mut j = i + 1;
            if text[j..].starts_with('{') {
                j = text[j..].find(['}', '\n']).map_or(text.len(), |k| if text[j + k..].starts_with('}') { j + k + 1 } else { j + k });
            } else if text[j..].starts_with('(') {
                cmd_pos = true;
                i += 2;
                continue;
            } else if text[j..].chars().next().is_some_and(|c| is_ident(c) || matches!(c, '@' | '*' | '#' | '?' | '-' | '$' | '!')) {
                let first = text[j..].chars().next().unwrap();
                if is_ident_start(first) {
                    while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c)) { j += c2.len_utf8(); }
                } else {
                    j += first.len_utf8();
                }
            }
            if j > i + 1 {
                push(&mut out, i..j, Tok::Type);
                i = j;
                cmd_pos = false;
                continue;
            }
        }
        if rest.starts_with("&&") || rest.starts_with("||") {
            cmd_pos = true;
            i += 2;
            continue;
        }
        if matches!(ch, '|' | ';' | '(' | '{') {
            cmd_pos = true;
            i += 1;
            continue;
        }
        if ch == '-' && !cmd_pos && rest[1..].chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '-') {
            let mut j = i + 1;
            while let Some(c2) = text[j..].chars().next().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) {
                j += c2.len_utf8();
            }
            push(&mut out, i..j, Tok::Attr);
            i = j;
            continue;
        }
        if ch.is_ascii_digit() && !cmd_pos && (i == 0 || text[..i].ends_with([' ', '\t', '=', ':', ','])) {
            let end = number_end(text, i);
            if text[end..].is_empty() || text[end..].starts_with([' ', '\t', '\n', ';', '|', '&', ')', '}']) {
                push(&mut out, i..end, Tok::Number);
                i = end;
                continue;
            }
        }
        if is_ident_start(ch) || (cmd_pos && ch == '.') {
            let mut j = i;
            while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c) || matches!(c, '-' | '.' | '/')) {
                j += c2.len_utf8();
            }
            let w = &text[i..j];
            if text[j..].starts_with('=') && !w.contains(['-', '/', '.']) {
                push(&mut out, i..j, Tok::Attr);
                i = j + 1;
                continue;
            }
            if KW.contains(&w) {
                push(&mut out, i..j, Tok::Keyword);
                cmd_pos = matches!(w, "if" | "then" | "else" | "elif" | "do" | "time" | "exec");
            } else if matches!(w, "true" | "false") {
                push(&mut out, i..j, Tok::Literal);
                cmd_pos = false;
            } else if cmd_pos {
                push(&mut out, i..j, Tok::BuiltIn);
                cmd_pos = PREFIX_CMDS.contains(&w);
            }
            i = j;
            continue;
        }
        if !matches!(ch, '&' | '>' | '<' | ')') {
            cmd_pos = false;
        }
        i += ch.len_utf8();
    }
    out
}

fn http(text: &str) -> Vec<Span> {
    const METHODS: &[&str] = &["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS", "CONNECT", "TRACE"];
    let mut out = vec![];
    let mut at = 0;
    let mut in_body = false;
    for (idx, line) in text.split('\n').enumerate() {
        let clean = line.strip_suffix('\r').unwrap_or(line);
        if in_body {
            let body = &text[at..];
            let trimmed = body.trim_start();
            let sub = if trimmed.starts_with('{') || trimmed.starts_with('[') {
                json(body)
            } else if trimmed.starts_with('<') {
                markup(body, false)
            } else {
                vec![]
            };
            for (r, c, it) in sub {
                out.push((at + r.start..at + r.end, c, it));
            }
            break;
        }
        if clean.is_empty() {
            in_body = idx > 0;
            at += line.len() + 1;
            continue;
        }
        if idx == 0 {
            if clean.starts_with("HTTP/") {
                let mut parts = clean.splitn(3, ' ');
                if let Some(proto) = parts.next() {
                    push(&mut out, at..at + proto.len(), Tok::Type);
                    let mut p = at + proto.len() + 1;
                    if let Some(code_s) = parts.next() {
                        push(&mut out, p..p + code_s.len(), Tok::Number);
                        p += code_s.len() + 1;
                        if let Some(reason) = parts.next() {
                            push(&mut out, p..p + reason.len(), Tok::Title);
                        }
                    }
                }
            } else if let Some((m, rest)) = clean.split_once(' ') && METHODS.contains(&m) {
                push(&mut out, at..at + m.len(), Tok::Keyword);
                let u_start = at + m.len() + 1;
                if let Some((uri, proto)) = rest.rsplit_once(' ') && proto.starts_with("HTTP/") {
                    push(&mut out, u_start..u_start + uri.len(), Tok::String);
                    push(&mut out, u_start + uri.len() + 1..at + clean.len(), Tok::Type);
                } else {
                    push(&mut out, u_start..at + clean.len(), Tok::String);
                }
            }
        } else if let Some(colon) = clean.find(':') {
            push(&mut out, at..at + colon, Tok::Attr);
            let val = &clean[colon + 1..];
            let lead = val.len() - val.trim_start().len();
            if lead < val.len() {
                push(&mut out, at + colon + 1 + lead..at + clean.len(), Tok::String);
            }
        }
        at += line.len() + 1;
    }
    out
}

fn latex(text: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if ch == '%' {
            let end = rest.find('\n').map_or(text.len(), |k| i + k);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if ch == '\\' {
            let mut j = i + 1;
            if let Some(next) = text[j..].chars().next() {
                if next.is_ascii_alphabetic() {
                    while let Some(c2) = text[j..].chars().next().filter(|c| c.is_ascii_alphabetic() || *c == '*') {
                        j += c2.len_utf8();
                    }
                } else {
                    j += next.len_utf8();
                }
            }
            let cmd = &text[i..j];
            push(&mut out, i..j, if matches!(cmd, "\\[" | "\\]" | "\\(" | "\\)") { Tok::Tag } else { Tok::Keyword });
            i = j;
            if matches!(cmd, "\\begin" | "\\end") && text[i..].starts_with('{') && let Some(k) = text[i + 1..].find(['}', '\n']).filter(|k| text[i + 1 + k..].starts_with('}')) {
                push(&mut out, i + 1..i + 1 + k, Tok::Type);
                i += k + 2;
            }
            continue;
        }
        if ch == '$' {
            let len = if rest.starts_with("$$") { 2 } else { 1 };
            push(&mut out, i..i + len, Tok::Tag);
            i += len;
            continue;
        }
        if ch.is_ascii_digit() {
            let end = number_end(text, i);
            push(&mut out, i..end, Tok::Number);
            i = end;
            continue;
        }
        i += ch.len_utf8();
    }
    out
}

fn assembly(text: &str) -> Vec<Span> {
    const OPS: &[&str] = &[
        "mov", "movb", "movw", "movl", "movq", "movzx", "movsx", "lea", "leaq", "add", "addl", "addq", "sub", "subl",
        "subq", "mul", "imul", "div", "idiv", "inc", "dec", "neg", "and", "or", "xor", "not", "shl", "shr", "sal", "sar",
        "rol", "ror", "cmp", "cmpl", "cmpq", "test", "jmp", "je", "jne", "jz", "jnz", "jg", "jge", "jl", "jle", "ja",
        "jae", "jb", "jbe", "call", "callq", "ret", "retq", "push", "pushq", "pop", "popq", "nop", "hlt", "syscall",
        "int", "leave", "enter", "ldr", "str", "ldp", "stp", "adr", "adrp", "b", "bl", "br", "blr", "cbz", "cbnz", "svc",
        "li", "la", "lw", "sw", "ld", "sd", "addi", "beq", "bne", "jal", "jalr", "ecall", "section", "global", "extern",
        "db", "dw", "dd", "dq", "equ",
    ];
    const REGS: &[&str] = &[
        "rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rbp", "rsp", "rip", "eax", "ebx", "ecx", "edx", "esi", "edi", "ebp",
        "esp", "ax", "bx", "cx", "dx", "si", "di", "bp", "sp", "al", "ah", "bl", "bh", "cl", "ch", "dl", "dh", "r8", "r9",
        "r10", "r11", "r12", "r13", "r14", "r15", "x0", "x1", "x2", "x3", "x4", "x5", "x6", "x7", "x8", "x9", "x10",
        "x29", "x30", "w0", "w1", "w2", "w3", "w4", "w5", "w6", "w7", "lr", "pc", "xzr", "wzr", "a0", "a1", "a2", "a3",
        "t0", "t1", "t2", "s0", "s1", "ra", "zero",
    ];
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if ch == ';' || rest.starts_with("//") || (ch == '#' && (i == 0 || text[..i].ends_with('\n'))) {
            let end = rest.find('\n').map_or(text.len(), |k| i + k);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if let Some(after) = rest.strip_prefix("/*") {
            let end = after.find("*/").map_or(text.len(), |k| i + 2 + k + 2);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if ch == '"' || ch == '\'' {
            let end = string_end(text, i, ch);
            push(&mut out, i..end, Tok::String);
            i = end;
            continue;
        }
        if ch == '%' && rest[1..].chars().next().is_some_and(is_ident_start) {
            let mut j = i + 1;
            while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c)) { j += c2.len_utf8(); }
            push(&mut out, i..j, Tok::Type);
            i = j;
            continue;
        }
        if (ch == '#' || ch == '$')
            && (rest[1..].chars().next().is_some_and(|c| c.is_ascii_digit())
                || (rest[1..].starts_with('-') && rest[2..].chars().next().is_some_and(|c| c.is_ascii_digit())))
        {
            let end = number_end(text, i + 1 + usize::from(rest[1..].starts_with('-')));
            push(&mut out, i..end, Tok::Number);
            i = end;
            continue;
        }
        if ch.is_ascii_digit() {
            let end = number_end(text, i);
            push(&mut out, i..end, Tok::Number);
            i = end;
            continue;
        }
        if is_ident_start(ch) || ch == '.' {
            let mut j = i + ch.len_utf8();
            while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c) || *c == '.') { j += c2.len_utf8(); }
            let w = &text[i..j];
            if text[j..].starts_with(':') {
                push(&mut out, i..j + 1, Tok::Title);
                i = j + 1;
                continue;
            }
            if (ch == '.' && j > i + 1) || OPS.iter().any(|o| o.eq_ignore_ascii_case(w)) {
                push(&mut out, i..j, Tok::Keyword);
            } else if REGS.iter().any(|r| r.eq_ignore_ascii_case(w)) {
                push(&mut out, i..j, Tok::Type);
            }
            i = j;
            continue;
        }
        i += ch.len_utf8();
    }
    out
}

fn gherkin(text: &str) -> Vec<Span> {
    const HEADS: &[&str] = &["Feature:", "Rule:", "Background:", "Scenario Outline:", "Scenario Template:", "Scenario:", "Examples:", "Scenarios:"];
    const STEPS: &[&str] = &["Given ", "When ", "Then ", "And ", "But ", "* "];
    let mut out = vec![];
    let mut at = 0;
    for line in text.split('\n') {
        let trimmed = line.trim_start_matches([' ', '\t']);
        let lead = line.len() - trimmed.len();
        if trimmed.starts_with('#') {
            push(&mut out, at + lead..at + line.len(), Tok::Comment);
        } else if trimmed.starts_with('@') {
            let mut i = lead;
            while i < line.len() {
                if line[i..].starts_with('@') {
                    let mut j = i + 1;
                    while let Some(c2) = line[j..].chars().next().filter(|c| !c.is_whitespace()) { j += c2.len_utf8(); }
                    push(&mut out, at + i..at + j, Tok::Attr);
                    i = j;
                } else {
                    i += line[i..].chars().next().unwrap().len_utf8();
                }
            }
        } else {
            let mut pos = lead;
            if let Some(h) = HEADS.iter().find(|h| trimmed.starts_with(**h)) {
                push(&mut out, at + lead..at + lead + h.len(), Tok::Keyword);
                pos = lead + h.len();
            } else if let Some(st) = STEPS.iter().find(|st| trimmed.starts_with(**st)) {
                push(&mut out, at + lead..at + lead + st.len() - 1, Tok::Keyword);
                pos = lead + st.len();
            }
            let mut i = pos;
            while i < line.len() {
                let rest = &line[i..];
                let ch = rest.chars().next().unwrap();
                if ch == '"' || ch == '\'' {
                    let end = string_end(line, i, ch);
                    push(&mut out, at + i..at + end, Tok::String);
                    i = end;
                } else if ch == '<' && let Some(k) = rest[1..].find('>') {
                    push(&mut out, at + i..at + i + k + 2, Tok::Type);
                    i += k + 2;
                } else if ch.is_ascii_digit() {
                    let end = number_end(line, i);
                    push(&mut out, at + i..at + end, Tok::Number);
                    i = end;
                } else {
                    i += ch.len_utf8();
                }
            }
        }
        at += line.len() + 1;
    }
    out
}

fn mermaid(text: &str) -> Vec<Span> {
    const KW: &[&str] = &[
        "graph", "flowchart", "sequenceDiagram", "classDiagram", "stateDiagram", "stateDiagram-v2", "erDiagram", "gantt",
        "pie", "journey", "gitGraph", "mindmap", "timeline", "quadrantChart", "xychart-beta", "subgraph", "end",
        "participant", "actor", "activate", "deactivate", "note", "Note", "over", "left", "right", "of", "loop", "alt",
        "else", "opt", "par", "and", "rect", "class", "state", "direction", "style", "classDef", "linkStyle", "click",
        "title", "section", "TD", "TB", "BT", "RL", "LR", "commit", "branch", "checkout", "merge", "dateFormat",
    ];
    const ARROWS: &[&str] = &["<-->", "-.->", "-->>", "->>", "-->", "==>", "---", "--x", "-x", "--o", "-o", "===", "-.-"];
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if rest.starts_with("%%") {
            let end = rest.find('\n').map_or(text.len(), |k| i + k);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if ch == '"' {
            let end = string_end(text, i, ch);
            push(&mut out, i..end, Tok::String);
            i = end;
            continue;
        }
        if let Some(arr) = ARROWS.iter().find(|a| rest.starts_with(**a)) {
            push(&mut out, i..i + arr.len(), Tok::Tag);
            i += arr.len();
            continue;
        }
        if ch.is_ascii_digit() {
            let end = number_end(text, i);
            push(&mut out, i..end, Tok::Number);
            i = end;
            continue;
        }
        if is_ident_start(ch) {
            let mut j = i;
            while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c) || *c == '-') { j += c2.len_utf8(); }
            let w = &text[i..j];
            if KW.contains(&w) {
                push(&mut out, i..j, Tok::Keyword);
            }
            i = j;
            continue;
        }
        i += ch.len_utf8();
    }
    out
}

fn markup(text: &str, templates: bool) -> Vec<Span> {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(text.len(), |k| i + k + 3);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if templates && (rest.starts_with("{{") || rest.starts_with("{%")) {
            let close = if rest.starts_with("{{") { "}}" } else { "%}" };
            let end = rest[2..].find(close).map_or(text.len(), |k| i + 2 + k + 2);
            push(&mut out, i..end, Tok::Keyword);
            i = end;
            continue;
        }
        if rest.starts_with('<') && rest[1..].chars().next().is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?')) {
            let mut j = i + 1;
            if text[j..].starts_with('/') || text[j..].starts_with('!') || text[j..].starts_with('?') {
                j += 1;
            }
            let name_start = j;
            while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c) || *c == '-' || *c == ':' || *c == '.') {
                j += c2.len_utf8();
            }
            push(&mut out, name_start..j, Tok::Tag);
            while j < text.len() && !text[j..].starts_with('>') {
                let c2 = text[j..].chars().next().unwrap();
                if c2 == '"' || c2 == '\'' {
                    let end = string_end(text, j, c2);
                    push(&mut out, j..end, Tok::String);
                    j = end;
                } else if is_ident_start(c2) {
                    let a = j;
                    while let Some(c3) = text[j..].chars().next().filter(|c| is_ident(*c) || *c == '-' || *c == ':') {
                        j += c3.len_utf8();
                    }
                    push(&mut out, a..j, Tok::Attr);
                } else {
                    j += c2.len_utf8();
                }
            }
            i = j;
            continue;
        }
        i += rest.chars().next().unwrap().len_utf8();
    }
    out
}

fn css(text: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut i = 0;
    let mut depth = 0;
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if let Some(body) = rest.strip_prefix("/*") {
            let end = body.find("*/").map_or(text.len(), |k| i + 2 + k + 2);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if rest.starts_with("//") {
            let end = rest.find('\n').map_or(text.len(), |k| i + k);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        match ch {
            '{' => depth += 1,
            '}' => depth = (depth - 1).max(0),
            '"' | '\'' => {
                let end = string_end(text, i, ch);
                push(&mut out, i..end, Tok::String);
                i = end;
                continue;
            }
            _ => {}
        }
        if ch.is_ascii_digit() || (ch == '#' && depth > 0) {
            let mut j = i + 1;
            while j < text.len() && (text.as_bytes()[j].is_ascii_alphanumeric() || text.as_bytes()[j] == b'.' || text.as_bytes()[j] == b'%') {
                j += 1;
            }
            push(&mut out, i..j, Tok::Number);
            i = j;
            continue;
        }
        if is_ident_start(ch) || ch == '-' || ch == '.' || ch == '#' || ch == '@' || ch == '$' {
            let mut j = i + ch.len_utf8();
            while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c) || *c == '-') {
                j += c2.len_utf8();
            }
            let after = text[j..].trim_start_matches([' ', '\t']).chars().next();
            let tok = if ch == '@' {
                Tok::Keyword
            } else if ch == '$' {
                Tok::Type
            } else if depth > 0 && matches!(after, Some(':' | '(')) {
                Tok::BuiltIn
            } else if depth == 0 {
                match ch {
                    '.' => Tok::Type,
                    '#' => Tok::Title,
                    _ => Tok::Tag,
                }
            } else {
                i = j;
                continue;
            };
            push(&mut out, i..j, tok);
            i = j;
            continue;
        }
        i += ch.len_utf8();
    }
    out
}

fn diff(text: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut at = 0;
    for line in text.split('\n') {
        let r = at..at + line.len();
        if line.starts_with('+') {
            push(&mut out, r, Tok::String);
        } else if line.starts_with('-') {
            push(&mut out, r, Tok::Tag);
        } else if line.starts_with("@@") {
            push(&mut out, r, Tok::Title);
        }
        at += line.len() + 1;
    }
    out
}

fn push_md(out: &mut Vec<StyledSpan>, r: Range<usize>, t: Tok, style: SpanStyle) {
    if r.start < r.end {
        out.push((r, color(t), style));
    }
}

fn md_fence(t: &str) -> Option<(u8, usize, &str)> {
    let b = *t.as_bytes().first()?;
    if b != b'`' && b != b'~' {
        return None;
    }
    let n = t.bytes().take_while(|&c| c == b).count();
    (n >= 3).then(|| (b, n, &t[n..]))
}

fn md_hr(t: &str) -> bool {
    let mut ch = 0u8;
    let mut n = 0usize;
    for b in t.bytes() {
        if b == b' ' || b == b'\t' {
            continue;
        }
        if ch == 0 {
            if !matches!(b, b'-' | b'*' | b'_') {
                return false;
            }
            ch = b;
        } else if b != ch {
            return false;
        }
        n += 1;
    }
    n >= 3
}

fn md_table_sep(t: &str) -> bool {
    t.contains('|')
        && t.contains('-')
        && t.bytes().all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
        && t.split('|').any(|cell| {
            let c = cell.trim().trim_matches(':');
            c.len() >= 2 && c.bytes().all(|b| b == b'-')
        })
}

fn md_word_boundary(line: &str, pos: usize, before: bool) -> bool {
    if before {
        line[..pos].chars().next_back().is_none_or(|c| !c.is_alphanumeric() && c != '_')
    } else {
        line[pos..].chars().next().is_none_or(|c| !c.is_alphanumeric() && c != '_')
    }
}

struct MdTickRuns {
    runs: Vec<(usize, usize)>,
    next_same: Vec<Option<usize>>,
}

impl MdTickRuns {
    fn build(line: &str) -> Self {
        let bytes = line.as_bytes();
        let mut runs = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'`' {
                let start = i;
                while i < bytes.len() && bytes[i] == b'`' {
                    i += 1;
                }
                runs.push((start, i - start));
            } else {
                i += 1;
            }
        }
        let mut order: Vec<usize> = (0..runs.len()).collect();
        order.sort_unstable_by_key(|&k| (runs[k].1, k));
        let mut next_same = vec![None; runs.len()];
        for w in order.windows(2) {
            if runs[w[0]].1 == runs[w[1]].1 {
                next_same[w[0]] = Some(w[1]);
            }
        }
        Self { runs, next_same }
    }

    fn lookup(&self, i: usize) -> (usize, Option<usize>) {
        let idx = self.runs.partition_point(|&(pos, _)| pos < i);
        let Some(&(pos, len)) = self.runs.get(idx) else { return (0, None) };
        if pos != i {
            return (0, None);
        }
        let close = self.next_same[idx].map(|j| self.runs[j].0 + self.runs[j].1);
        (len, close)
    }
}

#[derive(Default)]
struct MdScan {
    ticks: Option<MdTickRuns>,
    next_rbracket: Option<Option<usize>>,
    next_rbracket2: Option<Option<usize>>,
    next_rparen: Option<Option<usize>>,
    next_gt: Option<Option<usize>>,
    next_comment_end: Option<Option<usize>>,
    next_delim: [Option<Option<usize>>; 7],
    next_math: [Option<Option<usize>>; 2],
}

enum MdStep {
    Span(usize),
    Skip(usize),
}

fn md_next_byte(line: &str, cache: &mut Option<Option<usize>>, from: usize, needle: u8) -> Option<usize> {
    if let Some(pos) = *cache && pos.is_none_or(|p| p >= from) {
        return pos;
    }
    let found = line.as_bytes().get(from..)?.iter().position(|&b| b == needle).map(|rel| from + rel);
    *cache = Some(found);
    found
}

fn md_next_sub(line: &str, cache: &mut Option<Option<usize>>, from: usize, needle: &str) -> Option<usize> {
    if let Some(pos) = *cache && pos.is_none_or(|p| p >= from) {
        return pos;
    }
    let found = line.get(from..)?.find(needle).map(|rel| from + rel);
    *cache = Some(found);
    found
}

fn md_find_delim(line: &str, from: usize, delim: &str, word_bound: bool, cache: &mut Option<Option<usize>>) -> Option<usize> {
    let start = from + delim.len();
    if start >= line.len() {
        return None;
    }
    let first = line[start..].chars().next()?;
    if first.is_whitespace() || (delim.len() == 1 && first == delim.chars().next().unwrap()) {
        return None;
    }
    if let Some(pos) = *cache && pos.is_none_or(|p| p >= start) {
        return pos.map(|close| close + delim.len());
    }
    let mut scan = start;
    while let Some(rel) = line[scan..].find(delim) {
        let close = scan + rel;
        let prev = line[..close].chars().next_back();
        let after = close + delim.len();
        let doubled = delim.len() == 1 && line[after..].starts_with(delim);
        if prev.is_some_and(|c| !c.is_whitespace() && c != '\\')
            && !doubled
            && (!word_bound || md_word_boundary(line, after, false))
        {
            *cache = Some(Some(close));
            return Some(after);
        }
        scan = close + 1;
    }
    *cache = Some(None);
    None
}

fn md_inline_code_step(line: &str, i: usize, scan: &mut MdScan) -> Option<MdStep> {
    let runs = scan.ticks.get_or_insert_with(|| MdTickRuns::build(line));
    let (len, close) = runs.lookup(i);
    if len == 0 {
        return None;
    }
    Some(match close {
        Some(end) => MdStep::Span(end),
        None => MdStep::Skip(len),
    })
}

fn md_math_end(line: &str, i: usize, scan: &mut MdScan) -> Option<usize> {
    let double = line[i..].starts_with("$$");
    let delim = if double { "$$" } else { "$" };
    let start = i + delim.len();
    if start >= line.len() || (!double && line[start..].starts_with([' ', '\t', '$'])) {
        return None;
    }
    let cache = &mut scan.next_math[usize::from(double)];
    if let Some(pos) = *cache && pos.is_none_or(|p| p >= start) {
        return pos.map(|close| close + delim.len());
    }
    let mut pos = start;
    while let Some(rel) = line[pos..].find(delim) {
        let close = pos + rel;
        let prev = line[..close].chars().next_back();
        if prev != Some('\\') && (double || !matches!(prev, Some(' ' | '\t'))) {
            *cache = Some(Some(close));
            return Some(close + delim.len());
        }
        pos = close + 1;
    }
    *cache = Some(None);
    None
}

fn md_try_link_or_tag(
    line: &str,
    at: usize,
    i: usize,
    base_style: SpanStyle,
    scan: &mut MdScan,
    out: &mut Vec<StyledSpan>,
) -> Option<usize> {
    let rest = &line[i..];
    let ch = rest.chars().next()?;
    let is_img = rest.starts_with("![");
    if is_img || ch == '[' {
        let search_from = i + 1 + usize::from(is_img);
        if let Some(abs_bracket) = md_next_byte(line, &mut scan.next_rbracket, search_from, b']') {
            let tail_at = abs_bracket + 1;
            let tail = &line[tail_at..];
            let close_abs = if tail.starts_with('(') {
                md_next_byte(line, &mut scan.next_rparen, tail_at + 1, b')')
            } else if tail.starts_with('[') {
                md_next_byte(line, &mut scan.next_rbracket2, tail_at + 1, b']')
            } else {
                None
            };
            if let Some(end_abs) = close_abs {
                push_md(out, at + i..at + tail_at, Tok::Attr, base_style);
                push_md(out, at + tail_at..at + end_abs + 1, Tok::String, base_style);
                return Some(end_abs + 1);
            }
        }
    }
    if ch == '<' && let Some(gt_abs) = md_next_byte(line, &mut scan.next_gt, i + 1, b'>') {
        let inner = &line[i + 1..gt_abs];
        if inner.starts_with("http://") || inner.starts_with("https://") || inner.starts_with("mailto:") || (inner.contains('@') && !inner.contains(' ')) {
            push_md(out, at + i..at + gt_abs + 1, Tok::String, base_style);
            return Some(gt_abs + 1);
        }
        if rest.starts_with("<!--") && let Some(ce_abs) = md_next_sub(line, &mut scan.next_comment_end, i + 4, "-->") {
            push_md(out, at + i..at + ce_abs + 3, Tok::Comment, SpanStyle { italic: true, ..base_style });
            return Some(ce_abs + 3);
        }
        if inner.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '/') {
            push_md(out, at + i..at + gt_abs + 1, Tok::Tag, base_style);
            return Some(gt_abs + 1);
        }
    }
    None
}

fn md_try_emphasis(
    line: &str,
    at: usize,
    i: usize,
    base_style: SpanStyle,
    scan: &mut MdScan,
    out: &mut Vec<StyledSpan>,
) -> Option<usize> {
    let rest = &line[i..];
    if rest.starts_with("~~~") {
        return None;
    }
    if rest.starts_with("~~") && let Some(end) = md_find_delim(line, i, "~~", false, &mut scan.next_delim[0]) {
        push_md(out, at + i..at + end, Tok::Comment, SpanStyle { strike: true, ..base_style });
        return Some(end);
    }
    for (slot, (delim, tok, style, wb)) in [
        ("***", Tok::Keyword, SpanStyle { bold: true, italic: true, ..base_style }, false),
        ("___", Tok::Keyword, SpanStyle { bold: true, italic: true, ..base_style }, true),
        ("**", Tok::Keyword, SpanStyle { bold: true, ..base_style }, false),
        ("__", Tok::Keyword, SpanStyle { bold: true, ..base_style }, true),
        ("*", Tok::Type, SpanStyle { italic: true, ..base_style }, false),
        ("_", Tok::Type, SpanStyle { italic: true, ..base_style }, true),
    ]
    .into_iter()
    .enumerate()
    {
        if rest.starts_with(delim)
            && (!wb || md_word_boundary(line, i, true))
            && let Some(end) = md_find_delim(line, i, delim, wb, &mut scan.next_delim[slot + 1])
        {
            push_md(out, at + i..at + end, tok, style);
            return Some(end);
        }
    }
    None
}

fn md_try_inline(
    line: &str,
    at: usize,
    i: usize,
    table_row: bool,
    base_style: SpanStyle,
    scan: &mut MdScan,
    out: &mut Vec<StyledSpan>,
) -> Option<MdStep> {
    let rest = &line[i..];
    let ch = rest.chars().next()?;
    if ch == '\\' && rest.len() > 1 && rest.as_bytes()[1].is_ascii_punctuation() {
        push_md(out, at + i..at + i + 2, Tok::Comment, base_style);
        return Some(MdStep::Span(i + 2));
    }
    if table_row && ch == '|' {
        push_md(out, at + i..at + i + 1, Tok::Comment, base_style);
        return Some(MdStep::Span(i + 1));
    }
    if ch == '`' {
        return match md_inline_code_step(line, i, scan) {
            Some(MdStep::Span(end)) => {
                push_md(out, at + i..at + end, Tok::String, base_style);
                Some(MdStep::Span(end))
            }
            other => other,
        };
    }
    if ch == '$' && let Some(end) = md_math_end(line, i, scan) {
        push_md(out, at + i..at + end, Tok::Number, base_style);
        return Some(MdStep::Span(end));
    }
    md_try_link_or_tag(line, at, i, base_style, scan, out)
        .or_else(|| md_try_emphasis(line, at, i, base_style, scan, out))
        .map(MdStep::Span)
}

fn md_inline(
    line: &str,
    at: usize,
    start: usize,
    table_row: bool,
    base: Option<(Tok, SpanStyle)>,
    out: &mut Vec<StyledSpan>,
) {
    let base_style = base.map_or_else(SpanStyle::default, |(_, s)| s);
    let mut scan = MdScan::default();
    let mut i = start;
    let mut plain_start = start;
    while i < line.len() {
        let prev_len = out.len();
        match md_try_inline(line, at, i, table_row, base_style, &mut scan, out) {
            Some(MdStep::Span(next)) => {
                if plain_start < i && let Some((tok, st)) = base {
                    let added = out.split_off(prev_len);
                    push_md(out, at + plain_start..at + i, tok, st);
                    out.extend(added);
                }
                i = next;
                plain_start = i;
            }
            Some(MdStep::Skip(len)) => {
                i += len;
            }
            None => {
                i += line[i..].chars().next().unwrap().len_utf8();
            }
        }
    }
    if let Some((tok, st)) = base {
        push_md(out, at + plain_start..at + line.len(), tok, st);
    }
}

fn md_list_prefix(line: &str, at: usize, start: usize, out: &mut Vec<StyledSpan>) -> usize {
    let rest = &line[start..];
    let mut i = start;
    if rest.starts_with("- ") || rest.starts_with("* ") || rest.starts_with("+ ") {
        push_md(out, at + i..at + i + 1, Tok::Title, SpanStyle::default());
        i += 2;
    } else {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0
            && matches!(rest.as_bytes().get(digits), Some(b'.' | b')'))
            && rest.as_bytes().get(digits + 1) == Some(&b' ')
        {
            push_md(out, at + i..at + i + digits + 1, Tok::Number, SpanStyle::default());
            i += digits + 2;
        } else {
            return i;
        }
    }
    let after = &line[i..];
    if (after.starts_with("[ ]") || after.starts_with("[x]") || after.starts_with("[X]"))
        && after.as_bytes().get(3).is_none_or(|b| *b == b' ' || *b == b'\t')
    {
        let checked = !after.starts_with("[ ]");
        push_md(out, at + i..at + i + 3, if checked { Tok::Literal } else { Tok::Attr }, SpanStyle::default());
        i += 3;
    }
    i
}

fn markdown_styled(text: &str) -> Vec<StyledSpan> {
    let mut out = vec![];
    let mut at = 0;
    let mut fence: Option<(u8, usize)> = None;
    for line in text.split('\n') {
        let r = at..at + line.len();
        let t = line.trim_start();
        let lead = line.len() - t.len();
        if let Some((fc, flen)) = fence {
            if let Some((c2, n2, rest)) = md_fence(t) && c2 == fc && n2 >= flen && rest.trim().is_empty() {
                fence = None;
                push_md(&mut out, r, Tok::Comment, SpanStyle { italic: true, ..Default::default() });
            } else {
                push_md(&mut out, r, Tok::String, SpanStyle::default());
            }
        } else if let Some((fc, flen, info)) = md_fence(t) {
            fence = Some((fc, flen));
            push_md(&mut out, at + lead..at + lead + flen, Tok::Comment, SpanStyle { italic: true, ..Default::default() });
            let info_trim = info.trim();
            if !info_trim.is_empty() {
                let info_lead = info.len() - info.trim_start().len();
                let start = at + lead + flen + info_lead;
                push_md(&mut out, start..start + info_trim.len(), Tok::Type, SpanStyle::default());
            }
        } else if md_hr(t) {
            push_md(&mut out, at + lead..at + line.len(), Tok::Comment, SpanStyle::default());
        } else {
            let hashes = t.bytes().take_while(|&b| b == b'#').count();
            if (1..=6).contains(&hashes) && t.as_bytes().get(hashes).is_none_or(|b| *b == b' ' || *b == b'\t') {
                let bold = SpanStyle { bold: true, ..Default::default() };
                push_md(&mut out, at + lead..at + lead + hashes, Tok::Keyword, bold);
                let mut body = lead + hashes;
                while line.as_bytes().get(body).is_some_and(|b| *b == b' ' || *b == b'\t') {
                    body += 1;
                }
                md_inline(line, at, body, false, Some((Tok::Tag, bold)), &mut out);
            } else if t.starts_with('[') && let Some(mid) = t[1..].find("]:") && mid > 0 {
                push_md(&mut out, at + lead..at + lead + mid + 2, Tok::Attr, SpanStyle::default());
                push_md(&mut out, at + lead + mid + 2..at + line.len(), Tok::String, SpanStyle::default());
            } else if md_table_sep(t) {
                push_md(&mut out, at + lead..at + line.len(), Tok::Comment, SpanStyle::default());
            } else {
                let mut i = lead;
                while line[i..].starts_with('>') {
                    push_md(&mut out, at + i..at + i + 1, Tok::Title, SpanStyle::default());
                    i += 1;
                    while line.as_bytes().get(i).is_some_and(|b| *b == b' ' || *b == b'\t') {
                        i += 1;
                    }
                }
                i = md_list_prefix(line, at, i, &mut out);
                let table_row = t.starts_with('|') || line[i..].contains(" | ");
                md_inline(line, at, i, table_row, None, &mut out);
            }
        }
        at += line.len() + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(lang: &str, text: &str) -> Vec<(String, u32)> {
        spans(lang, text)
            .into_iter()
            .map(|(r, h, _)| {
                let rgb: gpui::Rgba = h.into();
                let v = ((rgb.r * 255.).round() as u32) << 16 | ((rgb.g * 255.).round() as u32) << 8 | (rgb.b * 255.).round() as u32;
                (text[r].to_string(), v)
            })
            .collect()
    }

    #[test]
    fn rust() {
        let k = kinds("Rust", "fn main() {\n    println!(\"hi\"); // x\n    let n: u8 = 3;\n}");
        assert_eq!(
            k,
            vec![
                ("fn".into(), 0xb2565c),
                ("main".into(), 0x5f7e43),
                ("println!".into(), 0x5f7e43),
                ("\"hi\"".into(), 0x89713a),
                ("// x".into(), 0x8d9096),
                ("let".into(), 0xb2565c),
                ("u8".into(), 0x3878b1),
                ("3".into(), 0x9759b3),
            ]
        );
    }

    #[test]
    fn markup_tags() {
        let k = kinds("HTML", "<a href=\"x\">t</a>");
        assert_eq!(k[0], ("a".into(), 0xb2565c));
        assert_eq!(k[1], ("href".into(), 0x3878b1));
        assert_eq!(k[2], ("\"x\"".into(), 0x89713a));
        assert_eq!(k[3], ("a".into(), 0xb2565c));
    }

    #[test]
    fn python_strings() {
        let k = kinds("Python", "x = f\"a{b}\"\n\"\"\"l1\nl2\"\"\"");
        assert_eq!(k, vec![("f\"a{b}\"".into(), 0x89713a), ("\"\"\"l1\nl2\"\"\"".into(), 0x89713a)]);
    }

    #[test]
    fn objective_c() {
        let src = "#import \"Loggin.h\"\n#import <Foundation/Foundation.h>\n@protocol Loggin <NSObject>\n- (void)log;\n@end\n@interface Animal : NSObject <Loggin>\n@property (nonatomic, copy) NSString *name;\n@end\n- (id)init { self = [super init]; NSLog(@\"hi %@\", self.name); return self ? self : nil; } // x\nBOOL ok = YES;";
        let words: std::collections::HashMap<String, u32> = kinds("Objective-C", src).into_iter().collect();
        let (kw, string, ty, title, lit, func) = (0xb2565c, 0x89713a, 0x3878b1, 0x5f7e43, 0x9759b3, 0x5f7e43);
        for (w, c) in [
            ("#import", kw), ("\"Loggin.h\"", string), ("<Foundation/Foundation.h>", string), ("@protocol", kw), ("@end", kw),
            ("@interface", kw), ("Animal", title), ("NSObject", ty), ("@property", kw), ("nonatomic", kw), ("copy", kw),
            ("NSString", ty), ("void", ty), ("id", ty), ("self", kw), ("super", kw), ("NSLog", func), ("@\"hi %@\"", string),
            ("nil", lit), ("YES", lit), ("BOOL", ty), ("// x", 0x8d9096),
        ] {
            assert_eq!(words.get(w), Some(&c), "{w}");
        }
    }

    #[test]
    fn plain_is_uncoloured() {
        assert!(spans("Plain Text", "fn main() {}").is_empty());
        assert!(spans("plain text", "fn main() {}").is_empty());
        assert!(spans("plaintext", "fn main() {}").is_empty());
    }

    #[test]
    fn aliases_and_case_normalize() {
        let rs_canon = kinds("Rust", "fn main() { let x = 1; }");
        assert_eq!(kinds("rust", "fn main() { let x = 1; }"), rs_canon);
        assert_eq!(kinds("rs", "fn main() { let x = 1; }"), rs_canon);
        assert!(!spans("py", "def f(x):\n    return x + 1").is_empty());
        assert!(!spans("python3", "def f(x):\n    return x + 1").is_empty());
        assert!(!spans("js", "const x = 42;").is_empty());
        assert!(!spans("ts", "interface User { id: number }").is_empty());
        assert!(!spans("cpp", "#include <vector>\nint main() { return 0; }").is_empty());
        assert!(!spans("sh", "echo \"$HOME\"").is_empty());
        assert!(!spans("yml", "name: app\nenabled: true").is_empty());
        assert!(!spans("jsonc", "{\"key\": \"val\", \"n\": 1}").is_empty());
        assert!(!spans("mysql", "SELECT id FROM users WHERE active = 1;").is_empty());
    }

    #[test]
    fn missing_and_upgraded_languages_highlight() {
        let j: std::collections::HashMap<String, u32> = kinds("JSON", "{\"name\": \"alice\", \"ok\": true, \"n\": 42}").into_iter().collect();
        assert_eq!(j.get("\"name\""), Some(&0x3878b1));
        assert_eq!(j.get("\"alice\""), Some(&0x89713a));
        assert_eq!(j.get("true"), Some(&0x9759b3));
        assert_eq!(j.get("42"), Some(&0x9759b3));

        let y: std::collections::HashMap<String, u32> = kinds("YAML", "# cfg\nname: \"demo\"\ncount: 3\ndebug: true\n").into_iter().collect();
        assert_eq!(y.get("# cfg"), Some(&0x8d9096));
        assert_eq!(y.get("name"), Some(&0x3878b1));
        assert_eq!(y.get("\"demo\""), Some(&0x89713a));
        assert_eq!(y.get("3"), Some(&0x9759b3));
        assert_eq!(y.get("true"), Some(&0x9759b3));

        let t: std::collections::HashMap<String, u32> = kinds("TOML", "[package]\nname = \"omn\"\nport = 8080 # hi\n").into_iter().collect();
        assert_eq!(t.get("[package]"), Some(&0xb2565c));
        assert_eq!(t.get("name"), Some(&0x3878b1));
        assert_eq!(t.get("\"omn\""), Some(&0x89713a));
        assert_eq!(t.get("8080"), Some(&0x9759b3));
        assert_eq!(t.get("# hi"), Some(&0x8d9096));

        let sh: std::collections::HashMap<String, u32> = kinds("Bash", "#!/bin/bash\nif [ -f \"$FILE\" ]; then\n  echo --color $USER\nfi\n").into_iter().collect();
        assert_eq!(sh.get("#!/bin/bash"), Some(&0x8d9096));
        assert_eq!(sh.get("if"), Some(&0xb2565c));
        assert_eq!(sh.get("echo"), Some(&0x5f7e43));
        assert_eq!(sh.get("--color"), Some(&0x3878b1));
        assert_eq!(sh.get("$USER"), Some(&0x3878b1));

        assert!(!spans("HTTP", "POST /api/v1 HTTP/1.1\nContent-Type: application/json\n\n{\"ok\": true}").is_empty());
        assert!(!spans("LaTeX", "% note\n\\documentclass{article}\n\\begin{document}$x^2$\\end{document}").is_empty());
        assert!(!spans("Assembly language", ".section .text\nmain:\n  mov %rax, 0x10 ; load\n  ret\n").is_empty());
        assert!(!spans("Gherkin", "@smoke\nFeature: Login\n  Scenario: Valid user\n    Given user \"alice\"\n    Then status is 200\n").is_empty());
        assert!(!spans("Mermaid", "%% diagram\nflowchart TD\n  A[\"Start\"] --> B[\"End\"]\n").is_empty());

        let c: std::collections::HashMap<String, u32> = kinds("C", "#include <stdio.h>\nint main() { printf(\"ok\"); return 0; }").into_iter().collect();
        assert_eq!(c.get("#include"), Some(&0xb2565c));
        assert_eq!(c.get("<stdio.h>"), Some(&0x89713a));
        let html = kinds("HTML", "1 < 2 && <div class=\"a\">ok</div>");
        assert!(html.iter().any(|(w, _)| w == "div"), "standalone `<` must not break later HTML tags: {html:?}");
    }

    #[test]
    fn all_registered_languages_produce_valid_sorted_non_overlapping_spans() {
        let sample = |name: &str| match name {
            "HTML" | "XML" | "HTMLBars" | "Django" => "<div class=\"box\">{{ title }}</div>",
            "CSS" | "SCSS" => ".card { color: #336df4; margin: 12px; /* note */ }",
            "Diff" => "@@ -1,2 +1,2 @@\n-old\n+new\n",
            "Markdown" => "# Title\nSee `code` and **bold** [link](https://example.com)\n",
            "JSON" => "{\"id\": 1, \"ok\": true, \"name\": \"test\"}",
            "YAML" => "name: demo\nport: 8080\nenabled: true\n",
            "TOML" | "Properties" => "[app]\nname = \"demo\"\nport = 8080\n",
            "Bash" | "Shell" => "echo \"hi $USER\" # comment\n",
            "HTTP" => "GET /index.html HTTP/1.1\nHost: example.com\n",
            "LaTeX" => "\\section{Intro} $E = mc^2$ % comment",
            "Assembly language" => "main:\n  mov eax, 1 ; comment\n  ret\n",
            "Gherkin" => "Feature: Demo\n  Scenario: Run\n    Given \"input\" 1\n",
            "Mermaid" => "flowchart LR\n  A[\"One\"] --> B[\"Two\"]\n",
            "Nginx" => "server { listen 80; location / { proxy_pass http://127.0.0.1:8080; } }",
            "Apache" => "<VirtualHost *:80>\nServerName example.com\n</VirtualHost>",
            "Dockerfile" => "FROM rust:1.80\nRUN cargo build --release\n",
            "Makefile" => "all:\n\techo \"build\"\n",
            "CMake" => "cmake_minimum_required(VERSION 3.20)\nproject(Demo)\n",
            "GraphQL" => "query GetUser($id: ID!) { user(id: $id) { name } }",
            "SQL" => "SELECT id, name FROM users WHERE active = true;",
            "COBOL" => "IDENTIFICATION DIVISION.\nPROGRAM-ID. HELLO.\nDISPLAY \"HI\".\nSTOP RUN.",
            "ABAP" => "REPORT zdemo.\nDATA lv_x TYPE i VALUE 1.\nWRITE 'hi'.",
            "Prolog" => "parent(tom, bob). % fact\nmain :- write('hi'), true.",
            "Lisp" | "Scheme" => "(define (square x) (* x x)) ; sq",
            "Fortran" => "program demo\n  integer :: n = 1\n  print *, 'hi'\nend program demo",
            "SAS" => "data work.out; set work.in; if x > 1 then y = 'ok'; run;",
            "VBScript" | "Visual Basic" => "Function Add(x)\n  If x > 0 Then Add = x + 1\nEnd Function",
            "Delphi" => "program Demo; begin writeln('hi'); end.",
            "Ada" => "procedure Main is begin null; end Main;",
            "VHDL" => "entity Demo is end entity; -- vhdl",
            "Verilog" => "module demo(input wire clk); assign y = 1; endmodule",
            _ => "function demo(x) { return \"hi\" + 42; } // comment\n# note\nlet y = true;",
        };
        for &(name, _, _) in fdl_core::lang::LANGS {
            if name == fdl_core::lang::PLAIN {
                continue;
            }
            let text = sample(name);
            let out = spans(name, text);
            assert!(!out.is_empty(), "language {name:?} produced zero highlight spans");
            let mut prev_end = 0usize;
            for (r, _, _) in &out {
                assert!(r.start < r.end && r.end <= text.len(), "{name}: invalid range {r:?}");
                assert!(text.is_char_boundary(r.start) && text.is_char_boundary(r.end), "{name}: non-UTF8 boundary {r:?}");
                assert!(r.start >= prev_end, "{name}: overlapping or unsorted spans (prev_end={prev_end}, cur={r:?})");
                prev_end = r.end;
            }
        }
    }

    #[test]
    fn markdown_gfm_highlighting_and_styles() {
        let src = "# Heading with `code`\n\n> - [x] **bold** *italic* ***both*** ~~strike~~ ![img](a.png) <https://example.com> $x^2$\n1. foo_bar_baz ``a ` b`` <span>hi</span>\n---\n| A | B |\n| --- | :---: |\n| 1 | 2 |\n```rust\nlet x = 1;\n```\n";
        let out = styled_spans("Markdown", src);
        let mut prev_end = 0usize;
        for (r, _, _) in &out {
            assert!(r.start < r.end && r.end <= src.len(), "invalid range {r:?}");
            assert!(src.is_char_boundary(r.start) && src.is_char_boundary(r.end));
            assert!(r.start >= prev_end, "overlap prev={prev_end} cur={r:?}");
            prev_end = r.end;
        }
        let find = |needle: &str| {
            out.iter().find(|(r, _, _)| &src[r.clone()] == needle).map(|(_, _, st)| *st)
        };
        assert!(find("#").is_some_and(|s| s.bold));
        assert!(find("Heading with ").is_some_and(|s| s.bold));
        assert!(find("`code`").is_some_and(|s| s.bold));
        assert!(find("**bold**").is_some_and(|s| s.bold && !s.italic));
        assert!(find("*italic*").is_some_and(|s| s.italic && !s.bold));
        assert!(find("***both***").is_some_and(|s| s.bold && s.italic));
        assert!(find("~~strike~~").is_some_and(|s| s.strike));
        assert!(find("[x]").is_some());
        assert!(find("1.").is_some());
        assert!(find("``a ` b``").is_some());
        assert!(find("![img]").is_some());
        assert!(find("<https://example.com>").is_some());
        assert!(find("$x^2$").is_some());
        assert!(find("<span>").is_some());
        assert!(find("---").is_some());
        assert!(find("| --- | :---: |").is_some());
        assert!(find("rust").is_some());
        assert!(find("_bar_").is_none(), "snake_case underscores must not trigger italic");
    }

    #[test]
    fn markdown_pathological_inline_runs_linear_time() {
        let cases = [
            format!("a{}", "`".repeat(50_000)),
            "[".repeat(50_000),
            format!("{}]", "[".repeat(50_000)),
            format!("{}(", "[".repeat(50_000)),
            format!("{}][", "[".repeat(25_000)),
            "<".repeat(50_000),
            format!("{}>", "<!--".repeat(12_500)),
            "**a ".repeat(12_500),
            "*a ".repeat(16_000),
            "~~a ".repeat(12_500),
            "_a ".repeat(16_000),
            "$a ".repeat(16_000),
            format!("# a{}", "`".repeat(20_000)),
        ];
        let start = std::time::Instant::now();
        for src in &cases {
            let out = styled_spans("Markdown", src);
            let mut prev_end = 0usize;
            for (r, _, _) in &out {
                assert!(r.start < r.end && r.end <= src.len());
                assert!(src.is_char_boundary(r.start) && src.is_char_boundary(r.end));
                assert!(r.start >= prev_end);
                prev_end = r.end;
            }
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(2), "pathological markdown scan took {:?}", start.elapsed());
    }
}
