use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proxy { pub url: String, pub bypass: String }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct System { pub pac: Option<String>, pub manual: Option<Proxy> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source { Env, Setting, Pac, Manual, None }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route { pub proxies: Vec<String>, pub direct: bool, pub bypass: String, pub from: Source }

impl Route {
    pub fn direct() -> Self { Route { proxies: vec![], direct: true, bypass: String::new(), from: Source::None } }
    pub fn ways(&self) -> Vec<Option<String>> {
        let mut w: Vec<Option<String>> = self.proxies.iter().cloned().map(Some).collect();
        if self.direct || w.is_empty() { w.push(None) }
        w
    }
}

const ENV: [&str; 5] = ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY", "http_proxy"];
const KEEP: Duration = Duration::from_secs(60);
const LOCAL: &str = "localhost,127.0.0.1,::1";

static OVERRIDE: Mutex<Option<String>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static CACHE: Mutex<Option<(Route, Instant, u64)>> = Mutex::new(None);

pub fn set_override(proxy: Option<String>) {
    *OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()) = proxy.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

pub fn route() -> Route { cached(false).0 }

pub fn refresh() -> (Route, bool) { cached(true) }

fn cached(fresh: bool) -> (Route, bool) { cached_with(fresh, resolve) }

fn cached_with(fresh: bool, f: impl FnOnce() -> Route) -> (Route, bool) {
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let generation = GENERATION.load(Ordering::SeqCst);
    if !fresh && let Some((r, at, g)) = &*c && *g == generation && at.elapsed() < KEEP { return (r.clone(), false) }
    let r = f();
    let changed = c.as_ref().is_none_or(|(old, _, _)| *old != r);
    *c = Some((r.clone(), Instant::now(), generation));
    (r, changed)
}

pub fn resolve() -> Route {
    let env = ENV.iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()));
    let setting = OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if env.is_some() || setting.is_some() {
        return resolve_with(env, setting, System::default(), |_| None);
    }
    resolve_with(None, None, system(), fetch_pac)
}

fn resolve_with(env: Option<String>, setting: Option<String>, sys: System, load_pac: impl FnOnce(&str) -> Option<String>) -> Route {
    if let Some(p) = env.filter(|v| !v.trim().is_empty()) {
        return Route { proxies: vec![url_of(&p)], direct: false, bypass: LOCAL.into(), from: Source::Env };
    }
    if let Some(p) = setting.filter(|v| !v.trim().is_empty()) {
        return Route { proxies: vec![url_of(&p)], direct: false, bypass: LOCAL.into(), from: Source::Setting };
    }
    if let Some(pac) = &sys.pac && let Some(script) = load_pac(pac) {
        let proxies = pac_proxies(&script);
        if !proxies.is_empty() { return Route { proxies, direct: true, bypass: LOCAL.into(), from: Source::Pac } }
    }
    match sys.manual {
        Some(p) => Route { proxies: vec![p.url], direct: true, bypass: p.bypass, from: Source::Manual },
        None => Route::direct(),
    }
}

pub fn url_of(p: &str) -> String {
    let p = p.trim();
    match p.split_once("://") {
        Some((s, rest)) if s.eq_ignore_ascii_case("socks5") || s.eq_ignore_ascii_case("socks") => format!("socks5h://{rest}"),
        Some((s, rest)) if s.eq_ignore_ascii_case("socks4") => format!("socks4a://{rest}"),
        Some(_) => p.to_string(),
        None => format!("http://{p}"),
    }
}

pub fn valid(p: &str) -> bool {
    let u = url_of(p);
    let Some((scheme, rest)) = u.split_once("://") else { return false };
    if !["http", "https", "socks5h", "socks4a"].contains(&scheme.to_ascii_lowercase().as_str()) { return false }
    let host = rest.trim_end_matches('/').rsplit('@').next().unwrap_or("");
    let (h, port) = match host.rsplit_once(':') { Some((h, p)) => (h, p), None => return false };
    !h.is_empty() && !h.contains(['/', ' ']) && port.parse::<u16>().is_ok_and(|p| p > 0)
}

#[allow(unused_mut)]
fn command(program: &str) -> Command {
    let mut c = Command::new(program);
    #[cfg(target_os = "windows")]
    { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }
    c.stdin(Stdio::null()).stderr(Stdio::null());
    c
}

pub fn system() -> System {
    #[cfg(target_os = "macos")]
    { command("/usr/sbin/scutil").arg("--proxy").output().map(|o| scutil(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default() }
    #[cfg(target_os = "windows")]
    { command("reg").args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings"]).output().map(|o| reg(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default() }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    { let _ = command; System::default() }
}

pub fn scutil(text: &str) -> System {
    let (mut keys, mut exceptions) = (std::collections::HashMap::new(), Vec::new());
    let (mut depth, mut list) = (0usize, false);
    for line in text.lines().map(str::trim) {
        if line == "}" { depth = depth.saturating_sub(1); if depth == 1 { list = false } continue }
        let (k, v) = line.split_once(" : ").unwrap_or((line, ""));
        let (k, v) = (k.trim(), v.trim());
        if depth == 1 { if v.ends_with('{') { list = k == "ExceptionsList" } else { keys.insert(k, v); } }
        else if depth == 2 && list { exceptions.push(v) }
        if line.ends_with('{') { depth += 1 }
    }
    let key = |k: &str| keys.get(k).copied().unwrap_or("").trim();
    let pac = (key("ProxyAutoConfigEnable") == "1" && !key("ProxyAutoConfigURLString").is_empty()).then(|| key("ProxyAutoConfigURLString").to_string());
    let manual = [("HTTPS", "http"), ("HTTP", "http"), ("SOCKS", "socks5h")].into_iter()
        .find(|(kind, _)| key(&format!("{kind}Enable")) == "1" && !key(&format!("{kind}Proxy")).is_empty() && !key(&format!("{kind}Proxy")).chars().any(char::is_whitespace))
        .map(|(kind, scheme)| {
            let host = key(&format!("{kind}Proxy"));
            let host = if host.contains(':') { format!("[{host}]") } else { host.to_string() };
            let url = match key(&format!("{kind}Port")) { "" | "0" => format!("{scheme}://{host}"), port => format!("{scheme}://{host}:{port}") };
            Proxy { url, bypass: bypass(exceptions) }
        });
    System { pac, manual }
}

pub fn reg(text: &str) -> System {
    let value = |name: &str| text.lines().find_map(|l| {
        let mut f = l.split_whitespace();
        f.next()?.eq_ignore_ascii_case(name).then(|| f.skip(1).collect::<Vec<_>>().join(" "))
    });
    let pac = value("AutoConfigURL").map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let manual = (|| {
        let enabled = value("ProxyEnable")?;
        if u32::from_str_radix(enabled.trim_start_matches("0x"), 16).ok()? == 0 { return None }
        let server = value("ProxyServer")?;
        let entries: Vec<(&str, &str)> = server.split(';').map(str::trim).filter(|e| !e.is_empty())
            .map(|e| match e.split_once('=') {
                Some((k, v)) if !k.contains("://") => (k.trim(), v.trim()),
                _ => ("", e),
            }).collect();
        let (addr, scheme) = [("https", "http"), ("", "http"), ("http", "http"), ("socks", "socks4a")].into_iter()
            .find_map(|(p, scheme)| entries.iter().find(|(q, a)| q.eq_ignore_ascii_case(p) && !a.is_empty()).map(|(_, a)| (*a, scheme)))?;
        if addr.chars().any(char::is_whitespace) { return None }
        let url = if addr.contains("://") { addr.to_string() } else { format!("{scheme}://{addr}") };
        Some(Proxy { url, bypass: bypass(value("ProxyOverride").as_deref().unwrap_or("").split(';')) })
    })();
    System { pac, manual }
}

fn bypass<'a>(exceptions: impl IntoIterator<Item = &'a str>) -> String {
    let mut hosts: Vec<String> = LOCAL.split(',').map(str::to_string).collect();
    for h in exceptions.into_iter().filter_map(noproxy_host) { if !hosts.contains(&h) { hosts.push(h) } }
    hosts.join(",")
}

fn noproxy_host(e: &str) -> Option<String> {
    let e = e.trim().to_ascii_lowercase();
    if e.is_empty() || e.starts_with('<') { return None }
    if e == "*" { return Some(e) }
    if let Some(d) = e.strip_prefix("*.").or_else(|| e.strip_prefix('.')) { return (!d.is_empty() && !d.contains('*')).then(|| d.to_string()) }
    let (ip, bits) = match e.split_once('/') { Some((ip, b)) => (ip, Some(b.parse::<u32>().ok()?)), None => (&*e, None) };
    let parts: Vec<&str> = ip.split('.').collect();
    let num = |p: &str| p.parse::<u8>().is_ok();
    let cidr = |octets: &[&str], bits: usize| { let mut o = octets.to_vec(); o.resize(4, "0"); format!("{}/{bits}", o.join(".")) };
    if e.contains('*') {
        let n = parts.iter().take_while(|p| num(p)).count();
        return (bits.is_none() && (1..4).contains(&n) && parts[n..].iter().all(|p| *p == "*")).then(|| cidr(&parts[..n], 8 * n));
    }
    match bits { Some(b) if parts.len() < 4 && parts.iter().all(|p| num(p)) => Some(cidr(&parts, b as usize)), _ => Some(e) }
}

fn fetch_pac(url: &str) -> Option<String> {
    if let Some(path) = url.strip_prefix("file://") {
        let path = path.strip_prefix('/').filter(|p| p.as_bytes().get(1) == Some(&b':')).unwrap_or(path);
        return std::fs::read_to_string(unpercent(path)).ok();
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().proxy(None).timeout_global(Some(Duration::from_secs(4))).http_status_as_error(true).build().into();
    let mut r = agent.get(url).call().ok()?;
    r.body_mut().with_config().limit(8 * 1024 * 1024).read_to_string().ok()
}

fn unpercent(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) { out.push(v); i += 3; continue }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn pac_proxies(script: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for lit in literals(script) {
        let Some(entries) = pac_result(&lit) else { continue };
        for e in entries.into_iter().flatten() { if !out.contains(&e) { out.push(e) } }
    }
    out
}

fn pac_result(s: &str) -> Option<Vec<Option<String>>> {
    let parts: Vec<&str> = s.split(';').map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() { return None }
    parts.into_iter().map(|p| {
        let mut w = p.split_whitespace();
        let kind = w.next()?.to_ascii_uppercase();
        let addr = w.next();
        if w.next().is_some() { return None }
        let scheme = match (kind.as_str(), addr) {
            ("DIRECT", None) => return Some(None),
            ("PROXY" | "HTTP", Some(_)) => "http",
            ("HTTPS", Some(_)) => "https",
            ("SOCKS5", Some(_)) => "socks5h",
            ("SOCKS" | "SOCKS4", Some(_)) => "socks4a",
            _ => return None,
        };
        let addr = addr?;
        let (h, port) = addr.rsplit_once(':')?;
        (!h.is_empty() && port.parse::<u16>().is_ok_and(|p| p > 0) && !addr.contains('/')).then(|| Some(format!("{scheme}://{addr}")))
    }).collect()
}

fn literals(script: &str) -> Vec<String> {
    let (mut out, mut cur, mut chars) = (vec![], String::new(), script.chars().peekable());
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => match c {
                '\\' => { if let Some(n) = chars.next() { cur.push(n) } }
                '\n' => { quote = None; cur.clear() }
                c if c == q => { quote = None; out.push(std::mem::take(&mut cur)) }
                c => cur.push(c),
            },
            None => match c {
                '"' | '\'' | '`' => quote = Some(c),
                '/' if chars.peek() == Some(&'/') => { for n in chars.by_ref() { if n == '\n' { break } } }
                '/' if chars.peek() == Some(&'*') => { chars.next(); let mut prev = ' '; for n in chars.by_ref() { if prev == '*' && n == '/' { break } prev = n } }
                _ => {}
            },
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proxy(url: &str, bypass: &str) -> Option<Proxy> { Some(Proxy { url: url.into(), bypass: bypass.into() }) }

    #[test]
    fn macos_proxy_settings() {
        let clash = "<dictionary> {
  ExceptionsList : <array> {
    0 : *.local
    1 : 169.254/16
    2 : 192.168.0.0/16
    3 : 10.*
    4 : example.com
    5 : *foo*
  }
  ExcludeSimpleHostnames : 1
  FTPPassive : 1
  HTTPEnable : 1
  HTTPPort : 7890
  HTTPProxy : 127.0.0.1
  HTTPSEnable : 1
  HTTPSPort : 7891
  HTTPSProxy : 127.0.0.1
  SOCKSEnable : 1
  SOCKSPort : 7892
  SOCKSProxy : 127.0.0.1
  __SCOPED__ : <dictionary> {
    en0 : <dictionary> {
      HTTPSEnable : 1
      HTTPSPort : 1
      HTTPSProxy : scoped.example
      ProxyAutoConfigEnable : 1
      ProxyAutoConfigURLString : http://scoped/pac
    }
  }
}
";
        let bypass = "localhost,127.0.0.1,::1,local,169.254.0.0/16,192.168.0.0/16,10.0.0.0/8,example.com";
        assert_eq!(scutil(clash), System { pac: None, manual: proxy("http://127.0.0.1:7891", bypass) });
        let http = clash.replace("HTTPSEnable : 1\n  HTTPSPort", "HTTPSEnable : 0\n  HTTPSPort");
        assert_eq!(scutil(&http).manual, proxy("http://127.0.0.1:7890", bypass));
        let socks = "<dictionary> {\n  SOCKSEnable : 1\n  SOCKSPort : 1080\n  SOCKSProxy : ::1\n}\n";
        assert_eq!(scutil(socks).manual, proxy("socks5h://[::1]:1080", "localhost,127.0.0.1,::1"));
        assert_eq!(scutil("<dictionary> {\n  ExceptionsList : <array> {\n    0 : *.local\n    1 : 169.254/16\n  }\n  FTPPassive : 1\n}\n"), System::default());
        assert_eq!(scutil(""), System::default());
        let pac = "<dictionary> {\n  HTTPEnable : 0\n  ProxyAutoConfigEnable : 1\n  ProxyAutoConfigURLString : http://127.0.0.1:7890/proxy.pac\n}\n";
        assert_eq!(scutil(pac), System { pac: Some("http://127.0.0.1:7890/proxy.pac".into()), manual: None });
        assert_eq!(scutil(&pac.replace("Enable : 1", "Enable : 0")).pac, None);
    }

    #[test]
    fn windows_proxy_settings() {
        let reg_of = |enable: &str, server: &str| format!("\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\r\n    \
            ProxyEnable    REG_DWORD    {enable}\r\n    ProxyServer    REG_SZ    {server}\r\n    \
            ProxyOverride    REG_SZ    localhost;127.*;10.*;172.16.*;192.168.*;*.lan;<local>\r\n");
        let m = |enable: &str, server: &str| reg(&reg_of(enable, server)).manual;
        let bypass = "localhost,127.0.0.1,::1,127.0.0.0/8,10.0.0.0/8,172.16.0.0/16,192.168.0.0/16,lan";
        assert_eq!(m("0x1", "127.0.0.1:7890"), proxy("http://127.0.0.1:7890", bypass));
        assert_eq!(m("0x0", "127.0.0.1:7890"), None);
        assert_eq!(m("0x1", "http=127.0.0.1:8080;https=127.0.0.1:8443;socks=127.0.0.1:1080"), proxy("http://127.0.0.1:8443", bypass));
        assert_eq!(m("0x1", "http=127.0.0.1:8080;socks=127.0.0.1:1080"), proxy("http://127.0.0.1:8080", bypass));
        assert_eq!(m("0x1", "socks=127.0.0.1:1080"), proxy("socks4a://127.0.0.1:1080", bypass));
        assert_eq!(m("0x1", "socks5://127.0.0.1:1080"), proxy("socks5://127.0.0.1:1080", bypass));
        assert_eq!(m("0x1", "http=http://127.0.0.1:8080;https=https://127.0.0.1:8443"), proxy("https://127.0.0.1:8443", bypass));
        assert_eq!(m("0x1", "http = 127.0.0.1:8080 ; https = 127.0.0.1:8443 "), proxy("http://127.0.0.1:8443", bypass));
        assert_eq!(m("0x1", "http=http://bad host:8080"), None);
        assert_eq!(m("0x1", "ftp=127.0.0.1:21"), None);
        assert_eq!(reg("    ProxyEnable    REG_DWORD    0x1\r\n"), System::default());
        let v2rayn = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\r\n    \
            CertificateRevocation    REG_DWORD    0x1\r\n    ProxyEnable    REG_DWORD    0x0\r\n    \
            AutoConfigURL    REG_SZ    http://127.0.0.1:10810/pac?t=638700000000000000\r\n    ProxyServer    REG_SZ    127.0.0.1:10809\r\n";
        assert_eq!(reg(v2rayn), System { pac: Some("http://127.0.0.1:10810/pac?t=638700000000000000".into()), manual: None });
        assert_eq!(reg(&v2rayn.replace("0x0", "0x1")).manual, proxy("http://127.0.0.1:10809", LOCAL));
    }

    #[test]
    fn pac_scripts_name_their_proxies() {
        assert_eq!(pac_proxies("function FindProxyForURL(url, host) {\n  return \"PROXY 127.0.0.1:7897; SOCKS5 127.0.0.1:7897; DIRECT;\"\n}\n"),
            vec!["http://127.0.0.1:7897", "socks5h://127.0.0.1:7897"]);
        let gfw = r#"// Generated by gfwlist2pac; don't edit
var proxy = 'PROXY 127.0.0.1:10809;';
var direct = 'DIRECT;';
/* the user's "own" rules */
var rules = ["||google.com", "||googleapis.com", "@@||baidu.com", "|http://85.17.73.31/"];
function FindProxyForURL(url, host) {
  if (match(rules, url, host)) return proxy;
  return direct;
}"#;
        assert_eq!(pac_proxies(gfw), vec!["http://127.0.0.1:10809"]);
        assert_eq!(pac_proxies("var proxy = \"SOCKS5 127.0.0.1:1080; SOCKS 127.0.0.1:1080; DIRECT;\";"), vec!["socks5h://127.0.0.1:1080", "socks4a://127.0.0.1:1080"]);
        assert_eq!(pac_proxies("return 'HTTPS proxy.example:443';"), vec!["https://proxy.example:443"]);
        assert!(pac_proxies("function FindProxyForURL(u, h) { return 'DIRECT'; }").is_empty());
        assert!(pac_proxies("var s = 'PROXY'; var t = 'proxy me now'; var x = \"PROXY a:b\";").is_empty());
        assert!(pac_proxies("// return 'PROXY 127.0.0.1:1';\nreturn \"DIRECT\";").is_empty());
        let corp = "function FindProxyForURL(url, host) {\n if (isPlainHostName(host) || dnsDomainIs(host, \".corp\")) return \"DIRECT\";\n if (shExpMatch(host, \"*.cn\")) return \"PROXY cn.proxy:8080; DIRECT\";\n return \"PROXY a.proxy:3128; PROXY cn.proxy:8080\";\n}";
        assert_eq!(pac_proxies(corp), vec!["http://cn.proxy:8080", "http://a.proxy:3128"]);
    }

    #[test]
    fn proxies_are_written_as_urls() {
        assert_eq!(url_of(" 127.0.0.1:7890 "), "http://127.0.0.1:7890");
        assert_eq!(url_of("socks5://127.0.0.1:7891"), "socks5h://127.0.0.1:7891");
        assert_eq!(url_of("SOCKS://u:p@h:1"), "socks5h://u:p@h:1");
        assert_eq!(url_of("socks4://h:1"), "socks4a://h:1");
        assert_eq!(url_of("http://h:1"), "http://h:1");
        for ok in ["127.0.0.1:7890", "http://127.0.0.1:7890", "socks5://127.0.0.1:7891", "https://u:p@proxy.example:443/", "[::1]:1080"] { assert!(valid(ok), "{ok}") }
        for bad in ["", "127.0.0.1", "ftp://h:1", "h:0", "h:99999", "http://:80", "a b:1"] { assert!(!valid(bad), "{bad}") }
    }

    #[test]
    fn routes_try_each_proxy_then_direct() {
        let r = Route { proxies: vec!["http://a:1".into(), "socks5h://a:2".into()], direct: true, bypass: LOCAL.into(), from: Source::Pac };
        assert_eq!(r.ways(), vec![Some("http://a:1".into()), Some("socks5h://a:2".into()), None]);
        assert_eq!(Route { direct: false, ..r }.ways().len(), 2);
        assert_eq!(Route::direct().ways(), vec![None]);
        assert!(literals("a = 'x\\'y'; b = \"z\"").iter().eq(["x'y", "z"].iter()));
        assert_eq!(unpercent("C:/Users/A%20B/p.pac"), "C:/Users/A B/p.pac");
    }

    #[test]
    fn scutil_rejects_whitespace_and_keeps_star_and_dot_bypass() {
        let bad_https = "<dictionary> {\n  ExceptionsList : <array> {\n    0 : *\n    1 : .corp\n    2 : *.\n    3 : .\n    4 : *bad*\n  }\n  HTTPSEnable : 1\n  HTTPSPort : 8443\n  HTTPSProxy : bad host\n  HTTPEnable : 1\n  HTTPPort : 0\n  HTTPProxy : 127.0.0.1\n}\n";
        assert_eq!(scutil(bad_https).manual, proxy("http://127.0.0.1", "localhost,127.0.0.1,::1,*,corp"));
        let only_bad = "<dictionary> {\n  HTTPSEnable : 1\n  HTTPSPort : 8443\n  HTTPSProxy : bad\thost\n}\n";
        assert_eq!(scutil(only_bad).manual, None);
        assert_eq!(scutil("}\n}\n<dictionary> {\n  HTTPEnable : 1\n  HTTPPort : \n  HTTPProxy : proxy.local\n}\n").manual, proxy("http://proxy.local", LOCAL));
    }

    #[test]
    fn pac_result_rejects_port_zero_slashes_and_malformed_entries() {
        assert!(pac_proxies("return 'PROXY 127.0.0.1:0';").is_empty());
        assert!(pac_proxies("return 'PROXY 127.0.0.1:8080/path';").is_empty());
        assert!(pac_proxies("return 'PROXY http://127.0.0.1:8080';").is_empty());
        assert!(pac_proxies("return 'PROXY 127.0.0.1:8080 extra';").is_empty());
        assert!(pac_proxies("return 'DIRECT 127.0.0.1:8080';").is_empty());
        assert!(pac_proxies("return 'PROXY :8080';").is_empty());
        assert!(pac_proxies("/* return 'PROXY 127.0.0.1:9999'; */\nreturn `HTTP a:80; SOCKS4 b:1080; DIRECT`;").eq(&vec!["http://a:80", "socks4a://b:1080"]));
    }

    #[test]
    fn resolve_precedence_and_pac_fallback() {
        let manual = Proxy { url: "http://manual:8080".into(), bypass: "localhost,127.0.0.1,::1,corp".into() };
        let sys_both = System { pac: Some("http://pac.local/p.pac".into()), manual: Some(manual.clone()) };
        let pac_script = |_: &str| Some("function FindProxyForURL(u,h){ return 'PROXY pac.local:3128; DIRECT'; }".into());

        let r_env = resolve_with(Some("127.0.0.1:7890".into()), Some("127.0.0.1:9999".into()), sys_both.clone(), |_| panic!("env beats pac"));
        assert_eq!(r_env, Route { proxies: vec!["http://127.0.0.1:7890".into()], direct: false, bypass: LOCAL.into(), from: Source::Env });

        let r_set = resolve_with(None, Some("socks5://127.0.0.1:1080".into()), sys_both.clone(), |_| panic!("setting beats pac"));
        assert_eq!(r_set, Route { proxies: vec!["socks5h://127.0.0.1:1080".into()], direct: false, bypass: LOCAL.into(), from: Source::Setting });

        let r_pac = resolve_with(None, None, sys_both.clone(), pac_script);
        assert_eq!(r_pac, Route { proxies: vec!["http://pac.local:3128".into()], direct: true, bypass: LOCAL.into(), from: Source::Pac });

        let r_manual_on_direct_pac = resolve_with(None, None, sys_both.clone(), |_| Some("return 'DIRECT';".into()));
        assert_eq!(r_manual_on_direct_pac, Route { proxies: vec![manual.url.clone()], direct: true, bypass: manual.bypass.clone(), from: Source::Manual });

        let r_manual_on_pac_err = resolve_with(None, None, sys_both, |_| None);
        assert_eq!(r_manual_on_pac_err, Route { proxies: vec![manual.url], direct: true, bypass: manual.bypass, from: Source::Manual });

        let r_none = resolve_with(None, None, System::default(), |_| None);
        assert_eq!(r_none, Route::direct());
    }

    #[test]
    fn cache_invalidates_on_override_and_refresh() {
        static GUARD: Mutex<()> = Mutex::new(());
        let _lock = GUARD.lock().unwrap_or_else(|e| e.into_inner());
        *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let r1 = Route { proxies: vec!["http://127.0.0.1:1111".into()], direct: false, bypass: LOCAL.into(), from: Source::Setting };
        let r2 = Route { proxies: vec!["http://127.0.0.1:2222".into()], direct: false, bypass: LOCAL.into(), from: Source::Setting };
        let mut calls = 0;
        let (got, changed) = cached_with(false, || { calls += 1; r1.clone() });
        assert_eq!((got, changed, calls), (r1.clone(), true, 1));
        let (got, changed) = cached_with(false, || { calls += 1; r2.clone() });
        assert_eq!((got, changed, calls), (r1.clone(), false, 1));
        set_override(Some("127.0.0.1:2222".into()));
        let (got, changed) = cached_with(false, || { calls += 1; r2.clone() });
        assert_eq!((got, changed, calls), (r2.clone(), true, 2));
        let (got, changed) = cached_with(true, || { calls += 1; r2.clone() });
        assert_eq!((got, changed, calls), (r2.clone(), false, 3));
        let (got, changed) = cached_with(true, || { calls += 1; Route::direct() });
        assert_eq!((got, changed, calls), (Route::direct(), true, 4));
        set_override(None);
        *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    #[test]
    fn fetch_pac_reads_file_url_and_local_http() {
        use std::io::{Read, Write};
        let dir = crate::vfs::TestDir::new("pac-fetch");
        let file = dir.join("my rules.pac");
        let body = "function FindProxyForURL(u,h){ return 'PROXY 127.0.0.1:8888; DIRECT'; }";
        std::fs::write(&file, body).unwrap();
        let file_url = format!("file://{}", file.to_string_lossy().replace('\\', "/").replace(' ', "%20"));
        let read = fetch_pac(&file_url).unwrap();
        assert_eq!(pac_proxies(&read), vec!["http://127.0.0.1:8888"]);
        let _ = std::fs::remove_dir_all(&dir);

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf);
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        let fetched = fetch_pac(&format!("http://{addr}/proxy.pac")).unwrap();
        srv.join().unwrap();
        assert_eq!(pac_proxies(&fetched), vec!["http://127.0.0.1:8888"]);
    }
}
