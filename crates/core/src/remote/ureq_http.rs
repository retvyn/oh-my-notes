use super::proxy::{self, Route, Source};
use super::storage_sync::normalize_etag;
use super::{Error, Http, PAUSED, Request, Response, Result};
use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_BODY: u64 = 64 * 1024 * 1024;
const MAX_HTTP_BODY: u64 = 110 * 1024 * 1024;

#[derive(Clone, Copy)]
struct AgentSpec {
    https_only: bool,
    allow_non_standard_methods: bool,
    follow_redirects: bool,
    timeout_connect: Option<Duration>,
    timeout_rw: Option<Duration>,
    timeout_global: Option<Duration>,
    max_idle_age: Option<Duration>,
    with_ua: bool,
}

fn build_agent(way: &Option<String>, spec: AgentSpec) -> std::result::Result<ureq::Agent, String> {
    let proxy = match way {
        Some(p) => Some(ureq::Proxy::new(p).map_err(|e| format!("{p}: {e}"))?),
        None => None,
    };
    let mut b = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .proxy(proxy)
        .timeout_global(spec.timeout_global);
    if spec.https_only {
        b = b.https_only(true);
    }
    if spec.allow_non_standard_methods {
        b = b.allow_non_standard_methods(true);
    }
    if !spec.follow_redirects {
        b = b.max_redirects(0).max_redirects_will_error(false);
    }
    if let Some(t) = spec.timeout_connect {
        b = b.timeout_connect(Some(t));
    }
    if let Some(t) = spec.timeout_rw {
        b = b.timeout_per_read(Some(t)).timeout_per_write(Some(t));
    }
    if let Some(age) = spec.max_idle_age {
        b = b.max_idle_age(age);
    }
    if spec.with_ua {
        b = b.user_agent(concat!("Oh My Notes/", env!("CARGO_PKG_VERSION")));
    }
    Ok(b.build().into())
}

fn is_stale_msg(m: &str) -> bool {
    m.contains("end of file") || m.contains("reset") || m.contains("broken pipe")
}

fn connecting(e: &ureq::Error) -> bool {
    use std::io::ErrorKind::*;
    match e {
        ureq::Error::ConnectionFailed | ureq::Error::HostNotFound | ureq::Error::ConnectProxyFailed(_) | ureq::Error::InvalidProxyUrl => true,
        ureq::Error::Timeout(t) => matches!(t, ureq::Timeout::Connect | ureq::Timeout::Resolve),
        ureq::Error::Io(io) => matches!(
            io.kind(),
            ConnectionRefused | ConnectionReset | ConnectionAborted | TimedOut | AddrNotAvailable | NotConnected | HostUnreachable | NetworkUnreachable | PermissionDenied
        ),
        _ => false,
    }
}

pub(crate) fn extract_host_from_authority(authority: &str) -> &str {
    let no_user = authority.rsplit('@').next().unwrap_or(authority);
    if let Some(rest) = no_user.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        no_user.split(':').next().unwrap_or("")
    }
}

fn should_bypass_proxy(host: &str, bypass_list: &str) -> bool {
    let h = host.trim().trim_matches(['[', ']']).to_ascii_lowercase();
    if h == "localhost" || h == "127.0.0.1" || h == "::1" || h.starts_with("127.") {
        return true;
    }
    for entry in bypass_list.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let e = entry.trim_start_matches(['*', '.']).to_ascii_lowercase();
        if e.is_empty() { continue; }
        if e == "*" || h == e || h.ends_with(&format!(".{e}")) {
            return true;
        }
    }
    false
}

fn read_response_body(
    resp: &mut ureq::http::Response<ureq::Body>,
    limit: u64,
    got: &dyn Fn(u64),
    stop: Option<&AtomicBool>,
    deadline: Option<web_time::Instant>,
) -> std::result::Result<Vec<u8>, Error> {
    let halt = || stop.is_some_and(|s| s.load(Ordering::SeqCst));
    let mut body = Vec::new();
    let mut from = resp.body_mut().with_config().limit(limit).reader();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if halt() { return Err(Error::Offline(PAUSED.into())); }
        if deadline.is_some_and(|u| web_time::Instant::now() >= u) {
            return Err(Error::Offline("download timed out".into()));
        }
        match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                body.extend_from_slice(&buf[..n]);
                got(body.len() as u64);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(Error::Offline(e.to_string())),
        }
    }
    Ok(body)
}

#[derive(Clone)]
pub struct UreqHttp {
    fixed: Option<Route>,
    local: bool,
    agents: Arc<Mutex<HashMap<Option<String>, ureq::Agent>>>,
    good: Arc<Mutex<Option<Option<String>>>>,
}

impl UreqHttp {
    pub fn new(proxy: Option<&str>) -> Self {
        let fixed = proxy.map(|p| Route { proxies: vec![proxy::url_of(p)], direct: false, bypass: String::new(), from: Source::Setting });
        UreqHttp { fixed, local: false, agents: Arc::default(), good: Arc::default() }
    }

    pub fn local() -> Self { UreqHttp { fixed: Some(Route::direct()), local: true, agents: Arc::default(), good: Arc::default() } }

    pub fn way(&self) -> Option<Option<String>> { self.good.lock().unwrap_or_else(|e| e.into_inner()).clone() }

    fn agent(&self, way: &Option<String>) -> std::result::Result<ureq::Agent, String> {
        let mut agents = self.agents.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(a) = agents.get(way) { return Ok(a.clone()) }
        let (effective_way, spec) = if self.local {
            (
                None,
                AgentSpec {
                    https_only: false,
                    allow_non_standard_methods: false,
                    follow_redirects: true,
                    timeout_connect: None,
                    timeout_rw: None,
                    timeout_global: Some(Duration::from_secs(300)),
                    max_idle_age: None,
                    with_ua: false,
                },
            )
        } else {
            (
                way.clone(),
                AgentSpec {
                    https_only: true,
                    allow_non_standard_methods: false,
                    follow_redirects: true,
                    timeout_connect: Some(Duration::from_secs(15)),
                    timeout_rw: Some(Duration::from_secs(60)),
                    timeout_global: Some(Duration::from_secs(3 * 3600)),
                    max_idle_age: Some(Duration::from_secs(55)),
                    with_ua: true,
                },
            )
        };
        let agent = build_agent(&effective_way, spec)?;
        agents.insert(way.clone(), agent.clone());
        Ok(agent)
    }

    fn via(&self, route: &Route, req: &Request, sent: &dyn Fn(u64), got: &dyn Fn(u64), stop: Option<&AtomicBool>, deadline: Option<web_time::Instant>) -> std::result::Result<Response, (Error, bool)> {
        let mut ways = route.ways();
        if let Some(g) = self.good.lock().unwrap_or_else(|e| e.into_inner()).clone() && let Some(i) = ways.iter().position(|w| *w == g) { let w = ways.remove(i); ways.insert(0, w) }
        let (n, mut said) = (ways.len(), vec![]);
        for way in ways {
            if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
                return Err((Error::Offline(PAUSED.into()), false));
            }
            if deadline.is_some_and(|u| u.saturating_duration_since(web_time::Instant::now()).is_zero()) {
                return Err((Error::Offline("download timed out".into()), false));
            }
            let agent = match self.agent(&way) { Ok(a) => a, Err(e) => { said.push(e); continue } };
            let stale = |r: &std::result::Result<Response, (Error, bool)>| matches!(r, Err((Error::Offline(m), _)) if is_stale_msg(m));
            let mut r = once(&agent, req.clone(), sent, got, stop, deadline);
            for _ in 0..2 {
                if !stale(&r) || stop.is_some_and(|s| s.load(Ordering::SeqCst)) { break }
                r = once(&agent, req.clone(), sent, got, stop, deadline);
            }
            match r {
                Ok(x) => { *self.good.lock().unwrap_or_else(|e| e.into_inner()) = Some(way); return Ok(x) }
                Err((Error::Offline(m), true)) => said.push(match &way { Some(p) => format!("{p}: {m}"), None if n > 1 => format!("direct: {m}"), None => m }),
                Err((Error::Offline(m), c)) if !said.is_empty() => { said.push(match &way { Some(p) => format!("{p}: {m}"), None => format!("direct: {m}") }); return Err((Error::Offline(said.join("; ")), c)) }
                Err(e) => return Err(e),
            }
        }
        Err((Error::Offline(said.join("; ")), true))
    }
}

impl Http for UreqHttp {
    fn send(&self, req: Request) -> Result<Response> { self.send_counted(req, &|_| {}) }

    fn send_counted(&self, req: Request, sent: &dyn Fn(u64)) -> Result<Response> { self.send_maybe(req, sent, &|_| {}, None, None) }

    fn send_until(&self, req: Request, sent: &dyn Fn(u64), stop: &Arc<AtomicBool>) -> Result<Response> {
        if stop.load(Ordering::SeqCst) { return Err(Error::Offline(PAUSED.into())) }
        self.send_maybe(req, sent, &|_| {}, Some(&**stop), None)
    }
}

impl UreqHttp {
    pub fn get_counted(&self, url: &str, got: &dyn Fn(u64)) -> Result<Response> {
        self.send_maybe(Request { method: "GET".into(), url: url.into(), headers: vec![], body: None }, &|_| {}, got, None, None)
    }

    pub fn get_before(&self, url: &str, headers: Vec<(String, String)>, deadline: web_time::Instant) -> Result<Response> {
        self.send_maybe(Request { method: "GET".into(), url: url.into(), headers, body: None }, &|_| {}, &|_| {}, None, Some(deadline))
    }

    fn send_maybe(&self, req: Request, sent: &dyn Fn(u64), got: &dyn Fn(u64), stop: Option<&AtomicBool>, deadline: Option<web_time::Instant>) -> Result<Response> {
        let (method, path) = (req.method.clone(), req.url.split_once("://").and_then(|(_, r)| r.find('/').map(|i| r[i..].to_string())).unwrap_or_default());
        let host = req.url.split_once("://").map_or("", |(_, r)| r.split(['/', '?']).next().unwrap_or(r)).to_string();
        let t = web_time::Instant::now();
        let route = self.fixed.clone().unwrap_or_else(proxy::route);
        let mut r = self.via(&route, &req, sent, got, stop, deadline);
        let expired = deadline.is_some_and(|u| u.saturating_duration_since(web_time::Instant::now()).is_zero());
        if !expired && self.fixed.is_none() && !stop.is_some_and(|s| s.load(Ordering::SeqCst)) && matches!(r, Err((Error::Offline(_), true))) && let (again, true) = proxy::refresh() {
            r = self.via(&again, &req, sent, got, stop, deadline);
        }
        let paused = || stop.is_some_and(|s| s.load(Ordering::SeqCst));
        let r = r.map_err(|(e, _)| match e { Error::Offline(_) if paused() => Error::Offline(PAUSED.into()), Error::Offline(m) => Error::Offline(format!("{host}: {m}")), e => e });
        if crate::app_dirs::env_os_any("OH_MY_NOTES_CLOUD_TRACE", "OH_MY_NOTE_CLOUD_TRACE").is_some() {
            let what = match &r { Ok(x) => x.status.to_string(), Err(e) => e.to_string() };
            eprintln!("[cloud] {method} {} {what} {} ms", path.split('?').next().unwrap_or(""), t.elapsed().as_millis());
        }
        r
    }
}

fn once(agent: &ureq::Agent, req: Request, counted: &dyn Fn(u64), got: &dyn Fn(u64), stop: Option<&AtomicBool>, deadline: Option<web_time::Instant>) -> std::result::Result<Response, (Error, bool)> {
    let halt = || stop.is_some_and(|s| s.load(Ordering::SeqCst));
    if halt() { return Err((Error::Offline(PAUSED.into()), false)) }
    let mut b = ureq::http::Request::builder().method(req.method.as_str()).uri(&req.url);
    for (k, v) in &req.headers { b = b.header(k, v) }
    let sent = match req.body {
        Some(body) => {
            b = b.header("Content-Length", body.len().to_string());
            let mut reader = Counted { body: std::io::Cursor::new(body), sent: counted, at: 0, stop };
            let mut request = b.body(ureq::SendBody::from_reader(&mut reader)).map_err(|e| (Error::Other(e.to_string()), false))?;
            if let Some(until) = deadline {
                let left = until.saturating_duration_since(web_time::Instant::now());
                if left.is_zero() { return Err((Error::Offline("download timed out".into()), false)) }
                request = agent.configure_request(request).timeout_global(Some(left)).build();
            }
            agent.run(request)
        }
        None => {
            let mut request = b.body(()).map_err(|e| (Error::Other(e.to_string()), false))?;
            if let Some(until) = deadline {
                let left = until.saturating_duration_since(web_time::Instant::now());
                if left.is_zero() { return Err((Error::Offline("download timed out".into()), false)) }
                request = agent.configure_request(request).timeout_global(Some(left)).build();
            }
            agent.run(request)
        }
    };
    let mut r = sent.map_err(|e| if halt() { (Error::Offline(PAUSED.into()), false) } else { let c = connecting(&e); (offline(e), c) })?;
    let status = r.status().as_u16();
    let headers = r.headers().iter().map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string())).collect();
    let body = read_response_body(&mut r, MAX_BODY, got, stop, deadline).map_err(|e| (e, false))?;
    Ok(Response { status, headers, body })
}

struct Counted<'a> { body: std::io::Cursor<Vec<u8>>, sent: &'a dyn Fn(u64), at: u64, stop: Option<&'a AtomicBool> }
impl Read for Counted<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.stop.is_some_and(|s| s.load(Ordering::SeqCst)) { return Err(std::io::Error::other(PAUSED)) }
        let n = self.body.read(buf)?;
        if n > 0 { self.at += n as u64; (self.sent)(self.at) }
        Ok(n)
    }
}

fn offline(e: ureq::Error) -> Error {
    match e {
        ureq::Error::Io(_) | ureq::Error::Timeout(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Tls(_) | ureq::Error::Protocol(_)
        | ureq::Error::ConnectProxyFailed(_) | ureq::Error::InvalidProxyUrl => Error::Offline(e.to_string()),
        e => Error::Other(e.to_string()),
    }
}

#[derive(Clone, Debug)]
pub(crate) struct HttpResp {
    pub status: u16,
    pub etag: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResp {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub(crate) const HTTP_CANCELLED: &str = "sync cancelled";

thread_local! {
    static HTTP_CANCEL: std::cell::RefCell<Option<Arc<AtomicBool>>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn with_http_cancel<R>(cancel: Option<Arc<AtomicBool>>, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<Arc<AtomicBool>>);
    impl Drop for Reset {
        fn drop(&mut self) {
            HTTP_CANCEL.with(|c| *c.borrow_mut() = self.0.take());
        }
    }
    let prev = HTTP_CANCEL.with(|c| c.borrow_mut().replace_with_opt(cancel));
    let _reset = Reset(prev);
    f()
}

trait OptReplace<T> {
    fn replace_with_opt(&mut self, next: Option<T>) -> Option<T>;
}

impl<T> OptReplace<T> for Option<T> {
    fn replace_with_opt(&mut self, next: Option<T>) -> Option<T> {
        std::mem::replace(self, next)
    }
}

pub(crate) fn current_http_cancel() -> Option<Arc<AtomicBool>> {
    HTTP_CANCEL.with(|c| c.borrow().clone())
}

pub(crate) fn is_http_cancelled() -> bool {
    HTTP_CANCEL.with(|c| c.borrow().as_ref().is_some_and(|flag| flag.load(Ordering::SeqCst)))
}

#[derive(Clone, Default)]
pub(crate) struct HttpPool {
    agents: Arc<Mutex<HashMap<(Option<String>, bool), ureq::Agent>>>,
    good: Arc<Mutex<Option<Option<String>>>>,
}

impl HttpPool {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn agent(&self, way: &Option<String>, follow_redirects: bool) -> std::result::Result<ureq::Agent, String> {
        let key = (way.clone(), follow_redirects);
        let mut guard = self.agents.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(a) = guard.get(&key) {
            return Ok(a.clone());
        }
        let agent = build_agent(
            way,
            AgentSpec {
                https_only: false,
                allow_non_standard_methods: true,
                follow_redirects,
                timeout_connect: Some(Duration::from_secs(10)),
                timeout_rw: Some(Duration::from_secs(30)),
                timeout_global: Some(Duration::from_secs(120)),
                max_idle_age: Some(Duration::from_secs(55)),
                with_ua: true,
            },
        )?;
        guard.insert(key, agent.clone());
        Ok(agent)
    }

    pub(crate) fn send(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> std::result::Result<HttpResp, String> {
        self.send_inner(method, url, headers, body, true)
    }

    pub(crate) fn send_no_redirect(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> std::result::Result<HttpResp, String> {
        self.send_inner(method, url, headers, body, false)
    }

    fn send_inner(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>, follow_redirects: bool) -> std::result::Result<HttpResp, String> {
        let cancel = current_http_cancel();
        let stop = cancel.as_deref();
        if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            return Err(HTTP_CANCELLED.to_string());
        }
        let host = url
            .split_once("://")
            .map_or("", |(_, rest)| rest.split(['/', '?']).next().unwrap_or(rest));
        let host_only = extract_host_from_authority(host);
        let mut ways = if should_bypass_proxy(host_only, "") {
            vec![None]
        } else {
            let route = proxy::route();
            if should_bypass_proxy(host_only, &route.bypass) {
                vec![None]
            } else {
                route.ways()
            }
        };
        if let Some(g) = self.good.lock().unwrap_or_else(|e| e.into_inner()).clone()
            && let Some(i) = ways.iter().position(|w| *w == g)
        {
            let w = ways.remove(i);
            ways.insert(0, w);
        }

        let mut errs: Vec<String> = Vec::new();
        for way in ways {
            if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
                return Err(HTTP_CANCELLED.to_string());
            }
            let agent = match self.agent(&way, follow_redirects) {
                Ok(a) => a,
                Err(e) => {
                    errs.push(e);
                    continue;
                }
            };
            let mut res = send_pool_once(&agent, method, url, headers, body, stop);
            for _ in 0..2 {
                if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
                    return Err(HTTP_CANCELLED.to_string());
                }
                if !matches!(&res, Err((m, _)) if is_stale_msg(m)) { break; }
                res = send_pool_once(&agent, method, url, headers, body, stop);
            }
            match res {
                Ok(resp) => {
                    *self.good.lock().unwrap_or_else(|e| e.into_inner()) = Some(way);
                    return Ok(resp);
                }
                Err((msg, _)) if msg == HTTP_CANCELLED || stop.is_some_and(|s| s.load(Ordering::SeqCst)) => {
                    return Err(HTTP_CANCELLED.to_string());
                }
                Err((msg, true)) => {
                    errs.push(match &way {
                        Some(p) => format!("{p}: {msg}"),
                        None => msg,
                    });
                }
                Err((msg, false)) => return Err(format!("{host}: {msg}")),
            }
        }
        Err(format!("{host}: {}", errs.join("; ")))
    }
}

struct SliceCounted<'a> {
    body: std::io::Cursor<&'a [u8]>,
    stop: Option<&'a AtomicBool>,
}

impl Read for SliceCounted<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            return Err(std::io::Error::other(HTTP_CANCELLED));
        }
        self.body.read(buf)
    }
}

fn send_pool_once(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    stop: Option<&AtomicBool>,
) -> std::result::Result<HttpResp, (String, bool)> {
    if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
        return Err((HTTP_CANCELLED.to_string(), false));
    }
    let m = ureq::http::Method::from_bytes(method.as_bytes()).map_err(|e| (format!("invalid method {method}: {e}"), false))?;
    let mut b = ureq::http::Request::builder().method(m).uri(url);
    let mut has_len = false;
    for (k, v) in headers {
        if k.eq_ignore_ascii_case("content-length") { has_len = true; }
        b = b.header(*k, *v);
    }
    let call_res = match body {
        Some(bytes) => {
            if !has_len {
                b = b.header("Content-Length", bytes.len().to_string());
            }
            let mut reader = SliceCounted { body: std::io::Cursor::new(bytes), stop };
            let req = b.body(ureq::SendBody::from_reader(&mut reader)).map_err(|e| (e.to_string(), false))?;
            agent.run(req)
        }
        None => {
            let req = b.body(()).map_err(|e| (e.to_string(), false))?;
            agent.run(req)
        }
    };
    let mut resp = call_res.map_err(|e| {
        if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            (HTTP_CANCELLED.to_string(), false)
        } else {
            (e.to_string(), connecting(&e))
        }
    })?;
    let status = resp.status().as_u16();
    let resp_headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let etag = resp_headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("etag"))
        .map(|(_, v)| normalize_etag(v))
        .filter(|s| !s.is_empty());
    let body = read_response_body(&mut resp, MAX_HTTP_BODY, &|_| {}, stop, None).map_err(|e| {
        if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            (HTTP_CANCELLED.to_string(), false)
        } else {
            (e.to_string(), false)
        }
    })?;
    Ok(HttpResp { status, etag, headers: resp_headers, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_say_which_host_and_which_ways_failed() {
        let free = || std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        let (a, b) = (free(), free());
        let route = Route { proxies: vec![format!("http://127.0.0.1:{a}"), format!("socks5h://127.0.0.1:{b}")], direct: false, bypass: String::new(), from: Source::Pac };
        let http = UreqHttp { fixed: Some(route), local: false, agents: Arc::default(), good: Arc::default() };
        let r = http.send(Request { method: "GET".into(), url: "https://oauth2.googleapis.com/token".into(), headers: vec![], body: None });
        let Err(Error::Offline(m)) = r else { panic!("{r:?}") };
        assert!(m.starts_with(&format!("oauth2.googleapis.com: http://127.0.0.1:{a}: ")) && m.contains(&format!("; socks5h://127.0.0.1:{b}: ")), "{m}");
        assert_eq!(http.agents.lock().unwrap().len(), 2);
    }

    #[test]
    fn get_before_enforces_shared_deadline_across_proxy_routes() {
        let free = || std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        let (a, b) = (free(), free());
        let route = Route { proxies: vec![format!("http://127.0.0.1:{a}"), format!("http://127.0.0.1:{b}")], direct: false, bypass: String::new(), from: Source::Pac };
        let http = UreqHttp { fixed: Some(route), local: false, agents: Arc::default(), good: Arc::default() };
        let past = web_time::Instant::now().checked_sub(Duration::from_millis(10)).unwrap_or_else(web_time::Instant::now);
        let r = http.get_before("https://example.com/pic.png", vec![], past);
        let Err(Error::Offline(m)) = r else { panic!("{r:?}") };
        assert!(m.contains("download timed out"), "{m}");
        assert_eq!(http.agents.lock().unwrap().len(), 0, "expired deadline must not build or try proxy routes");

        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let hold = std::thread::spawn(move || {
            let _conn = listener.accept().ok();
            std::thread::sleep(Duration::from_millis(600));
        });
        let local = UreqHttp::local();
        let start = web_time::Instant::now();
        let r = local.get_before(&format!("http://127.0.0.1:{port}/slow"), vec![], start + Duration::from_millis(120));
        assert!(matches!(r, Err(Error::Offline(_))), "{r:?}");
        assert!(start.elapsed() < Duration::from_secs(2), "shared deadline took {:?}", start.elapsed());
        let _ = hold.join();
    }

    #[test]
    fn send_until_cancels_before_and_during_upload_without_thread_spawn() {
        let local = UreqHttp::local();
        let pre_stop = Arc::new(AtomicBool::new(true));
        let r = local.send_until(
            Request { method: "GET".into(), url: "http://127.0.0.1:1/never".into(), headers: vec![], body: None },
            &|_| {},
            &pre_stop,
        );
        assert_eq!(r, Err(Error::Offline(PAUSED.into())));

        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let stop = Arc::new(AtomicBool::new(false));
        let stop_on_send = stop.clone();
        let body = vec![b'a'; 1024 * 1024];
        let r2 = local.send_until(
            Request { method: "POST".into(), url: format!("http://127.0.0.1:{port}/up"), headers: vec![], body: Some(body) },
            &move |n| if n > 0 { stop_on_send.store(true, Ordering::SeqCst); },
            &stop,
        );
        assert_eq!(r2, Err(Error::Offline(PAUSED.into())));
        let _ = srv.join();
    }
}
