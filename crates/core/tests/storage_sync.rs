use base64::Engine;
use fdl_core::remote::s3::{S3Client, S3Config};
use fdl_core::remote::storage_sync::{
    BackendConfig, ConflictStrategy, GlobalSyncSettings, RemoteBackend, SyncProfile, SyncSummary,
    backend_state_path, sync_profile_with_backend,
};
use fdl_core::remote::webdav::{WebDavClient, WebDavConfig};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

struct TestDir(PathBuf);

impl TestDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("omn-storage-sync-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, rel: &str, content: &[u8]) {
        let full = self.0.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(full, content).unwrap();
    }

    fn read(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.0.join(rel)).unwrap()
    }

    fn remove(&self, rel: &str) {
        std::fs::remove_file(self.0.join(rel)).unwrap();
    }

    fn exists(&self, rel: &str) -> bool {
        self.0.join(rel).exists()
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sync_v3(vault: &Path, state_root: &Path, backend: &dyn RemoteBackend) -> Result<SyncSummary, String> {
    let profile = SyncProfile {
        id: "test".into(),
        name: "Test".into(),
        enabled: true,
        backend: BackendConfig::default(),
    };
    let settings = GlobalSyncSettings {
        conflict: ConflictStrategy::KeepBoth,
        protect_modify_percentage: 100,
        accurate_mtime: false,
        ..Default::default()
    };
    sync_profile_with_backend(vault, state_root, &profile, &settings, backend, false)
        .map(|o| o.summary)
        .map_err(|e| e.to_string())
}

struct HttpReq {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpReq {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

struct HttpOut {
    status: u16,
    reason: &'static str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpOut {
    fn new(status: u16, reason: &'static str, body: Vec<u8>) -> Self {
        Self { status, reason, headers: Vec::new(), body }
    }

    fn header(mut self, k: &str, v: impl Into<String>) -> Self {
        self.headers.push((k.to_string(), v.into()));
        self
    }
}

struct LoopbackServer {
    addr: String,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LoopbackServer {
    fn start<F>(handler: F) -> Self
    where
        F: Fn(HttpReq) -> HttpOut + Send + Sync + 'static,
    {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let handler = Arc::new(handler);
        let handle = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                        if let Some(req) = read_http_request(&mut stream) {
                            let resp = handler(req);
                            let _ = write_http_response(&mut stream, &resp);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr: format!("127.0.0.1:{port}"),
            stop,
            handle: Some(handle),
        }
    }

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(&self.addr);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn read_http_request(stream: &mut TcpStream) -> Option<HttpReq> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 { return None; }
    let mut parts = line.trim_end_matches(['\r', '\n']).split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut headers = Vec::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).ok()? == 0 { break; }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() { break; }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let is_chunked = headers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked"));
    let body = if is_chunked {
        let mut out = Vec::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).ok()? == 0 { break; }
            let sz_hex = line.trim().split(';').next().unwrap_or("");
            let sz = usize::from_str_radix(sz_hex, 16).ok()?;
            if sz == 0 {
                line.clear();
                let _ = reader.read_line(&mut line);
                break;
            }
            let mut chunk = vec![0u8; sz];
            reader.read_exact(&mut chunk).ok()?;
            out.extend_from_slice(&chunk);
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf);
        }
        out
    } else {
        let len: usize = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, v)| v.parse().ok())
            .unwrap_or(0);
        let mut buf = vec![0u8; len];
        if len > 0 {
            reader.read_exact(&mut buf).ok()?;
        }
        buf
    };
    Some(HttpReq { method, target, headers, body })
}

fn write_http_response(stream: &mut TcpStream, resp: &HttpOut) -> std::io::Result<()> {
    write!(stream, "HTTP/1.1 {} {}\r\n", resp.status, resp.reason)?;
    for (k, v) in &resp.headers {
        write!(stream, "{k}: {v}\r\n")?;
    }
    write!(stream, "Content-Length: {}\r\nConnection: close\r\n\r\n", resp.body.len())?;
    stream.write_all(&resp.body)?;
    stream.flush()
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).unwrap();
    m.update(data);
    m.finalize().into_bytes().into()
}

fn encode_uri_segment(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::new();
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16))
        {
            out.push(((h << 4) | l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn parse_query(q: &str) -> Vec<(String, String)> {
    if q.is_empty() { return vec![]; }
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (percent_decode(k), percent_decode(v)),
            None => (percent_decode(p), String::new()),
        })
        .collect()
}

struct MockS3State {
    bucket: String,
    region: String,
    access_key: String,
    secret_key: String,
    page_size: usize,
    corrupt_put_md5_etag: bool,
    sse_kms: bool,
    objects: BTreeMap<String, Vec<u8>>,
}

fn verify_sigv4(req: &HttpReq, st: &MockS3State) -> Result<(), (&'static str, &'static str)> {
    let auth = req.header("authorization").ok_or(("AccessDenied", "Missing Authorization header"))?;
    let amz_date = req.header("x-amz-date").ok_or(("AccessDenied", "Missing x-amz-date"))?;
    let payload_hdr = req.header("x-amz-content-sha256").ok_or(("AccessDenied", "Missing x-amz-content-sha256"))?;
    let _ = req.header("host").ok_or(("AccessDenied", "Missing host"))?;

    let expected_payload = sha256_hex(&req.body);
    if payload_hdr != expected_payload {
        return Err(("XAmzContentSHA256Mismatch", "Payload hash mismatch"));
    }
    if amz_date.len() < 8 {
        return Err(("AuthorizationHeaderMalformed", "Invalid x-amz-date"));
    }
    let date_stamp = &amz_date[..8];
    let (path, raw_query) = req.target.split_once('?').unwrap_or((req.target.as_str(), ""));
    let mut pairs: Vec<(String, String)> = parse_query(raw_query)
        .into_iter()
        .map(|(k, v)| (encode_uri_segment(&k), encode_uri_segment(&v)))
        .collect();
    pairs.sort();
    let canonical_query = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let signed_headers = auth
        .split(',')
        .find_map(|p| p.trim().strip_prefix("SignedHeaders="))
        .unwrap_or("host;x-amz-content-sha256;x-amz-date");
    let mut header_names: Vec<&str> = signed_headers.split(';').filter(|h| !h.is_empty()).collect();
    header_names.sort();
    header_names.dedup();
    if !header_names.contains(&"host")
        || !header_names.contains(&"x-amz-content-sha256")
        || !header_names.contains(&"x-amz-date")
    {
        return Err(("AuthorizationHeaderMalformed", "Missing required signed headers"));
    }
    let mut canonical_headers = String::new();
    for hname in &header_names {
        let val = req
            .header(hname)
            .ok_or(("AuthorizationHeaderMalformed", "Signed header not present in request"))?;
        let norm = if *hname == "host" { val.to_ascii_lowercase() } else { val.trim().to_string() };
        canonical_headers.push_str(&format!("{hname}:{norm}\n"));
    }
    let signed_headers = header_names.join(";");
    let canonical_req = format!("{}\n{path}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{expected_payload}", req.method);
    let scope = format!("{date_stamp}/{}/s3/aws4_request", st.region);
    let sts = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}", sha256_hex(canonical_req.as_bytes()));

    let k_date = hmac_sha256(format!("AWS4{}", st.secret_key).as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, st.region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let expected_sig: String = hmac_sha256(&k_signing, sts.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let expected_auth = format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={expected_sig}",
        st.access_key
    );
    if auth != expected_auth {
        return Err(("SignatureDoesNotMatch", "The request signature we calculated does not match"));
    }
    Ok(())
}

fn spawn_mock_s3(bucket: &str, region: &str, access_key: &str, secret_key: &str, page_size: usize) -> (LoopbackServer, Arc<Mutex<MockS3State>>) {
    let state = Arc::new(Mutex::new(MockS3State {
        bucket: bucket.to_string(),
        region: region.to_string(),
        access_key: access_key.to_string(),
        secret_key: secret_key.to_string(),
        page_size,
        corrupt_put_md5_etag: false,
        sse_kms: false,
        objects: BTreeMap::new(),
    }));
    let st = state.clone();
    let server = LoopbackServer::start(move |req| {
        let mut guard = st.lock().unwrap();
        if let Err((code, msg)) = verify_sigv4(&req, &guard) {
            let xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Error><Code>{code}</Code><Message>{msg}</Message></Error>");
            return HttpOut::new(403, "Forbidden", xml.into_bytes()).header("Content-Type", "application/xml");
        }
        let (path, raw_query) = req.target.split_once('?').unwrap_or((req.target.as_str(), ""));
        let bucket_prefix = format!("/{}", guard.bucket);
        if path == bucket_prefix || path == format!("{bucket_prefix}/") {
            if req.method == "GET" {
                let q = parse_query(raw_query);
                let prefix = q.iter().find(|(k, _)| k == "prefix").map(|(_, v)| v.as_str()).unwrap_or("");
                let max_keys: usize = q
                    .iter()
                    .find(|(k, _)| k == "max-keys")
                    .and_then(|(_, v)| v.parse().ok())
                    .unwrap_or(guard.page_size);
                let start_idx: usize = q
                    .iter()
                    .find(|(k, _)| k == "continuation-token")
                    .and_then(|(_, v)| v.strip_prefix("page-").and_then(|n| n.parse().ok()))
                    .unwrap_or(0);
                let matched: Vec<(&String, &Vec<u8>)> = guard
                    .objects
                    .iter()
                    .filter(|(k, _)| k.starts_with(prefix))
                    .collect();
                let end_idx = (start_idx + max_keys).min(matched.len());
                let is_truncated = end_idx < matched.len();
                let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">");
                xml.push_str(&format!("<Name>{}</Name>", xml_escape(&guard.bucket)));
                xml.push_str(&format!("<IsTruncated>{}</IsTruncated>", if is_truncated { "true" } else { "false" }));
                if is_truncated {
                    xml.push_str(&format!("<NextContinuationToken>page-{end_idx}</NextContinuationToken>"));
                }
                for (k, v) in &matched[start_idx..end_idx] {
                    let etag = sha256_hex(v);
                    xml.push_str(&format!(
                        "<Contents><Key>{}</Key><ETag>&quot;{etag}&quot;</ETag><Size>{}</Size></Contents>",
                        xml_escape(k),
                        v.len()
                    ));
                }
                xml.push_str("</ListBucketResult>");
                return HttpOut::new(200, "OK", xml.into_bytes()).header("Content-Type", "application/xml");
            }
            return HttpOut::new(405, "Method Not Allowed", vec![]);
        }

        let Some(rest) = path.strip_prefix(&format!("{bucket_prefix}/")) else {
            let xml = "<?xml version=\"1.0\"?><Error><Code>NoSuchBucket</Code><Message>Bucket not found</Message></Error>";
            return HttpOut::new(404, "Not Found", xml.as_bytes().to_vec());
        };
        let key = percent_decode(rest);
        match req.method.as_str() {
            "PUT" => {
                let etag = if guard.corrupt_put_md5_etag || guard.sse_kms {
                    "\"00000000000000000000000000000000\"".to_string()
                } else {
                    format!("\"{}\"", sha256_hex(&req.body))
                };
                let sse_kms = guard.sse_kms;
                guard.objects.insert(key, req.body);
                let out = HttpOut::new(200, "OK", vec![]).header("ETag", etag);
                if sse_kms {
                    out.header("x-amz-server-side-encryption", "aws:kms")
                } else {
                    out
                }
            }
            "GET" => match guard.objects.get(&key) {
                Some(bytes) => {
                    let etag = format!("\"{}\"", sha256_hex(bytes));
                    HttpOut::new(200, "OK", bytes.clone()).header("ETag", etag)
                }
                None => HttpOut::new(404, "Not Found", b"<Error><Code>NoSuchKey</Code></Error>".to_vec()),
            },
            "DELETE" => {
                guard.objects.remove(&key);
                HttpOut::new(204, "No Content", vec![])
            }
            _ => HttpOut::new(405, "Method Not Allowed", vec![]),
        }
    });
    (server, state)
}

struct MockDavState {
    base_prefix: String,
    omit_etag: bool,
    omit_last_modified: bool,
    omit_content_length: bool,
    forbid_existing_mkcol: bool,
    emit_owner_href: bool,
    truncate_put: bool,
    truncate_to_zero: bool,
    version: u64,
    dirs: BTreeSet<String>,
    files: BTreeMap<String, (Vec<u8>, u64)>,
}

impl MockDavState {
    fn put_direct(&mut self, rel: &str, bytes: Vec<u8>) {
        let segs: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
        for i in 1..segs.len() {
            self.dirs.insert(segs[..i].join("/"));
        }
        self.version += 1;
        self.files.insert(segs.join("/"), (bytes, self.version));
    }
}

fn spawn_mock_webdav(base_prefix: &str, username: &str, password: &str, omit_etag: bool) -> (LoopbackServer, Arc<Mutex<MockDavState>>) {
    let mut dirs = BTreeSet::new();
    dirs.insert(String::new());
    let state = Arc::new(Mutex::new(MockDavState {
        base_prefix: base_prefix.trim_matches('/').to_string(),
        omit_etag,
        omit_last_modified: false,
        omit_content_length: false,
        forbid_existing_mkcol: false,
        emit_owner_href: false,
        truncate_put: false,
        truncate_to_zero: false,
        version: 0,
        dirs,
        files: BTreeMap::new(),
    }));
    let st = state.clone();
    let expected_auth = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}").as_bytes())
    );
    let server = LoopbackServer::start(move |req| {
        if req.header("authorization") != Some(expected_auth.as_str()) {
            return HttpOut::new(401, "Unauthorized", b"Unauthorized".to_vec()).header("WWW-Authenticate", "Basic realm=\"dav\"");
        }
        let mut guard = st.lock().unwrap();
        let path = req.target.split(['?', '#']).next().unwrap_or("/");
        let segs: Vec<String> = path
            .split('/')
            .filter(|s| !s.is_empty())
            .map(percent_decode)
            .collect();
        let base_segs: Vec<String> = guard
            .base_prefix
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        if segs.len() < base_segs.len() || segs[..base_segs.len()] != base_segs[..] {
            return HttpOut::new(404, "Not Found", vec![]);
        }
        let rel_segs = &segs[base_segs.len()..];
        let rel = rel_segs.join("/");

        let encode_href = |r: &str, is_dir: bool| -> String {
            let mut out = String::new();
            for s in &base_segs {
                out.push('/');
                out.push_str(&encode_uri_segment(s));
            }
            if !r.is_empty() {
                for s in r.split('/') {
                    out.push('/');
                    out.push_str(&encode_uri_segment(s));
                }
            }
            if is_dir && !out.ends_with('/') {
                out.push('/');
            }
            if out.is_empty() { "/".to_string() } else { out }
        };

        match req.method.as_str() {
            "OPTIONS" => HttpOut::new(200, "OK", vec![]).header("DAV", "1, 2"),
            "MKCOL" => {
                if guard.dirs.contains(&rel) {
                    if guard.forbid_existing_mkcol {
                        return HttpOut::new(403, "Forbidden", vec![]);
                    }
                    return HttpOut::new(405, "Method Not Allowed", vec![]);
                }
                let parent = rel.rsplit_once('/').map_or("", |(p, _)| p);
                if !guard.dirs.contains(parent) {
                    return HttpOut::new(409, "Conflict", vec![]);
                }
                guard.dirs.insert(rel);
                HttpOut::new(201, "Created", vec![])
            }
            "PROPFIND" => {
                let depth = req.header("depth").unwrap_or("1").to_ascii_lowercase();
                if depth == "infinity" {
                    return HttpOut::new(403, "Forbidden", b"Depth infinity disabled".to_vec());
                }
                if !guard.dirs.contains(&rel) && !guard.files.contains_key(&rel) {
                    return HttpOut::new(404, "Not Found", vec![]);
                }
                let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?><d:multistatus xmlns:d=\"DAV:\" xmlns:lp1=\"DAV:\">");
                if guard.dirs.contains(&rel) {
                    xml.push_str(&format!(
                        "<d:response><d:href>{}</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                        xml_escape(&encode_href(&rel, true))
                    ));
                    if depth == "1" {
                        let prefix = if rel.is_empty() { String::new() } else { format!("{rel}/") };
                        let child_dirs: Vec<String> = guard
                            .dirs
                            .iter()
                            .filter(|d| !d.is_empty() && d.starts_with(&prefix) && !d[prefix.len()..].contains('/'))
                            .cloned()
                            .collect();
                        for d in child_dirs {
                            xml.push_str(&format!(
                                "<d:response><d:href>{}</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                                xml_escape(&encode_href(&d, true))
                            ));
                        }
                        let child_files: Vec<(String, usize, u64)> = guard
                            .files
                            .iter()
                            .filter(|(f, _)| f.starts_with(&prefix) && !f[prefix.len()..].contains('/'))
                            .map(|(f, (b, v))| (f.clone(), b.len(), *v))
                            .collect();
                        for (f, sz, ver) in child_files {
                            let etag_tag = if guard.omit_etag {
                                String::new()
                            } else {
                                format!("<lp1:getetag>&quot;v{ver}-{sz}&quot;</lp1:getetag>")
                            };
                            let lm_tag = if guard.omit_last_modified {
                                String::new()
                            } else {
                                format!("<d:getlastmodified>Wed, 16 Dec 2026 15:00:{:02} GMT</d:getlastmodified>", ver % 60)
                            };
                            let owner_tag = if guard.emit_owner_href {
                                "<d:owner><d:href>https://dav.example.com/principals/alice</d:href></d:owner>"
                            } else {
                                ""
                            };
                            let cl_tag = if guard.omit_content_length {
                                String::new()
                            } else {
                                format!("<d:getcontentlength>{sz}</d:getcontentlength>")
                            };
                            xml.push_str(&format!(
                                "<d:response><d:href>{}</d:href><d:propstat><d:prop><d:resourcetype/>{etag_tag}{lm_tag}{cl_tag}{owner_tag}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                                xml_escape(&encode_href(&f, false))
                            ));
                        }
                    }
                } else if let Some((bytes, ver)) = guard.files.get(&rel) {
                    let etag_tag = if guard.omit_etag {
                        String::new()
                    } else {
                        format!("<lp1:getetag>&quot;v{ver}-{}&quot;</lp1:getetag>", bytes.len())
                    };
                    let lm_tag = if guard.omit_last_modified {
                        String::new()
                    } else {
                        format!("<d:getlastmodified>Wed, 16 Dec 2026 15:00:{:02} GMT</d:getlastmodified>", ver % 60)
                    };
                    let cl_tag = if guard.omit_content_length {
                        String::new()
                    } else {
                        format!("<d:getcontentlength>{}</d:getcontentlength>", bytes.len())
                    };
                    xml.push_str(&format!(
                        "<d:response><d:href>{}</d:href><d:propstat><d:prop><d:resourcetype/>{etag_tag}{lm_tag}{cl_tag}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                        xml_escape(&encode_href(&rel, false)),
                    ));
                }
                xml.push_str("</d:multistatus>");
                HttpOut::new(207, "Multi-Status", xml.into_bytes()).header("Content-Type", "application/xml; charset=utf-8")
            }
            "PUT" => {
                let parent = rel.rsplit_once('/').map_or("", |(p, _)| p);
                if !guard.dirs.contains(parent) {
                    return HttpOut::new(409, "Conflict", vec![]);
                }
                guard.version += 1;
                let ver = guard.version;
                let stored = if guard.truncate_to_zero {
                    Vec::new()
                } else if guard.truncate_put && req.body.len() > 2 {
                    req.body[..req.body.len() - 2].to_vec()
                } else {
                    req.body
                };
                let sz = stored.len();
                guard.files.insert(rel, (stored, ver));
                let out = HttpOut::new(201, "Created", vec![]);
                if guard.omit_etag {
                    out
                } else {
                    out.header("ETag", format!("\"v{ver}-{sz}\""))
                }
            }
            "GET" => match guard.files.get(&rel) {
                Some((bytes, _)) => HttpOut::new(200, "OK", bytes.clone()),
                None => HttpOut::new(404, "Not Found", vec![]),
            },
            "DELETE" => {
                guard.files.remove(&rel);
                HttpOut::new(204, "No Content", vec![])
            }
            _ => HttpOut::new(405, "Method Not Allowed", vec![]),
        }
    });
    (server, state)
}

#[test]
fn s3_connection_auth_pagination_and_cjk_keys() {
    let (srv, _) = spawn_mock_s3("notes-bucket", "auto", "AK_TEST", "SK_SECRET", 2);
    let cfg = S3Config {
        endpoint: srv.url(),
        bucket: "notes-bucket".into(),
        region: "auto".into(),
        prefix: "vault/sub".into(),
        access_key: "AK_TEST".into(),
        secret_key: "SK_SECRET".into(),
        path_style: true,
    };
    assert!(S3Client::new(cfg.clone()).unwrap().test_connection().is_ok());

    let mut bad_cfg = cfg.clone();
    bad_cfg.secret_key = "WRONG_SECRET".into();
    let err = S3Client::new(bad_cfg).unwrap().test_connection().unwrap_err();
    assert!(err.contains("403") && err.contains("SignatureDoesNotMatch"), "{err}");

    let client = S3Client::new(cfg).unwrap();
    let samples = [
        ("root.md", b"# Root\n".as_slice()),
        ("文件夹/会议 纪要.md", "中文内容 + 空格".as_bytes()),
        ("notes/A & B.xml", b"<doc><p>a &amp; b</p></doc>"),
        (".ohmynote/meta/doc1.json", b"{\"title\":\"ok\"}"),
    ];
    for (k, v) in samples {
        client.put_object(k, v).unwrap();
    }

    let list = client.list_objects().unwrap();
    let keys: Vec<&str> = list.iter().map(|o| o.key.as_str()).collect();
    assert_eq!(keys, vec![".ohmynote/meta/doc1.json", "notes/A & B.xml", "root.md", "文件夹/会议 纪要.md"]);

    assert_eq!(client.get_object("文件夹/会议 纪要.md").unwrap(), "中文内容 + 空格".as_bytes());
    assert_eq!(client.get_object("notes/A & B.xml").unwrap(), b"<doc><p>a &amp; b</p></doc>");

    client.delete_object("root.md").unwrap();
    let after = client.list_objects().unwrap();
    assert_eq!(after.len(), 3);
    assert!(!after.iter().any(|o| o.key == "root.md"));
}

#[test]
fn s3_full_bidirectional_sync_lifecycle_and_conflict() {
    let (srv, state) = spawn_mock_s3("sync-bucket", "us-east-1", "AK1", "SK1", 2);
    let client = S3Client::new(S3Config {
        endpoint: srv.url(),
        bucket: "sync-bucket".into(),
        region: "us-east-1".into(),
        prefix: "oh-my-notes".into(),
        access_key: "AK1".into(),
        secret_key: "SK1".into(),
        path_style: true,
    })
    .unwrap();

    let dev_a = TestDir::new("s3-a");
    let dev_b = TestDir::new("s3-b");
    let st_a = TestDir::new("s3-st-a");
    let st_b = TestDir::new("s3-st-b");

    dev_a.write("notes/shared.md", b"v1 shared");
    dev_a.write("中文目录/会议 纪要.md", "第一版".as_bytes());
    dev_a.write(".ohmynote/meta/m1.json", b"{\"ok\":true}");
    dev_a.write(".ohmynote/local/device.json", b"local only");
    dev_a.write(".ohmynote/cache/idx.bin", b"cache only");
    dev_a.write(".ohmynote/storage-sync.json", b"secret creds");
    dev_a.write(".git/HEAD", b"ref: refs/heads/main");
    dev_a.write(".DS_Store", b"junk");
    dev_a.write("notes/scratch.tmp", b"tmp");
    dev_a.write("notes/active.lock", b"lock");

    let s1 = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(s1, SyncSummary { uploaded: 3, downloaded: 0, deleted_local: 0, deleted_remote: 0, conflicts: 0, unchanged: 0 });
    assert!(backend_state_path(st_a.path(), "test").is_file());
    {
        let st = state.lock().unwrap();
        assert_eq!(st.objects.len(), 3);
        assert!(st.objects.contains_key("oh-my-notes/notes/shared.md"));
        assert!(st.objects.contains_key("oh-my-notes/中文目录/会议 纪要.md"));
        assert!(st.objects.contains_key("oh-my-notes/.ohmynote/meta/m1.json"));
    }

    let s_noop = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(s_noop, SyncSummary { uploaded: 0, downloaded: 0, deleted_local: 0, deleted_remote: 0, conflicts: 0, unchanged: 3 });

    let b1 = sync_v3(dev_b.path(), st_b.path(), &client).unwrap();
    assert_eq!(b1, SyncSummary { uploaded: 0, downloaded: 3, deleted_local: 0, deleted_remote: 0, conflicts: 0, unchanged: 0 });
    assert_eq!(dev_b.read("notes/shared.md"), b"v1 shared");
    assert_eq!(dev_b.read("中文目录/会议 纪要.md"), "第一版".as_bytes());

    dev_a.write("a_only.md", b"from A");
    dev_a.write("中文目录/会议 纪要.md", "第二版-A".as_bytes());
    let a2 = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(a2.uploaded, 2);
    assert_eq!(a2.unchanged, 2);

    dev_b.write("b_only.md", b"from B");
    let b2 = sync_v3(dev_b.path(), st_b.path(), &client).unwrap();
    assert_eq!(b2.uploaded, 1);
    assert_eq!(b2.downloaded, 2);
    assert_eq!(dev_b.read("a_only.md"), b"from A");
    assert_eq!(dev_b.read("中文目录/会议 纪要.md"), "第二版-A".as_bytes());

    let a3 = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(a3.downloaded, 1);
    assert_eq!(dev_a.read("b_only.md"), b"from B");

    dev_a.remove("a_only.md");
    let a4 = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(a4.deleted_remote, 1);
    let b4 = sync_v3(dev_b.path(), st_b.path(), &client).unwrap();
    assert_eq!(b4.deleted_local, 1);
    assert!(!dev_b.exists("a_only.md"));

    dev_a.remove("b_only.md");
    dev_b.write("b_only.md", b"updated on B before A deleted");
    let b5 = sync_v3(dev_b.path(), st_b.path(), &client).unwrap();
    assert_eq!(b5.uploaded, 1);
    let a5 = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(a5.downloaded, 1);
    assert_eq!(dev_a.read("b_only.md"), b"updated on B before A deleted");

    dev_a.write("notes/shared.md", b"local edit on A");
    dev_b.write("notes/shared.md", b"remote edit on B");
    let b6 = sync_v3(dev_b.path(), st_b.path(), &client).unwrap();
    assert_eq!(b6.uploaded, 1);

    let a6 = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(a6.conflicts, 1);
    assert_eq!(dev_a.read("notes/shared.md"), b"local edit on A");

    let conflict_files: Vec<PathBuf> = std::fs::read_dir(dev_a.path().join("notes"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("shared.conflict-") && n.ends_with(".md"))
        })
        .collect();
    assert_eq!(conflict_files.len(), 1);
    assert_eq!(std::fs::read(&conflict_files[0]).unwrap(), b"remote edit on B");

    let a7 = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(a7.conflicts, 0);
}

#[test]
fn webdav_connection_auth_mkcol_cjk_and_full_sync_lifecycle() {
    let (srv, _) = spawn_mock_webdav("/dav", "alice", "app-password-123", false);
    let dav_cfg = WebDavConfig {
        url: format!("{}/dav/", srv.url()),
        remote_path: "/Oh My Notes/云同步".into(),
        username: "alice".into(),
        password: "app-password-123".into(),
    };
    let client = WebDavClient::new(dav_cfg.clone()).unwrap();
    assert!(client.test_connection().is_ok());

    let mut bad = dav_cfg.clone();
    bad.password = "wrong".into();
    let err = WebDavClient::new(bad).unwrap().test_connection().unwrap_err();
    assert!(err.contains("401"), "{err}");

    let dev_a = TestDir::new("dav-a");
    let dev_b = TestDir::new("dav-b");
    let st_a = TestDir::new("dav-st-a");
    let st_b = TestDir::new("dav-st-b");

    dev_a.write("中文目录/子目录/测试 笔记.md", "WebDAV 内容 v1".as_bytes());
    dev_a.write("readme.md", b"hello webdav");
    dev_a.write(".ohmynote/meta/doc.json", b"{\"id\":1}");
    dev_a.write("Thumbs.db", b"ignore");
    dev_a.write(".ohmynote/cache/c.bin", b"ignore");

    let a1 = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(a1, SyncSummary { uploaded: 3, downloaded: 0, deleted_local: 0, deleted_remote: 0, conflicts: 0, unchanged: 0 });

    let a_noop = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(a_noop, SyncSummary { uploaded: 0, downloaded: 0, deleted_local: 0, deleted_remote: 0, conflicts: 0, unchanged: 3 });

    let b1 = sync_v3(dev_b.path(), st_b.path(), &client).unwrap();
    assert_eq!(b1, SyncSummary { uploaded: 0, downloaded: 3, deleted_local: 0, deleted_remote: 0, conflicts: 0, unchanged: 0 });
    assert_eq!(dev_b.read("中文目录/子目录/测试 笔记.md"), "WebDAV 内容 v1".as_bytes());
    assert_eq!(dev_b.read("readme.md"), b"hello webdav");

    dev_b.write("readme.md", b"edited on B");
    dev_b.remove(".ohmynote/meta/doc.json");
    let b2 = sync_v3(dev_b.path(), st_b.path(), &client).unwrap();
    assert_eq!(b2.uploaded, 1);
    assert_eq!(b2.deleted_remote, 1);

    let a2 = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(a2.downloaded, 1);
    assert_eq!(a2.deleted_local, 1);
    assert_eq!(dev_a.read("readme.md"), b"edited on B");
    assert!(!dev_a.exists(".ohmynote/meta/doc.json"));

    dev_a.write("中文目录/子目录/测试 笔记.md", "A 的修改".as_bytes());
    dev_b.write("中文目录/子目录/测试 笔记.md", "B 的修改".as_bytes());
    assert_eq!(sync_v3(dev_b.path(), st_b.path(), &client).unwrap().uploaded, 1);

    let a3 = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(a3.conflicts, 1);
    assert_eq!(dev_a.read("中文目录/子目录/测试 笔记.md"), "A 的修改".as_bytes());

    let conflict_files: Vec<PathBuf> = std::fs::read_dir(dev_a.path().join("中文目录/子目录"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("测试 笔记.conflict-") && n.ends_with(".md"))
        })
        .collect();
    assert_eq!(conflict_files.len(), 1);
    assert_eq!(std::fs::read(&conflict_files[0]).unwrap(), "B 的修改".as_bytes());
}

#[test]
fn webdav_fallback_lastmodified_when_etag_omitted() {
    let (srv, state) = spawn_mock_webdav("/dav", "user", "pass", true);
    let client = WebDavClient::new(WebDavConfig {
        url: format!("{}/dav", srv.url()),
        remote_path: "/Vault".into(),
        username: "user".into(),
        password: "pass".into(),
    })
    .unwrap();
    let dev = TestDir::new("dav-lm");
    let st = TestDir::new("dav-lm-st");
    dev.write("note.md", b"initial");

    let s1 = sync_v3(dev.path(), st.path(), &client).unwrap();
    assert_eq!(s1.uploaded, 1);
    let s2 = sync_v3(dev.path(), st.path(), &client).unwrap();
    assert_eq!(s2.unchanged, 1);
    assert_eq!(s2.downloaded, 0);

    state.lock().unwrap().put_direct("Vault/note.md", b"remote update without etag".to_vec());
    let s3 = sync_v3(dev.path(), st.path(), &client).unwrap();
    assert_eq!(s3.downloaded, 1);
    assert_eq!(dev.read("note.md"), b"remote update without etag");
}

#[test]
fn conflict_converges_in_two_syncs_and_remote_delete_is_safe() {
    use fdl_core::remote::storage_sync::RemoteObject;

    struct MockBackend {
        objects: Mutex<BTreeMap<String, (Vec<u8>, u64)>>,
        ver: Mutex<u64>,
        fail_put_key: Mutex<Option<String>>,
    }

    impl MockBackend {
        fn new() -> Self {
            Self { objects: Mutex::new(BTreeMap::new()), ver: Mutex::new(0), fail_put_key: Mutex::new(None) }
        }
        fn remove_remote(&self, key: &str) {
            self.objects.lock().unwrap().remove(key);
        }
        fn read_remote(&self, key: &str) -> Option<Vec<u8>> {
            self.objects.lock().unwrap().get(key).map(|(b, _)| b.clone())
        }
    }

    impl RemoteBackend for MockBackend {
        fn test_connection(&self) -> Result<(), String> { Ok(()) }
        fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
            Ok(self
                .objects
                .lock()
                .unwrap()
                .iter()
                .map(|(k, (b, v))| RemoteObject { key: k.clone(), etag: format!("e-{v}"), size: b.len() as u64, mtime_ms: None })
                .collect())
        }
        fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> {
            self.objects.lock().unwrap().get(rel_path).map(|(b, _)| b.clone()).ok_or_else(|| "not found".into())
        }
        fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> {
            if self.fail_put_key.lock().unwrap().as_deref() == Some(rel_path) {
                return Err("injected put failure".into());
            }
            let mut v = self.ver.lock().unwrap();
            *v += 1;
            let ver = *v;
            self.objects.lock().unwrap().insert(rel_path.to_string(), (bytes.to_vec(), ver));
            Ok(Some(format!("e-{ver}")))
        }
        fn delete_object(&self, rel_path: &str) -> Result<(), String> {
            self.objects.lock().unwrap().remove(rel_path);
            Ok(())
        }
    }

    let backend = MockBackend::new();
    let dev_a = TestDir::new("conv-a");
    let dev_b = TestDir::new("conv-b");
    let st_a = TestDir::new("conv-st-a");
    let st_b = TestDir::new("conv-st-b");

    dev_a.write("shared.md", b"v1");
    assert_eq!(sync_v3(dev_a.path(), st_a.path(), &backend).unwrap().uploaded, 1);
    assert_eq!(sync_v3(dev_b.path(), st_b.path(), &backend).unwrap().downloaded, 1);

    dev_a.write("shared.md", b"edit from A");
    dev_b.write("shared.md", b"edit from B");
    assert_eq!(sync_v3(dev_b.path(), st_b.path(), &backend).unwrap().uploaded, 1);

    let a_conflict = sync_v3(dev_a.path(), st_a.path(), &backend).unwrap();
    assert_eq!(a_conflict.conflicts, 1);
    assert_eq!(dev_a.read("shared.md"), b"edit from A");
    assert_eq!(backend.read_remote("shared.md").as_deref(), Some(b"edit from A".as_slice()));

    let a_after = sync_v3(dev_a.path(), st_a.path(), &backend).unwrap();
    assert_eq!(a_after.conflicts, 0);
    assert_eq!(a_after.uploaded, 0);
    assert_eq!(a_after.downloaded, 0);

    dev_b.remove("shared.md");
    let b_after_del = sync_v3(dev_b.path(), st_b.path(), &backend).unwrap();
    assert_eq!(b_after_del.deleted_remote, 0);
    assert_eq!(b_after_del.downloaded, 2);
    assert_eq!(dev_b.read("shared.md"), b"edit from A");
    let b_conflicts: Vec<PathBuf> = std::fs::read_dir(dev_b.path())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("shared.conflict-")))
        .collect();
    assert_eq!(b_conflicts.len(), 1);
    assert_eq!(std::fs::read(&b_conflicts[0]).unwrap(), b"edit from B");

    let backend2 = MockBackend::new();
    let dev_c = TestDir::new("conv-fallback-c");
    let dev_d = TestDir::new("conv-fallback-d");
    let st_c = TestDir::new("conv-st-c");
    let st_d = TestDir::new("conv-st-d");
    dev_c.write("note.md", b"local only C");
    dev_d.write("note.md", b"remote only D");
    assert_eq!(sync_v3(dev_d.path(), st_d.path(), &backend2).unwrap().uploaded, 1);

    *backend2.fail_put_key.lock().unwrap() = Some("note.md".into());
    let c1 = sync_v3(dev_c.path(), st_c.path(), &backend2);
    assert!(c1.is_err(), "conflict primary upload failure must propagate error: {c1:?}");
    assert_eq!(dev_c.read("note.md"), b"local only C");
    assert_eq!(backend2.read_remote("note.md").as_deref(), Some(b"remote only D".as_slice()));

    *backend2.fail_put_key.lock().unwrap() = None;
    backend2.remove_remote("note.md");
    let c2 = sync_v3(dev_c.path(), st_c.path(), &backend2).unwrap();
    assert_eq!(c2.deleted_local, 0);
    assert_eq!(c2.uploaded, 1);
    assert_eq!(dev_c.read("note.md"), b"local only C");
    assert_eq!(backend2.read_remote("note.md").as_deref(), Some(b"local only C".as_slice()));
}

#[test]
fn partial_mid_sync_failure_persists_completed_progress() {
    use fdl_core::remote::storage_sync::RemoteObject;

    struct FaultyBackend {
        objects: Mutex<BTreeMap<String, (Vec<u8>, u64)>>,
        ver: Mutex<u64>,
        fail_key: Mutex<Option<String>>,
        put_counts: Mutex<BTreeMap<String, usize>>,
    }

    impl RemoteBackend for FaultyBackend {
        fn test_connection(&self) -> Result<(), String> { Ok(()) }
        fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
            Ok(self
                .objects
                .lock()
                .unwrap()
                .iter()
                .map(|(k, (b, v))| RemoteObject { key: k.clone(), etag: format!("v{v}"), size: b.len() as u64, mtime_ms: None })
                .collect())
        }
        fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> {
            self.objects.lock().unwrap().get(rel_path).map(|(b, _)| b.clone()).ok_or_else(|| "missing".into())
        }
        fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> {
            *self.put_counts.lock().unwrap().entry(rel_path.to_string()).or_insert(0) += 1;
            if self.fail_key.lock().unwrap().as_deref() == Some(rel_path) {
                return Err(format!("transient failure on {rel_path}"));
            }
            let mut v = self.ver.lock().unwrap();
            *v += 1;
            let ver = *v;
            self.objects.lock().unwrap().insert(rel_path.to_string(), (bytes.to_vec(), ver));
            Ok(Some(format!("v{ver}")))
        }
        fn delete_object(&self, rel_path: &str) -> Result<(), String> {
            self.objects.lock().unwrap().remove(rel_path);
            Ok(())
        }
    }

    let backend = FaultyBackend {
        objects: Mutex::new(BTreeMap::new()),
        ver: Mutex::new(0),
        fail_key: Mutex::new(None),
        put_counts: Mutex::new(BTreeMap::new()),
    };
    let dev = TestDir::new("partial-progress");
    let st = TestDir::new("partial-progress-st");
    dev.write("c_existing.md", b"already synced");
    assert_eq!(sync_v3(dev.path(), st.path(), &backend).unwrap().uploaded, 1);

    dev.write("a_first.md", b"first new file");
    dev.write("b_second.md", b"second new file");
    *backend.fail_key.lock().unwrap() = Some("b_second.md".into());

    let err = sync_v3(dev.path(), st.path(), &backend).unwrap_err();
    assert!(err.contains("b_second.md"), "{err}");

    *backend.fail_key.lock().unwrap() = None;
    let retry = sync_v3(dev.path(), st.path(), &backend).unwrap();
    assert_eq!(retry.conflicts, 0);
    assert_eq!(retry.uploaded, 1);
    assert_eq!(retry.unchanged, 2);
    assert_eq!(backend.put_counts.lock().unwrap().get("a_first.md").copied(), Some(1));
}

#[test]
fn webdav_etagless_and_lastmodifiedless_server_does_not_loop_or_resurrect() {
    let (srv, state) = spawn_mock_webdav("/dav", "user", "pass", true);
    state.lock().unwrap().omit_last_modified = true;
    let client = WebDavClient::new(WebDavConfig {
        url: format!("{}/dav", srv.url()),
        remote_path: "/Vault".into(),
        username: "user".into(),
        password: "pass".into(),
    })
    .unwrap();
    let dev = TestDir::new("dav-no-etag-no-lm");
    let st = TestDir::new("dav-no-etag-no-lm-st");
    dev.write("note.md", b"hello");

    let s1 = sync_v3(dev.path(), st.path(), &client).unwrap();
    assert_eq!(s1.uploaded, 1);
    let s2 = sync_v3(dev.path(), st.path(), &client).unwrap();
    assert_eq!(s2.unchanged, 1);
    assert_eq!(s2.conflicts, 0);
    assert_eq!(s2.downloaded, 0);

    dev.write("note.md", b"edited locally");
    let s3 = sync_v3(dev.path(), st.path(), &client).unwrap();
    assert_eq!(s3.uploaded, 1);
    assert_eq!(s3.conflicts, 0);

    dev.remove("note.md");
    let s4 = sync_v3(dev.path(), st.path(), &client).unwrap();
    assert_eq!(s4.deleted_remote, 1);
    assert!(!dev.exists("note.md"));
    let s5 = sync_v3(dev.path(), st.path(), &client).unwrap();
    assert_eq!(s5.downloaded, 0);
    assert!(!dev.exists("note.md"));
}

#[test]
fn webdav_handles_403_existing_mkcol_cjk_base_leading_space_and_nested_owner_href() {
    let (srv, state) = spawn_mock_webdav("/dav/我的笔记", "alice", "secret", false);
    {
        let mut st = state.lock().unwrap();
        st.forbid_existing_mkcol = true;
        st.emit_owner_href = true;
        st.dirs.insert("同步目录".into());
    }
    let cfg = WebDavConfig {
        url: format!("{}/dav/我的笔记", srv.url()),
        remote_path: "/同步目录".into(),
        username: "alice".into(),
        password: "secret".into(),
    };
    let client = WebDavClient::new(cfg).unwrap();
    assert!(client.test_connection().is_ok());

    let dev_a = TestDir::new("dav-edge-a");
    let dev_b = TestDir::new("dav-edge-b");
    let st_a = TestDir::new("dav-edge-st-a");
    let st_b = TestDir::new("dav-edge-st-b");

    dev_a.write(" leading.md", b"leading space root");
    dev_a.write(" sub/ indented.md", b"leading space nested");
    dev_a.write(".ohmynote/meta/doc.json.bak", b"backup ignored");

    let a1 = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(a1.uploaded, 2);

    let b1 = sync_v3(dev_b.path(), st_b.path(), &client).unwrap();
    assert_eq!(b1.downloaded, 2);
    assert_eq!(dev_b.read(" leading.md"), b"leading space root");
    assert_eq!(dev_b.read(" sub/ indented.md"), b"leading space nested");
    assert!(!dev_b.exists(".ohmynote/meta/doc.json.bak"));

    let a2 = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(a2.unchanged, 2);
    assert_eq!(a2.conflicts, 0);
}

#[test]
fn storage_sync_checkpoints_wal_sqlite_and_skips_bak() {
    let (srv, _state) = spawn_mock_s3("wal-bucket", "us-east-1", "AK1", "SK1", 10);
    let client = S3Client::new(S3Config {
        endpoint: srv.url(),
        bucket: "wal-bucket".into(),
        region: "us-east-1".into(),
        prefix: "vault".into(),
        access_key: "AK1".into(),
        secret_key: "SK1".into(),
        path_style: true,
    })
    .unwrap();

    let dev_a = TestDir::new("wal-a");
    let dev_b = TestDir::new("wal-b");
    let st_a = TestDir::new("wal-st-a");
    let st_b = TestDir::new("wal-st-b");
    let db_path = dev_a.path().join("items.sqlite");
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    conn.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t (v TEXT); INSERT INTO t VALUES ('from-wal');").unwrap();
    dev_a.write(".ohmynote/meta/m.json.bak", b"should not sync");

    let s1 = sync_v3(dev_a.path(), st_a.path(), &client).unwrap();
    assert_eq!(s1.uploaded, 1);
    drop(conn);

    let s2 = sync_v3(dev_b.path(), st_b.path(), &client).unwrap();
    assert_eq!(s2.downloaded, 1);
    assert!(!dev_b.exists(".ohmynote/meta/m.json.bak"));

    let b_conn = rusqlite::Connection::open(dev_b.path().join("items.sqlite")).unwrap();
    let val: String = b_conn.query_row("SELECT v FROM t", [], |r| r.get(0)).unwrap();
    assert_eq!(val, "from-wal");
}

#[test]
fn multi_backend_applies_global_settings_and_shared_e2ee_passphrase_across_s3_and_webdav() {
    use fdl_core::remote::storage_sync::{
        BackendConfig, ConflictStrategy, EncryptionConfig, EncryptionMode, GlobalSyncSettings, MultiSyncConfig,
        SecretStore, SyncDirection, SyncProfile, SyncRunOptions, load_all_backend_states, sync_multi, test_profile,
    };

    let (s3_srv, s3_state) = spawn_mock_s3("global-bucket", "us-east-1", "AK_G", "SK_G", 10);
    let (dav_srv, dav_state) = spawn_mock_webdav("/dav", "alice", "pw123", false);

    let vault = TestDir::new("multi-global-vault");
    let state_dir = TestDir::new("multi-global-state");
    vault.write("public.md", b"hello global sync");
    vault.write("_private.md", b"skip underscore");

    let secrets = SecretStore::memory();
    secrets.set_global_passphrase("shared-vault-pass").unwrap();

    let s3_profile = SyncProfile {
        id: "bk-s3".into(),
        name: "S3".into(),
        enabled: true,
        backend: BackendConfig::S3(S3Config {
            endpoint: s3_srv.url(),
            bucket: "global-bucket".into(),
            region: "us-east-1".into(),
            prefix: "vault".into(),
            access_key: "AK_G".into(),
            secret_key: "SK_G".into(),
            path_style: true,
        }),
    };
    let dav_profile = SyncProfile {
        id: "bk-dav".into(),
        name: "WebDAV".into(),
        enabled: true,
        backend: BackendConfig::WebDav(WebDavConfig {
            url: format!("{}/dav/", dav_srv.url()),
            remote_path: "/Vault".into(),
            username: "alice".into(),
            password: "pw123".into(),
        }),
    };

    let cfg = MultiSyncConfig {
        version: fdl_core::remote::storage_sync::MULTI_CONFIG_VERSION,
        vault_path: vault.path().display().to_string(),
        settings: GlobalSyncSettings {
            direction: SyncDirection::Bidirectional,
            conflict: ConflictStrategy::SmartMerge,
            encryption: EncryptionConfig { mode: EncryptionMode::OmnE2ee, encrypt_filenames: false },
            protect_modify_percentage: 100,
            accurate_mtime: true,
            sync_underscore_items: false,
            auto_sync_mins: 0,
            sync_on_save: false,
            sync_on_save_delay_secs: 5,
            show_status_bar: true,
            ..Default::default()
        },
        profiles: vec![s3_profile.clone(), dav_profile.clone()],
    };

    assert!(test_profile(&s3_profile, &cfg.settings, &secrets).is_ok());
    assert!(test_profile(&dav_profile, &cfg.settings, &secrets).is_ok());

    let report = sync_multi(vault.path(), state_dir.path(), &cfg, &secrets, &SyncRunOptions::default());
    assert!(report.all_ok(), "{:?}", report.results);
    assert_eq!(report.results.len(), 2);

    let hdr = fdl_core::remote::crypt::CRYPT_HEADER_KEY;
    {
        let st = s3_state.lock().unwrap();
        assert!(st.objects.contains_key(&format!("vault/{hdr}")));
        let raw_s3 = st.objects.get("vault/public.md").expect("encrypted file on S3");
        assert_ne!(raw_s3, b"hello global sync");
        assert!(!st.objects.contains_key("vault/_private.md"));
    }
    {
        let st = dav_state.lock().unwrap();
        assert!(st.files.contains_key(&format!("Vault/{hdr}")));
        let (raw_dav, _) = st.files.get("Vault/public.md").expect("encrypted file on WebDAV");
        assert_ne!(raw_dav, b"hello global sync");
        assert!(!st.files.contains_key("Vault/_private.md"));
    }

    let states = load_all_backend_states(state_dir.path(), vault.path(), &cfg);
    assert!(states["bk-s3"].last_success_at.is_some());
    assert!(states["bk-dav"].last_success_at.is_some());

    let dev_b = TestDir::new("multi-global-b");
    let state_b = TestDir::new("multi-global-state-b");
    let mut cfg_b = cfg.clone();
    cfg_b.profiles = vec![dav_profile];
    let rep_b = sync_multi(dev_b.path(), state_b.path(), &cfg_b, &secrets, &SyncRunOptions::default());
    assert!(rep_b.all_ok(), "{:?}", rep_b.results);
    assert_eq!(dev_b.read("public.md"), b"hello global sync");
    assert!(!dev_b.exists("_private.md"));
}

#[test]
fn s3_and_webdav_upload_integrity_and_interrupted_upload_recovery() {
    let (s3_srv, s3_state) = spawn_mock_s3("verify-bucket", "us-east-1", "AK_V", "SK_V", 10);
    let s3_client = S3Client::new(S3Config {
        endpoint: s3_srv.url(),
        bucket: "verify-bucket".into(),
        region: "us-east-1".into(),
        prefix: "v".into(),
        access_key: "AK_V".into(),
        secret_key: "SK_V".into(),
        path_style: true,
    })
    .unwrap();
    s3_state.lock().unwrap().corrupt_put_md5_etag = true;
    let err = s3_client.put_object("bad.md", b"hello integrity").unwrap_err();
    assert!(err.contains("integrity check failed"), "expected ETag integrity failure, got: {err}");
    {
        let mut st = s3_state.lock().unwrap();
        st.corrupt_put_md5_etag = false;
        st.sse_kms = true;
    }
    let kms_etag = s3_client.put_object("kms.md", b"sse-kms payload").unwrap();
    assert_eq!(kms_etag.as_deref(), Some("00000000000000000000000000000000"));
    {
        let mut st = s3_state.lock().unwrap();
        st.sse_kms = false;
        st.objects.clear();
    }

    let dev = TestDir::new("s3-int-dev");
    let st = TestDir::new("s3-int-st");
    for i in 0..12 {
        dev.write(&format!("n{i:02}.md"), format!("unchanged content {i}").as_bytes());
    }
    let s1 = sync_v3(dev.path(), st.path(), &s3_client).unwrap();
    assert_eq!(s1.uploaded, 12);
    let _ = std::fs::remove_file(backend_state_path(st.path(), "test"));
    let profile = SyncProfile { id: "test".into(), name: "S3".into(), enabled: true, backend: BackendConfig::default() };
    let strict = GlobalSyncSettings { conflict: ConflictStrategy::SmartMerge, protect_modify_percentage: 20, ..Default::default() };
    let out = sync_profile_with_backend(dev.path(), st.path(), &profile, &strict, &s3_client, false).unwrap();
    assert_eq!((out.summary.unchanged, out.summary.conflicts, out.summary.uploaded), (12, 0, 0));

    let (dav_srv, dav_state) = spawn_mock_webdav("/dav", "alice", "pw", false);
    dav_state.lock().unwrap().truncate_put = true;
    let dav_client = WebDavClient::new(WebDavConfig {
        url: format!("{}/dav/", dav_srv.url()),
        remote_path: "/Notes".into(),
        username: "alice".into(),
        password: "pw".into(),
    })
    .unwrap();
    let dav_err = dav_client.put_object("trunc.md", b"complete payload bytes").unwrap_err();
    assert!(dav_err.contains("integrity check failed"), "expected WebDAV size verification failure, got: {dav_err}");
    {
        let mut st = dav_state.lock().unwrap();
        st.truncate_put = false;
        st.truncate_to_zero = true;
    }
    let zero_err = dav_client.put_object("zero.md", b"must not truncate to zero").unwrap_err();
    assert!(zero_err.contains("integrity check failed"), "expected WebDAV 0-byte truncation failure, got: {zero_err}");

    let (dav_nocl_srv, dav_nocl_state) = spawn_mock_webdav("/dav", "alice", "pw", true);
    dav_nocl_state.lock().unwrap().omit_content_length = true;
    let dav_nocl = WebDavClient::new(WebDavConfig {
        url: format!("{}/dav/", dav_nocl_srv.url()),
        remote_path: "/Notes".into(),
        username: "alice".into(),
        password: "pw".into(),
    })
    .unwrap();
    let d_nocl = TestDir::new("dav-nocl-dev");
    let s_nocl = TestDir::new("dav-nocl-st");
    d_nocl.write("note.md", b"hello without content-length");
    let sum1 = sync_v3(d_nocl.path(), s_nocl.path(), &dav_nocl).unwrap();
    assert_eq!(sum1.uploaded, 1);
    let sum2 = sync_v3(d_nocl.path(), s_nocl.path(), &dav_nocl).unwrap();
    assert_eq!((sum2.unchanged, sum2.downloaded, sum2.conflicts, sum2.uploaded), (1, 0, 0, 0));
}

#[test]
fn webdav_e2ee_streaming_sync_works_with_encrypted_filenames_and_docs_first() {
    use fdl_core::remote::crypt::CRYPT_HEADER_KEY;
    use fdl_core::remote::storage_sync::{
        EncryptionConfig, EncryptionMode, MultiSyncConfig, SecretStore, SyncDirection, SyncRunOptions, sync_multi,
    };

    let (dav_srv, dav_state) = spawn_mock_webdav("/dav", "alice", "pw123", false);
    let secrets = SecretStore::memory();
    secrets.set_global_passphrase("stream-e2ee-pass").unwrap();

    let dav_profile = SyncProfile {
        id: "bk-dav-e2ee".into(),
        name: "WebDAV E2EE".into(),
        enabled: true,
        backend: BackendConfig::WebDav(WebDavConfig {
            url: format!("{}/dav/", dav_srv.url()),
            remote_path: "/Vault".into(),
            username: "alice".into(),
            password: "pw123".into(),
        }),
    };

    let dev_a = TestDir::new("dav-e2ee-stream-a");
    let st_a = TestDir::new("dav-e2ee-stream-st-a");
    dev_a.write("root.md", b"# Root Note");
    dev_a.write("projects/plan.md", b"# Project Plan");
    dev_a.write(".assets/pic.bin", b"\x89PNG\r\n\x1a\nstream");
    dev_a.write(".ohmynote/objects/ab/abcdef1234", b"history-object-bytes");

    let cfg_a = MultiSyncConfig {
        version: fdl_core::remote::storage_sync::MULTI_CONFIG_VERSION,
        vault_path: dev_a.path().display().to_string(),
        settings: GlobalSyncSettings {
            direction: SyncDirection::Bidirectional,
            conflict: ConflictStrategy::SmartMerge,
            encryption: EncryptionConfig { mode: EncryptionMode::OmnE2ee, encrypt_filenames: true },
            protect_modify_percentage: 50,
            accurate_mtime: true,
            ..Default::default()
        },
        profiles: vec![dav_profile.clone()],
    };

    let rep_a = sync_multi(dev_a.path(), st_a.path(), &cfg_a, &secrets, &SyncRunOptions::default());
    assert!(rep_a.all_ok(), "{:?}", rep_a.results);
    assert_eq!(rep_a.results[0].outcome.as_ref().unwrap().summary.uploaded, 4);

    {
        let st = dav_state.lock().unwrap();
        assert!(st.files.contains_key(&format!("Vault/{CRYPT_HEADER_KEY}")));
        assert!(!st.files.keys().any(|k| k.contains("root.md") || k.contains("projects") || k.contains("plan.md")));
        assert!(!st.files.keys().any(|k| k.contains(".ohmynote")));
    }

    let dev_b = TestDir::new("dav-e2ee-stream-b");
    let st_b = TestDir::new("dav-e2ee-stream-st-b");
    let mut cfg_b = cfg_a.clone();
    cfg_b.vault_path = dev_b.path().display().to_string();
    let rep_b = sync_multi(dev_b.path(), st_b.path(), &cfg_b, &secrets, &SyncRunOptions::default());
    assert!(rep_b.all_ok(), "{:?}", rep_b.results);
    assert_eq!(rep_b.results[0].outcome.as_ref().unwrap().summary.downloaded, 4);
    assert_eq!(dev_b.read("root.md"), b"# Root Note");
    assert_eq!(dev_b.read("projects/plan.md"), b"# Project Plan");
    assert_eq!(dev_b.read(".assets/pic.bin"), b"\x89PNG\r\n\x1a\nstream");
    assert_eq!(dev_b.read(".ohmynote/objects/ab/abcdef1234"), b"history-object-bytes");

    let rep_b2 = sync_multi(dev_b.path(), st_b.path(), &cfg_b, &secrets, &SyncRunOptions::default());
    assert!(rep_b2.all_ok(), "{:?}", rep_b2.results);
    let s_b2 = &rep_b2.results[0].outcome.as_ref().unwrap().summary;
    assert_eq!((s_b2.unchanged, s_b2.uploaded, s_b2.downloaded, s_b2.conflicts), (4, 0, 0, 0));

    dev_a.write("projects/plan.md", b"# Project Plan v2");
    let rep_a2 = sync_multi(dev_a.path(), st_a.path(), &cfg_a, &secrets, &SyncRunOptions::default());
    assert!(rep_a2.all_ok(), "{:?}", rep_a2.results);
    assert_eq!(rep_a2.results[0].outcome.as_ref().unwrap().summary.uploaded, 1);

    let rep_b3 = sync_multi(dev_b.path(), st_b.path(), &cfg_b, &secrets, &SyncRunOptions::default());
    assert!(rep_b3.all_ok(), "{:?}", rep_b3.results);
    assert_eq!(rep_b3.results[0].outcome.as_ref().unwrap().summary.downloaded, 1);
    assert_eq!(dev_b.read("projects/plan.md"), b"# Project Plan v2");
}

#[test]
fn streaming_binary_conflict_and_large_e2ee_webdav_sync_round_trip() {
    use fdl_core::remote::storage_sync::{
        EncryptionConfig, EncryptionMode, MultiSyncConfig, SecretStore, SyncDirection, SyncRunOptions, sync_multi,
    };

    let (dav_srv, _) = spawn_mock_webdav("/dav", "alice", "pw123", false);
    let secrets = SecretStore::memory();
    secrets.set_global_passphrase("big-bin-e2ee").unwrap();

    let dav_profile = SyncProfile {
        id: "bk-dav-big".into(),
        name: "WebDAV Big".into(),
        enabled: true,
        backend: BackendConfig::WebDav(WebDavConfig {
            url: format!("{}/dav/", dav_srv.url()),
            remote_path: "/Vault".into(),
            username: "alice".into(),
            password: "pw123".into(),
        }),
    };

    let dev_a = TestDir::new("dav-big-a");
    let st_a = TestDir::new("dav-big-st-a");
    let dev_b = TestDir::new("dav-big-b");
    let st_b = TestDir::new("dav-big-st-b");

    let blob_v1: Vec<u8> = (0..1_500_000).map(|i| (i % 251) as u8).collect();
    let blob_a2: Vec<u8> = (0..1_600_000).map(|i| ((i * 7 + 3) % 251) as u8).collect();
    let blob_b2: Vec<u8> = (0..1_400_000).map(|i| ((i * 11 + 5) % 251) as u8).collect();
    dev_a.write(".assets/archive.bin", &blob_v1);

    let make_cfg = |vault: &Path| MultiSyncConfig {
        version: fdl_core::remote::storage_sync::MULTI_CONFIG_VERSION,
        vault_path: vault.display().to_string(),
        settings: GlobalSyncSettings {
            direction: SyncDirection::Bidirectional,
            conflict: ConflictStrategy::SmartMerge,
            encryption: EncryptionConfig { mode: EncryptionMode::OmnE2ee, encrypt_filenames: true },
            protect_modify_percentage: 50,
            accurate_mtime: true,
            ..Default::default()
        },
        profiles: vec![dav_profile.clone()],
    };

    let cfg_a = make_cfg(dev_a.path());
    let cfg_b = make_cfg(dev_b.path());
    assert!(sync_multi(dev_a.path(), st_a.path(), &cfg_a, &secrets, &SyncRunOptions::default()).all_ok());
    assert!(sync_multi(dev_b.path(), st_b.path(), &cfg_b, &secrets, &SyncRunOptions::default()).all_ok());
    assert_eq!(dev_b.read(".assets/archive.bin"), blob_v1);

    dev_a.write(".assets/archive.bin", &blob_a2);
    dev_b.write(".assets/archive.bin", &blob_b2);
    assert!(sync_multi(dev_a.path(), st_a.path(), &cfg_a, &secrets, &SyncRunOptions::default()).all_ok());
    let rep_conflict = sync_multi(dev_b.path(), st_b.path(), &cfg_b, &secrets, &SyncRunOptions::default());
    assert!(rep_conflict.all_ok(), "{:?}", rep_conflict.results);
    assert_eq!(rep_conflict.results[0].outcome.as_ref().unwrap().summary.conflicts, 1);
    assert_eq!(dev_b.read(".assets/archive.bin"), blob_b2);

    let assets_entries: Vec<String> = std::fs::read_dir(dev_b.path().join(".assets"))
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .collect();
    assert!(!assets_entries.iter().any(|n| n.ends_with(".tmp")), "must not leave .tmp files: {assets_entries:?}");
    let conflict_file = assets_entries
        .iter()
        .find(|n| n.starts_with("archive.conflict-") && n.ends_with(".bin"))
        .expect("must create binary conflict copy");
    assert_eq!(dev_b.read(&format!(".assets/{conflict_file}")), blob_a2);
}
