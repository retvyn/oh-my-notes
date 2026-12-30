use super::proxy::{self, Route, Source};
use super::storage_sync::normalize_etag;
use super::{Error, Http, PAUSED, Request, Response, Result};
use std::collections::HashMap;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_BODY: u64 = 64 * 1024 * 1024;
const MAX_HTTP_BODY: u64 = 110 * 1024 * 1024;
const MAX_STREAM_ERR_BODY: u64 = 256 * 1024;
const STREAM_BUF_SIZE: usize = 64 * 1024;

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
    let low = m.to_ascii_lowercase();
    low.contains("end of file")
        || low.contains("unexpected eof")
        || low.contains("unexpected-eof")
        || low.contains("close_notify")
        || low.contains("peer closed connection")
        || low.contains("peer disconnected")
        || low.contains("server disconnected")
        || low.contains("connection disconnected")
        || low.contains("connection closed")
        || low.contains("reset")
        || low.contains("broken pipe")
        || low.contains("connection aborted")
        || low.contains("software caused connection abort")
        || low.contains("forcibly closed")
        || low.contains("premature")
        || low.contains("incomplete message")
}

fn is_retryable_ureq_err(e: &ureq::Error) -> bool {
    use std::io::ErrorKind::*;
    match e {
        ureq::Error::Io(io)
            if matches!(io.kind(), UnexpectedEof | ConnectionReset | ConnectionAborted | BrokenPipe | Interrupted) =>
        {
            true
        }
        _ => is_stale_msg(&e.to_string()),
    }
}

fn retry_backoff(attempt: usize) -> Duration {
    if cfg!(test) {
        return match attempt {
            0 => Duration::ZERO,
            1 => Duration::from_millis(10),
            _ => Duration::from_millis(25),
        };
    }
    match attempt {
        0 => Duration::ZERO,
        1 => Duration::from_millis(200),
        _ => Duration::from_millis(600),
    }
}

fn sleep_retry_cancellable(dur: Duration, stop: Option<&AtomicBool>, deadline: Option<web_time::Instant>) -> bool {
    if dur.is_zero() {
        return !stop.is_some_and(|s| s.load(Ordering::SeqCst));
    }
    let end = web_time::Instant::now() + dur;
    while web_time::Instant::now() < end {
        if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            return false;
        }
        if deadline.is_some_and(|u| web_time::Instant::now() >= u) {
            return false;
        }
        let step = end.saturating_duration_since(web_time::Instant::now()).min(Duration::from_millis(40));
        if !step.is_zero() {
            std::thread::sleep(step);
        }
    }
    !stop.is_some_and(|s| s.load(Ordering::SeqCst))
}

fn connecting(e: &ureq::Error) -> bool {
    use std::io::ErrorKind::*;
    match e {
        ureq::Error::ConnectionFailed | ureq::Error::HostNotFound | ureq::Error::ConnectProxyFailed(_) | ureq::Error::InvalidProxyUrl => true,
        ureq::Error::Timeout(t) => matches!(t, ureq::Timeout::Connect | ureq::Timeout::Resolve),
        ureq::Error::Io(io) => matches!(
            io.kind(),
            ConnectionRefused | ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof | TimedOut | AddrNotAvailable | NotConnected | HostUnreachable | NetworkUnreachable | PermissionDenied
        ),
        _ => is_stale_msg(&e.to_string()),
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
                    max_idle_age: Some(Duration::from_secs(15)),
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
            let mut agent = match self.agent(&way) { Ok(a) => a, Err(e) => { said.push(e); continue } };
            let stale = |r: &std::result::Result<Response, (Error, bool)>| matches!(r, Err((Error::Offline(m), _)) if is_stale_msg(m));
            let mut r = once(&agent, req.clone(), sent, got, stop, deadline);
            for attempt in 0..3 {
                if !stale(&r) || stop.is_some_and(|s| s.load(Ordering::SeqCst)) { break }
                if !sleep_retry_cancellable(retry_backoff(attempt), stop, deadline) { break }
                self.agents.lock().unwrap_or_else(|e| e.into_inner()).remove(&way);
                agent = match self.agent(&way) { Ok(a) => a, Err(e) => { r = Err((Error::Offline(e), true)); break } };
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

#[derive(Clone, Debug)]
pub(crate) struct HttpStreamResp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub bytes_written: u64,
    pub error_body: Vec<u8>,
}

impl HttpStreamResp {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub(crate) trait HttpResponseMeta {
    fn status_code(&self) -> u16;
    fn response_header(&self, name: &str) -> Option<&str>;
}

impl HttpResponseMeta for HttpResp {
    fn status_code(&self) -> u16 { self.status }
    fn response_header(&self, name: &str) -> Option<&str> { self.header(name) }
}

impl HttpResponseMeta for HttpStreamResp {
    fn status_code(&self) -> u16 { self.status }
    fn response_header(&self, name: &str) -> Option<&str> { self.header(name) }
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
    agents: Arc<Mutex<HashMap<(Option<String>, bool, bool), ureq::Agent>>>,
    good: Arc<Mutex<Option<Option<String>>>>,
}

impl HttpPool {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn agent(&self, way: &Option<String>, follow_redirects: bool, streaming: bool) -> std::result::Result<ureq::Agent, String> {
        let key = (way.clone(), follow_redirects, streaming);
        let mut guard = self.agents.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(a) = guard.get(&key) {
            return Ok(a.clone());
        }
        let spec = if streaming {
            AgentSpec {
                https_only: false,
                allow_non_standard_methods: true,
                follow_redirects,
                timeout_connect: Some(Duration::from_secs(15)),
                timeout_rw: Some(Duration::from_secs(60)),
                timeout_global: None,
                max_idle_age: Some(Duration::from_secs(15)),
                with_ua: true,
            }
        } else {
            AgentSpec {
                https_only: false,
                allow_non_standard_methods: true,
                follow_redirects,
                timeout_connect: Some(Duration::from_secs(10)),
                timeout_rw: Some(Duration::from_secs(30)),
                timeout_global: Some(Duration::from_secs(120)),
                max_idle_age: Some(Duration::from_secs(15)),
                with_ua: true,
            }
        };
        let agent = build_agent(way, spec)?;
        guard.insert(key, agent.clone());
        Ok(agent)
    }

    fn resolve_ways(&self, url: &str) -> (String, Vec<Option<String>>) {
        let host = url
            .split_once("://")
            .map_or("", |(_, rest)| rest.split(['/', '?']).next().unwrap_or(rest))
            .to_string();
        let host_only = extract_host_from_authority(&host);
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
        (host, ways)
    }

    fn run_across_ways<T, F>(
        &self,
        url: &str,
        follow_redirects: bool,
        streaming: bool,
        mut call: F,
    ) -> std::result::Result<T, String>
    where
        F: FnMut(&ureq::Agent, Option<&AtomicBool>) -> std::result::Result<T, (String, bool, bool)>,
    {
        let cancel = current_http_cancel();
        let stop = cancel.as_deref();
        if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            return Err(HTTP_CANCELLED.to_string());
        }
        let (host, ways) = self.resolve_ways(url);
        let mut errs: Vec<String> = Vec::new();
        let num_ways = ways.len();
        for way in ways {
            if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
                return Err(HTTP_CANCELLED.to_string());
            }
            let mut agent = match self.agent(&way, follow_redirects, streaming) {
                Ok(a) => a,
                Err(e) => {
                    errs.push(e);
                    continue;
                }
            };
            let mut res = call(&agent, stop);
            for attempt in 0..3 {
                if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
                    return Err(HTTP_CANCELLED.to_string());
                }
                if !matches!(&res, Err((_, _, true))) { break; }
                if !sleep_retry_cancellable(retry_backoff(attempt), stop, None) {
                    return Err(HTTP_CANCELLED.to_string());
                }
                self.agents.lock().unwrap_or_else(|e| e.into_inner()).remove(&(way.clone(), follow_redirects, streaming));
                agent = match self.agent(&way, follow_redirects, streaming) {
                    Ok(a) => a,
                    Err(e) => {
                        res = Err((e, true, false));
                        break;
                    }
                };
                res = call(&agent, stop);
            }
            match res {
                Ok(resp) => {
                    *self.good.lock().unwrap_or_else(|e| e.into_inner()) = Some(way);
                    return Ok(resp);
                }
                Err((msg, _, _)) if msg == HTTP_CANCELLED || stop.is_some_and(|s| s.load(Ordering::SeqCst)) => {
                    return Err(HTTP_CANCELLED.to_string());
                }
                Err((msg, try_next, retryable)) if try_next || (retryable && num_ways > 1) => {
                    errs.push(match &way {
                        Some(p) => format!("{p}: {msg}"),
                        None => msg,
                    });
                }
                Err((msg, _, _)) => return Err(format!("{host}: {msg}")),
            }
        }
        Err(format!("{host}: {}", errs.join("; ")))
    }

    pub(crate) fn send(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> std::result::Result<HttpResp, String> {
        self.send_inner(method, url, headers, body, true)
    }

    pub(crate) fn send_no_redirect(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> std::result::Result<HttpResp, String> {
        self.send_inner(method, url, headers, body, false)
    }

    fn send_inner(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>, follow_redirects: bool) -> std::result::Result<HttpResp, String> {
        self.run_across_ways(url, follow_redirects, false, |agent, stop| {
            send_pool_once(agent, method, url, headers, body, stop)
        })
    }

    pub(crate) fn send_file(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        file_path: &Path,
        offset: u64,
        len: u64,
        follow_redirects: bool,
    ) -> std::result::Result<HttpResp, String> {
        self.run_across_ways(url, follow_redirects, true, |agent, stop| {
            send_file_pool_once(agent, method, url, headers, file_path, offset, len, stop)
        })
    }

    pub(crate) fn download_to_file(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        follow_redirects: bool,
        dest_path: &Path,
    ) -> std::result::Result<HttpStreamResp, String> {
        self.run_across_ways(url, follow_redirects, true, |agent, stop| {
            download_pool_once(agent, method, url, headers, dest_path, stop)
        })
    }
}

struct FileSliceReader<'a> {
    file: std::fs::File,
    remaining: u64,
    stop: Option<&'a AtomicBool>,
}

impl Read for FileSliceReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            return Err(std::io::Error::other(HTTP_CANCELLED));
        }
        if self.remaining == 0 {
            return Ok(0);
        }
        let max = (buf.len() as u64).min(self.remaining) as usize;
        let n = self.file.read(&mut buf[..max])?;
        if n == 0 && self.remaining > 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "local file truncated while streaming upload",
            ));
        }
        self.remaining -= n as u64;
        Ok(n)
    }
}

fn send_file_pool_once(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    file_path: &Path,
    offset: u64,
    len: u64,
    stop: Option<&AtomicBool>,
) -> std::result::Result<HttpResp, (String, bool, bool)> {
    if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
        return Err((HTTP_CANCELLED.to_string(), false, false));
    }
    let m = ureq::http::Method::from_bytes(method.as_bytes())
        .map_err(|e| (format!("invalid method {method}: {e}"), false, false))?;
    let mut b = ureq::http::Request::builder().method(m).uri(url);
    let mut has_len = false;
    for (k, v) in headers {
        if k.eq_ignore_ascii_case("content-length") { has_len = true; }
        b = b.header(*k, *v);
    }
    if !has_len {
        b = b.header("Content-Length", len.to_string());
    }
    let mut file = std::fs::File::open(file_path)
        .map_err(|e| (format!("open upload file {}: {e}", file_path.display()), false, false))?;
    if offset > 0 {
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| (format!("seek upload file {}: {e}", file_path.display()), false, false))?;
    }
    let mut reader = FileSliceReader { file, remaining: len, stop };
    let req = b
        .body(ureq::SendBody::from_reader(&mut reader))
        .map_err(|e| (e.to_string(), false, false))?;
    let mut resp = agent.run(req).map_err(|e| {
        if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            (HTTP_CANCELLED.to_string(), false, false)
        } else {
            let msg = e.to_string();
            let local_trunc = msg.contains("local file truncated while streaming upload");
            let retryable = !local_trunc && is_retryable_ureq_err(&e);
            (msg, !local_trunc && connecting(&e), retryable)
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
            (HTTP_CANCELLED.to_string(), false, false)
        } else {
            let msg = e.to_string();
            let retryable = is_stale_msg(&msg);
            (msg, false, retryable)
        }
    })?;
    Ok(HttpResp { status, etag, headers: resp_headers, body })
}

fn download_pool_once(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    dest_path: &Path,
    stop: Option<&AtomicBool>,
) -> std::result::Result<HttpStreamResp, (String, bool, bool)> {
    if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
        return Err((HTTP_CANCELLED.to_string(), false, false));
    }
    let m = ureq::http::Method::from_bytes(method.as_bytes())
        .map_err(|e| (format!("invalid method {method}: {e}"), false, false))?;
    let mut b = ureq::http::Request::builder().method(m).uri(url);
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    let req = b.body(()).map_err(|e| (e.to_string(), false, false))?;
    let mut resp = agent.run(req).map_err(|e| {
        if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            (HTTP_CANCELLED.to_string(), false, false)
        } else {
            let retryable = is_retryable_ureq_err(&e);
            (e.to_string(), connecting(&e), retryable)
        }
    })?;
    let status = resp.status().as_u16();
    let resp_headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();

    if !(200..300).contains(&status) {
        let error_body = read_response_body(&mut resp, MAX_STREAM_ERR_BODY, &|_| {}, stop, None)
            .unwrap_or_default();
        return Ok(HttpStreamResp { status, headers: resp_headers, bytes_written: 0, error_body });
    }

    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| (format!("create download dir {}: {e}", parent.display()), false, false))?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(dest_path)
        .map_err(|e| (format!("open download file {}: {e}", dest_path.display()), false, false))?;
    let mut writer = BufWriter::with_capacity(STREAM_BUF_SIZE, file);
    let mut from = resp.body_mut().with_config().limit(u64::MAX).reader();
    let mut buf = vec![0u8; STREAM_BUF_SIZE];
    let mut written = 0u64;
    loop {
        if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            drop(writer);
            let _ = std::fs::remove_file(dest_path);
            return Err((HTTP_CANCELLED.to_string(), false, false));
        }
        match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                writer.write_all(&buf[..n]).map_err(|e| {
                    (format!("write download file {}: {e}", dest_path.display()), false, false)
                })?;
                written += n as u64;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => {
                drop(writer);
                let _ = std::fs::remove_file(dest_path);
                if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
                    return Err((HTTP_CANCELLED.to_string(), false, false));
                }
                let msg = e.to_string();
                let retryable = is_stale_msg(&msg)
                    || matches!(
                        e.kind(),
                        std::io::ErrorKind::UnexpectedEof
                            | std::io::ErrorKind::ConnectionReset
                            | std::io::ErrorKind::ConnectionAborted
                            | std::io::ErrorKind::BrokenPipe
                    );
                return Err((msg, false, retryable));
            }
        }
    }
    writer.flush().map_err(|e| (format!("flush download file {}: {e}", dest_path.display()), false, false))?;
    let has_encoding = resp_headers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("content-encoding") && !v.trim().is_empty() && !v.trim().eq_ignore_ascii_case("identity"));
    if !has_encoding
        && method != "HEAD"
        && !matches!(status, 204 | 304)
        && let Some(expected_len) = resp_headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, v)| v.trim().parse::<u64>().ok())
        && written < expected_len
    {
        drop(writer);
        let _ = std::fs::remove_file(dest_path);
        return Err((format!("incomplete download body: expected {expected_len} bytes, got {written}"), false, true));
    }
    Ok(HttpStreamResp { status, headers: resp_headers, bytes_written: written, error_body: Vec::new() })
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
) -> std::result::Result<HttpResp, (String, bool, bool)> {
    if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
        return Err((HTTP_CANCELLED.to_string(), false, false));
    }
    let m = ureq::http::Method::from_bytes(method.as_bytes()).map_err(|e| (format!("invalid method {method}: {e}"), false, false))?;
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
            let req = b.body(ureq::SendBody::from_reader(&mut reader)).map_err(|e| (e.to_string(), false, false))?;
            agent.run(req)
        }
        None => {
            let req = b.body(()).map_err(|e| (e.to_string(), false, false))?;
            agent.run(req)
        }
    };
    let mut resp = call_res.map_err(|e| {
        if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            (HTTP_CANCELLED.to_string(), false, false)
        } else {
            let retryable = is_retryable_ureq_err(&e);
            (e.to_string(), connecting(&e), retryable)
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
            (HTTP_CANCELLED.to_string(), false, false)
        } else {
            let msg = e.to_string();
            let retryable = is_stale_msg(&msg);
            (msg, false, retryable)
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

    #[test]
    fn http_pool_retries_unexpected_eof_and_close_notify_on_fresh_connection() {
        assert!(is_stale_msg(
            "io: peer closed connection without sending TLS close_notify: https://docs.rs/rustls/latest/rustls/manual/_03_howto/index.html#unexpected-eof"
        ));
        assert!(is_stale_msg("unexpected EOF"));
        assert!(is_stale_msg("Connection reset by peer"));
        assert!(is_stale_msg("broken pipe"));
        assert!(!is_stale_msg("HTTP 403 Forbidden"));

        use std::io::Write;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hits_bg = hits.clone();
        let srv = std::thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut stream, _)) = listener.accept() else { break };
                let n = hits_bg.fetch_add(1, Ordering::SeqCst) + 1;
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                if n <= 2 {
                    drop(stream);
                } else if n == 3 {
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 40\r\nConnection: close\r\n\r\npartial");
                    let _ = stream.flush();
                    drop(stream);
                } else {
                    let body = b"recovered-ok";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.write_all(body);
                    let _ = stream.flush();
                }
            }
        });

        let pool = HttpPool::new();
        let resp = pool.send("GET", &format!("http://127.0.0.1:{port}/drive"), &[], None).unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, b"recovered-ok");
        assert_eq!(hits.load(Ordering::SeqCst), 4);
        let _ = srv.join();
    }

    #[test]
    fn http_pool_streams_file_slice_upload_and_recovers_truncated_file_download() {
        let tmp_dir = std::env::temp_dir().join(format!("omn-http-stream-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let src_path = tmp_dir.join("src.bin");
        let dst_path = tmp_dir.join("dst.bin");
        let payload: Vec<u8> = (0..(200 * 1024)).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src_path, &payload).unwrap();

        let slice_off = 12_345u64;
        let slice_len = 90_000u64;
        let expected_slice = payload[slice_off as usize..(slice_off + slice_len) as usize].to_vec();

        let up_listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let up_port = up_listener.local_addr().unwrap().port();
        let received = Arc::new(Mutex::new(Vec::<u8>::new()));
        let recv_bg = received.clone();
        let up_srv = std::thread::spawn(move || {
            for attempt in 0..2 {
                let Ok((mut stream, _)) = up_listener.accept() else { break };
                if attempt == 0 {
                    let mut buf = [0u8; 512];
                    let _ = stream.read(&mut buf);
                    drop(stream);
                    continue;
                }
                let mut raw = Vec::new();
                let mut header_end = None;
                let mut content_len = 0usize;
                let mut buf = [0u8; 8192];
                while let Ok(n) = stream.read(&mut buf) {
                    if n == 0 { break; }
                    raw.extend_from_slice(&buf[..n]);
                    if header_end.is_none()
                        && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = Some(pos + 4);
                        let hdr = String::from_utf8_lossy(&raw[..pos]);
                        for line in hdr.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(he) = header_end && raw.len() >= he + content_len {
                        break;
                    }
                }
                let he = header_end.unwrap();
                *recv_bg.lock().unwrap() = raw[he..he + content_len].to_vec();
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
                let _ = stream.flush();
            }
        });

        let pool = HttpPool::new();
        let up_resp = pool
            .send_file("PUT", &format!("http://127.0.0.1:{up_port}/chunk"), &[], &src_path, slice_off, slice_len, true)
            .unwrap();
        assert_eq!(up_resp.status, 200);
        assert_eq!(*received.lock().unwrap(), expected_slice);
        let _ = up_srv.join();

        let dl_listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let dl_port = dl_listener.local_addr().unwrap().port();
        let dl_payload = payload.clone();
        let dl_srv = std::thread::spawn(move || {
            for attempt in 0..2 {
                let Ok((mut stream, _)) = dl_listener.accept() else { break };
                let mut req_buf = [0u8; 2048];
                let _ = stream.read(&mut req_buf);
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    dl_payload.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
                if attempt == 0 {
                    let _ = stream.write_all(&dl_payload[..4096]);
                    let _ = stream.flush();
                    drop(stream);
                } else {
                    let _ = stream.write_all(&dl_payload);
                    let _ = stream.flush();
                }
            }
        });

        let dl_resp = pool
            .download_to_file("GET", &format!("http://127.0.0.1:{dl_port}/blob"), &[], true, &dst_path)
            .unwrap();
        assert_eq!(dl_resp.status, 200);
        assert_eq!(dl_resp.bytes_written, payload.len() as u64);
        assert_eq!(std::fs::read(&dst_path).unwrap(), payload);
        let _ = dl_srv.join();
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
