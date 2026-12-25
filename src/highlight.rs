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
enum Tok { Comment, Keyword, Literal, String, Number, BuiltIn, Type, Title, Tag, Attr }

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

const F_BANG_MACROS: u16 = 1 << 0;
const F_CAPS_TYPES: u16 = 1 << 1;
const F_CI: u16 = 1 << 2;
const F_PY_STR: u16 = 1 << 3;
const F_DIRECTIVES: u16 = 1 << 4;
const F_DECORATORS: u16 = 1 << 5;
const F_CALLS: u16 = 1 << 6;
const F_RUST_ATTRS: u16 = 1 << 7;
const F_HYPHEN_ID: u16 = 1 << 8;

struct LangSpec {
    langs: &'static [&'static str],
    line_c: &'static [&'static str],
    block_c: Option<(&'static str, &'static str)>,
    quotes: &'static str,
    sigils: &'static str,
    kw: &'static [&'static str],
    lit: &'static [&'static str],
    bi: &'static [&'static str],
    ty: &'static [&'static str],
    def: &'static [&'static str],
    ops: &'static [&'static str],
    flags: u16,
}

const EMPTY: &[&str] = &[];
const C_LINE: &[&str] = &["//"];
const HASH_LINE: &[&str] = &["#"];
const DASH_LINE: &[&str] = &["--"];
const PCT_LINE: &[&str] = &["%"];
const C_HASH_LINE: &[&str] = &["//", "#"];
const C_BLK: Option<(&str, &str)> = Some(("/*", "*/"));

const LIT_NIL: &[&str] = &["false", "nil", "true"];
const LIT_NULL: &[&str] = &["false", "null", "true"];
const LIT_C_LIKE: &[&str] = &["False", "NULL", "None", "True", "false", "nil", "null", "nullptr", "true", "undefined"];

const BASE: LangSpec = LangSpec {
    langs: EMPTY, line_c: EMPTY, block_c: None, quotes: "\"'", sigils: "",
    kw: EMPTY, lit: EMPTY, bi: EMPTY, ty: EMPTY, def: EMPTY, ops: EMPTY, flags: 0,
};

macro_rules! lang {
    ($langs:expr, $lc:expr, $bc:expr, $fl:expr $(, $f:ident : $v:expr)* $(,)?) => {
        LangSpec { langs: $langs, line_c: $lc, block_c: $bc, flags: $fl, $($f: $v,)* ..BASE }
    };
}

const JS_KW: &[&str] = &["abstract", "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "declare",
    "default", "delete", "do", "else", "enum", "export", "extends", "finally", "for", "from", "function", "get", "if", "implements", "import",
    "in", "infer", "instanceof", "interface", "is", "keyof", "let", "loop", "namespace", "new", "of", "override", "private", "protected",
    "public", "readonly", "return", "satisfies", "set", "static", "super", "switch", "then", "this", "throw", "try", "type", "typeof",
    "unless", "until", "var", "void", "when", "while", "with", "yield"];
const JS_LIT: &[&str] = &["Infinity", "NaN", "false", "null", "true", "undefined"];
const JS_BI: &[&str] = &["Array", "Boolean", "Buffer", "Date", "Error", "JSON", "Map", "Math", "Number", "Object", "Promise", "RegExp", "Set",
    "String", "Symbol", "URL", "clearInterval", "clearTimeout", "console", "document", "exports", "fetch", "globalThis", "module",
    "parseFloat", "parseInt", "process", "require", "setInterval", "setTimeout", "window"];
const JS_TY: &[&str] = &["Awaited", "Exclude", "Extract", "Omit", "Partial", "Pick", "Readonly", "Record", "Required", "ReturnType", "any",
    "bigint", "boolean", "never", "number", "object", "string", "symbol", "unknown"];
const JS_DEF: &[&str] = &["class", "function", "interface"];

const JVM_KW: &[&str] = &["abstract", "as", "async", "await", "break", "case", "catch", "class", "companion", "const", "continue", "contract",
    "data", "default", "defer", "delegate", "delete", "do", "echo", "else", "enum", "event", "explicit", "export", "extends", "extension",
    "extern", "fallthrough", "fileprivate", "final", "finally", "fn", "for", "foreach", "from", "fun", "func", "function", "get", "goto",
    "guard", "if", "implements", "import", "in", "include", "infix", "init", "inline", "inout", "interface", "internal", "is", "late",
    "lateinit", "let", "lock", "mapping", "match", "memory", "message", "mixin", "modifier", "mutating", "namespace", "new", "object",
    "oneof", "open", "operator", "optional", "out", "override", "package", "params", "payable", "pragma", "private", "protected", "protocol",
    "public", "pure", "readonly", "record", "ref", "repeat", "repeated", "require", "required", "return", "returns", "rpc", "sealed",
    "select", "self", "service", "set", "sizeof", "static", "storage", "struct", "super", "suspend", "switch", "synchronized", "syntax",
    "template", "this", "throw", "throws", "trait", "try", "typealias", "typedef", "typeof", "unchecked", "union", "unsafe", "use", "using",
    "val", "var", "view", "virtual", "volatile", "when", "where", "while", "with", "yield"];
const JVM_TY: &[&str] = &["Any", "Array", "Bool", "Boolean", "Double", "Float", "Future", "Int", "List", "Long", "Map", "Object", "Option",
    "Optional", "Result", "Set", "Stream", "String", "Task", "Unit", "Void", "address", "bool", "boolean", "byte", "bytes", "bytes32", "char",
    "decimal", "double", "float", "int", "int16", "int256", "int32", "int64", "int8", "ivec2", "ivec3", "ivec4", "long", "mat2", "mat3",
    "mat4", "sampler2D", "short", "signed", "size_t", "string", "uint", "uint16", "uint256", "uint32", "uint64", "uint8", "unsigned", "vec2",
    "vec3", "vec4", "void"];
const JVM_DEF: &[&str] = &["class", "contract", "enum", "fun", "func", "function", "interface", "message", "protocol", "record", "service",
    "struct", "trait"];

const ERL_KW: &[&str] = &["after", "alias", "and", "andalso", "band", "begin", "bnot", "bor", "bsl", "bsr", "bxor", "case", "catch", "cond",
    "def", "defimpl", "defmacro", "defmodule", "defp", "defprotocol", "defstruct", "div", "do", "else", "end", "fn", "for", "fun", "if",
    "import", "in", "let", "not", "of", "or", "orelse", "quote", "raise", "receive", "rem", "require", "rescue", "try", "unless", "unquote",
    "use", "when", "with", "xor"];
const ERL_LIT: &[&str] = &["error", "false", "nil", "ok", "true"];
const ERL_DEF: &[&str] = &["def", "defmacro", "defmodule", "defp"];

const HDL_KW: &[&str] = &["always", "always_comb", "always_ff", "and", "architecture", "assign", "begin", "bit", "buffer", "byte", "case",
    "component", "constant", "default", "downto", "else", "elsif", "end", "endcase", "endfunction", "endmodule", "endpackage", "endtask",
    "entity", "enum", "for", "function", "generate", "generic", "if", "import", "in", "initial", "inout", "input", "int", "integer", "is",
    "library", "localparam", "logic", "loop", "map", "module", "nand", "negedge", "nor", "not", "of", "or", "others", "out", "output",
    "package", "parameter", "port", "posedge", "process", "reg", "signal", "struct", "subtype", "task", "then", "to", "type", "typedef",
    "until", "use", "variable", "wait", "when", "while", "wire", "xor"];
const HDL_TY: &[&str] = &["boolean", "natural", "positive", "signed", "std_logic", "std_logic_vector", "unsigned"];
const HDL_DEF: &[&str] = &["architecture", "entity", "function", "module", "package", "task"];
const MERMAID_ARROWS: &[&str] = &["<-->", "-.->", "-->>", "->>", "-->", "==>", "---", "--x", "-x", "--o", "-o", "===", "-.-"];

const LANG_SPECS: &[LangSpec] = &[
    lang!(&["Rust"], C_LINE, C_BLK, F_BANG_MACROS | F_CAPS_TYPES | F_CALLS | F_RUST_ATTRS,
        kw: &["Self", "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "fn", "for", "if",
            "impl", "in", "let", "loop", "macro_rules", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "static", "struct",
            "super", "trait", "type", "union", "unsafe", "use", "where", "while"],
        lit: &["Err", "None", "Ok", "Some", "false", "true"],
        ty: &["Arc", "BTreeMap", "Box", "Cow", "Future", "HashMap", "HashSet", "Option", "Path", "PathBuf", "Pin", "Rc", "Result", "String",
            "Vec", "bool", "char", "f32", "f64", "i128", "i16", "i32", "i64", "i8", "isize", "str", "u128", "u16", "u32", "u64", "u8", "usize"],
        def: &["enum", "fn", "mod", "struct", "trait", "type", "union"]),
    lang!(&["JavaScript", "TypeScript"], C_LINE, C_BLK, F_CAPS_TYPES | F_DECORATORS | F_CALLS,
        quotes: "\"'`", kw: JS_KW, lit: JS_LIT, bi: JS_BI, ty: JS_TY, def: JS_DEF),
    lang!(&["CoffeeScript"], HASH_LINE, Some(("###", "###")), F_CAPS_TYPES | F_DECORATORS | F_CALLS,
        quotes: "\"'`", kw: JS_KW, lit: JS_LIT, bi: JS_BI, ty: JS_TY, def: JS_DEF),
    lang!(&["Python"], HASH_LINE, None, F_PY_STR | F_DECORATORS | F_CALLS,
        kw: &["and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def", "del", "elif", "else", "except",
            "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "match", "nonlocal", "not", "or", "pass", "raise",
            "return", "try", "while", "with", "yield"],
        lit: &["False", "None", "True"],
        bi: &["abs", "all", "any", "bin", "bool", "bytes", "chr", "classmethod", "cls", "dict", "divmod", "enumerate", "filter", "float",
            "getattr", "hasattr", "hex", "id", "input", "int", "isinstance", "issubclass", "iter", "len", "list", "map", "max", "min",
            "next", "object", "oct", "open", "ord", "pow", "print", "property", "range", "repr", "reversed", "round", "self", "set",
            "setattr", "sorted", "staticmethod", "str", "sum", "super", "tuple", "type", "zip"],
        def: &["class", "def"]),
    lang!(&["Go"], C_LINE, C_BLK, F_CALLS, quotes: "\"'`",
        kw: &["break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if",
            "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type", "var"],
        lit: &["false", "iota", "nil", "true"],
        bi: &["append", "cap", "clear", "close", "complex", "copy", "delete", "imag", "len", "make", "max", "min", "new", "panic", "print",
            "println", "real", "recover"],
        ty: &["any", "bool", "byte", "comparable", "complex128", "complex64", "error", "float32", "float64", "int", "int16", "int32",
            "int64", "int8", "rune", "string", "uint", "uint16", "uint32", "uint64", "uint8", "uintptr"],
        def: &["func"]),
    lang!(&["Objective-C"], C_LINE, C_BLK, F_CAPS_TYPES | F_DIRECTIVES | F_CALLS,
        kw: &["__block", "__kindof", "__strong", "__unsafe_unretained", "__weak", "assign", "atomic", "auto", "break", "bycopy", "byref",
            "case", "const", "continue", "copy", "default", "do", "else", "enum", "extern", "for", "getter", "goto", "if", "in", "inline",
            "inout", "nonatomic", "nonnull", "nullable", "oneway", "out", "readonly", "readwrite", "register", "retain", "return", "self",
            "setter", "sizeof", "static", "strong", "struct", "super", "switch", "typedef", "typeof", "union", "volatile", "weak", "while"],
        lit: &["NO", "NULL", "Nil", "YES", "false", "nil", "true"],
        bi: &["NSAssert", "NSLocalizedString", "NSLog", "NSStringFromClass", "NSStringFromSelector", "dispatch_async", "dispatch_once"],
        ty: &["BOOL", "Class", "IMP", "SEL", "bool", "char", "double", "float", "id", "instancetype", "int", "int32_t", "int64_t", "long",
            "short", "signed", "size_t", "uint32_t", "uint64_t", "uint8_t", "unsigned", "void"],
        def: &["@class", "@implementation", "@interface", "@protocol"]),
    lang!(&["C", "C++"], C_LINE, C_BLK, F_DIRECTIVES | F_CALLS,
        kw: &["alignas", "alignof", "and", "asm", "auto", "break", "case", "catch", "class", "co_await", "co_return", "co_yield", "concept",
            "const", "const_cast", "consteval", "constexpr", "constinit", "continue", "decltype", "default", "delete", "do", "dynamic_cast",
            "else", "enum", "explicit", "export", "extern", "final", "for", "friend", "goto", "if", "inline", "mutable", "namespace", "new",
            "noexcept", "not", "operator", "or", "override", "private", "protected", "public", "register", "reinterpret_cast", "requires",
            "restrict", "return", "sizeof", "static", "static_assert", "static_cast", "struct", "switch", "template", "this",
            "thread_local", "throw", "try", "typedef", "typeid", "typename", "union", "using", "virtual", "volatile", "while"],
        lit: &["NULL", "false", "nullptr", "true"],
        bi: &["calloc", "fprintf", "free", "malloc", "memcpy", "memset", "printf", "realloc", "scanf", "snprintf", "sprintf", "std", "strlen"],
        ty: &["FILE", "bool", "char", "char16_t", "char32_t", "char8_t", "double", "float", "int", "int16_t", "int32_t", "int64_t", "int8_t",
            "intptr_t", "long", "map", "optional", "ptrdiff_t", "set", "shared_ptr", "short", "signed", "size_t", "span", "ssize_t",
            "string", "string_view", "uint16_t", "uint32_t", "uint64_t", "uint8_t", "uintptr_t", "unique_ptr", "unordered_map",
            "unordered_set", "unsigned", "variant", "vector", "void", "wchar_t"],
        def: &["class", "enum", "namespace", "struct", "union"]),
    lang!(&["Java", "Kotlin", "Swift", "Dart", "Scala", "Groovy", "D", "Apex"], C_LINE, C_BLK, F_CAPS_TYPES | F_DECORATORS | F_CALLS,
        kw: JVM_KW, lit: LIT_C_LIKE, ty: JVM_TY, def: JVM_DEF),
    lang!(&["C#"], C_LINE, C_BLK, F_CAPS_TYPES | F_DIRECTIVES | F_CALLS, kw: JVM_KW, lit: LIT_C_LIKE, ty: JVM_TY, def: JVM_DEF),
    lang!(&["Solidity"], C_LINE, C_BLK, F_DECORATORS | F_CALLS, kw: JVM_KW, lit: LIT_C_LIKE, ty: JVM_TY, def: JVM_DEF),
    lang!(&["OpenGL Shading Language"], C_LINE, C_BLK, F_DIRECTIVES | F_CALLS, kw: JVM_KW, lit: LIT_C_LIKE, ty: JVM_TY, def: JVM_DEF),
    lang!(&["ProtoBuf"], C_LINE, C_BLK, F_CAPS_TYPES | F_CALLS, kw: JVM_KW, lit: LIT_C_LIKE, ty: JVM_TY, def: JVM_DEF),
    lang!(&["Thrift"], C_HASH_LINE, C_BLK, F_CAPS_TYPES | F_CALLS, kw: JVM_KW, lit: LIT_C_LIKE, ty: JVM_TY, def: JVM_DEF),
    lang!(&["PHP"], C_HASH_LINE, C_BLK, F_CAPS_TYPES | F_DECORATORS | F_CALLS, sigils: "$", kw: JVM_KW, lit: LIT_C_LIKE, ty: JVM_TY, def: JVM_DEF),
    lang!(&["PowerShell"], HASH_LINE, Some(("<#", "#>")), F_CI | F_CALLS | F_HYPHEN_ID, sigils: "$",
        kw: &["begin", "break", "catch", "class", "continue", "data", "define", "do", "dynamicparam", "else", "elseif", "end", "enum",
            "exit", "filter", "finally", "for", "foreach", "from", "function", "hidden", "if", "in", "inlinescript", "parallel", "param",
            "process", "return", "sequence", "static", "switch", "throw", "trap", "try", "until", "using", "var", "while", "workflow"],
        lit: &["$false", "$null", "$true", "false", "null", "true"],
        bi: &["cat", "cd", "clear", "cls", "convertfrom-json", "convertto-json", "copy-item", "cp", "dir", "echo", "foreach-object",
            "format-list", "format-table", "get-childitem", "get-command", "get-content", "get-help", "get-item", "get-location",
            "get-process", "get-service", "import-module", "invoke-restmethod", "invoke-webrequest", "ls", "move-item", "mv", "new-item",
            "pwd", "remove-item", "rm", "select-object", "set-content", "set-item", "set-location", "sort-object", "start-service",
            "stop-process", "stop-service", "test-path", "where-object", "write-error", "write-host", "write-output", "write-warning"]),
    lang!(&["Dockerfile"], HASH_LINE, None, F_CI, sigils: "$",
        kw: &["add", "arg", "as", "cmd", "copy", "entrypoint", "env", "expose", "from", "healthcheck", "label", "maintainer", "onbuild",
            "run", "shell", "stopsignal", "user", "volume", "workdir"],
        lit: &["false", "none", "true"]),
    lang!(&["Makefile"], HASH_LINE, None, 0, sigils: "$",
        kw: &["define", "else", "endef", "endif", "export", "ifdef", "ifeq", "ifndef", "ifneq", "include", "override", "private", "sinclude",
            "undefine", "unexport", "vpath"],
        bi: &["abspath", "addprefix", "addsuffix", "and", "basename", "call", "dir", "error", "eval", "filter", "findstring", "firstword",
            "flavor", "foreach", "if", "info", "join", "lastword", "notdir", "or", "origin", "patsubst", "phony", "realpath", "shell",
            "sort", "strip", "subst", "suffix", "value", "warning", "wildcard", "word", "wordlist", "words"]),
    lang!(&["CMake"], HASH_LINE, Some(("#[[", "]]")), F_CI | F_CALLS, quotes: "\"", sigils: "$",
        kw: &["alias", "and", "block", "break", "cache", "continue", "defined", "else", "elseif", "endblock", "endforeach", "endfunction",
            "endif", "endmacro", "endwhile", "exists", "force", "foreach", "function", "if", "imported", "in", "interface", "languages",
            "macro", "matches", "module", "not", "object", "or", "parent_scope", "private", "public", "quiet", "required", "return",
            "shared", "static", "target", "version", "while"],
        lit: &["false", "no", "notfound", "off", "on", "true", "yes"],
        bi: &["add_compile_options", "add_custom_command", "add_custom_target", "add_definitions", "add_executable", "add_library",
            "add_subdirectory", "add_test", "cmake_minimum_required", "configure_file", "enable_testing", "file", "find_library",
            "find_package", "find_path", "find_program", "include", "include_directories", "install", "link_directories", "list", "math",
            "message", "option", "project", "set", "set_target_properties", "string", "target_compile_definitions",
            "target_compile_features", "target_compile_options", "target_include_directories", "target_link_libraries", "target_sources",
            "unset"]),
    lang!(&["Nginx"], HASH_LINE, None, 0, sigils: "$",
        kw: &["access_log", "add_header", "alias", "allow", "auth_basic", "autoindex", "break", "client_max_body_size", "default_type",
            "deny", "error_log", "error_page", "events", "expires", "fastcgi_param", "fastcgi_pass", "geo", "gzip", "gzip_types", "http",
            "if", "include", "index", "internal", "keepalive_timeout", "limit_except", "listen", "location", "log_format", "mail", "map",
            "pid", "proxy_buffering", "proxy_cache", "proxy_connect_timeout", "proxy_http_version", "proxy_pass", "proxy_read_timeout",
            "proxy_redirect", "proxy_set_header", "resolver", "return", "rewrite", "root", "sendfile", "server", "server_name", "set",
            "ssl_certificate", "ssl_certificate_key", "ssl_ciphers", "ssl_protocols", "stream", "tcp_nodelay", "tcp_nopush", "try_files",
            "types", "upstream", "user", "uwsgi_pass", "worker_connections", "worker_processes"],
        lit: &["auto", "default_server", "http2", "last", "off", "on", "permanent", "redirect", "ssl"]),
    lang!(&["Apache"], HASH_LINE, None, F_CI,
        kw: &["addhandler", "addtype", "alias", "allow", "allowoverride", "customlog", "deny", "directory", "directoryindex",
            "directorymatch", "documentroot", "else", "elseif", "errordocument", "errorlog", "files", "filesmatch", "header", "if",
            "ifdefine", "ifmodule", "include", "includeoptional", "limit", "limitexcept", "listen", "loadmodule", "location",
            "locationmatch", "loglevel", "options", "order", "proxy", "proxypass", "proxypassreverse", "proxypreservehost", "redirect",
            "redirectmatch", "requestheader", "require", "rewritebase", "rewritecond", "rewriteengine", "rewriterule", "satisfy",
            "scriptalias", "serveradmin", "serveralias", "servername", "setenv", "setenvif", "sethandler", "sslcertificatefile",
            "sslcertificatekeyfile", "sslengine", "sslprotocol", "virtualhost"],
        lit: &["all", "denied", "from", "granted", "none", "off", "on"]),
    lang!(&["Perl"], HASH_LINE, None, F_CALLS, quotes: "\"'`", sigils: "$@%",
        kw: &["BEGIN", "END", "and", "bless", "cmp", "defined", "delete", "die", "do", "else", "elsif", "eq", "eval", "exists", "for",
            "foreach", "ge", "goto", "gt", "if", "last", "le", "local", "lt", "my", "ne", "next", "no", "not", "or", "our", "package",
            "redo", "ref", "require", "return", "state", "sub", "undef", "unless", "until", "use", "warn", "while", "xor"],
        lit: &["undef"],
        bi: &["chomp", "chop", "close", "each", "grep", "join", "keys", "length", "map", "open", "pop", "print", "printf", "push", "say",
            "scalar", "shift", "sort", "split", "substr", "unshift", "values"],
        def: &["package", "sub"]),
    lang!(&["SQL"], DASH_LINE, C_BLK, F_CI | F_CALLS, quotes: "'\"`",
        kw: &["add", "all", "alter", "analyze", "and", "any", "as", "asc", "auto_increment", "begin", "between", "by", "cascade", "case",
            "check", "column", "commit", "conflict", "constraint", "create", "cross", "database", "default", "delete", "desc", "distinct",
            "drop", "else", "end", "except", "exists", "explain", "fetch", "first", "foreign", "from", "full", "function", "grant",
            "group", "having", "if", "ilike", "in", "index", "inner", "insert", "intersect", "into", "is", "join", "key", "left", "like",
            "limit", "natural", "next", "not", "nothing", "nulls", "offset", "on", "only", "or", "order", "outer", "over", "partition",
            "primary", "procedure", "recursive", "references", "rename", "replace", "restrict", "returning", "revoke", "right",
            "rollback", "rows", "schema", "select", "serial", "set", "similar", "some", "table", "temp", "temporary", "then",
            "transaction", "trigger", "truncate", "union", "unique", "update", "using", "values", "view", "when", "where", "window", "with"],
        lit: &["current_date", "current_time", "current_timestamp", "false", "null", "true"],
        bi: &["abs", "avg", "cast", "ceil", "coalesce", "concat", "convert", "count", "date_trunc", "dense_rank", "floor", "group_concat",
            "json_extract", "jsonb_extract_path", "lag", "lead", "length", "lower", "max", "min", "now", "nullif", "rank", "round",
            "row_number", "string_agg", "substr", "substring", "sum", "trim", "upper"],
        ty: &["bigint", "blob", "bool", "boolean", "bytea", "char", "clob", "date", "datetime", "decimal", "double", "enum", "float", "int",
            "integer", "interval", "json", "jsonb", "mediumint", "nchar", "numeric", "nvarchar", "real", "smallint", "text", "time",
            "timestamp", "timestamptz", "tinyint", "uuid", "varchar"]),
    lang!(&["Ruby"], HASH_LINE, None, F_CAPS_TYPES | F_CALLS, quotes: "\"'`", sigils: "@$",
        kw: &["alias", "and", "attr_accessor", "attr_reader", "attr_writer", "begin", "break", "case", "class", "def", "defined?", "do",
            "else", "elsif", "end", "ensure", "extend", "for", "if", "in", "include", "lambda", "module", "next", "not", "or", "prepend",
            "private", "proc", "protected", "public", "raise", "redo", "require", "require_relative", "rescue", "retry", "return", "self",
            "super", "then", "undef", "unless", "until", "when", "while", "yield"],
        lit: LIT_NIL, bi: &["each", "gets", "inject", "loop", "map", "p", "pp", "print", "puts", "reduce", "reject", "select"],
        def: &["class", "def", "module"]),
    lang!(&["Lua"], DASH_LINE, Some(("--[[", "]]")), F_CALLS,
        kw: &["and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in", "local", "not", "or", "repeat", "return",
            "then", "until", "while"],
        lit: LIT_NIL,
        bi: &["assert", "coroutine", "debug", "error", "getmetatable", "io", "ipairs", "math", "next", "os", "pairs", "pcall", "print",
            "rawget", "rawset", "require", "select", "setmetatable", "string", "table", "tonumber", "tostring", "type", "xpcall"],
        def: &["function"]),
    lang!(&["GraphQL"], HASH_LINE, None, F_CAPS_TYPES | F_DECORATORS, quotes: "\"",
        kw: &["directive", "enum", "extend", "fragment", "implements", "input", "interface", "mutation", "on", "query", "repeatable",
            "scalar", "schema", "subscription", "type", "union"],
        lit: LIT_NULL, ty: &["Boolean", "Float", "ID", "Int", "String"],
        def: &["enum", "fragment", "input", "interface", "mutation", "query", "scalar", "subscription", "type", "union"]),
    lang!(&["R"], HASH_LINE, None, F_CALLS,
        kw: &["break", "else", "for", "function", "if", "in", "next", "repeat", "return", "while"],
        lit: &["F", "FALSE", "Inf", "NA", "NULL", "NaN", "T", "TRUE"],
        bi: &["apply", "c", "cat", "data.frame", "factor", "ggplot", "head", "lapply", "length", "library", "list", "matrix", "max", "mean",
            "min", "ncol", "nrow", "paste", "paste0", "plot", "print", "rep", "require", "sapply", "sd", "seq", "sprintf", "str", "sum",
            "summary", "tail", "vector"]),
    lang!(&["Julia"], HASH_LINE, Some(("#=", "=#")), F_CAPS_TYPES | F_CALLS,
        kw: &["abstract", "baremodule", "begin", "break", "catch", "const", "continue", "do", "else", "elseif", "end", "export", "finally",
            "for", "function", "global", "if", "import", "in", "isa", "let", "local", "macro", "module", "mutable", "primitive", "quote",
            "return", "struct", "try", "type", "using", "where", "while"],
        lit: &["Inf", "NaN", "false", "missing", "nothing", "true"],
        bi: &["collect", "filter", "length", "map", "ones", "pop!", "print", "println", "push!", "range", "size", "sum", "zeros"],
        def: &["function", "macro", "module", "struct"]),
    lang!(&["MATLAB"], PCT_LINE, Some(("%{", "%}")), F_CALLS, quotes: "'\"",
        kw: &["break", "case", "catch", "classdef", "continue", "else", "elseif", "end", "for", "function", "global", "if", "methods",
            "otherwise", "parfor", "persistent", "properties", "return", "spmd", "switch", "try", "while"],
        lit: &["Inf", "NaN", "eps", "false", "inf", "nan", "pi", "true"],
        bi: &["abs", "cos", "disp", "exp", "eye", "figure", "fprintf", "length", "linspace", "log", "max", "mean", "min", "ones", "plot",
            "sin", "size", "sprintf", "sqrt", "sum", "zeros"],
        def: &["classdef", "function"]),
    lang!(&["Haskell"], DASH_LINE, Some(("{-", "-}")), F_CAPS_TYPES,
        kw: &["case", "class", "data", "default", "deriving", "do", "else", "forall", "foreign", "hiding", "if", "import", "in", "infix",
            "infixl", "infixr", "instance", "let", "module", "newtype", "of", "qualified", "then", "type", "where"],
        lit: &["False", "Just", "Left", "Nothing", "Right", "True"],
        ty: &["Applicative", "Bool", "Char", "Double", "Either", "Eq", "Float", "Functor", "IO", "Int", "Integer", "Maybe", "Monad", "Ord",
            "Ordering", "Read", "Show", "String"]),
    lang!(&["Erlang"], PCT_LINE, None, F_CAPS_TYPES | F_CALLS, kw: ERL_KW, lit: ERL_LIT, def: ERL_DEF),
    lang!(&["Elixir"], HASH_LINE, None, F_CAPS_TYPES | F_CALLS, kw: ERL_KW, lit: ERL_LIT, def: ERL_DEF),
    lang!(&["Lisp", "Scheme"], &[";"], Some(("#|", "|#")), 0, quotes: "\"",
        kw: &["and", "apply", "begin", "case", "cond", "defclass", "defconstant", "define", "defmacro", "defn", "defparameter", "defstruct",
            "defun", "defvar", "do", "eval", "export", "fn", "funcall", "if", "import", "lambda", "let", "let*", "letrec", "library",
            "loop", "module", "not", "ns", "or", "progn", "quasiquote", "quote", "require", "return", "set!", "setf", "setq", "unless",
            "unquote", "values", "when"],
        lit: &["#f", "#t", "false", "nil", "t", "true"],
        bi: &["append", "car", "cdr", "cons", "display", "eq?", "equal?", "filter", "format", "length", "list", "map", "newline", "null?",
            "pair?", "print", "reduce"],
        def: &["define", "defmacro", "defn", "defun"]),
    lang!(&["Fortran"], &["!"], None, F_CI | F_CALLS,
        kw: &["allocatable", "allocate", "call", "case", "close", "contains", "cycle", "deallocate", "default", "dimension", "do", "else",
            "elseif", "elsewhere", "end", "enddo", "endif", "exit", "function", "if", "implicit", "in", "inout", "intent", "interface",
            "module", "none", "only", "open", "optional", "out", "parameter", "pointer", "print", "private", "program", "public", "read",
            "result", "return", "save", "select", "stop", "subroutine", "target", "then", "type", "use", "where", "while", "write"],
        lit: &[".false.", ".true.", "false", "true"],
        ty: &["character", "complex", "double", "integer", "logical", "precision", "real"],
        def: &["function", "module", "program", "subroutine", "type"]),
    lang!(&["SAS"], EMPTY, C_BLK, F_CI,
        kw: &["and", "array", "as", "by", "cards", "class", "create", "data", "datalines", "do", "drop", "else", "end", "eq", "filename",
            "footnote", "format", "from", "ge", "group", "gt", "if", "in", "informat", "input", "join", "keep", "label", "le", "length",
            "libname", "lt", "macro", "mend", "merge", "model", "ne", "not", "on", "options", "or", "order", "output", "proc", "quit",
            "rename", "retain", "run", "select", "set", "sql", "table", "tables", "then", "title", "var", "where"]),
    lang!(&["VBScript", "Visual Basic"], &["'"], None, F_CI | F_CALLS, quotes: "\"",
        kw: &["and", "andalso", "as", "byref", "byval", "call", "case", "catch", "class", "const", "dim", "do", "each", "else", "elseif",
            "end", "error", "exit", "explicit", "finally", "for", "friend", "function", "goto", "if", "imports", "in", "is", "let", "like",
            "loop", "me", "mod", "module", "mustoverride", "mybase", "namespace", "new", "next", "not", "on", "option", "optional", "or",
            "orelse", "overloads", "overrides", "private", "property", "protected", "public", "readonly", "redim", "resume", "return",
            "select", "set", "shared", "static", "step", "strict", "sub", "then", "throw", "to", "try", "until", "wend", "while", "with",
            "xor"],
        lit: &["empty", "false", "nothing", "null", "true"],
        ty: &["boolean", "byte", "char", "date", "decimal", "double", "integer", "long", "object", "short", "single", "string", "variant"],
        def: &["class", "function", "module", "property", "sub"]),
    lang!(&["Delphi"], C_LINE, Some(("{", "}")), F_CI | F_CALLS, quotes: "'",
        kw: &["abstract", "and", "array", "as", "begin", "case", "class", "const", "constructor", "destructor", "div", "do", "downto",
            "else", "end", "except", "file", "finalization", "finally", "for", "function", "if", "implementation", "in", "inherited",
            "initialization", "interface", "is", "mod", "nil", "not", "object", "of", "or", "out", "override", "private", "procedure",
            "program", "property", "protected", "public", "published", "raise", "read", "record", "repeat", "result", "self", "set",
            "then", "to", "try", "type", "unit", "until", "uses", "var", "virtual", "while", "with", "write", "xor"],
        lit: LIT_NIL,
        ty: &["ansistring", "boolean", "byte", "cardinal", "char", "double", "extended", "int64", "integer", "pointer", "single", "string",
            "variant", "word"],
        def: &["constructor", "destructor", "function", "procedure", "program", "unit"]),
    lang!(&["Ada"], DASH_LINE, None, F_CI, quotes: "\"",
        kw: &["abort", "abs", "abstract", "accept", "access", "aliased", "all", "and", "array", "at", "begin", "body", "case", "constant",
            "declare", "delay", "delta", "digits", "do", "else", "elsif", "end", "entry", "exception", "exit", "for", "function",
            "generic", "goto", "if", "in", "interface", "is", "limited", "loop", "mod", "new", "not", "null", "of", "or", "others", "out",
            "overriding", "package", "pragma", "private", "procedure", "protected", "raise", "range", "record", "rem", "renames",
            "requeue", "return", "reverse", "select", "separate", "some", "subtype", "synchronized", "tagged", "task", "terminate", "then",
            "type", "until", "use", "when", "while", "with", "xor"],
        lit: LIT_NULL, ty: &["boolean", "character", "float", "integer", "natural", "positive", "string"],
        def: &["function", "package", "procedure", "subtype", "type"]),
    lang!(&["COBOL"], &["*>"], None, F_CI | F_HYPHEN_ID,
        kw: &["accept", "add", "and", "assign", "at", "author", "by", "call", "close", "comp", "compute", "data", "delete", "display",
            "divide", "division", "else", "end", "end-evaluate", "end-if", "end-perform", "environment", "evaluate", "exit", "fd", "file",
            "from", "giving", "goback", "identification", "if", "initialize", "inspect", "linkage", "move", "multiply", "not", "occurs",
            "open", "or", "other", "paragraph", "perform", "pic", "picture", "procedure", "program-id", "read", "redefines", "returning",
            "rewrite", "run", "search", "section", "select", "start", "stop", "string", "subtract", "then", "times", "to", "unstring",
            "until", "using", "value", "varying", "when", "working-storage", "write"],
        lit: &["false", "high-values", "low-values", "space", "spaces", "true", "zero", "zeroes", "zeros"]),
    lang!(&["Prolog"], PCT_LINE, C_BLK, F_CAPS_TYPES | F_CALLS,
        kw: &["cut", "div", "dynamic", "fail", "false", "is", "mod", "module", "not", "rem", "repeat", "true", "use_module"],
        bi: &["append", "arg", "assert", "asserta", "assertz", "atom", "bagof", "findall", "functor", "halt", "length", "member", "nl",
            "nonvar", "number", "read", "retract", "setof", "sort", "var", "write", "writeln"]),
    lang!(&["VHDL"], DASH_LINE, None, F_CI, quotes: "\"", kw: HDL_KW, ty: HDL_TY, def: HDL_DEF),
    lang!(&["Verilog"], C_LINE, C_BLK, 0, quotes: "\"", kw: HDL_KW, ty: HDL_TY, def: HDL_DEF),
    lang!(&["ABAP"], &["\""], None, F_CI | F_HYPHEN_ID, quotes: "'`",
        kw: &["abap_false", "abap_true", "and", "append", "assigning", "at", "begin", "bound", "by", "call", "case", "catch", "changing",
            "check", "class", "class-methods", "cleanup", "clear", "constants", "continue", "corresponding", "data", "definition",
            "delete", "do", "else", "elseif", "end", "endcase", "endclass", "enddo", "endform", "endif", "endinterface", "endloop",
            "endmethod", "endselect", "endtry", "endwhile", "eq", "exit", "field-symbols", "fields", "form", "free", "from", "function",
            "ge", "group", "gt", "hashed", "if", "implementation", "include", "initial", "insert", "interface", "into", "is", "key", "le",
            "like", "loop", "lt", "method", "methods", "modify", "move", "ne", "not", "of", "or", "order", "others", "parameters",
            "perform", "private", "program", "protected", "public", "raise", "read", "refresh", "report", "return", "rows", "section",
            "select", "select-options", "single", "sorted", "standard", "table", "tables", "times", "to", "try", "type", "types", "up",
            "using", "value", "when", "where", "while", "with", "write"],
        lit: &["abap_false", "abap_true", "space"]),
    lang!(&["Mermaid"], &["%%"], None, F_HYPHEN_ID, quotes: "\"", ops: MERMAID_ARROWS,
        kw: &["BT", "LR", "Note", "RL", "TB", "TD", "activate", "actor", "alt", "and", "branch", "checkout", "class", "classDef",
            "classDiagram", "click", "commit", "dateFormat", "deactivate", "direction", "else", "end", "erDiagram", "flowchart", "gantt",
            "gitGraph", "graph", "journey", "left", "linkStyle", "loop", "merge", "mindmap", "note", "of", "opt", "over", "par",
            "participant", "pie", "quadrantChart", "rect", "right", "section", "sequenceDiagram", "state", "stateDiagram",
            "stateDiagram-v2", "style", "subgraph", "timeline", "title", "xychart-beta"]),
];

const SHELL_KW: &[&str] = &["alias", "break", "case", "continue", "declare", "do", "done", "elif", "else", "esac", "eval", "exec", "export",
    "fi", "for", "function", "if", "in", "local", "readonly", "return", "select", "set", "shift", "source", "then", "time", "trap",
    "typeset", "unalias", "unset", "until", "while"];
const SHELL_PREFIX: &[&str] = &["builtin", "command", "env", "exec", "nohup", "sudo", "time", "xargs"];
const HTTP_METHODS: &[&str] = &["CONNECT", "DELETE", "GET", "HEAD", "OPTIONS", "PATCH", "POST", "PUT", "TRACE"];
const ASM_OPS: &[&str] = &["add", "addi", "addl", "addq", "adr", "adrp", "and", "b", "beq", "bl", "blr", "bne", "br", "call", "callq",
    "cbnz", "cbz", "cmp", "cmpl", "cmpq", "db", "dd", "dec", "div", "dq", "dw", "ecall", "enter", "equ", "extern", "global", "hlt", "idiv",
    "imul", "inc", "int", "ja", "jae", "jal", "jalr", "jb", "jbe", "je", "jg", "jge", "jl", "jle", "jmp", "jne", "jnz", "jz", "la", "ld",
    "ldp", "ldr", "lea", "leaq", "leave", "li", "lw", "mov", "movb", "movl", "movq", "movsx", "movw", "movzx", "mul", "neg", "nop", "not",
    "or", "pop", "popq", "push", "pushq", "ret", "retq", "rol", "ror", "sal", "sar", "sd", "section", "shl", "shr", "stp", "str", "sub",
    "subl", "subq", "svc", "sw", "syscall", "test", "xor"];
const ASM_REGS: &[&str] = &["a0", "a1", "a2", "a3", "ah", "al", "ax", "bh", "bl", "bp", "bx", "ch", "cl", "cx", "dh", "di", "dl", "dx",
    "eax", "ebp", "ebx", "ecx", "edi", "edx", "esi", "esp", "lr", "pc", "r10", "r11", "r12", "r13", "r14", "r15", "r8", "r9", "ra", "rax",
    "rbp", "rbx", "rcx", "rdi", "rdx", "rip", "rsi", "rsp", "s0", "s1", "si", "sp", "t0", "t1", "t2", "w0", "w1", "w2", "w3", "w4", "w5",
    "w6", "w7", "wzr", "x0", "x1", "x10", "x2", "x29", "x3", "x30", "x4", "x5", "x6", "x7", "x8", "x9", "xzr", "zero"];

fn lang_spec(lang: &str) -> Option<&'static LangSpec> { LANG_SPECS.iter().find(|s| s.langs.contains(&lang)) }
fn is_ident_start(ch: char) -> bool { ch.is_alphabetic() || ch == '_' }
fn is_ident(ch: char) -> bool { ch.is_alphanumeric() || ch == '_' }

fn has_word(list: &[&str], w: &str, ci: bool) -> bool {
    if list.is_empty() { return false; }
    if !ci { return list.binary_search(&w).is_ok(); }
    let mut buf = [0u8; 64];
    if w.len() <= buf.len() && w.is_ascii() {
        for (d, &b) in buf.iter_mut().zip(w.as_bytes()) { *d = b.to_ascii_lowercase(); }
        list.binary_search(&std::str::from_utf8(&buf[..w.len()]).unwrap()).is_ok()
    } else {
        list.binary_search(&w.to_ascii_lowercase().as_str()).is_ok()
    }
}

fn normalize_lang<'a>(lang: &'a str, text: &str) -> Option<&'a str> {
    let raw = lang.trim();
    if text.is_empty() || raw.is_empty() { return None; }
    let canon = fdl_core::lang::exact(raw).unwrap_or(raw);
    (!canon.eq_ignore_ascii_case(fdl_core::lang::PLAIN)).then_some(canon)
}

pub fn spans(lang: &str, text: &str) -> Vec<Span> {
    let Some(lang) = normalize_lang(lang, text) else { return vec![] };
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
        _ => lang_spec(lang).map_or_else(Vec::new, |s| code(s, text)),
    }
}

pub fn styled_spans(lang: &str, text: &str) -> Vec<StyledSpan> {
    let Some(lang) = normalize_lang(lang, text) else { return vec![] };
    if lang == "Markdown" { return markdown_styled(text); }
    spans(lang, text).into_iter().map(|(r, c, italic)| (r, c, SpanStyle { italic, bold: false, strike: false })).collect()
}

fn push(out: &mut Vec<Span>, r: Range<usize>, t: Tok) {
    if r.start < r.end { out.push((r, color(t), t == Tok::Comment)); }
}

fn line_end(text: &str, i: usize) -> usize { text[i..].find('\n').map_or(text.len(), |k| i + k) }
fn block_end(text: &str, i: usize, open: usize, close: &str) -> usize { text[i + open..].find(close).map_or(text.len(), |k| i + open + k + close.len()) }
fn scan_while(text: &str, mut j: usize, pred: impl Fn(char) -> bool) -> usize {
    while let Some(c) = text[j..].chars().next().filter(|c| pred(*c)) { j += c.len_utf8(); }
    j
}
fn scan_delim(text: &str, j: usize, close: char) -> usize {
    text[j..].find([close, '\n']).map_or(text.len(), |k| j + k + usize::from(text[j + k..].starts_with(close)))
}

fn scan_comments(text: &str, i: usize, line_c: &[&str], block_c: Option<(&str, &str)>, out: &mut Vec<Span>) -> Option<usize> {
    let rest = &text[i..];
    if line_c.iter().any(|lc| rest.starts_with(lc)) {
        let end = line_end(text, i); push(out, i..end, Tok::Comment); return Some(end);
    }
    if let Some((open, close)) = block_c && rest.starts_with(open) {
        let end = block_end(text, i, open.len(), close); push(out, i..end, Tok::Comment); return Some(end);
    }
    None
}

fn scan_lines(text: &str, mut f: impl FnMut(&mut Vec<Span>, usize, &str, &str, usize)) -> Vec<Span> {
    let (mut out, mut at) = (vec![], 0);
    for line in text.split('\n') {
        let trimmed = line.trim_start_matches([' ', '\t']);
        f(&mut out, at, line, trimmed, line.len() - trimmed.len());
        at += line.len() + 1;
    }
    out
}

fn string_end(text: &str, i: usize, q: char) -> usize {
    let (mut esc, base) = (false, i + q.len_utf8());
    for (k, ch) in text[base..].char_indices() {
        if esc { esc = false; }
        else if ch == '\\' { esc = true; }
        else if ch == q { return base + k + ch.len_utf8(); }
        else if ch == '\n' && q != '`' { return base + k; }
    }
    text.len()
}

fn number_end(text: &str, mut j: usize) -> usize {
    let b = text.as_bytes();
    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || (b[j] == b'.' && b.get(j + 1).is_some_and(u8::is_ascii_digit))) { j += 1; }
    j
}

fn code(s: &LangSpec, text: &str) -> Vec<Span> {
    let (mut out, mut i, mut prev_word) = (vec![], 0, None::<&str>);
    let (ci, flag) = (s.flags & F_CI != 0, |f: u16| s.flags & f != 0);
    while i < text.len() {
        if let Some(end) = scan_comments(text, i, s.line_c, s.block_c, &mut out) { i = end; continue; }
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if flag(F_RUST_ATTRS) && (rest.starts_with("#[") || rest.starts_with("#![")) {
            let (mut depth, mut j) = (1usize, i + 2 + usize::from(rest.starts_with("#![")));
            while j < text.len() && depth > 0 {
                let c2 = text[j..].chars().next().unwrap();
                if c2 == '[' { depth += 1; } else if c2 == ']' { depth -= 1; } else if c2 == '\n' { break; }
                j += c2.len_utf8();
            }
            push(&mut out, i..j, Tok::Attr); i = j; prev_word = None; continue;
        }
        if flag(F_DIRECTIVES) && (ch == '@' || ch == '#') {
            if ch == '@' && rest[1..].starts_with('"') {
                let end = string_end(text, i + 1, '"'); push(&mut out, i..end, Tok::String); i = end; prev_word = None; continue;
            }
            let j = scan_while(text, i + 1, is_ident);
            if j > i + 1 {
                let w = &text[i..j];
                push(&mut out, i..j, Tok::Keyword); i = j;
                if matches!(w, "#import" | "#include") {
                    let gap = text[i..].len() - text[i..].trim_start_matches([' ', '\t']).len();
                    if text[i + gap..].starts_with('<') && let Some(k) = text[i + gap..].find(['>', '\n']).filter(|k| text[i + gap + k..].starts_with('>')) {
                        push(&mut out, i + gap..i + gap + k + 1, Tok::String); i += gap + k + 1;
                    }
                }
                prev_word = Some(w); continue;
            }
        }
        if flag(F_DECORATORS) && ch == '@' && rest[1..].chars().next().is_some_and(is_ident_start) {
            let j = scan_while(text, i + 1, |c| is_ident(c) || c == '.');
            push(&mut out, i..j, Tok::Attr); i = j; prev_word = None; continue;
        }
        if flag(F_PY_STR) && s.quotes.contains(ch) {
            let triple = if ch == '"' { "\"\"\"" } else { "'''" };
            if rest.starts_with(triple) {
                let end = block_end(text, i, 3, triple); push(&mut out, i..end, Tok::String); i = end; prev_word = None; continue;
            }
        }
        if s.quotes.contains(ch) {
            let lifetime = ch == '\'' && flag(F_BANG_MACROS) && { let mut a = rest[1..].chars(); !(a.next() == Some('\\') || a.next() == Some('\'')) };
            if lifetime {
                let j = scan_while(text, i + 1, is_ident);
                if j > i + 1 { push(&mut out, i..j, Tok::Type); i = j; prev_word = None; continue; }
            } else {
                let end = string_end(text, i, ch); push(&mut out, i..end, Tok::String); i = end; prev_word = None; continue;
            }
        }
        if !s.ops.is_empty() && let Some(op) = s.ops.iter().find(|o| rest.starts_with(**o)) {
            push(&mut out, i..i + op.len(), Tok::Tag); i += op.len(); prev_word = None; continue;
        }
        if !s.sigils.is_empty() && s.sigils.contains(ch) {
            let j0 = i + ch.len_utf8();
            let j = if text[j0..].starts_with('{') { scan_delim(text, j0, '}') }
                else if text[j0..].starts_with('(') { scan_delim(text, j0, ')') }
                else { scan_while(text, j0, |c| is_ident(c) || c == ':') };
            if j > i + 1 { push(&mut out, i..j, if has_word(s.lit, &text[i..j], ci) { Tok::Literal } else { Tok::Type }); i = j; continue; }
        }
        if ch.is_ascii_digit() { let end = number_end(text, i); push(&mut out, i..end, Tok::Number); i = end; prev_word = None; continue; }
        if is_ident_start(ch) {
            let hy = flag(F_HYPHEN_ID);
            let mut j = scan_while(text, i, |c| is_ident(c) || (hy && c == '-'));
            let (w, next) = (&text[i..j], text[j..].chars().next());
            if flag(F_PY_STR) && w.len() <= 2 && w.chars().all(|c| "fFrRbBuU".contains(c)) && let Some(q) = next.filter(|q| s.quotes.contains(*q)) {
                let triple = if q == '"' { "\"\"\"" } else { "'''" };
                let end = if text[j..].starts_with(triple) { block_end(text, j, 3, triple) } else { string_end(text, j, q) };
                push(&mut out, i..end, Tok::String); i = end; prev_word = None; continue;
            }
            let tok = if prev_word.is_some_and(|p| has_word(s.def, p, ci)) { Some(Tok::Title) }
                else if flag(F_BANG_MACROS) && next == Some('!') { j += 1; Some(Tok::BuiltIn) }
                else if has_word(s.kw, w, ci) { Some(Tok::Keyword) }
                else if has_word(s.lit, w, ci) { Some(Tok::Literal) }
                else if has_word(s.ty, w, ci) { Some(Tok::Type) }
                else if has_word(s.bi, w, ci) { Some(Tok::BuiltIn) }
                else if flag(F_CALLS) && next == Some('(') && w.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_') { Some(Tok::Title) }
                else if flag(F_CAPS_TYPES) && w.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && w.chars().any(|c| c.is_ascii_lowercase()) { Some(Tok::Type) }
                else { None };
            if let Some(t) = tok { push(&mut out, i..j, t); }
            prev_word = Some(w); i = j; continue;
        }
        if !ch.is_whitespace() { prev_word = None; }
        i += ch.len_utf8();
    }
    out
}

fn json(text: &str) -> Vec<Span> {
    const LIT: &[&str] = &["Infinity", "NaN", "false", "null", "true"];
    let (mut out, mut i) = (vec![], 0);
    while i < text.len() {
        if let Some(end) = scan_comments(text, i, C_LINE, C_BLK, &mut out) { i = end; continue; }
        let ch = text[i..].chars().next().unwrap();
        if ch == '"' || ch == '\'' {
            let end = string_end(text, i, ch);
            push(&mut out, i..end, if text[end..].trim_start_matches([' ', '\t']).starts_with(':') { Tok::Attr } else { Tok::String });
            i = end;
        } else if ch.is_ascii_digit() || (ch == '-' && text.as_bytes().get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let mut j = number_end(text, i + usize::from(ch == '-'));
            if matches!(text.as_bytes().get(j), Some(b'e' | b'E')) {
                j += 1 + usize::from(matches!(text.as_bytes().get(j + 1), Some(b'+' | b'-')));
                while text.as_bytes().get(j).is_some_and(u8::is_ascii_digit) { j += 1; }
            }
            push(&mut out, i..j, Tok::Number); i = j;
        } else if is_ident_start(ch) {
            let j = scan_while(text, i, is_ident);
            if has_word(LIT, &text[i..j], false) { push(&mut out, i..j, Tok::Literal); }
            else if text[j..].trim_start_matches([' ', '\t']).starts_with(':') { push(&mut out, i..j, Tok::Attr); }
            i = j;
        } else { i += ch.len_utf8(); }
    }
    out
}

fn yaml_scalar(text: &str, base: usize, out: &mut Vec<Span>) {
    const LIT: &[&str] = &["false", "no", "null", "off", "on", "true", "yes", "~"];
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if ch == '#' && (i == 0 || text[..i].ends_with([' ', '\t'])) { push(out, base + i..base + text.len(), Tok::Comment); return; }
        if ch == '"' || ch == '\'' { let end = string_end(text, i, ch); push(out, base + i..base + end, Tok::String); i = end; continue; }
        if matches!(ch, '&' | '*' | '!') && rest[1..].chars().next().is_some_and(|c| !c.is_whitespace()) {
            let j = scan_while(text, i + 1, |c| !c.is_whitespace() && !matches!(c, ',' | ']' | '}'));
            push(out, base + i..base + j, Tok::Type); i = j; continue;
        }
        let boundary = i == 0 || text[..i].ends_with([' ', '\t', '[', '{', ',']);
        if boundary && (ch.is_ascii_digit() || (ch == '-' && rest.as_bytes().get(1).is_some_and(u8::is_ascii_digit))) {
            let end = number_end(text, i + usize::from(ch == '-'));
            if text[end..].is_empty() || text[end..].starts_with([' ', '\t', ',', ']', '}', '#']) { push(out, base + i..base + end, Tok::Number); i = end; continue; }
        }
        if boundary && (is_ident_start(ch) || ch == '~') {
            let j = scan_while(text, i, |c| !c.is_whitespace() && !matches!(c, ',' | ']' | '}' | ':'));
            if text[j..].starts_with(':') && (text[j + 1..].is_empty() || text[j + 1..].starts_with([' ', '\t'])) {
                push(out, base + i..base + j, Tok::Attr); i = j + 1; continue;
            }
            if has_word(LIT, &text[i..j], true) && (text[j..].is_empty() || text[j..].starts_with([' ', '\t', ',', ']', '}', '#'])) {
                push(out, base + i..base + j, Tok::Literal);
            }
            i = j; continue;
        }
        i += ch.len_utf8();
    }
}

fn find_yaml_colon(s: &str) -> Option<usize> {
    let (mut quote, mut esc) = (None, false);
    for (i, ch) in s.char_indices() {
        if let Some(q) = quote {
            if esc { esc = false; } else if ch == '\\' && q == '"' { esc = true; } else if ch == q { quote = None; }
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

fn yaml(text: &str) -> Vec<Span> {
    scan_lines(text, |out, at, line, trimmed, lead| {
        if trimmed.starts_with('#') { push(out, at + lead..at + line.len(), Tok::Comment); }
        else if matches!(trimmed.trim_end(), "---" | "...") { push(out, at + lead..at + lead + 3, Tok::Keyword); }
        else {
            let mut off = lead;
            if line[off..].starts_with("- ") {
                push(out, at + off..at + off + 1, Tok::Keyword);
                off += 2;
                off += line[off..].len() - line[off..].trim_start_matches([' ', '\t']).len();
            }
            let body = &line[off..];
            if let Some(colon) = find_yaml_colon(body) {
                push(out, at + off..at + off + body[..colon].trim_end_matches([' ', '\t']).len(), Tok::Attr);
                yaml_scalar(&body[colon + 1..], at + off + colon + 1, out);
            } else { yaml_scalar(body, at + off, out); }
        }
    })
}

fn kv_config(text: &str, properties: bool) -> Vec<Span> {
    scan_lines(text, |out, at, line, trimmed, lead| {
        if trimmed.starts_with('#') || trimmed.starts_with(';') || (properties && trimmed.starts_with('!')) {
            push(out, at + lead..at + line.len(), Tok::Comment);
        } else if trimmed.starts_with('[') && let Some(close) = trimmed.rfind(']') {
            push(out, at + lead..at + lead + close + 1, Tok::Tag);
            if let Some(c) = trimmed[close + 1..].find('#') { push(out, at + lead + close + 1 + c..at + line.len(), Tok::Comment); }
        } else if let Some(k) = if properties { trimmed.find(['=', ':']) } else { trimmed.find('=') } {
            push(out, at + lead..at + lead + trimmed[..k].trim_end_matches([' ', '\t']).len(), Tok::Attr);
            yaml_scalar(&trimmed[k + 1..], at + lead + k + 1, out);
        } else { yaml_scalar(trimmed, at + lead, out); }
    })
}

fn shell(text: &str) -> Vec<Span> {
    let (mut out, mut i, mut cmd_pos) = (vec![], 0, true);
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if ch == '\n' { cmd_pos = true; i += 1; continue; }
        if ch == ' ' || ch == '\t' { i += 1; continue; }
        if ch == '#' && (i == 0 || text[..i].ends_with([' ', '\t', '\n', ';', '(', '{'])) {
            let end = line_end(text, i); push(&mut out, i..end, Tok::Comment); i = end; continue;
        }
        if matches!(ch, '"' | '\'' | '`') { let end = string_end(text, i, ch); push(&mut out, i..end, Tok::String); i = end; cmd_pos = false; continue; }
        if ch == '$' {
            let j0 = i + 1;
            if text[j0..].starts_with('(') { cmd_pos = true; i += 2; continue; }
            let j = if text[j0..].starts_with('{') { scan_delim(text, j0, '}') }
                else if let Some(f) = text[j0..].chars().next().filter(|c| is_ident(*c) || matches!(c, '@' | '*' | '#' | '?' | '-' | '$' | '!')) {
                    if is_ident_start(f) { scan_while(text, j0, is_ident) } else { j0 + f.len_utf8() }
                } else { j0 };
            if j > j0 { push(&mut out, i..j, Tok::Type); i = j; cmd_pos = false; continue; }
        }
        if rest.starts_with("&&") || rest.starts_with("||") { cmd_pos = true; i += 2; continue; }
        if matches!(ch, '|' | ';' | '(' | '{') { cmd_pos = true; i += 1; continue; }
        if ch == '-' && !cmd_pos && rest[1..].chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '-') {
            let j = scan_while(text, i + 1, |c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
            push(&mut out, i..j, Tok::Attr); i = j; continue;
        }
        if ch.is_ascii_digit() && !cmd_pos && (i == 0 || text[..i].ends_with([' ', '\t', '=', ':', ','])) {
            let end = number_end(text, i);
            if text[end..].is_empty() || text[end..].starts_with([' ', '\t', '\n', ';', '|', '&', ')', '}']) { push(&mut out, i..end, Tok::Number); i = end; continue; }
        }
        if is_ident_start(ch) || (cmd_pos && ch == '.') {
            let j = scan_while(text, i, |c| is_ident(c) || matches!(c, '-' | '.' | '/'));
            let w = &text[i..j];
            if text[j..].starts_with('=') && !w.contains(['-', '/', '.']) { push(&mut out, i..j, Tok::Attr); i = j + 1; continue; }
            if has_word(SHELL_KW, w, false) { push(&mut out, i..j, Tok::Keyword); cmd_pos = matches!(w, "if" | "then" | "else" | "elif" | "do" | "time" | "exec"); }
            else if matches!(w, "true" | "false") { push(&mut out, i..j, Tok::Literal); cmd_pos = false; }
            else if cmd_pos { push(&mut out, i..j, Tok::BuiltIn); cmd_pos = has_word(SHELL_PREFIX, w, false); }
            i = j; continue;
        }
        if !matches!(ch, '&' | '>' | '<' | ')') { cmd_pos = false; }
        i += ch.len_utf8();
    }
    out
}

fn http(text: &str) -> Vec<Span> {
    let (mut out, mut at, mut in_body) = (vec![], 0, false);
    for (idx, line) in text.split('\n').enumerate() {
        let clean = line.strip_suffix('\r').unwrap_or(line);
        if in_body {
            let (body, trimmed) = (&text[at..], text[at..].trim_start());
            let sub = if trimmed.starts_with(['{', '[']) { json(body) } else if trimmed.starts_with('<') { markup(body, false) } else { vec![] };
            out.extend(sub.into_iter().map(|(r, c, it)| (at + r.start..at + r.end, c, it)));
            break;
        }
        if clean.is_empty() { in_body = idx > 0; at += line.len() + 1; continue; }
        if idx == 0 {
            if clean.starts_with("HTTP/") {
                let mut p = at;
                for (k, part) in clean.splitn(3, ' ').enumerate() { push(&mut out, p..p + part.len(), [Tok::Type, Tok::Number, Tok::Title][k]); p += part.len() + 1; }
            } else if let Some((m, rest)) = clean.split_once(' ') && has_word(HTTP_METHODS, m, false) {
                push(&mut out, at..at + m.len(), Tok::Keyword);
                let u0 = at + m.len() + 1;
                if let Some((uri, proto)) = rest.rsplit_once(' ') && proto.starts_with("HTTP/") {
                    push(&mut out, u0..u0 + uri.len(), Tok::String);
                    push(&mut out, u0 + uri.len() + 1..at + clean.len(), Tok::Type);
                } else { push(&mut out, u0..at + clean.len(), Tok::String); }
            }
        } else if let Some(colon) = clean.find(':') {
            push(&mut out, at..at + colon, Tok::Attr);
            let val = &clean[colon + 1..];
            push(&mut out, at + colon + 1 + val.len() - val.trim_start().len()..at + clean.len(), Tok::String);
        }
        at += line.len() + 1;
    }
    out
}

fn latex(text: &str) -> Vec<Span> {
    let (mut out, mut i) = (vec![], 0);
    while i < text.len() {
        let ch = text[i..].chars().next().unwrap();
        if ch == '%' { let end = line_end(text, i); push(&mut out, i..end, Tok::Comment); i = end; }
        else if ch == '\\' {
            let j = match text[i + 1..].chars().next() {
                Some(n) if n.is_ascii_alphabetic() => scan_while(text, i + 1, |c| c.is_ascii_alphabetic() || c == '*'),
                Some(n) => i + 1 + n.len_utf8(),
                None => i + 1,
            };
            let cmd = &text[i..j];
            push(&mut out, i..j, if matches!(cmd, "\\[" | "\\]" | "\\(" | "\\)") { Tok::Tag } else { Tok::Keyword });
            i = j;
            if matches!(cmd, "\\begin" | "\\end") && text[i..].starts_with('{')
                && let Some(k) = text[i + 1..].find(['}', '\n']).filter(|k| text[i + 1 + k..].starts_with('}'))
            { push(&mut out, i + 1..i + 1 + k, Tok::Type); i += k + 2; }
        } else if ch == '$' { let len = 1 + usize::from(text[i..].starts_with("$$")); push(&mut out, i..i + len, Tok::Tag); i += len; }
        else if ch.is_ascii_digit() { let end = number_end(text, i); push(&mut out, i..end, Tok::Number); i = end; }
        else { i += ch.len_utf8(); }
    }
    out
}

fn assembly(text: &str) -> Vec<Span> {
    let (mut out, mut i) = (vec![], 0);
    while i < text.len() {
        if let Some(end) = scan_comments(text, i, &[";", "//"], C_BLK, &mut out) { i = end; continue; }
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if ch == '#' && (i == 0 || text[..i].ends_with('\n')) { let end = line_end(text, i); push(&mut out, i..end, Tok::Comment); i = end; }
        else if ch == '"' || ch == '\'' { let end = string_end(text, i, ch); push(&mut out, i..end, Tok::String); i = end; }
        else if ch == '%' && rest[1..].chars().next().is_some_and(is_ident_start) { let j = scan_while(text, i + 1, is_ident); push(&mut out, i..j, Tok::Type); i = j; }
        else if (ch == '#' || ch == '$') && rest.as_bytes()[1 + usize::from(rest[1..].starts_with('-'))..].first().is_some_and(u8::is_ascii_digit) {
            let end = number_end(text, i + 1 + usize::from(rest[1..].starts_with('-'))); push(&mut out, i..end, Tok::Number); i = end;
        } else if ch.is_ascii_digit() { let end = number_end(text, i); push(&mut out, i..end, Tok::Number); i = end; }
        else if is_ident_start(ch) || ch == '.' {
            let j = scan_while(text, i + ch.len_utf8(), |c| is_ident(c) || c == '.');
            if text[j..].starts_with(':') { push(&mut out, i..j + 1, Tok::Title); i = j + 1; continue; }
            if (ch == '.' && j > i + 1) || has_word(ASM_OPS, &text[i..j], true) { push(&mut out, i..j, Tok::Keyword); }
            else if has_word(ASM_REGS, &text[i..j], true) { push(&mut out, i..j, Tok::Type); }
            i = j;
        } else { i += ch.len_utf8(); }
    }
    out
}

fn gherkin(text: &str) -> Vec<Span> {
    const HEADS: &[&str] = &["Feature:", "Rule:", "Background:", "Scenario Outline:", "Scenario Template:", "Scenario:", "Examples:", "Scenarios:"];
    const STEPS: &[&str] = &["Given ", "When ", "Then ", "And ", "But ", "* "];
    scan_lines(text, |out, at, line, trimmed, lead| {
        if trimmed.starts_with('#') { push(out, at + lead..at + line.len(), Tok::Comment); }
        else if trimmed.starts_with('@') {
            let mut i = lead;
            while i < line.len() {
                if line[i..].starts_with('@') { let j = scan_while(line, i + 1, |c| !c.is_whitespace()); push(out, at + i..at + j, Tok::Attr); i = j; }
                else { i += line[i..].chars().next().unwrap().len_utf8(); }
            }
        } else {
            let mut i = if let Some(h) = HEADS.iter().find(|h| trimmed.starts_with(**h)) { push(out, at + lead..at + lead + h.len(), Tok::Keyword); lead + h.len() }
                else if let Some(st) = STEPS.iter().find(|st| trimmed.starts_with(**st)) { push(out, at + lead..at + lead + st.len() - 1, Tok::Keyword); lead + st.len() }
                else { lead };
            while i < line.len() {
                let ch = line[i..].chars().next().unwrap();
                if ch == '"' || ch == '\'' { let end = string_end(line, i, ch); push(out, at + i..at + end, Tok::String); i = end; }
                else if ch == '<' && let Some(k) = line[i + 1..].find('>') { push(out, at + i..at + i + k + 2, Tok::Type); i += k + 2; }
                else if ch.is_ascii_digit() { let end = number_end(line, i); push(out, at + i..at + end, Tok::Number); i = end; }
                else { i += ch.len_utf8(); }
            }
        }
    })
}

fn markup(text: &str, templates: bool) -> Vec<Span> {
    let (mut out, mut i) = (vec![], 0);
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with("<!--") { let end = block_end(text, i, 4, "-->"); push(&mut out, i..end, Tok::Comment); i = end; }
        else if templates && (rest.starts_with("{{") || rest.starts_with("{%")) {
            let end = block_end(text, i, 2, if rest.starts_with("{{") { "}}" } else { "%}" }); push(&mut out, i..end, Tok::Keyword); i = end;
        } else if rest.starts_with('<') && rest[1..].chars().next().is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?')) {
            let ns = i + 1 + usize::from(text[i + 1..].starts_with(['/', '!', '?']));
            let mut j = scan_while(text, ns, |c| is_ident(c) || matches!(c, '-' | ':' | '.'));
            push(&mut out, ns..j, Tok::Tag);
            while j < text.len() && !text[j..].starts_with('>') {
                let c2 = text[j..].chars().next().unwrap();
                if c2 == '"' || c2 == '\'' { let end = string_end(text, j, c2); push(&mut out, j..end, Tok::String); j = end; }
                else if is_ident_start(c2) { let end = scan_while(text, j, |c| is_ident(c) || matches!(c, '-' | ':')); push(&mut out, j..end, Tok::Attr); j = end; }
                else { j += c2.len_utf8(); }
            }
            i = j;
        } else { i += rest.chars().next().unwrap().len_utf8(); }
    }
    out
}

fn css(text: &str) -> Vec<Span> {
    let (mut out, mut i, mut depth) = (vec![], 0, 0i32);
    while i < text.len() {
        if let Some(end) = scan_comments(text, i, C_LINE, C_BLK, &mut out) { i = end; continue; }
        let ch = text[i..].chars().next().unwrap();
        match ch {
            '{' => { depth += 1; i += 1; }
            '}' => { depth = (depth - 1).max(0); i += 1; }
            '"' | '\'' => { let end = string_end(text, i, ch); push(&mut out, i..end, Tok::String); i = end; }
            _ if ch.is_ascii_digit() || (ch == '#' && depth > 0) => {
                let mut j = i + 1;
                while text.as_bytes().get(j).is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'%')) { j += 1; }
                push(&mut out, i..j, Tok::Number); i = j;
            }
            _ if is_ident_start(ch) || matches!(ch, '-' | '.' | '#' | '@' | '$') => {
                let j = scan_while(text, i + ch.len_utf8(), |c| is_ident(c) || c == '-');
                let after = text[j..].trim_start_matches([' ', '\t']).chars().next();
                let tok = if ch == '@' { Some(Tok::Keyword) } else if ch == '$' { Some(Tok::Type) }
                    else if depth > 0 && matches!(after, Some(':' | '(')) { Some(Tok::BuiltIn) }
                    else if depth == 0 { Some(match ch { '.' => Tok::Type, '#' => Tok::Title, _ => Tok::Tag }) }
                    else { None };
                if let Some(t) = tok { push(&mut out, i..j, t); }
                i = j;
            }
            _ => i += ch.len_utf8(),
        }
    }
    out
}

fn diff(text: &str) -> Vec<Span> {
    scan_lines(text, |out, at, line, _, _| {
        let tok = if line.starts_with('+') { Some(Tok::String) } else if line.starts_with('-') { Some(Tok::Tag) } else if line.starts_with("@@") { Some(Tok::Title) } else { None };
        if let Some(t) = tok { push(out, at..at + line.len(), t); }
    })
}

fn push_md(out: &mut Vec<StyledSpan>, r: Range<usize>, t: Tok, style: SpanStyle) {
    if r.start < r.end { out.push((r, color(t), style)); }
}

fn md_fence(t: &str) -> Option<(u8, usize, &str)> {
    let b = *t.as_bytes().first().filter(|b| matches!(b, b'`' | b'~'))?;
    let n = t.bytes().take_while(|&c| c == b).count();
    (n >= 3).then(|| (b, n, &t[n..]))
}

fn md_hr(t: &str) -> bool {
    let (mut ch, mut n) = (0u8, 0usize);
    for b in t.bytes().filter(|&b| b != b' ' && b != b'\t') {
        if ch == 0 { if !matches!(b, b'-' | b'*' | b'_') { return false; } ch = b; } else if b != ch { return false; }
        n += 1;
    }
    n >= 3
}

fn md_table_sep(t: &str) -> bool {
    t.contains('|') && t.contains('-') && t.bytes().all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
        && t.split('|').any(|c| { let c = c.trim().trim_matches(':'); c.len() >= 2 && c.bytes().all(|b| b == b'-') })
}

fn md_word_boundary(line: &str, pos: usize, before: bool) -> bool {
    let ch = if before { line[..pos].chars().next_back() } else { line[pos..].chars().next() };
    ch.is_none_or(|c| !c.is_alphanumeric() && c != '_')
}

struct MdTickRuns { runs: Vec<(usize, usize)>, next_same: Vec<Option<usize>> }

impl MdTickRuns {
    fn build(line: &str) -> Self {
        let (bytes, mut runs, mut i) = (line.as_bytes(), Vec::new(), 0);
        while i < bytes.len() {
            if bytes[i] == b'`' { let s = i; while i < bytes.len() && bytes[i] == b'`' { i += 1; } runs.push((s, i - s)); } else { i += 1; }
        }
        let mut order: Vec<usize> = (0..runs.len()).collect();
        order.sort_unstable_by_key(|&k| (runs[k].1, k));
        let mut next_same = vec![None; runs.len()];
        for w in order.windows(2) { if runs[w[0]].1 == runs[w[1]].1 { next_same[w[0]] = Some(w[1]); } }
        Self { runs, next_same }
    }

    fn lookup(&self, i: usize) -> (usize, Option<usize>) {
        let idx = self.runs.partition_point(|&(pos, _)| pos < i);
        match self.runs.get(idx) {
            Some(&(pos, len)) if pos == i => (len, self.next_same[idx].map(|j| self.runs[j].0 + self.runs[j].1)),
            _ => (0, None),
        }
    }
}

#[derive(Default)]
struct MdScan {
    ticks: Option<MdTickRuns>,
    next_byte: [Option<Option<usize>>; 4],
    next_comment_end: Option<Option<usize>>,
    next_delim: [Option<Option<usize>>; 7],
    next_math: [Option<Option<usize>>; 2],
}

enum MdStep { Span(usize), Skip(usize) }

fn md_cached(cache: &mut Option<Option<usize>>, from: usize, f: impl FnOnce() -> Option<usize>) -> Option<usize> {
    if let Some(pos) = *cache && pos.is_none_or(|p| p >= from) { return pos; }
    let found = f();
    *cache = Some(found);
    found
}

fn md_next_byte(line: &str, cache: &mut Option<Option<usize>>, from: usize, needle: u8) -> Option<usize> {
    md_cached(cache, from, || line.as_bytes().get(from..)?.iter().position(|&b| b == needle).map(|r| from + r))
}

fn md_find_delim(line: &str, from: usize, delim: &str, wb: bool, cache: &mut Option<Option<usize>>) -> Option<usize> {
    let start = from + delim.len();
    let first = line.get(start..)?.chars().next()?;
    if first.is_whitespace() || (delim.len() == 1 && first == delim.chars().next().unwrap()) { return None; }
    md_cached(cache, start, || {
        let mut scan = start;
        while let Some(rel) = line[scan..].find(delim) {
            let (close, after) = (scan + rel, scan + rel + delim.len());
            if line[..close].chars().next_back().is_some_and(|c| !c.is_whitespace() && c != '\\')
                && !(delim.len() == 1 && line[after..].starts_with(delim))
                && (!wb || md_word_boundary(line, after, false))
            { return Some(close); }
            scan = close + 1;
        }
        None
    }).map(|c| c + delim.len())
}

fn md_math_end(line: &str, i: usize, scan: &mut MdScan) -> Option<usize> {
    let double = line[i..].starts_with("$$");
    let delim = if double { "$$" } else { "$" };
    let start = i + delim.len();
    if start >= line.len() || (!double && line[start..].starts_with([' ', '\t', '$'])) { return None; }
    md_cached(&mut scan.next_math[usize::from(double)], start, || {
        let mut pos = start;
        while let Some(rel) = line[pos..].find(delim) {
            let close = pos + rel;
            let prev = line[..close].chars().next_back();
            if prev != Some('\\') && (double || !matches!(prev, Some(' ' | '\t'))) { return Some(close); }
            pos = close + 1;
        }
        None
    }).map(|c| c + delim.len())
}

fn md_try_link_or_tag(line: &str, at: usize, i: usize, bs: SpanStyle, scan: &mut MdScan, out: &mut Vec<StyledSpan>) -> Option<usize> {
    let rest = &line[i..];
    let ch = rest.chars().next()?;
    let is_img = rest.starts_with("![");
    if (is_img || ch == '[') && let Some(rb) = md_next_byte(line, &mut scan.next_byte[0], i + 1 + usize::from(is_img), b']') {
        let tail_at = rb + 1;
        let close = if line[tail_at..].starts_with('(') { md_next_byte(line, &mut scan.next_byte[1], tail_at + 1, b')') }
            else if line[tail_at..].starts_with('[') { md_next_byte(line, &mut scan.next_byte[2], tail_at + 1, b']') }
            else { None };
        if let Some(end) = close {
            push_md(out, at + i..at + tail_at, Tok::Attr, bs);
            push_md(out, at + tail_at..at + end + 1, Tok::String, bs);
            return Some(end + 1);
        }
    }
    if ch == '<' && let Some(gt) = md_next_byte(line, &mut scan.next_byte[3], i + 1, b'>') {
        let inner = &line[i + 1..gt];
        if inner.starts_with("http://") || inner.starts_with("https://") || inner.starts_with("mailto:") || (inner.contains('@') && !inner.contains(' ')) {
            push_md(out, at + i..at + gt + 1, Tok::String, bs); return Some(gt + 1);
        }
        if rest.starts_with("<!--") && let Some(ce) = md_cached(&mut scan.next_comment_end, i + 4, || line.get(i + 4..)?.find("-->").map(|r| i + 4 + r)) {
            push_md(out, at + i..at + ce + 3, Tok::Comment, SpanStyle { italic: true, ..bs }); return Some(ce + 3);
        }
        if inner.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '/') {
            push_md(out, at + i..at + gt + 1, Tok::Tag, bs); return Some(gt + 1);
        }
    }
    None
}

fn md_try_emphasis(line: &str, at: usize, i: usize, bs: SpanStyle, scan: &mut MdScan, out: &mut Vec<StyledSpan>) -> Option<usize> {
    let rest = &line[i..];
    if rest.starts_with("~~~") { return None; }
    if rest.starts_with("~~") && let Some(end) = md_find_delim(line, i, "~~", false, &mut scan.next_delim[0]) {
        push_md(out, at + i..at + end, Tok::Comment, SpanStyle { strike: true, ..bs }); return Some(end);
    }
    for (slot, (d, tok, st, wb)) in [
        ("***", Tok::Keyword, SpanStyle { bold: true, italic: true, ..bs }, false),
        ("___", Tok::Keyword, SpanStyle { bold: true, italic: true, ..bs }, true),
        ("**", Tok::Keyword, SpanStyle { bold: true, ..bs }, false),
        ("__", Tok::Keyword, SpanStyle { bold: true, ..bs }, true),
        ("*", Tok::Type, SpanStyle { italic: true, ..bs }, false),
        ("_", Tok::Type, SpanStyle { italic: true, ..bs }, true),
    ].into_iter().enumerate() {
        if rest.starts_with(d) && (!wb || md_word_boundary(line, i, true))
            && let Some(end) = md_find_delim(line, i, d, wb, &mut scan.next_delim[slot + 1])
        { push_md(out, at + i..at + end, tok, st); return Some(end); }
    }
    None
}

fn md_try_inline(line: &str, at: usize, i: usize, table: bool, bs: SpanStyle, scan: &mut MdScan, out: &mut Vec<StyledSpan>) -> Option<MdStep> {
    let rest = &line[i..];
    let ch = rest.chars().next()?;
    if ch == '\\' && rest.len() > 1 && rest.as_bytes()[1].is_ascii_punctuation() { push_md(out, at + i..at + i + 2, Tok::Comment, bs); return Some(MdStep::Span(i + 2)); }
    if table && ch == '|' { push_md(out, at + i..at + i + 1, Tok::Comment, bs); return Some(MdStep::Span(i + 1)); }
    if ch == '`' {
        let (len, close) = scan.ticks.get_or_insert_with(|| MdTickRuns::build(line)).lookup(i);
        return (len > 0).then(|| match close { Some(end) => { push_md(out, at + i..at + end, Tok::String, bs); MdStep::Span(end) } None => MdStep::Skip(len) });
    }
    if ch == '$' && let Some(end) = md_math_end(line, i, scan) { push_md(out, at + i..at + end, Tok::Number, bs); return Some(MdStep::Span(end)); }
    md_try_link_or_tag(line, at, i, bs, scan, out).or_else(|| md_try_emphasis(line, at, i, bs, scan, out)).map(MdStep::Span)
}

fn md_inline(line: &str, at: usize, start: usize, table: bool, base: Option<(Tok, SpanStyle)>, out: &mut Vec<StyledSpan>) {
    let (bs, mut scan, mut i, mut plain_start) = (base.map_or_else(SpanStyle::default, |(_, s)| s), MdScan::default(), start, start);
    while i < line.len() {
        let prev_len = out.len();
        match md_try_inline(line, at, i, table, bs, &mut scan, out) {
            Some(MdStep::Span(next)) => {
                if plain_start < i && let Some((tok, st)) = base {
                    let added = out.split_off(prev_len);
                    push_md(out, at + plain_start..at + i, tok, st);
                    out.extend(added);
                }
                i = next; plain_start = i;
            }
            Some(MdStep::Skip(len)) => i += len,
            None => i += line[i..].chars().next().unwrap().len_utf8(),
        }
    }
    if let Some((tok, st)) = base { push_md(out, at + plain_start..at + line.len(), tok, st); }
}

fn md_list_prefix(line: &str, at: usize, start: usize, out: &mut Vec<StyledSpan>) -> usize {
    let rest = &line[start..];
    let mut i = if rest.starts_with("- ") || rest.starts_with("* ") || rest.starts_with("+ ") {
        push_md(out, at + start..at + start + 1, Tok::Title, SpanStyle::default()); start + 2
    } else {
        let d = rest.bytes().take_while(u8::is_ascii_digit).count();
        if d > 0 && matches!(rest.as_bytes().get(d), Some(b'.' | b')')) && rest.as_bytes().get(d + 1) == Some(&b' ') {
            push_md(out, at + start..at + start + d + 1, Tok::Number, SpanStyle::default()); start + d + 2
        } else { return start; }
    };
    let after = &line[i..];
    if (after.starts_with("[ ]") || after.starts_with("[x]") || after.starts_with("[X]")) && after.as_bytes().get(3).is_none_or(|b| matches!(b, b' ' | b'\t')) {
        push_md(out, at + i..at + i + 3, if after.starts_with("[ ]") { Tok::Attr } else { Tok::Literal }, SpanStyle::default());
        i += 3;
    }
    i
}

fn markdown_styled(text: &str) -> Vec<StyledSpan> {
    let (mut out, mut at, mut fence) = (vec![], 0, None::<(u8, usize)>);
    for line in text.split('\n') {
        let (r, t) = (at..at + line.len(), line.trim_start());
        let lead = line.len() - t.len();
        if let Some((fc, flen)) = fence {
            if let Some((c2, n2, rest)) = md_fence(t) && c2 == fc && n2 >= flen && rest.trim().is_empty() {
                fence = None; push_md(&mut out, r, Tok::Comment, SpanStyle { italic: true, ..Default::default() });
            } else { push_md(&mut out, r, Tok::String, SpanStyle::default()); }
        } else if let Some((fc, flen, info)) = md_fence(t) {
            fence = Some((fc, flen));
            push_md(&mut out, at + lead..at + lead + flen, Tok::Comment, SpanStyle { italic: true, ..Default::default() });
            let info_trim = info.trim();
            if !info_trim.is_empty() {
                let start = at + lead + flen + info.len() - info.trim_start().len();
                push_md(&mut out, start..start + info_trim.len(), Tok::Type, SpanStyle::default());
            }
        } else if md_hr(t) {
            push_md(&mut out, at + lead..at + line.len(), Tok::Comment, SpanStyle::default());
        } else {
            let hashes = t.bytes().take_while(|&b| b == b'#').count();
            if (1..=6).contains(&hashes) && t.as_bytes().get(hashes).is_none_or(|b| matches!(b, b' ' | b'\t')) {
                let bold = SpanStyle { bold: true, ..Default::default() };
                push_md(&mut out, at + lead..at + lead + hashes, Tok::Keyword, bold);
                let mut body = lead + hashes;
                while line.as_bytes().get(body).is_some_and(|b| matches!(b, b' ' | b'\t')) { body += 1; }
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
                    while line.as_bytes().get(i).is_some_and(|b| matches!(b, b' ' | b'\t')) { i += 1; }
                }
                i = md_list_prefix(line, at, i, &mut out);
                md_inline(line, at, i, t.starts_with('|') || line[i..].contains(" | "), None, &mut out);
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
        spans(lang, text).into_iter().map(|(r, h, _)| {
            let rgb: gpui::Rgba = h.into();
            let v = ((rgb.r * 255.).round() as u32) << 16 | ((rgb.g * 255.).round() as u32) << 8 | (rgb.b * 255.).round() as u32;
            (text[r].to_string(), v)
        }).collect()
    }

    #[test]
    fn lang_spec_tables_are_sorted_unique_and_case_consistent() {
        let check_sorted = |label: &str, list: &[&str], ci: bool| {
            for w in list.windows(2) { assert!(w[0] < w[1], "{label}: not strictly sorted at {:?} >= {:?}", w[0], w[1]); }
            if ci { for &w in list { assert!(w.bytes().all(|b| !b.is_ascii_uppercase()), "{label}: CI uppercase {w:?}"); } }
        };
        let mut seen = std::collections::HashSet::new();
        for spec in LANG_SPECS {
            let ci = spec.flags & F_CI != 0;
            assert!(!spec.langs.is_empty());
            for &lang in spec.langs {
                assert!(seen.insert(lang), "duplicate LangSpec entry {lang}");
            }
            let tag = spec.langs[0];
            for (sub, list) in [("kw", spec.kw), ("lit", spec.lit), ("bi", spec.bi), ("ty", spec.ty), ("def", spec.def)] {
                check_sorted(&format!("{tag}.{sub}"), list, ci);
            }
        }
        for (name, list, ci) in [("SHELL_KW", SHELL_KW, false), ("SHELL_PREFIX", SHELL_PREFIX, false), ("HTTP_METHODS", HTTP_METHODS, false), ("ASM_OPS", ASM_OPS, true), ("ASM_REGS", ASM_REGS, true)] {
            check_sorted(name, list, ci);
        }
    }

    #[test]
    fn language_tokens_aliases_and_all_registered_langs_produce_valid_spans() {
        let (kw, str_, ty, fn_, lit, com) = (0xb2565c, 0x89713a, 0x3878b1, 0x5f7e43, 0x9759b3, 0x8d9096);
        assert_eq!(kinds("Rust", "fn main() {\n    println!(\"hi\"); // x\n    let n: u8 = 3;\n}"),
            vec![("fn".into(), kw), ("main".into(), fn_), ("println!".into(), fn_), ("\"hi\"".into(), str_), ("// x".into(), com), ("let".into(), kw), ("u8".into(), ty), ("3".into(), lit)]);
        assert_eq!(kinds("HTML", "<a href=\"x\">t</a>"), vec![("a".into(), kw), ("href".into(), ty), ("\"x\"".into(), str_), ("a".into(), kw)]);
        assert!(kinds("HTML", "1 < 2 && <div class=\"a\">ok</div>").iter().any(|(w, _)| w == "div"));
        assert_eq!(kinds("Python", "x = f\"a{b}\"\n\"\"\"l1\nl2\"\"\""), vec![("f\"a{b}\"".into(), str_), ("\"\"\"l1\nl2\"\"\"".into(), str_)]);

        let objc = "#import \"Loggin.h\"\n#import <Foundation/Foundation.h>\n@protocol Loggin <NSObject>\n- (void)log;\n@end\n@interface Animal : NSObject <Loggin>\n@property (nonatomic, copy) NSString *name;\n@end\n- (id)init { self = [super init]; NSLog(@\"hi %@\", self.name); return self ? self : nil; } // x\nBOOL ok = YES;";
        let words: std::collections::HashMap<String, u32> = kinds("Objective-C", objc).into_iter().collect();
        for (w, c) in [("#import", kw), ("\"Loggin.h\"", str_), ("<Foundation/Foundation.h>", str_), ("@protocol", kw), ("@interface", kw), ("Animal", fn_), ("NSObject", ty), ("@property", kw), ("NSString", ty), ("void", ty), ("id", ty), ("self", kw), ("NSLog", fn_), ("@\"hi %@\"", str_), ("nil", lit), ("YES", lit), ("BOOL", ty), ("// x", com)] {
            assert_eq!(words.get(w), Some(&c), "{w}");
        }
        for plain in ["Plain Text", "plain text", "plaintext"] { assert!(spans(plain, "fn main() {}").is_empty()); }

        let rs_canon = kinds("Rust", "fn main() { let x = 1; }");
        assert!(kinds("rust", "fn main() { let x = 1; }") == rs_canon && kinds("rs", "fn main() { let x = 1; }") == rs_canon);
        for (lang, src) in [
            ("py", "def f(x):\n    return x + 1"), ("python3", "def f(x):\n    return x + 1"), ("js", "const x = 42;"),
            ("ts", "interface User { id: number }"), ("cpp", "#include <vector>\nint main() { return 0; }"), ("sh", "echo \"$HOME\""),
            ("yml", "name: app\nenabled: true"), ("jsonc", "{\"key\": \"val\", \"n\": 1}"), ("mysql", "SELECT id FROM users WHERE active = 1;"),
            ("HTTP", "POST /api/v1 HTTP/1.1\nContent-Type: application/json\n\n{\"ok\": true}"),
            ("LaTeX", "% note\n\\documentclass{article}\n\\begin{document}$x^2$\\end{document}"),
            ("Assembly language", ".section .text\nmain:\n  mov %rax, 0x10 ; load\n  ret\n"),
            ("Gherkin", "@smoke\nFeature: Login\n  Scenario: Valid user\n    Given user \"alice\"\n    Then status is 200\n"),
            ("Mermaid", "%% diagram\nflowchart TD\n  A[\"Start\"] --> B[\"End\"]\n"),
        ] { assert!(!spans(lang, src).is_empty(), "{lang}"); }

        let j: std::collections::HashMap<_, _> = kinds("JSON", "{\"name\": \"alice\", \"ok\": true, \"n\": 42}").into_iter().collect();
        assert_eq!((j.get("\"name\""), j.get("\"alice\""), j.get("true"), j.get("42")), (Some(&ty), Some(&str_), Some(&lit), Some(&lit)));
        let y: std::collections::HashMap<_, _> = kinds("YAML", "# cfg\nname: \"demo\"\ncount: 3\ndebug: true\n").into_iter().collect();
        assert_eq!((y.get("# cfg"), y.get("name"), y.get("\"demo\""), y.get("3"), y.get("true")), (Some(&com), Some(&ty), Some(&str_), Some(&lit), Some(&lit)));
        let t: std::collections::HashMap<_, _> = kinds("TOML", "[package]\nname = \"omn\"\nport = 8080 # hi\n").into_iter().collect();
        assert_eq!((t.get("[package]"), t.get("name"), t.get("\"omn\""), t.get("8080"), t.get("# hi")), (Some(&kw), Some(&ty), Some(&str_), Some(&lit), Some(&com)));
        let sh: std::collections::HashMap<_, _> = kinds("Bash", "#!/bin/bash\nif [ -f \"$FILE\" ]; then\n  echo --color $USER\nfi\n").into_iter().collect();
        assert_eq!((sh.get("#!/bin/bash"), sh.get("if"), sh.get("echo"), sh.get("--color"), sh.get("$USER")), (Some(&com), Some(&kw), Some(&fn_), Some(&ty), Some(&ty)));
        let c: std::collections::HashMap<_, _> = kinds("C", "#include <stdio.h>\nint main() { printf(\"ok\"); return 0; }").into_iter().collect();
        assert_eq!((c.get("#include"), c.get("<stdio.h>")), (Some(&kw), Some(&str_)));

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
            if name == fdl_core::lang::PLAIN { continue; }
            let text = sample(name);
            let out = spans(name, text);
            assert!(!out.is_empty(), "{name}");
            let mut prev = 0;
            for (r, _, _) in &out {
                assert!(r.start < r.end && r.end <= text.len() && text.is_char_boundary(r.start) && text.is_char_boundary(r.end) && r.start >= prev, "{name}: {r:?}");
                prev = r.end;
            }
        }
    }

    #[test]
    fn markdown_gfm_highlighting_and_styles() {
        let src = "# Heading with `code`\n\n> - [x] **bold** *italic* ***both*** ~~strike~~ ![img](a.png) <https://example.com> $x^2$\n1. foo_bar_baz ``a ` b`` <span>hi</span>\n---\n| A | B |\n| --- | :---: |\n| 1 | 2 |\n```rust\nlet x = 1;\n```\n";
        let out = styled_spans("Markdown", src);
        let mut prev_end = 0usize;
        for (r, _, _) in &out {
            assert!(r.start < r.end && r.end <= src.len() && src.is_char_boundary(r.start) && src.is_char_boundary(r.end) && r.start >= prev_end);
            prev_end = r.end;
        }
        let find = |needle: &str| out.iter().find(|(r, _, _)| &src[r.clone()] == needle).map(|(_, _, st)| *st);
        assert!(find("#").is_some_and(|s| s.bold) && find("Heading with ").is_some_and(|s| s.bold) && find("`code`").is_some_and(|s| s.bold));
        assert!(find("**bold**").is_some_and(|s| s.bold && !s.italic) && find("*italic*").is_some_and(|s| s.italic && !s.bold));
        assert!(find("***both***").is_some_and(|s| s.bold && s.italic) && find("~~strike~~").is_some_and(|s| s.strike));
        assert!(find("[x]").is_some() && find("1.").is_some() && find("``a ` b``").is_some() && find("![img]").is_some());
        assert!(find("<https://example.com>").is_some() && find("$x^2$").is_some() && find("<span>").is_some());
        assert!(find("---").is_some() && find("| --- | :---: |").is_some() && find("rust").is_some());
        assert!(find("_bar_").is_none(), "snake_case underscores must not trigger italic");
    }

    #[test]
    fn markdown_pathological_inline_runs_linear_time() {
        let cases = [
            format!("a{}", "`".repeat(50_000)), "[".repeat(50_000), format!("{}]", "[".repeat(50_000)),
            format!("{}(", "[".repeat(50_000)), format!("{}][", "[".repeat(25_000)), "<".repeat(50_000),
            format!("{}>", "<!--".repeat(12_500)), "**a ".repeat(12_500), "*a ".repeat(16_000),
            "~~a ".repeat(12_500), "_a ".repeat(16_000), "$a ".repeat(16_000), format!("# a{}", "`".repeat(20_000)),
        ];
        let start = std::time::Instant::now();
        for src in &cases {
            let out = styled_spans("Markdown", src);
            let mut prev_end = 0usize;
            for (r, _, _) in &out {
                assert!(r.start < r.end && r.end <= src.len() && src.is_char_boundary(r.start) && src.is_char_boundary(r.end) && r.start >= prev_end);
                prev_end = r.end;
            }
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(2), "pathological markdown scan took {:?}", start.elapsed());
    }
}
