use super::storage_sync::{
    HttpPool, HttpStreamResp, PRECONDITION_FAILED_MARKER, RemoteBackend, RemoteObject, encode_uri_path,
    encode_uri_segment, hex_lower, is_hex_len, is_weak_size_only_etag, md5_bytes, md5_file, md5_hex, normalize_etag,
    parse_http_date_ms, parse_rfc3339_ms, parse_url_origin, s3_multipart_etag_file, sha256_and_md5_file_range,
    sha256_hex, utc_parts,
};
use base64::Engine;
use hmac::{Hmac, Mac};
use quick_xml::Reader;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::HashSet;
use std::path::Path;

const MULTIPART_THRESHOLD: u64 = 32 * 1024 * 1024;
const MULTIPART_PART_SIZE: u64 = 8 * 1024 * 1024;
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct S3Config {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub prefix: String,
    pub access_key: String,
    pub secret_key: String,
    pub path_style: bool,
}

impl S3Config {
    pub fn validate(&self) -> Result<(), String> {
        parse_url_origin(&self.endpoint).map_err(|e| format!("invalid S3 endpoint: {e}"))?;
        let bucket = self.bucket.trim();
        if bucket.is_empty() {
            return Err("S3 bucket must not be empty".to_string());
        }
        if bucket.chars().any(|c| c.is_whitespace() || matches!(c, '/' | '\\' | '?' | '#')) {
            return Err("S3 bucket contains invalid characters".to_string());
        }
        let region = self.region.trim();
        if region.chars().any(|c| c.is_whitespace() || c == '/' || c == '\\') {
            return Err("S3 region contains invalid characters".to_string());
        }
        for seg in self.prefix.trim().split('/').filter(|s| !s.is_empty()) {
            if seg == "." || seg == ".." {
                return Err("S3 prefix must not contain '.' or '..' segments".to_string());
            }
        }
        if self.access_key.trim().is_empty() {
            return Err("S3 access key must not be empty".to_string());
        }
        if self.secret_key.trim().is_empty() {
            return Err("S3 secret key must not be empty".to_string());
        }
        Ok(())
    }

    pub fn normalized_prefix(&self) -> String {
        let p = self.prefix.trim().trim_matches('/');
        if p.is_empty() { String::new() } else { format!("{p}/") }
    }

    pub fn effective_region(&self) -> String {
        let r = self.region.trim();
        if r.is_empty() { "us-east-1".to_string() } else { r.to_string() }
    }
}

#[derive(Clone)]
pub struct S3Client {
    config: S3Config,
    scheme: String,
    authority: String,
    base_path: String,
    bucket: String,
    region: String,
    prefix: String,
    http: HttpPool,
}

impl S3Client {
    pub fn new(config: S3Config) -> Result<Self, String> {
        config.validate()?;
        let (scheme, authority, base_path) = parse_url_origin(&config.endpoint)?;
        let authority = strip_default_port(&scheme, &authority);
        let bucket = config.bucket.trim().to_string();
        let region = config.effective_region();
        let prefix = config.normalized_prefix();
        Ok(Self {
            config,
            scheme,
            authority,
            base_path,
            bucket,
            region,
            prefix,
            http: HttpPool::new(),
        })
    }

    pub fn config(&self) -> &S3Config {
        &self.config
    }

    fn host(&self) -> String {
        if self.config.path_style {
            self.authority.clone()
        } else {
            format!("{}.{}", self.bucket, self.authority)
        }
    }

    fn bucket_uri(&self) -> String {
        if self.config.path_style {
            format!("{}/{}", self.base_path, encode_uri_segment(&self.bucket))
        } else if self.base_path.is_empty() {
            "/".to_string()
        } else {
            self.base_path.clone()
        }
    }

    fn object_uri(&self, rel_path: &str) -> Result<String, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("S3 object key must not be empty".to_string());
        }
        let full_key = format!("{}{clean}", self.prefix);
        let encoded = encode_uri_path(&full_key);
        if self.config.path_style {
            Ok(format!("{}/{}/{encoded}", self.base_path, encode_uri_segment(&self.bucket)))
        } else {
            Ok(format!("{}/{encoded}", self.base_path))
        }
    }

    fn signed_send(
        &self,
        method: &str,
        canonical_uri: &str,
        query: &[(&str, &str)],
        body: Option<&[u8]>,
        extra_headers: &[(&str, &str)],
    ) -> Result<super::storage_sync::HttpResp, String> {
        let host = self.host();
        let payload = body.unwrap_or(&[]);
        let signed_extras: Vec<(&str, &str)> = extra_headers
            .iter()
            .copied()
            .filter(|(k, _)| {
                let lk = k.to_ascii_lowercase();
                lk.starts_with("x-amz-") || lk == "content-md5"
            })
            .collect();
        super::oauth::retry_transient(|| {
            let now = crate::time::now();
            let sig = sign_v4_with_headers(
                method,
                &host,
                canonical_uri,
                query,
                payload,
                &signed_extras,
                self.config.access_key.trim(),
                self.config.secret_key.trim(),
                &self.region,
                now,
            );
            let url = if sig.canonical_query.is_empty() {
                format!("{}://{host}{canonical_uri}", self.scheme)
            } else {
                format!("{}://{host}{canonical_uri}?{}", self.scheme, sig.canonical_query)
            };
            let mut headers: Vec<(&str, &str)> = vec![
                ("Host", &host),
                ("x-amz-date", &sig.amz_date),
                ("x-amz-content-sha256", &sig.payload_hash),
                ("Authorization", &sig.authorization),
            ];
            headers.extend_from_slice(extra_headers);
            self.http.send(method, &url, &headers, body)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn signed_send_file(
        &self,
        method: &str,
        canonical_uri: &str,
        query: &[(&str, &str)],
        src_path: &Path,
        offset: u64,
        len: u64,
        payload_hash: &str,
        extra_headers: &[(&str, &str)],
    ) -> Result<super::storage_sync::HttpResp, String> {
        let host = self.host();
        let signed_extras: Vec<(&str, &str)> = extra_headers
            .iter()
            .copied()
            .filter(|(k, _)| {
                let lk = k.to_ascii_lowercase();
                lk.starts_with("x-amz-") || lk == "content-md5"
            })
            .collect();
        super::oauth::retry_transient(|| {
            let now = crate::time::now();
            let sig = sign_v4_with_payload_hash(
                method,
                &host,
                canonical_uri,
                query,
                payload_hash,
                &signed_extras,
                self.config.access_key.trim(),
                self.config.secret_key.trim(),
                &self.region,
                now,
            );
            let url = if sig.canonical_query.is_empty() {
                format!("{}://{host}{canonical_uri}", self.scheme)
            } else {
                format!("{}://{host}{canonical_uri}?{}", self.scheme, sig.canonical_query)
            };
            let mut headers: Vec<(&str, &str)> = vec![
                ("Host", &host),
                ("x-amz-date", &sig.amz_date),
                ("x-amz-content-sha256", &sig.payload_hash),
                ("Authorization", &sig.authorization),
            ];
            headers.extend_from_slice(extra_headers);
            self.http.send_file(method, &url, &headers, src_path, offset, len, true)
        })
    }

    fn signed_download_to_file(&self, canonical_uri: &str, dest_path: &Path) -> Result<HttpStreamResp, String> {
        let host = self.host();
        super::oauth::retry_transient(|| {
            let now = crate::time::now();
            let sig = sign_v4_with_payload_hash(
                "GET",
                &host,
                canonical_uri,
                &[],
                EMPTY_SHA256,
                &[],
                self.config.access_key.trim(),
                self.config.secret_key.trim(),
                &self.region,
                now,
            );
            let url = format!("{}://{host}{canonical_uri}", self.scheme);
            let headers: Vec<(&str, &str)> = vec![
                ("Host", &host),
                ("x-amz-date", &sig.amz_date),
                ("x-amz-content-sha256", &sig.payload_hash),
                ("Authorization", &sig.authorization),
            ];
            self.http.download_to_file("GET", &url, &headers, true, dest_path)
        })
    }

    pub fn test_connection(&self) -> Result<(), String> {
        let uri = self.bucket_uri();
        let mut query = vec![("list-type", "2"), ("max-keys", "1")];
        if !self.prefix.is_empty() {
            query.push(("prefix", &self.prefix));
        }
        let resp = self.signed_send("GET", &uri, &query, None, &[])?;
        if resp.status == 200 {
            Ok(())
        } else {
            Err(s3_error("S3 connection test failed", resp.status, &resp.body))
        }
    }

    pub fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
        let uri = self.bucket_uri();
        let mut objects = Vec::new();
        let mut token: Option<String> = None;
        let mut seen_tokens: HashSet<String> = HashSet::new();

        loop {
            let mut query: Vec<(&str, &str)> = vec![("list-type", "2")];
            if !self.prefix.is_empty() {
                query.push(("prefix", &self.prefix));
            }
            if let Some(ref t) = token {
                query.push(("continuation-token", t.as_str()));
            }
            let resp = self.signed_send("GET", &uri, &query, None, &[])?;
            if resp.status != 200 {
                return Err(s3_error("S3 list objects failed", resp.status, &resp.body));
            }
            let page = parse_list_objects_v2(&resp.body)?;
            for item in page.objects {
                let rel = if self.prefix.is_empty() {
                    item.key
                } else if let Some(stripped) = item.key.strip_prefix(&self.prefix) {
                    stripped.to_string()
                } else {
                    continue;
                };
                if rel.is_empty() || rel.ends_with('/') { continue; }
                let mut etag = normalize_etag(&item.etag);
                if etag.is_empty() {
                    if !item.last_modified.trim().is_empty() {
                        etag = format!("lm:{}:{}", item.last_modified.trim(), item.size);
                    } else {
                        etag = format!("sz:{}", item.size);
                    }
                }
                let mtime_ms = parse_rfc3339_ms(&item.last_modified);
                objects.push(RemoteObject {
                    key: rel,
                    etag,
                    size: item.size,
                    mtime_ms,
                });
            }
            if !page.is_truncated { break; }
            let Some(next) = page.next_token.filter(|t| !t.is_empty()) else { break };
            if !seen_tokens.insert(next.clone()) { break; }
            token = Some(next);
        }

        objects.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(objects)
    }

    pub fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let uri = self.object_uri(rel_path)?;
        let resp = self.signed_send("GET", &uri, &[], None, &[])?;
        if resp.status == 200 {
            Ok(resp.body)
        } else {
            Err(s3_error(&format!("S3 download '{rel_path}' failed"), resp.status, &resp.body))
        }
    }

    pub fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        let uri = self.object_uri(rel_path)?;
        let resp = self.signed_download_to_file(&uri, dest_path)?;
        if resp.status == 200 {
            Ok(resp.bytes_written)
        } else {
            Err(s3_error(&format!("S3 download '{rel_path}' failed"), resp.status, &resp.error_body))
        }
    }

    pub fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> {
        self.put_object_with_mtime(rel_path, bytes, None)
    }

    pub fn put_object_from_file(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        self.put_object_from_file_with_limits(rel_path, src_path, mtime_ms, MULTIPART_THRESHOLD, MULTIPART_PART_SIZE, None)
    }

    fn put_object_from_file_with_limits(
        &self,
        rel_path: &str,
        src_path: &Path,
        mtime_ms: Option<u64>,
        multipart_threshold: u64,
        part_size: u64,
        expected_etag: Option<&str>,
    ) -> Result<Option<String>, String> {
        let uri = self.object_uri(rel_path)?;
        let total = std::fs::metadata(src_path)
            .map_err(|e| format!("stat upload file {}: {e}", src_path.display()))?
            .len();
        if total > multipart_threshold {
            match self.put_multipart_from_file(rel_path, &uri, src_path, total, mtime_ms, part_size.max(1), expected_etag) {
                Ok(etag) => return Ok(etag),
                Err(MultipartErr::Unsupported) => {}
                Err(MultipartErr::Fatal(e)) => return Err(e),
            }
        }
        self.put_single_from_file(rel_path, &uri, src_path, total, mtime_ms)
    }

    fn put_single_from_file(
        &self,
        rel_path: &str,
        uri: &str,
        src_path: &Path,
        total: u64,
        mtime_ms: Option<u64>,
    ) -> Result<Option<String>, String> {
        let (payload_sha256, expected_md5_hex, md5_raw) = sha256_and_md5_file_range(src_path, 0, total)
            .map_err(|e| format!("hash upload file {}: {e}", src_path.display()))?;
        let mtime_str = mtime_ms.map(|ms| ms.to_string());
        let content_md5 = base64::engine::general_purpose::STANDARD.encode(md5_raw);
        let mut extra: Vec<(&str, &str)> = vec![
            ("Content-Type", "application/octet-stream"),
            ("Content-MD5", content_md5.as_str()),
        ];
        if let Some(ref v) = mtime_str {
            extra.push(("x-amz-meta-mtime", v.as_str()));
        }
        let resp = self.signed_send_file("PUT", uri, &[], src_path, 0, total, &payload_sha256, &extra)?;
        if (200..300).contains(&resp.status) {
            if !is_non_md5_sse(&resp)
                && let Some(ref etag) = resp.etag
                && is_hex_len(etag, 32)
                && !etag.eq_ignore_ascii_case(&expected_md5_hex)
            {
                return Err(format!(
                    "S3 upload '{rel_path}' integrity check failed: remote ETag {etag} != expected MD5 {expected_md5_hex}"
                ));
            }
            Ok(resp.etag)
        } else {
            Err(s3_error(&format!("S3 upload '{rel_path}' failed"), resp.status, &resp.body))
        }
    }

    fn put_multipart_from_file(
        &self,
        rel_path: &str,
        uri: &str,
        src_path: &Path,
        total: u64,
        mtime_ms: Option<u64>,
        part_size: u64,
        expected_etag: Option<&str>,
    ) -> Result<Option<String>, MultipartErr> {
        let mtime_str = mtime_ms.map(|ms| ms.to_string());
        let mut init_extra: Vec<(&str, &str)> = vec![("Content-Type", "application/octet-stream")];
        if let Some(ref v) = mtime_str {
            init_extra.push(("x-amz-meta-mtime", v.as_str()));
        }
        let init_resp = self
            .signed_send("POST", uri, &[("uploads", "")], None, &init_extra)
            .map_err(MultipartErr::Fatal)?;
        if matches!(init_resp.status, 405 | 501) {
            return Err(MultipartErr::Unsupported);
        }
        if !(200..300).contains(&init_resp.status) {
            return Err(MultipartErr::Fatal(s3_error(
                &format!("S3 initiate multipart upload '{rel_path}' failed"),
                init_resp.status,
                &init_resp.body,
            )));
        }
        let upload_id = parse_s3_tag_xml(&init_resp.body, "UploadId")
            .filter(|s| !s.is_empty())
            .ok_or_else(|| MultipartErr::Fatal(format!("S3 initiate multipart upload '{rel_path}' missing UploadId")))?;

        let abort = |uid: &str| {
            let _ = self.signed_send("DELETE", uri, &[("uploadId", uid)], None, &[]);
        };

        let mut parts: Vec<(u32, String)> = Vec::new();
        let mut offset = 0u64;
        let mut part_num = 1u32;
        while offset < total {
            let part_len = part_size.min(total - offset);
            let (part_sha256, part_md5_hex, part_md5_raw) = match sha256_and_md5_file_range(src_path, offset, part_len) {
                Ok(v) => v,
                Err(e) => {
                    abort(&upload_id);
                    return Err(MultipartErr::Fatal(format!("hash upload part {part_num} of {}: {e}", src_path.display())));
                }
            };
            let content_md5 = base64::engine::general_purpose::STANDARD.encode(part_md5_raw);
            let pnum_str = part_num.to_string();
            let resp = match self.signed_send_file(
                "PUT",
                uri,
                &[("partNumber", pnum_str.as_str()), ("uploadId", upload_id.as_str())],
                src_path,
                offset,
                part_len,
                &part_sha256,
                &[("Content-MD5", content_md5.as_str())],
            ) {
                Ok(r) => r,
                Err(e) => {
                    abort(&upload_id);
                    return Err(MultipartErr::Fatal(e));
                }
            };
            if !(200..300).contains(&resp.status) {
                abort(&upload_id);
                return Err(MultipartErr::Fatal(s3_error(
                    &format!("S3 upload part {part_num} for '{rel_path}' failed"),
                    resp.status,
                    &resp.body,
                )));
            }
            let Some(part_etag) = resp.etag.clone().filter(|s| !s.is_empty()) else {
                abort(&upload_id);
                return Err(MultipartErr::Fatal(format!(
                    "S3 upload part {part_num} for '{rel_path}' missing ETag header"
                )));
            };
            if !is_non_md5_sse(&resp)
                && is_hex_len(&part_etag, 32)
                && !part_etag.eq_ignore_ascii_case(&part_md5_hex)
            {
                abort(&upload_id);
                return Err(MultipartErr::Fatal(format!(
                    "S3 upload part {part_num} for '{rel_path}' integrity check failed: remote ETag {part_etag} != expected MD5 {part_md5_hex}"
                )));
            }
            parts.push((part_num, part_etag));
            offset += part_len;
            part_num += 1;
        }

        let mut xml = String::from("<CompleteMultipartUpload>");
        for (n, etag) in &parts {
            xml.push_str("<Part><PartNumber>");
            xml.push_str(&n.to_string());
            xml.push_str("</PartNumber><ETag>&quot;");
            xml.push_str(etag);
            xml.push_str("&quot;</ETag></Part>");
        }
        xml.push_str("</CompleteMultipartUpload>");
        let cond_if_match = expected_etag
            .filter(|e| !e.is_empty() && !is_weak_size_only_etag(e))
            .map(|e| format!("\"{}\"", normalize_etag(e)));
        let mut comp_headers: Vec<(&str, &str)> = vec![("Content-Type", "application/xml")];
        if let Some(ref im) = cond_if_match {
            comp_headers.push(("If-Match", im.as_str()));
        }
        let mut comp = match self.signed_send(
            "POST",
            uri,
            &[("uploadId", upload_id.as_str())],
            Some(xml.as_bytes()),
            &comp_headers,
        ) {
            Ok(r) => r,
            Err(e) => {
                abort(&upload_id);
                return Err(MultipartErr::Fatal(e));
            }
        };
        if cond_if_match.is_some() && is_s3_precondition_status(comp.status, &comp.body) {
            abort(&upload_id);
            return Err(MultipartErr::Fatal(format!(
                "{PRECONDITION_FAILED_MARKER} S3 multipart '{rel_path}' modified concurrently (HTTP {})",
                comp.status
            )));
        }
        if cond_if_match.is_some() && matches!(comp.status, 400 | 501) {
            if let Some(exp) = expected_etag
                && let Err(e) = self.verify_head_etag(rel_path, uri, exp)
            {
                abort(&upload_id);
                return Err(MultipartErr::Fatal(e));
            }
            comp = match self.signed_send(
                "POST",
                uri,
                &[("uploadId", upload_id.as_str())],
                Some(xml.as_bytes()),
                &[("Content-Type", "application/xml")],
            ) {
                Ok(r) => r,
                Err(e) => {
                    abort(&upload_id);
                    return Err(MultipartErr::Fatal(e));
                }
            };
        }
        if !(200..300).contains(&comp.status) {
            abort(&upload_id);
            return Err(MultipartErr::Fatal(s3_error(
                &format!("S3 complete multipart upload '{rel_path}' failed"),
                comp.status,
                &comp.body,
            )));
        }
        let final_etag = parse_s3_tag_xml(&comp.body, "ETag")
            .map(|e| normalize_etag(&e))
            .filter(|s| !s.is_empty())
            .or(comp.etag);
        Ok(final_etag)
    }

    pub fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        let uri = self.object_uri(rel_path)?;
        let mtime_str = mtime_ms.map(|ms| ms.to_string());
        let content_md5 = base64::engine::general_purpose::STANDARD.encode(md5_bytes(bytes));
        let mut extra: Vec<(&str, &str)> = vec![
            ("Content-Type", "application/octet-stream"),
            ("Content-MD5", content_md5.as_str()),
        ];
        if let Some(ref v) = mtime_str {
            extra.push(("x-amz-meta-mtime", v.as_str()));
        }
        let resp = self.signed_send("PUT", &uri, &[], Some(bytes), &extra)?;
        if (200..300).contains(&resp.status) {
            if !is_non_md5_sse(&resp)
                && let Some(ref etag) = resp.etag
                && is_hex_len(etag, 32)
            {
                let expected = md5_hex(bytes);
                if !etag.eq_ignore_ascii_case(&expected) {
                    return Err(format!(
                        "S3 upload '{rel_path}' integrity check failed: remote ETag {etag} != expected MD5 {expected}"
                    ));
                }
            }
            Ok(resp.etag)
        } else {
            Err(s3_error(&format!("S3 upload '{rel_path}' failed"), resp.status, &resp.body))
        }
    }

    pub fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> {
        let uri = self.object_uri(rel_path)?;
        let resp = self.signed_send("HEAD", &uri, &[], None, &[])?;
        if resp.status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&resp.status) {
            return Err(s3_error(&format!("S3 head '{rel_path}' failed"), resp.status, &resp.body));
        }
        if let Some(raw) = resp.header("x-amz-meta-mtime")
            && let Ok(val) = raw.trim().parse::<u64>()
        {
            return Ok(Some(if val < 10_000_000_000 { val.saturating_mul(1000) } else { val }));
        }
        Ok(resp.header("last-modified").and_then(parse_http_date_ms))
    }

    pub fn delete_object(&self, rel_path: &str) -> Result<(), String> {
        self.delete_object_if_match(rel_path, None)
    }

    fn verify_head_etag(&self, rel_path: &str, uri: &str, expected_etag: &str) -> Result<bool, String> {
        let exp = normalize_etag(expected_etag);
        if exp.is_empty() || is_weak_size_only_etag(&exp) {
            return Ok(true);
        }
        let head = self.signed_send("HEAD", uri, &[], None, &[])?;
        if head.status == 404 {
            return Ok(false);
        }
        if matches!(head.status, 405 | 501) {
            return Ok(true);
        }
        if !(200..300).contains(&head.status) {
            return Err(s3_error(&format!("S3 head '{rel_path}' failed"), head.status, &head.body));
        }
        if let Some(cur) = head.etag {
            let cur_norm = normalize_etag(&cur);
            if !cur_norm.is_empty() && !cur_norm.eq_ignore_ascii_case(&exp) {
                return Err(format!(
                    "{PRECONDITION_FAILED_MARKER} S3 '{rel_path}' modified concurrently (expected {exp}, found {cur_norm})"
                ));
            }
        }
        Ok(true)
    }

    pub fn put_object_from_file_if_match(
        &self,
        rel_path: &str,
        src_path: &Path,
        mtime_ms: Option<u64>,
        expected_etag: Option<&str>,
    ) -> Result<Option<String>, String> {
        if let Some(exp) = expected_etag.filter(|e| !e.is_empty() && !is_weak_size_only_etag(e)) {
            let uri = self.object_uri(rel_path)?;
            if self.verify_head_etag(rel_path, &uri, exp)? {
                let total = std::fs::metadata(src_path)
                    .map_err(|e| format!("stat upload file {}: {e}", src_path.display()))?
                    .len();
                if total <= MULTIPART_THRESHOLD {
                    let (payload_sha256, expected_md5_hex, md5_raw) = sha256_and_md5_file_range(src_path, 0, total)
                        .map_err(|e| format!("hash upload file {}: {e}", src_path.display()))?;
                    let mtime_str = mtime_ms.map(|ms| ms.to_string());
                    let content_md5 = base64::engine::general_purpose::STANDARD.encode(md5_raw);
                    let if_match = format!("\"{}\"", normalize_etag(exp));
                    let mut extra: Vec<(&str, &str)> = vec![
                        ("Content-Type", "application/octet-stream"),
                        ("Content-MD5", content_md5.as_str()),
                        ("If-Match", if_match.as_str()),
                    ];
                    if let Some(ref v) = mtime_str {
                        extra.push(("x-amz-meta-mtime", v.as_str()));
                    }
                    let resp = self.signed_send_file("PUT", &uri, &[], src_path, 0, total, &payload_sha256, &extra)?;
                    if (200..300).contains(&resp.status) {
                        if !is_non_md5_sse(&resp)
                            && let Some(ref etag) = resp.etag
                            && is_hex_len(etag, 32)
                            && !etag.eq_ignore_ascii_case(&expected_md5_hex)
                        {
                            return Err(format!(
                                "S3 upload '{rel_path}' integrity check failed: remote ETag {etag} != expected MD5 {expected_md5_hex}"
                            ));
                        }
                        return Ok(resp.etag);
                    }
                    if is_s3_precondition_status(resp.status, &resp.body) {
                        return Err(format!(
                            "{PRECONDITION_FAILED_MARKER} S3 '{rel_path}' modified concurrently (HTTP {})",
                            resp.status
                        ));
                    }
                    if !matches!(resp.status, 400 | 501) {
                        return Err(s3_error(&format!("S3 upload '{rel_path}' failed"), resp.status, &resp.body));
                    }
                } else {
                    return self.put_object_from_file_with_limits(
                        rel_path,
                        src_path,
                        mtime_ms,
                        MULTIPART_THRESHOLD,
                        MULTIPART_PART_SIZE,
                        Some(exp),
                    );
                }
            }
        }
        self.put_object_from_file(rel_path, src_path, mtime_ms)
    }

    pub fn put_object_with_mtime_if_match(
        &self,
        rel_path: &str,
        bytes: &[u8],
        mtime_ms: Option<u64>,
        expected_etag: Option<&str>,
    ) -> Result<Option<String>, String> {
        if let Some(exp) = expected_etag.filter(|e| !e.is_empty() && !is_weak_size_only_etag(e)) {
            let uri = self.object_uri(rel_path)?;
            if self.verify_head_etag(rel_path, &uri, exp)? {
                let mtime_str = mtime_ms.map(|ms| ms.to_string());
                let content_md5 = base64::engine::general_purpose::STANDARD.encode(md5_bytes(bytes));
                let if_match = format!("\"{}\"", normalize_etag(exp));
                let mut extra: Vec<(&str, &str)> = vec![
                    ("Content-Type", "application/octet-stream"),
                    ("Content-MD5", content_md5.as_str()),
                    ("If-Match", if_match.as_str()),
                ];
                if let Some(ref v) = mtime_str {
                    extra.push(("x-amz-meta-mtime", v.as_str()));
                }
                let resp = self.signed_send("PUT", &uri, &[], Some(bytes), &extra)?;
                if (200..300).contains(&resp.status) {
                    if !is_non_md5_sse(&resp)
                        && let Some(ref etag) = resp.etag
                        && is_hex_len(etag, 32)
                    {
                        let expected = md5_hex(bytes);
                        if !etag.eq_ignore_ascii_case(&expected) {
                            return Err(format!(
                                "S3 upload '{rel_path}' integrity check failed: remote ETag {etag} != expected MD5 {expected}"
                            ));
                        }
                    }
                    return Ok(resp.etag);
                }
                if is_s3_precondition_status(resp.status, &resp.body) {
                    return Err(format!(
                        "{PRECONDITION_FAILED_MARKER} S3 '{rel_path}' modified concurrently (HTTP {})",
                        resp.status
                    ));
                }
                if !matches!(resp.status, 400 | 501) {
                    return Err(s3_error(&format!("S3 upload '{rel_path}' failed"), resp.status, &resp.body));
                }
            }
        }
        self.put_object_with_mtime(rel_path, bytes, mtime_ms)
    }

    pub fn delete_object_if_match(&self, rel_path: &str, expected_etag: Option<&str>) -> Result<(), String> {
        let uri = self.object_uri(rel_path)?;
        if let Some(exp) = expected_etag.filter(|e| !e.is_empty() && !is_weak_size_only_etag(e)) {
            if !self.verify_head_etag(rel_path, &uri, exp)? {
                return Ok(());
            }
            let if_match = format!("\"{}\"", normalize_etag(exp));
            let resp = self.signed_send("DELETE", &uri, &[], None, &[("If-Match", if_match.as_str())])?;
            if (200..300).contains(&resp.status) || resp.status == 404 {
                return Ok(());
            }
            if is_s3_precondition_status(resp.status, &resp.body) {
                return Err(format!(
                    "{PRECONDITION_FAILED_MARKER} S3 '{rel_path}' modified concurrently (HTTP {})",
                    resp.status
                ));
            }
            if !matches!(resp.status, 400 | 501) {
                return Err(s3_error(&format!("S3 delete '{rel_path}' failed"), resp.status, &resp.body));
            }
        }
        let resp = self.signed_send("DELETE", &uri, &[], None, &[])?;
        if (200..300).contains(&resp.status) || resp.status == 404 {
            Ok(())
        } else {
            Err(s3_error(&format!("S3 delete '{rel_path}' failed"), resp.status, &resp.body))
        }
    }
}

impl RemoteBackend for S3Client {
    fn test_connection(&self) -> Result<(), String> { S3Client::test_connection(self) }
    fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { S3Client::list_objects(self) }
    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> { S3Client::get_object(self, rel_path) }
    fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        S3Client::get_object_to_file(self, rel_path, dest_path)
    }
    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> { S3Client::put_object(self, rel_path, bytes) }
    fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> { S3Client::put_object_with_mtime(self, rel_path, bytes, mtime_ms) }
    fn put_object_with_mtime_if_match(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>, expected_etag: Option<&str>) -> Result<Option<String>, String> {
        S3Client::put_object_with_mtime_if_match(self, rel_path, bytes, mtime_ms, expected_etag)
    }
    fn put_object_from_file(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        S3Client::put_object_from_file(self, rel_path, src_path, mtime_ms)
    }
    fn put_object_from_file_if_match(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>, expected_etag: Option<&str>) -> Result<Option<String>, String> {
        S3Client::put_object_from_file_if_match(self, rel_path, src_path, mtime_ms, expected_etag)
    }
    fn delete_object(&self, rel_path: &str) -> Result<(), String> { S3Client::delete_object(self, rel_path) }
    fn delete_object_if_match(&self, rel_path: &str, expected_etag: Option<&str>) -> Result<(), String> {
        S3Client::delete_object_if_match(self, rel_path, expected_etag)
    }
    fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> { S3Client::head_mtime(self, rel_path) }
    fn remote_content_matches(&self, obj: &RemoteObject, local_bytes: &[u8], local_sha256: &str) -> Option<bool> {
        if obj.size != local_bytes.len() as u64 {
            return Some(false);
        }
        let etag = normalize_etag(&obj.etag);
        if is_hex_len(&etag, 32) {
            return etag.eq_ignore_ascii_case(&md5_hex(local_bytes)).then_some(true);
        }
        if is_hex_len(&etag, 64) {
            return etag.eq_ignore_ascii_case(local_sha256).then_some(true);
        }
        None
    }
    fn remote_content_matches_file(&self, obj: &RemoteObject, local_path: &Path, local_size: u64, local_sha256: &str) -> Option<bool> {
        if obj.size != local_size {
            return Some(false);
        }
        let etag = normalize_etag(&obj.etag);
        if is_hex_len(&etag, 32)
            && let Ok((local_md5, _, sz)) = md5_file(local_path)
            && sz == local_size
        {
            return etag.eq_ignore_ascii_case(&local_md5).then_some(true);
        }
        if is_hex_len(&etag, 64) {
            return etag.eq_ignore_ascii_case(local_sha256).then_some(true);
        }
        if let Some((hex_part, count_str)) = etag.split_once('-')
            && is_hex_len(hex_part, 32)
            && let Ok(expected_parts) = count_str.parse::<u32>()
            && expected_parts >= 1
        {
            const CANDIDATE_PART_SIZES: [u64; 5] = [
                MULTIPART_PART_SIZE,
                5 * 1024 * 1024,
                16 * 1024 * 1024,
                32 * 1024 * 1024,
                64 * 1024 * 1024,
            ];
            for ps in CANDIDATE_PART_SIZES {
                let expected_for_ps = if local_size == 0 { 1 } else { local_size.div_ceil(ps) };
                if expected_for_ps == expected_parts as u64
                    && let Ok((mp_etag, _)) = s3_multipart_etag_file(local_path, ps)
                    && mp_etag.eq_ignore_ascii_case(&etag)
                {
                    return Some(true);
                }
            }
        }
        None
    }
}

enum MultipartErr {
    Unsupported,
    Fatal(String),
}

fn parse_s3_tag_xml(xml: &[u8], want_tag: &str) -> Option<String> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut in_tag = false;
    let mut val = String::new();
    loop {
        buf.clear();
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                if local_name(e.name().as_ref()) == want_tag.as_bytes() {
                    in_tag = true;
                    val.clear();
                }
            }
            Ok(Event::Text(t)) if in_tag => {
                if let Ok(s) = t.unescape() {
                    val.push_str(&s);
                }
            }
            Ok(Event::CData(t)) if in_tag => {
                val.push_str(&String::from_utf8_lossy(&t.into_inner()));
            }
            Ok(Event::End(e)) if in_tag && local_name(e.name().as_ref()) == want_tag.as_bytes() => {
                return Some(val.trim().to_string());
            }
            Ok(Event::Eof) | Err(_) => return None,
            _ => {}
        }
    }
}

fn is_non_md5_sse(resp: &super::storage_sync::HttpResp) -> bool {
    let kms = resp
        .header("x-amz-server-side-encryption")
        .is_some_and(|v| v.trim().to_ascii_lowercase().starts_with("aws:kms"));
    let sse_c = resp
        .header("x-amz-server-side-encryption-customer-algorithm")
        .is_some_and(|v| !v.trim().is_empty());
    kms || sse_c
}

struct SigV4Output {
    amz_date: String,
    payload_hash: String,
    canonical_query: String,
    authorization: String,
}

#[cfg(test)]
fn sign_v4(
    method: &str,
    host: &str,
    canonical_uri: &str,
    query: &[(&str, &str)],
    payload: &[u8],
    access_key: &str,
    secret_key: &str,
    region: &str,
    now_secs: u64,
) -> SigV4Output {
    sign_v4_with_headers(method, host, canonical_uri, query, payload, &[], access_key, secret_key, region, now_secs)
}

#[allow(clippy::too_many_arguments)]
fn sign_v4_with_headers(
    method: &str,
    host: &str,
    canonical_uri: &str,
    query: &[(&str, &str)],
    payload: &[u8],
    extra_signed: &[(&str, &str)],
    access_key: &str,
    secret_key: &str,
    region: &str,
    now_secs: u64,
) -> SigV4Output {
    let payload_hash = sha256_hex(payload);
    sign_v4_with_payload_hash(
        method,
        host,
        canonical_uri,
        query,
        &payload_hash,
        extra_signed,
        access_key,
        secret_key,
        region,
        now_secs,
    )
}

#[allow(clippy::too_many_arguments)]
fn sign_v4_with_payload_hash(
    method: &str,
    host: &str,
    canonical_uri: &str,
    query: &[(&str, &str)],
    payload_hash: &str,
    extra_signed: &[(&str, &str)],
    access_key: &str,
    secret_key: &str,
    region: &str,
    now_secs: u64,
) -> SigV4Output {
    let (y, m, d, h, mi, s) = utc_parts(now_secs);
    let date_stamp = format!("{y:04}{m:02}{d:02}");
    let amz_date = format!("{date_stamp}T{h:02}{mi:02}{s:02}Z");
    let payload_hash = payload_hash.to_string();

    let mut encoded_query: Vec<(String, String)> = query
        .iter()
        .map(|(k, v)| (encode_uri_segment(k), encode_uri_segment(v)))
        .collect();
    encoded_query.sort();
    let canonical_query = encoded_query
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");

    let mut signed_pairs: Vec<(String, String)> = vec![
        ("host".to_string(), host.trim().to_ascii_lowercase()),
        ("x-amz-content-sha256".to_string(), payload_hash.clone()),
        ("x-amz-date".to_string(), amz_date.clone()),
    ];
    for (k, v) in extra_signed {
        let lk = k.trim().to_ascii_lowercase();
        if !matches!(lk.as_str(), "host" | "x-amz-content-sha256" | "x-amz-date") {
            signed_pairs.push((lk, v.trim().to_string()));
        }
    }
    signed_pairs.sort_by(|a, b| a.0.cmp(&b.0));
    let mut canonical_headers = String::new();
    let mut header_names = Vec::with_capacity(signed_pairs.len());
    for (k, v) in &signed_pairs {
        canonical_headers.push_str(k);
        canonical_headers.push(':');
        canonical_headers.push_str(v);
        canonical_headers.push('\n');
        header_names.push(k.as_str());
    }
    let signed_headers = header_names.join(";");
    let canonical_request = format!(
        "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );

    let credential_scope = format!("{date_stamp}/{region}/s3/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{credential_scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );

    let k_secret = format!("AWS4{secret_key}");
    let k_date = hmac_sha256(k_secret.as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex_lower(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}"
    );
    SigV4Output {
        amz_date,
        payload_hash,
        canonical_query,
        authorization,
    }
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

fn strip_default_port(scheme: &str, authority: &str) -> String {
    if scheme == "http" && let Some(h) = authority.strip_suffix(":80") {
        return h.to_string();
    }
    if scheme == "https" && let Some(h) = authority.strip_suffix(":443") {
        return h.to_string();
    }
    authority.to_string()
}

struct ListItem {
    key: String,
    etag: String,
    last_modified: String,
    size: u64,
}

struct ListPage {
    objects: Vec<ListItem>,
    is_truncated: bool,
    next_token: Option<String>,
}

fn local_name(raw: &[u8]) -> &[u8] {
    raw.rsplit(|&b| b == b':').next().unwrap_or(raw)
}

fn parse_list_objects_v2(xml: &[u8]) -> Result<ListPage, String> {
    let text = String::from_utf8_lossy(xml);
    let mut reader = Reader::from_str(&text);
    reader.config_mut().trim_text(false);

    let mut page = ListPage {
        objects: Vec::new(),
        is_truncated: false,
        next_token: None,
    };

    let mut in_contents = false;
    let mut cur_tag = String::new();
    let mut text_buf = String::new();
    let mut key = String::new();
    let mut etag = String::new();
    let mut last_modified = String::new();
    let mut size: u64 = 0;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(local_name(e.name().as_ref())).into_owned();
                if name == "Contents" {
                    in_contents = true;
                    key.clear();
                    etag.clear();
                    last_modified.clear();
                    size = 0;
                } else {
                    cur_tag = name;
                    text_buf.clear();
                }
            }
            Ok(Event::Text(t)) => {
                if !cur_tag.is_empty() {
                    let s = t.unescape().map_err(|e| format!("parse S3 XML text: {e}"))?;
                    text_buf.push_str(&s);
                }
            }
            Ok(Event::CData(t)) => {
                if !cur_tag.is_empty() {
                    text_buf.push_str(&String::from_utf8_lossy(&t.into_inner()));
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(local_name(e.name().as_ref())).into_owned();
                if name == "Contents" {
                    if !key.is_empty() {
                        page.objects.push(ListItem {
                            key: std::mem::take(&mut key),
                            etag: std::mem::take(&mut etag),
                            last_modified: std::mem::take(&mut last_modified),
                            size,
                        });
                    }
                    in_contents = false;
                } else if name == cur_tag {
                    if in_contents {
                        match name.as_str() {
                            "Key" => key = std::mem::take(&mut text_buf),
                            "ETag" => etag = std::mem::take(&mut text_buf),
                            "LastModified" => last_modified = std::mem::take(&mut text_buf),
                            "Size" => size = text_buf.trim().parse().unwrap_or(0),
                            _ => {}
                        }
                    } else {
                        match name.as_str() {
                            "IsTruncated" => page.is_truncated = text_buf.trim().eq_ignore_ascii_case("true"),
                            "NextContinuationToken" => page.next_token = Some(text_buf.trim().to_string()),
                            _ => {}
                        }
                    }
                    cur_tag.clear();
                    text_buf.clear();
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("parse S3 ListObjectsV2 XML: {e}")),
            _ => {}
        }
    }

    Ok(page)
}

fn is_s3_precondition_status(status: u16, body: &[u8]) -> bool {
    if status == 412 {
        return true;
    }
    if status == 409 {
        let code = parse_s3_tag_xml(body, "Code").unwrap_or_default();
        return matches!(code.as_str(), "ConditionalRequestConflict" | "PreconditionFailed");
    }
    false
}

fn s3_error(action: &str, status: u16, body: &[u8]) -> String {
    let (code, message) = parse_s3_error_xml(body);
    match (status, code.as_deref(), message.as_deref()) {
        (401 | 403, Some(c), Some(m)) => format!("{action} (HTTP {status} {c}): {m}"),
        (401 | 403, Some(c), None) => format!("{action} (HTTP {status} {c}): authentication or permissions failed"),
        (401 | 403, None, _) => format!("{action} (HTTP {status}): authentication failed, check access key, secret key, region, and bucket permissions"),
        (404, Some(c), Some(m)) => format!("{action} (HTTP 404 {c}): {m}"),
        (404, _, _) => format!("{action} (HTTP 404): bucket or object not found"),
        (_, Some(c), Some(m)) => format!("{action} (HTTP {status} {c}): {m}"),
        (_, Some(c), None) => format!("{action} (HTTP {status} {c})"),
        _ => format!("{action} (HTTP {status})"),
    }
}

fn parse_s3_error_xml(xml: &[u8]) -> (Option<String>, Option<String>) {
    if xml.is_empty() { return (None, None); }
    let text = String::from_utf8_lossy(xml);
    let mut reader = Reader::from_str(&text);
    let mut cur = String::new();
    let mut buf = String::new();
    let mut code = None;
    let mut message = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                cur = String::from_utf8_lossy(local_name(e.name().as_ref())).into_owned();
                buf.clear();
            }
            Ok(Event::Text(t)) => {
                if matches!(cur.as_str(), "Code" | "Message")
                    && let Ok(s) = t.unescape()
                {
                    buf.push_str(&s);
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(local_name(e.name().as_ref())).into_owned();
                if name == cur {
                    let val = buf.trim().to_string();
                    if !val.is_empty() {
                        if name == "Code" {
                            code = Some(val);
                        } else if name == "Message" {
                            message = Some(val);
                        }
                    }
                    cur.clear();
                    buf.clear();
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    (code, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sigv4_matches_aws_list_objects_test_vector() {
        let sig = sign_v4(
            "GET",
            "examplebucket.s3.amazonaws.com",
            "/",
            &[("prefix", "J"), ("max-keys", "2")],
            b"",
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "us-east-1",
            1_369_353_600,
        );
        assert_eq!(sig.amz_date, "20130524T000000Z");
        assert_eq!(sig.canonical_query, "max-keys=2&prefix=J");
        assert_eq!(
            sig.authorization,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"
        );
    }

    #[test]
    fn parse_list_v2_xml_with_entities_and_pagination() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
  <Name>my-bucket</Name>
  <IsTruncated>true</IsTruncated>
  <NextContinuationToken>tok-2</NextContinuationToken>
  <Contents>
    <Key>notes/A &amp; B 笔记.md</Key>
    <ETag>&quot;d41d8cd98f00b204e9800998ecf8427e&quot;</ETag>
    <Size>128</Size>
  </Contents>
</ListBucketResult>"#;
        let page = parse_list_objects_v2(xml.as_bytes()).unwrap();
        assert!(page.is_truncated);
        assert_eq!(page.next_token.as_deref(), Some("tok-2"));
        assert_eq!(page.objects.len(), 1);
        assert_eq!(page.objects[0].key, "notes/A & B 笔记.md");
        assert_eq!(normalize_etag(&page.objects[0].etag), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(page.objects[0].size, 128);
    }

    #[test]
    fn config_validation_rejects_missing_fields() {
        assert!(S3Config::default().validate().is_err());
        let ok = S3Config {
            endpoint: "http://127.0.0.1:9000".into(),
            bucket: "notes".into(),
            region: String::new(),
            prefix: "/my/vault/".into(),
            access_key: "ak".into(),
            secret_key: "sk".into(),
            path_style: true,
        };
        assert!(ok.validate().is_ok());
        assert_eq!(ok.normalized_prefix(), "my/vault/");
        assert_eq!(ok.effective_region(), "us-east-1");
    }

    #[test]
    fn sigv4_signs_x_amz_meta_mtime_in_sorted_order() {
        let sig = sign_v4_with_headers(
            "PUT",
            "examplebucket.s3.amazonaws.com",
            "/note.md",
            &[],
            b"hello",
            &[("x-amz-meta-mtime", "1700000000123")],
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "us-east-1",
            1_369_353_600,
        );
        assert!(sig.authorization.contains("SignedHeaders=host;x-amz-content-sha256;x-amz-date;x-amz-meta-mtime"));
    }

    #[test]
    fn s3_multipart_file_upload_and_streaming_download_round_trip() {
        use super::super::oauth::mock_http::{MockResp, MockServer};
        use std::collections::BTreeMap;
        use std::sync::{Arc, Mutex};

        let parts_store: Arc<Mutex<BTreeMap<u32, Vec<u8>>>> = Arc::new(Mutex::new(BTreeMap::new()));
        let objects: Arc<Mutex<BTreeMap<String, Vec<u8>>>> = Arc::new(Mutex::new(BTreeMap::new()));
        let aborted: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let reject_part2 = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let unsupported_mp = Arc::new(std::sync::atomic::AtomicBool::new(false));

        let (ps, ob, ab, rp2, ump) = (
            parts_store.clone(),
            objects.clone(),
            aborted.clone(),
            reject_part2.clone(),
            unsupported_mp.clone(),
        );
        let server = MockServer::start(move |req| {
            let path = req.path().to_string();
            let q = req.query().to_string();
            match req.method.as_str() {
                "POST" if q.contains("uploads") => {
                    if ump.load(std::sync::atomic::Ordering::SeqCst) {
                        return MockResp::empty(501);
                    }
                    ps.lock().unwrap().clear();
                    MockResp::bytes(
                        200,
                        b"<InitiateMultipartUploadResult><UploadId>up-123</UploadId></InitiateMultipartUploadResult>".to_vec(),
                    )
                }
                "PUT" if q.contains("uploadId=up-123") => {
                    let pn: u32 = q
                        .split('&')
                        .find_map(|kv| kv.strip_prefix("partNumber="))
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    if pn == 2 && rp2.load(std::sync::atomic::Ordering::SeqCst) {
                        return MockResp::empty(400);
                    }
                    let expected_md5 = base64::engine::general_purpose::STANDARD.encode(md5_bytes(&req.body));
                    assert_eq!(req.header("content-md5"), Some(expected_md5.as_str()));
                    let etag = md5_hex(&req.body);
                    ps.lock().unwrap().insert(pn, req.body);
                    MockResp::empty(200).with_header("ETag", format!("\"{etag}\""))
                }
                "POST" if q.contains("uploadId=up-123") => {
                    let mut combined = Vec::new();
                    for chunk in ps.lock().unwrap().values() {
                        combined.extend_from_slice(chunk);
                    }
                    let count = ps.lock().unwrap().len();
                    ob.lock().unwrap().insert(path, combined);
                    let body = format!("<CompleteMultipartUploadResult><ETag>\"deadbeef-{count}\"</ETag></CompleteMultipartUploadResult>");
                    MockResp::bytes(200, body.into_bytes())
                }
                "DELETE" if q.contains("uploadId=") => {
                    ab.lock().unwrap().push(q);
                    MockResp::empty(204)
                }
                "PUT" => {
                    let etag = md5_hex(&req.body);
                    ob.lock().unwrap().insert(path, req.body);
                    MockResp::empty(200).with_header("ETag", format!("\"{etag}\""))
                }
                "GET" => match ob.lock().unwrap().get(&path) {
                    Some(b) => MockResp::bytes(200, b.clone()),
                    None => MockResp::empty(404),
                },
                _ => MockResp::empty(405),
            }
        });

        let client = S3Client::new(S3Config {
            endpoint: server.base_url(),
            bucket: "bkt".into(),
            region: "us-east-1".into(),
            prefix: "p".into(),
            access_key: "AK".into(),
            secret_key: "SK".into(),
            path_style: true,
        })
        .unwrap();

        let dir = std::env::temp_dir().join(format!("omn-s3-mp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("big.bin");
        let dst = dir.join("big-dl.bin");
        let payload: Vec<u8> = (0..180_000).map(|i| (i % 239) as u8).collect();
        std::fs::write(&src, &payload).unwrap();

        let etag = client
            .put_object_from_file_with_limits(".assets/big.bin", &src, Some(1_700_000_000_000), 64 * 1024, 64 * 1024, None)
            .unwrap();
        assert_eq!(etag.as_deref(), Some("deadbeef-3"));
        assert_eq!(parts_store.lock().unwrap().len(), 3);

        let dl_sz = client.get_object_to_file(".assets/big.bin", &dst).unwrap();
        assert_eq!(dl_sz, payload.len() as u64);
        assert_eq!(std::fs::read(&dst).unwrap(), payload);

        reject_part2.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(client.put_object_from_file_with_limits(".assets/fail.bin", &src, None, 64 * 1024, 64 * 1024, None).is_err());
        assert_eq!(aborted.lock().unwrap().len(), 1);
        reject_part2.store(false, std::sync::atomic::Ordering::SeqCst);

        unsupported_mp.store(true, std::sync::atomic::Ordering::SeqCst);
        let fallback_etag = client
            .put_object_from_file_with_limits(".assets/fallback.bin", &src, None, 64 * 1024, 64 * 1024, None)
            .unwrap();
        assert_eq!(fallback_etag.as_deref(), Some(md5_hex(&payload).as_str()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn s3_multipart_complete_enforces_if_match_and_aborts_on_412() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let saw_if_match = Arc::new(AtomicBool::new(false));
        let saw_abort = Arc::new(AtomicBool::new(false));
        let sim = saw_if_match.clone();
        let sab = saw_abort.clone();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming().take(5) {
                let Ok(mut s) = stream else { break };
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let mut hdr_end = None;
                let mut clen = 0usize;
                loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    if n == 0 { break; }
                    raw.extend_from_slice(&buf[..n]);
                    if hdr_end.is_none()
                        && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        hdr_end = Some(pos + 4);
                        let hdr_s = String::from_utf8_lossy(&raw[..pos]);
                        for line in hdr_s.lines().skip(1) {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                clen = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(he) = hdr_end && raw.len() >= he + clen { break; }
                }
                let he = hdr_end.unwrap_or(raw.len());
                let hdr_s = String::from_utf8_lossy(&raw[..he]).to_string();
                let first = hdr_s.lines().next().unwrap_or("");
                let resp = if first.starts_with("POST ") && first.contains("uploads") {
                    let xml = "<InitiateMultipartUploadResult><UploadId>up-cond</UploadId></InitiateMultipartUploadResult>";
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{xml}", xml.len())
                } else if first.starts_with("PUT ") && first.contains("partNumber=") {
                    let part_md5 = md5_hex(&raw[he..he + clen]);
                    format!("HTTP/1.1 200 OK\r\nETag: \"{part_md5}\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                } else if first.starts_with("POST ") && first.contains("uploadId=up-cond") {
                    if hdr_s.to_ascii_lowercase().contains("if-match: \"old-etag\"") {
                        sim.store(true, Ordering::SeqCst);
                    }
                    "HTTP/1.1 412 Precondition Failed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                } else if first.starts_with("DELETE ") && first.contains("uploadId=up-cond") {
                    sab.store(true, Ordering::SeqCst);
                    "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                } else {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                };
                let _ = s.write_all(resp.as_bytes());
                let _ = s.flush();
            }
        });

        let client = S3Client::new(S3Config {
            endpoint: format!("http://127.0.0.1:{port}"),
            bucket: "bkt".into(),
            region: "us-east-1".into(),
            access_key: "ak".into(),
            secret_key: "sk".into(),
            prefix: String::new(),
            path_style: true,
        })
        .unwrap();

        let dir = std::env::temp_dir().join(format!("omn-s3-mp-cond-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("big.bin");
        std::fs::write(&src, vec![b'z'; 100_000]).unwrap();

        let err = client
            .put_object_from_file_with_limits("big.bin", &src, None, 64 * 1024, 64 * 1024, Some("old-etag"))
            .unwrap_err();
        assert!(err.contains(PRECONDITION_FAILED_MARKER), "got: {err}");
        assert!(saw_if_match.load(Ordering::SeqCst));
        assert!(saw_abort.load(Ordering::SeqCst));
        let _ = handle.join();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
