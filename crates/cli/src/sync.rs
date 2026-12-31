use std::path::Path;

use fdl_core::remote::Error;
use fdl_core::remote::cloud::api::{FileVersion, Library};
use fdl_core::remote::cloud::deploy::{self, Options, Step, Storage};
use fdl_core::remote::cloud::local::{self, Api, Connection, Home, Link, Run};
use fdl_core::remote::cloud::api;
use fdl_core::remote::cloud::status::{AccountState, CloudStatus, FolderSync, OwnServer, Phase, Reason, SyncState};
use fdl_core::top_folders::{TopFolderEntry, TopFolders};
use serde_json::{Value, json};

use crate::Args;
use crate::fail::{Fail, R, fail};

const PLATFORM: &str = "cli";

pub(crate) fn err(e: Error) -> Fail {
    match e {
        Error::Auth(m) => fail("signed_out", format!("not connected to your sync server: {m}")).hint("`omn sync deploy` sets one up; `omn sync connect LINK` connects to one"),
        Error::Offline(m) => {
            let low = m.to_lowercase();
            let h = if low.contains("1027") || low.contains("daily limit") {
                "Cloudflare Workers Free daily limit (error 1027, 100,000 requests/day) resets at 00:00 UTC; Workers Paid lifts it"
            } else if low.contains("doesn't answer yet") || low.contains("tls") || low.contains("certificate") || low.contains("handshake") {
                "a brand-new workers.dev or custom domain TLS certificate can take up to 4 minutes to provision; wait a couple of minutes and retry (edits stay local)"
            } else {
                "check the network; edits stay here and go up on the next sync"
            };
            fail("offline", format!("can't connect: {m}")).hint(h)
        }
        Error::Quota(m) => fail("quota", format!("the cloud space is full: {m}")).hint("free some space with `omn sync space`"),
        Error::Upgrade => fail("upgrade", "this version of Oh My Notes is too old for the cloud").hint("update Oh My Notes"),
        Error::NotFound(m) => fail("not_found", m),
        Error::RateLimited { .. } => fail("rate_limited", "too many requests just now")
            .hint("try again in a minute; on Cloudflare Workers Free (error 1027), the 100,000 daily request limit resets at 00:00 UTC (Workers Paid lifts it)"),
        e => {
            let msg = e.to_string();
            let low = msg.to_lowercase();
            let f = fail("sync", msg);
            if low.contains("1027") || low.contains("daily limit") {
                f.hint("Cloudflare Workers Free daily limit (error 1027, 100,000 requests/day) resets at 00:00 UTC; Workers Paid lifts it")
            } else {
                f
            }
        }
    }
}

fn http_for(base: &str) -> std::sync::Arc<dyn fdl_core::remote::Http + Send + Sync> { local::http_for(base, None) }

fn cf_token(a: &Args, input: &mut crate::Input) -> R<String> {
    let t = if a.has("wrangler") { wrangler_token()? } else if a.has("token-stdin") { input.prompt_or_stdin("a Cloudflare API token")? } else { std::env::var("CLOUDFLARE_API_TOKEN").unwrap_or_default() };
    let t = t.trim().to_string();
    if t.is_empty() { return Err(fail("usage", "this needs a Cloudflare API token").hint(format!("make one at {} and pipe it in with --token-stdin, or set CLOUDFLARE_API_TOKEN", deploy::token_page()))) }
    Ok(t)
}

fn wrangler_token() -> R<String> {
    let npx = if cfg!(windows) { "npx.cmd" } else { "npx" };
    let out = std::process::Command::new(npx).args(["-y", "wrangler@4", "auth", "token", "--json"]).stderr(std::process::Stdio::inherit()).output()
        .map_err(|e| fail("usage", format!("couldn't run wrangler: {e}")).hint("--wrangler needs Node.js (npx); or make a token and use --token-stdin"))?;
    let token = serde_json::from_slice::<serde_json::Value>(&out.stdout).ok().and_then(|v| v.get("token").and_then(|t| t.as_str()).map(str::to_string)).filter(|t| !t.is_empty());
    token.ok_or_else(|| fail("usage", "wrangler has no Cloudflare sign-in").hint("run `npx -y wrangler@4 login` and choose Allow in the browser, then try again"))
}

fn own(home: &Home) -> R<()> {
    if home.self_hosted() { Ok(()) } else { Err(fail("not_own_server", "no self-hosted sync server is configured yet").hint("`omn sync deploy` sets one up; `omn sync connect LINK` connects to one")) }
}

fn step_text(s: Step) -> &'static str {
    match s {
        Step::Account => "Checking the Cloudflare account…",
        Step::Database => "Making the database…",
        Step::Storage => "Setting up storage…",
        Step::Upload => "Uploading the server…",
        Step::Address => "Giving it an address…",
        Step::Waiting => "Waiting for it to come up…",
    }
}

fn deploy_err(e: Error, wrangler: bool) -> Fail {
    match e {
        Error::Auth(m) => {
            let h = if wrangler {
                "wrangler's Cloudflare sign-in may have expired (error 10000): run `npx -y wrangler@4 login` and retry".to_string()
            } else {
                format!("if using wrangler, run `npx -y wrangler@4 login` (expired sign-in gives error 10000); otherwise make a token with the required permissions at {}", deploy::token_page())
            };
            fail("cloudflare_token", format!("Cloudflare refused the token: {m}")).hint(h)
        }
        Error::Offline(m) => {
            let low = m.to_lowercase();
            let h = if low.contains("doesn't answer yet") || low.contains("new address") || low.contains("tls") || low.contains("certificate") || low.contains("handshake") {
                "a brand-new workers.dev subdomain or custom domain TLS certificate can take up to 4 minutes to provision: wait a couple of minutes and retry (re-running reuses existing resources)"
            } else {
                "check your network/proxy settings; if deploying to a new workers.dev or custom domain, wait 2-4 minutes for TLS certificate provisioning and retry"
            };
            fail("offline", format!("can't reach Cloudflare: {m}")).hint(h)
        }
        Error::RateLimited { .. } => fail("rate_limited", "Cloudflare rate-limited the request")
            .hint("try again in a minute; on Cloudflare Workers Free (error 1027), the 100,000 daily request limit resets at 00:00 UTC (Workers Paid lifts it)"),
        e => {
            let msg = e.to_string();
            let low = msg.to_lowercase();
            let f = fail("deploy", msg);
            if low.contains("10000") || low.contains("authentication error") {
                f.hint("Cloudflare sign-in expired (error 10000): run `npx -y wrangler@4 login` (or refresh your API token) and retry")
            } else if low.contains("subdomain") || low.contains("workers.dev") {
                f.hint("open the Cloudflare dashboard's Workers & Pages once to initialize your workers.dev subdomain, then retry")
            } else if low.contains("1027") || low.contains("daily limit") {
                f.hint("Cloudflare Workers Free daily limit (error 1027, 100,000 requests/day) resets at 00:00 UTC; Workers Paid lifts it")
            } else if low.contains("tls") || low.contains("certificate") || low.contains("handshake") {
                f.hint("a brand-new workers.dev subdomain or custom domain TLS certificate can take up to 4 minutes to provision: wait a couple of minutes and retry")
            } else {
                f
            }
        }
    }
}

fn http(home: &Home) -> std::sync::Arc<dyn fdl_core::remote::Http + Send + Sync> { local::http_for(&home.base, None) }

pub(crate) fn api(home: &Home) -> Api { home.api(http(home), PLATFORM) }

pub(crate) fn run(home: &Home) -> R<Run<'_>> {
    own(home)?;
    let c = home.load();
    let (Some(token), Some(user)) = (home.token(), c.user) else { return Err(fail("signed_out", "not connected to your sync server").hint("`omn sync deploy` sets one up; `omn sync connect LINK` connects to one")) };
    if c.expired { return Err(fail("signed_out", "the connection to your sync server ran out").hint("`omn sync connect LINK` connects again")) }
    Ok(Run { home, http: http(home), token, user: user.id, device: home.device().map_err(err)?, stop: None, app: local::app_header(PLATFORM) })
}

fn noting(home: &Home, e: Error) -> Fail {
    if matches!(e, Error::Auth(_)) { let _ = home.update(|c| c.expired = true); }
    err(e)
}

pub(crate) fn name_of(p: &Path) -> String { p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string()) }

fn top(spec: &str) -> R<TopFolderEntry> {
    let (entries, _) = TopFolders::entries();
    let path = std::path::absolute(spec).ok().filter(|p| p.exists()).map(|p| p.canonicalize().unwrap_or(p));
    let mut hits: Vec<&TopFolderEntry> = entries.iter().filter(|e| e.key == spec || path.as_ref().is_some_and(|p| e.path.canonicalize().is_ok_and(|q| q == *p))).collect();
    if hits.is_empty() { hits = entries.iter().filter(|e| name_of(&e.path).to_lowercase() == spec.trim_end_matches(['/', '\\']).to_lowercase()).collect(); }
    match hits.as_slice() {
        [e] => Ok((*e).clone()),
        [] => Err(fail("not_found", format!("no top-level folder {spec:?}")).hint("`omn folders` lists them")),
        _ => Err(fail("ambiguous", format!("several folders are called {spec:?}")).hint("pass its path or key instead")),
    }
}

fn state_line(s: &SyncState) -> String {
    match s {
        SyncState::Off => "off".into(),
        SyncState::Synced { at } => format!("synced {}", ago(*at)),
        SyncState::Syncing { phase, done, total, .. } => format!("{} {done}/{total}", match phase { Phase::Checking => "checking", Phase::Uploading | Phase::FirstUpload => "uploading", Phase::Encrypting => "encrypting", Phase::Downloading | Phase::FirstDownload => "downloading" }),
        SyncState::Offline => "offline (edits stay here)".into(),
        SyncState::Paused { done, total } => format!("paused at {done}/{total}"),
        SyncState::Attention(r) => format!("needs you: {}", reason(r)),
    }
}

fn reason(r: &Reason) -> String {
    match r {
        Reason::QuotaFull => "the cloud space is full; new edits stay on this computer".into(),
        Reason::TooLarge { files } => format!("{} file(s) over 1 GB not uploaded: {}", files.len(), files.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>().join(", ")),
        Reason::Missing { files } => format!("{} file(s) couldn't be downloaded (retried later): {}", files.len(), files.iter().map(|(p, w)| format!("{p} ({w:?})")).collect::<Vec<_>>().join(", ")),
        Reason::BadNames { files } => format!("{} file(s) with names this system can't use not downloaded: {}", files.len(), files.join(", ")),
        Reason::SignIn => "reconnect to your server (`omn sync connect LINK`)".into(),
        Reason::Locked => "it is end-to-end encrypted: unlock it here (`omn sync e2ee join` or `recover`)".into(),
        Reason::Upgrade => "update Oh My Notes".into(),
        Reason::FirstChoice => "both this folder and the cloud have files: `omn sync now FOLDER --merge` puts them together, or `omn sync clone` downloads into a new folder".into(),
        Reason::LibraryGone => "its cloud copy was removed (restorable for 30 days via Settings › Sync)".into(),
        Reason::OtherSync => "this folder also syncs with GitHub".into(),
        Reason::LocalOnly => "this folder is only on this device".into(),
        Reason::Local { message } | Reason::Other { message } => message.clone(),
    }
}

fn ago(ms: u64) -> String {
    let s = fdl_core::remote::cloud::now().saturating_sub(ms) / 1000;
    match s { 0..60 => "just now".into(), 60..3600 => format!("{} min ago", s / 60), 3600..86400 => format!("{} h ago", s / 3600), _ => format!("{} days ago", s / 86400) }
}

fn size(b: u64) -> String { if b >= 1 << 30 { format!("{:.1} GB", b as f64 / (1u64 << 30) as f64) } else { format!("{:.1} MB", b as f64 / (1u64 << 20) as f64) } }

pub(crate) fn sync_one(run: &Run, link: &Link, out: &mut String) -> R<SyncState> {
    let last = std::cell::Cell::new(0u64);
    let progress = |p: Phase, done: u64, total: u64, _: Option<(u64, u64)>| if total > 0 && done != last.get() { last.set(done); eprintln!("{} {done}/{total}", if p == Phase::FirstDownload { "downloading" } else { "uploading" }) };
    let r = local::sync_folder(run, link, &|| false, &progress);
    let prev = run.home.last_state(&link.key).unwrap_or_default();
    let state = local::folder_state(&prev, &r);
    run.home.set_last_state(&link.key, &state);
    match r {
        Ok((_, o)) => {
            let name = name_of(&link.path);
            let mut parts = vec![];
            if !o.uploaded.is_empty() { parts.push(format!("{} up", o.uploaded.len())) }
            if !o.downloaded.is_empty() { parts.push(format!("{} down", o.downloaded.len())) }
            if !o.merged.is_empty() { parts.push(format!("{} merged", o.merged.len())) }
            if !o.conflicts.is_empty() { parts.push(format!("{} conflict(s) kept for you to pick in Oh My Notes", o.conflicts.len())) }
            *out += &format!("{name}\t{}{}\n", state_line(&state), if parts.is_empty() { String::new() } else { format!(" ({})", parts.join(", ")) });
            Ok(state)
        }
        Err(e) => Err(noting(run.home, e)),
    }
}

fn ask(prompt: &str, interactive: bool) -> Option<String> {
    use std::io::Write;
    if !interactive { return None; }
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    let mut s = String::new();
    (std::io::stdin().read_line(&mut s).ok()? > 0).then(|| s.trim().to_string())
}

fn e2ee(home: &Home, a: &Args, input: &mut crate::Input, out: &mut String) -> R<()> {
    use fdl_core::remote::cloud::e2ee::account::{self as acc, DeviceKeys, Hold, Join, PairUi};
    use fdl_core::remote::cloud::e2ee::recovery::RecoveryKey;
    let json_out = a.has("json");
    let interactive = input.is_interactive();
    let run = run(home)?;
    let api = api(home);
    let e2 = |e: fdl_core::remote::cloud::e2ee::Error| fail("e2ee", e.0);
    let me = run.device.clone();
    struct Term { interactive: bool }
    impl PairUi for Term {
        fn show(&self, code: &str) { eprintln!("On the other device, enter: {code}") }
        fn confirm(&self, digits: &str) -> bool { ask(&format!("Both screens show {digits}? [y/N] "), self.interactive).is_some_and(|s| s.eq_ignore_ascii_case("y")) }
    }
    let term = Term { interactive };
    let unlocked = || home.unlocked(&api).map_err(err)?.ok_or_else(|| fail("locked", "this device has no keys for end-to-end encryption").hint("`omn sync e2ee setup` (the first device), `join` (pair with one that has them) or `recover`"));
    match a.pos.get(1).map(String::as_str).unwrap_or("status") {
        "status" => {
            let has = home.device_keys().is_some();
            let c = home.load();
            let mut devices = vec![];
            let mut epoch = 0;
            if has { let u = unlocked()?; let u = u.lock().unwrap(); epoch = u.epoch(); devices = u.members.devices.values().filter(|d| d.revoked.is_none()).map(|d| json!({ "id": d.id, "name": u.device_name(&d.id).unwrap_or_default(), "this": d.id == u.device.id })).collect(); }
            let folders: Vec<Value> = c.folders.iter().map(|l| json!({ "folder": name_of(&l.path), "encrypted": c.encrypted.contains(&l.library) })).collect();
            if json_out { *out += &format!("{}
", json!({ "keys": has, "epoch": epoch, "devices": devices, "folders": folders })); return Ok(()) }
            *out += if has { "this device has the keys\n" } else { "this device has no keys (`omn sync e2ee setup`, `join` or `recover`)\n" };
            for d in &devices { *out += &format!("device\t{}{}\n", d["name"].as_str().unwrap_or(""), if d["this"] == true { "\t(this one)" } else { "" }); }
            for f in &folders { *out += &format!("{}\t{}\n", f["folder"].as_str().unwrap_or(""), if f["encrypted"] == true { "end-to-end encrypted" } else { "not encrypted" }); }
            Ok(())
        }
        "setup" => {
            if home.device_keys().is_some() { return Err(fail("exists", "this device has its keys already")) }
            let (u, rk) = acc::setup(&api, DeviceKeys::generate(&me.id), &me.name).map_err(|e| fail("e2ee", e.0).hint("another device set the keys up already? `omn sync e2ee join` pairs with it"))?;
            home.keep_unlocked(u);
            let w = rk.code().expect("a new key is made from a code");
            *out += &if json_out { format!("{}\n", json!({ "recovery_key": w })) } else { format!("End-to-end encryption is set up. Your recovery code (write it down; it is shown once, and without it and your devices nothing can be read again):\n\n{w}\n") };
            Ok(())
        }
        "recover" => {
            let text = match a.get("code").or(a.get("words")) { Some(w) => w.to_string(), None => ask("Recovery code: ", interactive).unwrap_or_default() };
            let rk = RecoveryKey::parse(&text).map_err(e2)?;
            let u = acc::recover(&api, &rk, DeviceKeys::generate(&me.id), &me.name).map_err(e2)?;
            home.keep_unlocked(u);
            *out += if json_out { "{\"recovered\":true}\n" } else { "this device has the keys again\n" };
            Ok(())
        }
        "pair" => {
            let u = unlocked()?;
            let mut u = u.lock().unwrap();
            let id = acc::hold(&api, &mut u, if a.has("qr") { Hold::Qr } else { Hold::Code }, &term).map_err(e2)?;
            home.note_trusted(&u);
            *out += &if json_out { format!("{}\n", json!({ "added": id })) } else { format!("{} has the keys now\n", u.device_name(&id).unwrap_or(id)) };
            Ok(())
        }
        "join" => {
            if home.device_keys().is_some() { return Err(fail("exists", "this device has its keys already")) }
            let code = match a.pos.get(2) { Some(c) => c.clone(), None => ask("Code from the other device: ", interactive).unwrap_or_default() };
            let how = if code.split_once("://").is_some_and(|(s, _)| fdl_core::app_url::is_scheme(s)) { Join::Qr(code) } else { Join::Code(code) };
            let u = acc::join(&api, DeviceKeys::generate(&me.id), &me.name, how, &term).map_err(e2)?;
            home.keep_unlocked(u);
            *out += if json_out { "{\"joined\":true}\n" } else { "this device has the keys now\n" };
            Ok(())
        }
        "allow" => {
            let u = unlocked()?;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(a.get("wait").and_then(|w| w.parse().ok()).unwrap_or(0));
            let id = loop {
                let open = acc::pending(&api).map_err(e2)?;
                let pick = match a.pos.get(2) { Some(want) => open.into_iter().find(|i| i == want), None => open.into_iter().next() };
                if let Some(id) = pick { break id }
                if std::time::Instant::now() >= deadline { return Err(fail("not_found", "no device is asking to be let in").hint("on the new device, sign in (the app asks by itself) or run `omn sync e2ee request`")) }
                std::thread::sleep(std::time::Duration::from_secs(1));
            };
            let mut u = u.lock().unwrap();
            let added = acc::allow(&api, &mut u, &id, &term).map_err(e2)?;
            home.note_trusted(&u);
            *out += &if json_out { format!("{}\n", json!({ "added": added })) } else { format!("{} has the keys now\n", u.device_name(&added).unwrap_or(added)) };
            Ok(())
        }
        "request" => {
            if home.device_keys().is_some() { return Err(fail("exists", "this device has its keys already")) }
            eprintln!("Waiting for another device to allow this one (Settings › Sync there, or `omn sync e2ee allow`)…");
            let u = acc::request(&api, DeviceKeys::generate(&me.id), &me.name, &term).map_err(e2)?;
            home.keep_unlocked(u);
            *out += if json_out { "{\"joined\":true}\n" } else { "this device has the keys now\n" };
            Ok(())
        }
        "remove" => {
            let spec = a.pos.get(2).ok_or_else(|| fail("usage", "missing a device (`omn sync e2ee status` lists them)"))?;
            let u = unlocked()?;
            let mut u = u.lock().unwrap();
            let hits: Vec<String> = u.members.devices.values().filter(|d| d.revoked.is_none() && (d.id.starts_with(spec.as_str()) || d.name == *spec)).map(|d| d.id.clone()).collect();
            let [id] = hits.as_slice() else { return Err(fail("not_found", format!("no single device {spec:?}")).hint("`omn sync e2ee status` lists them")) };
            if *id == u.device.id { return Err(fail("usage", "that is this device")) }
            u.revoke(&api, id).map_err(e2)?;
            home.note_trusted(&u);
            *out += if json_out { "{\"removed\":true}\n" } else { "removed; it can't read anything written from now on\n" };
            Ok(())
        }
        "recovery-code" => {
            let w = home.new_recovery_code(&api).map_err(err)?;
            *out += &if json_out { format!("{}\n", json!({ "recovery_key": w })) } else { format!("Your new recovery code (write it down; it is shown once, and the one before no longer works):\n\n{w}\n") };
            Ok(())
        }
        "encrypt" => {
            let t = top(a.pos.get(2).ok_or_else(|| fail("usage", "missing a folder"))?)?;
            let link = home.load().link(&t.key).cloned().ok_or_else(|| fail("not_synced", format!("{} doesn't sync", name_of(&t.path))))?;
            local::encrypt_folder(&run, &link, &name_of(&t.path), &|d, n| if !json_out { eprint!("\rcopying the history: {d}/{n}") }).map_err(|e| noting(home, e))?;
            if !json_out { eprintln!(); }
            *out += &if json_out { format!("{}\n", json!({ "folder": t.key, "encrypted": true })) } else { format!("{} is end-to-end encrypted in the cloud now\n", name_of(&t.path)) };
            Ok(())
        }
        s => Err(fail("usage", format!("no `omn sync e2ee {s}`")).hint("status, setup, recover, recovery-code, pair, join, allow, request, remove or encrypt")),
    }
}

pub fn sync(a: &Args, input: &mut crate::Input, out: &mut String) -> R<()> {
    let home = Home::new();
    let json_out = a.has("json");
    let sub = a.pos.first().map(String::as_str).unwrap_or("status");
    let arg = |i: usize, what: &str| a.pos.get(i).map(String::as_str).ok_or_else(|| fail("usage", format!("missing {what}")).hint("`omn help sync` shows how to call it"));
    match sub {
        "login" => Err(fail("self_hosted_only", "hosted Oh My Notes accounts are not used")
            .hint("sync with your own server via `omn sync deploy` or `omn sync connect LINK`")),
        "deploy" => {
            let token = cf_token(a, input)?;
            let mut o = Options::new(env!("CARGO_PKG_VERSION"));
            if let Some(n) = a.get("name") { o.name = n.into() }
            o.account = a.get("account").map(String::from);
            o.region = a.get("region").map(String::from);
            o.domain = a.get("domain").map(String::from);
            o.storage = match a.get("storage").unwrap_or("auto") { "auto" => Storage::Auto, "do" => Storage::DurableObjects, "r2" => Storage::R2, x => return Err(fail("bad_args", format!("--storage {x:?}: auto, do or r2"))) };
            if let Some(q) = a.get("quota-gb") { o.quota = Some(q.parse::<u64>().map_err(|_| fail("bad_args", "--quota-gb takes a whole number"))? << 30) }
            let cf = local::http_for(deploy::API, None);
            let d = deploy::deploy(&*cf, &token, &o, &|st| eprintln!("{}", step_text(st))).map_err(|e| deploy_err(e, a.has("wrangler")))?;
            let (home, _) = local::connect(http_for(&d.connection.base), &d.connection, PLATFORM)
                .map_err(|e| { let f = err(e); let h = format!("the server is up; connect to it with `omn sync connect {}` (keep the link to yourself)", d.connection.link()); f.hint(h) })?;
            home.update(|c| c.worker = Some(d.name.clone())).map_err(err)?;
            *out += &if json_out { format!("{}\n", json!({ "server": home.base, "workers_dev": d.workers_dev, "account": d.account, "name": d.name, "storage": d.storage, "region": d.region, "link": d.connection.link() })) } else {
                format!("Your server is up at {} and this computer syncs with it.\nThe link below connects any device (keep it to yourself; `omn sync rotate-key` makes a new one):\n{}\n\nNext: `omn sync on FOLDER`; on a phone, `omn sync pair` shows a code to scan.\n", home.base, d.connection.link())
            };
            Ok(())
        }
        "connect" => {
            let text = match (a.pos.get(1).map(String::as_str), a.pos.get(2)) {
                (Some("-") | None, _) => input.prompt_or_stdin("a connection link")?,
                (Some(addr), Some(k)) => format!("{addr} {k}"),
                (Some(l), None) => l.to_string(),
            };
            let c = Connection::parse(&text).ok_or_else(|| match Connection::address_only(&text) {
                Some(b) => fail("key_missing", format!("{b} is the server's address; connecting also takes its key")).hint(format!("`omn sync pair` on a connected device gives a link with one; with none connected, `omn sync recover {b}` makes a new key with the Cloudflare account it runs on")),
                None => fail("bad_args", "that isn't a connection link").hint("paste the whole link, https://…/pair#…, or the address and the key"),
            })?;
            let (home, _) = local::connect(http_for(&c.base), &c, PLATFORM).map_err(|e| match e {
                Error::Auth(m) => fail("bad_key", m).hint("the key may have been replaced, or the code used or run out: `omn sync pair` on a connected device gives a new one"),
                e => err(e),
            })?;
            *out += &if json_out { format!("{}\n", json!({ "server": home.base })) } else { format!("connected to {}; this computer syncs with it from now on (`omn sync on FOLDER`)\n", local::host(&home.base).replace('_', ":")) };
            Ok(())
        }
        "recover" => {
            let base = local::server_base(arg(1, "the server's address")?).ok_or_else(|| fail("bad_args", "that isn't a server address"))?;
            let kept = Home::for_base(&base).cloudflare_token();
            let token = match kept { Some(t) if !a.has("wrangler") && !a.has("token-stdin") => t, _ => cf_token(a, input)? };
            let cf = local::http_for(deploy::API, None);
            let c = deploy::recover(&*cf, &token, &base).map_err(|e| match e {
                Error::NotFound(m) => fail("not_found", m).hint(format!("sign in to the Cloudflare account it was deployed with and make a token at {}", deploy::token_page())),
                e => deploy_err(e, a.has("wrangler")),
            })?;
            let (home, _) = local::connect(http_for(&c.base), &c, PLATFORM)
                .map_err(|e| { let h = format!("the new key is made; connect with `omn sync connect {}` (keep the link to yourself)", c.link()); err(e).hint(h) })?;
            let _ = home.set_cloudflare_token(&token);
            *out += &if json_out { format!("{}\n", json!({ "server": home.base, "link": c.link() })) } else {
                format!("A new key is made and this computer syncs with {} again.\nThe old key and links no longer connect anything; devices already connected stay connected.\nThe new link (keep it; it connects any device):\n{}\n", local::host(&home.base).replace('_', ":"), c.link())
            };
            Ok(())
        }
        "server" => {
            let data = home.data.clone();
            match a.pos.get(1).map(String::as_str) {
                None => {
                    if json_out {
                        *out += &format!("{}\n", json!({ "server": if home.self_hosted() { home.base.as_str() } else { "" }, "own": home.self_hosted() }));
                    } else if home.self_hosted() {
                        *out += &format!("{} (your own)\n", home.base);
                    } else {
                        *out += "no self-hosted server configured (`omn sync deploy` or `omn sync connect LINK`)\n";
                    }
                }
                Some("official") => {
                    return Err(fail("self_hosted_only", "hosted Oh My Notes accounts are not used")
                        .hint("connect to your own server via `omn sync deploy` or `omn sync connect LINK`"));
                }
                Some(addr) => {
                    let base = local::server_base(addr).ok_or_else(|| fail("bad_args", format!("{addr:?} isn't a server address")))?;
                    if Home::for_base(&base).token().is_none() { return Err(fail("not_connected", format!("this computer hasn't connected to {base}")).hint("`omn sync connect LINK` connects with its link")) }
                    local::select(&data, Some(&base)).map_err(err)?;
                    *out += &format!("this computer syncs with {base} again\n");
                }
            }
            Ok(())
        }
        "pair" => {
            own(&home)?;
            run(&home)?;
            let p = api(&home).pair_code().map_err(|e| noting(&home, e))?;
            let c = Connection::parse(&p.link).ok_or_else(|| fail("sync", "the server sent a link this version can't read"))?;
            if json_out { *out += &format!("{}\n", json!({ "link": p.link, "app_link": c.app_link(), "expires": p.expires })); return Ok(()) }
            *out += &format!("{}\nScan it with the phone's camera and choose Open in Oh My Notes, or paste this link in Oh My Notes on the other device (Settings › Sync › Your own server):\n{}\nIt works once, until {}.\n", local::qr_text(&c.app_link()), p.link, fmt_time(p.expires));
            Ok(())
        }
        "rotate-key" => {
            own(&home)?;
            run(&home)?;
            let k = api(&home).rotate_key().map_err(|e| noting(&home, e))?;
            *out += &if json_out { format!("{}\n", json!({ "link": k.link })) } else { format!("New key made: the old link no longer connects anything; devices already connected stay connected.\nThe new link:\n{}\n", k.link) };
            Ok(())
        }
        "upgrade-server" => {
            own(&home)?;
            let name = a.get("name").map(String::from).or_else(|| deploy::worker_name(&home.base)).or_else(|| home.load().worker).ok_or_else(|| fail("usage", "which Worker? the server isn't on workers.dev").hint("pass --name WORKER"))?;
            let token = cf_token(a, input)?;
            let cf = local::http_for(deploy::API, None);
            deploy::upgrade(&*cf, &token, a.get("account"), &name, env!("CARGO_PKG_VERSION")).map_err(|e| deploy_err(e, a.has("wrangler")))?;
            *out += &format!("{name} now runs the server of Oh My Notes {}\n", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "logout" => {
            own(&home)?;
            if a.has("everywhere") { api(&home).revoke(None).map_err(err)?; }
            local::sign_out(&home, http(&home), PLATFORM).map_err(err)?;
            let _ = local::select(&home.data, None);
            *out += &if json_out { "{\"signed_out\":true}\n".into() } else { "disconnected from your server; the folders stay as they are on this computer\n".to_string() };
            Ok(())
        }
        "check" => {
            use fdl_core::remote::{Http, Request, UreqHttp, proxy};
            let r = proxy::refresh().0;
            let from = match r.from { proxy::Source::Env => "the environment (HTTPS_PROXY / ALL_PROXY)", proxy::Source::Setting => "Settings › Sync", proxy::Source::Pac => "the system's automatic setup (PAC)", proxy::Source::Manual => "the system's proxy", proxy::Source::None => "none" };
            let own = home.self_hosted();
            if !own {
                let v = json!({ "proxy": { "from": from, "proxies": r.proxies, "direct": r.direct }, "server": { "host": "", "own": false }, "hint": "no self-hosted server configured yet: run `omn sync deploy` or `omn sync connect LINK`" });
                if json_out { *out += &format!("{v}\n"); return Ok(()) }
                *out += &format!("proxy: {from}{}\n", if r.proxies.is_empty() { String::new() } else { format!(": {}{}", r.proxies.join(", "), if r.direct { ", then direct" } else { "" }) });
                *out += "server: none configured (`omn sync deploy` or `omn sync connect LINK`)\n";
                return Ok(());
            }
            let probe = |url: String| {
                let h = UreqHttp::new(None);
                let t = std::time::Instant::now();
                let res = h.send(Request { method: "GET".into(), url, headers: vec![], body: None });
                let ms = t.elapsed().as_millis() as u64;
                match res { Ok(x) => json!({ "ok": true, "status": x.status, "ms": ms, "via": h.way().flatten().unwrap_or_else(|| "direct".into()) }), Err(e) => json!({ "ok": false, "error": e.to_string(), "ms": ms }) }
            };
            let omn = probe(format!("{}/v1/status", home.base.trim_end_matches('/')));
            let host = home.base.split("://").nth(1).unwrap_or(&home.base).trim_end_matches('/').to_string();
            let hint = (omn["ok"] != true).then(|| format!("{}{}",
                if r.proxies.is_empty() { "no proxy is in use: if the browser reaches it through a proxy, give Oh My Notes the proxy's address (Settings › Network & Privacy › Proxy, or HTTPS_PROXY) or turn on the proxy app's TUN mode" } else { "the proxy above didn't get through: check that it is running and that it can reach the server" },
                if host.ends_with(".workers.dev") { "; workers.dev addresses are unreliable in some regions (mainland China): add a custom domain to the Worker on Cloudflare and connect with the link's address replaced by it (or `omn sync deploy --domain HOST`)" } else { "" }));
            let v = json!({ "proxy": { "from": from, "proxies": r.proxies, "direct": r.direct }, "server": { "host": host, "own": true }, "omn": omn, "hint": hint });
            if json_out { *out += &format!("{v}\n"); return Ok(()) }
            *out += &format!("proxy: {from}{}\n", if r.proxies.is_empty() { String::new() } else { format!(": {}{}", r.proxies.join(", "), if r.direct { ", then direct" } else { "" }) });
            let name = format!("{host} (your own server)");
            let x = &v["omn"];
            *out += &if x["ok"] == true { format!("{name}: reachable via {} ({} ms)\n", x["via"].as_str().unwrap_or(""), x["ms"]) } else { format!("{name}: can't connect: {}\n", x["error"].as_str().unwrap_or("")) };
            if let Some(h) = v["hint"].as_str() { *out += &format!("hint: {h}\n"); }
            Ok(())
        }
        "status" => {
            let s = status(&home);
            if json_out { *out += &format!("{}\n", serde_json::to_string(&s).unwrap()); return Ok(()) }
            let own = s.server.as_ref().map(|v| local::host(&v.base).replace('_', ":"));
            *out += &match &s.account {
                AccountState::SignedIn { .. } if let Some(h) = &own => format!("connected to your server {h}{}\n", s.usage.map(|u| format!(", {} of {} used", size(u.current + u.history), size(u.quota))).unwrap_or_default()),
                _ if let Some(h) = &own => format!("not connected to your server {h} (`omn sync connect LINK`)\n"),
                _ => "no server connected (`omn sync deploy` or `omn sync connect LINK`)\n".to_string(),
            };
            if local::switched_off(&home.data) { *out += "cloud sync is off on this device; the folders here don't sync (`omn sync on`)\n"; return Ok(()) }
            for f in &s.folders {
                let c = if f.conflicts > 0 { format!(", {} conflict(s)", f.conflicts) } else { String::new() };
                *out += &format!("{}\t{}{c}\n", f.name, state_line(&f.state));
            }
            for l in &s.elsewhere { *out += &format!("{}\tin the cloud only (`omn sync clone {} DEST`)\n", l.name, l.id); }
            Ok(())
        }
        "on" | "off" if a.pos.get(1).is_none() => {
            let on = sub == "on";
            local::set_switch(&home.data, on).map_err(|e| fail("local", e.to_string()))?;
            *out += &if json_out { format!("{}\n", json!({ "sync": on })) } else if on { "cloud sync is on; the folders here sync again (Oh My Notes takes it up when it comes forward)\n".to_string() } else { "cloud sync is off on this device: no folder syncs, the files here and in the cloud stay, and you stay signed in (`omn sync on`)\n".to_string() };
            Ok(())
        }
        "on" => {
            let _ = local::set_switch(&home.data, true);
            let t = top(arg(1, "a folder")?)?;
            let run = run(&home)?;
            let api = api(&home);
            let link = match (a.get("join"), a.has("merge")) {
                (Some(lib), true) => {
                    let mut libs = api.libraries().map_err(|e| noting(&home, e))?;
                    home.open_names(&api, &mut libs, &mut Default::default());
                    let id = libs.iter().find(|l| l.id == lib || l.name == lib).map(|l| l.id.clone()).ok_or_else(|| fail("not_found", format!("no cloud folder {lib}")).hint("`omn sync list-remote` lists them"))?;
                    let (link, shot) = local::merge_into(&home, &api, &t.key, &t.path, &name_of(&t.path), &id).map_err(|e| noting(&home, e))?;
                    if !json_out { *out += &format!("{} put together with the cloud folder {id}; a copy of it as it was is at {}\n", name_of(&t.path), shot.display()); }
                    link
                }
                (_, true) => return Err(fail("usage", "--merge needs --join LIBRARY")),
                (join, false) => {
                    let had = home.load().link(&t.key).is_some();
                    let link = local::turn_on(&home, &api, &t.key, &t.path, &name_of(&t.path), join).map_err(|e| noting(&home, e))?;
                    if !json_out { *out += &format!("{} syncs with the cloud now\n", name_of(&t.path)); }
                    if !had && join.is_none() && !link.merge && !json_out && let Ok(mut libs) = api.libraries() {
                        home.open_names(&api, &mut libs, &mut Default::default());
                        let name = name_of(&t.path);
                        if let Some(o) = libs.iter().find(|l| l.id != link.library && l.name == name && !home.load().folders.iter().any(|f| f.library == l.id)) {
                            *out += &format!("the cloud has another {name} ({}); this one went up apart. To put the two together: omn sync on {name} --join {} --merge\n", o.id, o.id);
                        }
                    }
                    link
                }
            };
            let state = sync_one(&run, &link, out)?;
            if json_out { *out += &format!("{}\n", json!({ "folder": t.key, "library": link.library, "state": state })); }
            Ok(())
        }
        "off" => {
            let t = top(arg(1, "a folder")?)?;
            let l = local::turn_off(&home, &t.key).map_err(err)?;
            home.set_last_state(&t.key, &SyncState::Off);
            *out += &if json_out { format!("{}\n", json!({ "folder": t.key, "was": l.map(|l| l.library) })) } else { format!("{} no longer syncs; its files stay here\n", name_of(&t.path)) };
            Ok(())
        }
        "now" => {
            if local::switched_off(&home.data) { return Err(fail("sync_off", "cloud sync is off on this device").hint("`omn sync on` turns it on")) }
            let run = run(&home)?;
            let keys: Vec<String> = match a.pos.get(1) {
                Some(spec) => {
                    let t = top(spec)?;
                    if home.load().link(&t.key).is_none() {
                        let before = fdl_core::remote::engine::State::load(&home.state_dir(&t.key)).is_ok_and(|s| !s.repo.is_empty());
                        let what = if before { "connects it to its cloud folder again" } else { "turns it on" };
                        return Err(fail("not_synced", format!("{} doesn't sync", name_of(&t.path))).hint(format!("`omn sync on {spec}` {what}")))
                    }
                    if a.has("merge") { home.update(|c| if let Some(l) = c.link_mut(&t.key) { l.merge = true }).map_err(err)?; }
                    vec![t.key]
                }
                None => home.load().folders.iter().map(|l| l.key.clone()).collect(),
            };
            if keys.is_empty() { *out += "no folder syncs yet (`omn sync on FOLDER`)\n"; return Ok(()) }
            let all = a.pos.get(1).is_none();
            let mut states = serde_json::Map::new();
            let mut text = String::new();
            let mut failed = 0usize;
            let mut first_err: Option<String> = None;
            for k in keys {
                let Some(link) = home.load().link(&k).cloned() else { continue };
                let st = match sync_one(&run, &link, &mut text) {
                    Ok(st) => st,
                    Err(f) if all && f.code != "signed_out" => {
                        failed += 1;
                        if first_err.is_none() { first_err = Some(f.message.clone()); }
                        let st = home.last_state(&k).unwrap_or_default();
                        text += &format!("{}\t{}\n", name_of(&link.path), if matches!(st, SyncState::Attention(_)) { state_line(&st) } else { f.message.clone() });
                        st
                    }
                    Err(f) => return Err(f),
                };
                states.insert(k, json!(st));
            }
            let keys: Vec<String> = states.keys().cloned().collect();
            if !json_out { crate::history::mirror_after_sync(&home, &keys, &mut text); }
            *out += &if json_out { format!("{}\n", Value::Object(states)) } else { text };
            if failed > 0 {
                return Err(fail("sync", format!("{failed} folder(s) failed to sync{}", first_err.map(|e| format!(": {e}")).unwrap_or_default())));
            }
            Ok(())
        }
        "mirror" => crate::history::mirror(&home, a, input, out),
        "e2ee" => e2ee(&home, a, input, out),
        "list-remote" | "ls" => {
            run(&home)?;
            let mut libs = api(&home).libraries().map_err(|e| noting(&home, e))?;
            home.open_names(&api(&home), &mut libs, &mut Default::default());
            let c = home.load();
            if json_out { *out += &format!("{}\n", json!({ "libraries": libs })); return Ok(()) }
            if libs.is_empty() { *out += "nothing in the cloud yet\n"; }
            for l in libs {
                let here = c.folders.iter().find(|x| x.library == l.id).map(|x| format!("\there: {}", x.path.display())).unwrap_or_default();
                let what = if l.encrypted() { "end-to-end encrypted".into() } else { format!("{} files, {}", l.files, size(l.bytes)) };
                *out += &format!("{}\t{}\t{what}\t{}{here}\n", l.name, l.id, ago(l.updated));
            }
            Ok(())
        }
        "clone" => {
            let run = run(&home)?;
            let lib = library(&home, arg(1, "a library (`omn sync list-remote`)")?)?;
            let dest = std::path::absolute(arg(2, "where to put it")?).map_err(|e| fail("bad_args", e.to_string()))?;
            let (entries, fixed) = TopFolders::entries();
            if fixed { return Err(fail("fixed", "this run's folder list is fixed (OH_MY_NOTES_HOME is set)").hint("set OH_MY_NOTES_FOLDERS too, or unset OH_MY_NOTES_HOME")) }
            let key = clone(&run, &lib, &dest, entries).map_err(|e| noting(&home, e))?;
            *out += &if json_out { format!("{}\n", json!({ "library": lib.id, "path": dest, "key": key })) } else { format!("{} downloaded to {} and added to Oh My Notes' folders; it syncs from now on\n", lib.name, dest.display()) };
            Ok(())
        }
        "devices" => {
            run(&home)?;
            if a.pos.get(1).map(String::as_str) == Some("sign-out") {
                let id = arg(2, "a device's id (from `omn sync devices`)")?;
                let ds = api(&home).sessions().map_err(|e| noting(&home, e))?;
                let d = ds.iter().find(|d| d.id.starts_with(id) && !id.is_empty()).ok_or_else(|| fail("not_found", format!("no device {id:?}")).hint("`omn sync devices` lists them"))?;
                if d.current { return Err(fail("usage", "that is this computer").hint("`omn sync logout` signs it out")) }
                api(&home).revoke(Some(&d.id)).map_err(|e| noting(&home, e))?;
                *out += &if json_out { format!("{}\n", json!({ "signed_out": d.id })) } else { format!("signed out {}; its folders stay on it\n", d.device_name) };
                return Ok(());
            }
            let ds = api(&home).sessions().map_err(|e| noting(&home, e))?;
            if json_out { *out += &format!("{}\n", json!({ "devices": ds })); return Ok(()) }
            for d in &ds {
                *out += &format!("{}\t{}\t{}\t{}{}\n", &d.id[..8.min(d.id.len())], d.kind, d.device_name, fmt_time(d.last_seen), if d.current { "\t(this computer)" } else { "" });
            }
            Ok(())
        }
        "conflicts" => {
            let links: Vec<Link> = match a.pos.get(1) {
                Some(spec) => { let t = top(spec)?; home.load().link(&t.key).cloned().into_iter().collect() }
                None => home.load().folders.clone(),
            };
            let mut list = vec![];
            for l in &links { for p in fdl_core::remote::cloud::conflict::pending(&home.data, &l.key, &l.path) { list.push((name_of(&l.path), p)) } }
            if json_out {
                let v: Vec<_> = list.iter().map(|(f, p)| json!({ "folder": f, "path": p.path, "device": p.device, "time": p.time, "places": p.places, "reverse": p.reverse, "outside": p.outside, "gone": p.gone })).collect();
                *out += &format!("{}\n", serde_json::Value::Array(v));
                return Ok(())
            }
            if list.is_empty() { *out += "nothing to review\n"; }
            for (f, p) in &list {
                let what = if p.gone { "\tdeleted or moved away (--keep theirs brings theirs back, --keep mine lets it go)" } else if p.reverse { "\ttook theirs (--keep theirs puts yours back)" } else { "" };
                *out += &format!("{f}/{}\t{} {}\t{}{}{what}\n", p.path, if p.outside { "changed by" } else { "changed on" }, p.device, fmt_time(p.time), if p.places > 1 { format!("\t{} places", p.places) } else { String::new() });
            }
            Ok(())
        }
        "resolve" => {
            use fdl_core::remote::cloud::conflict::{self, Pick};
            let (link, rel) = doc(&home, arg(1, "a document")?)?;
            let pick = match a.get("keep") {
                Some("mine") => Pick::Mine, Some("theirs") => Pick::Theirs, Some("both") => Pick::Both,
                _ => return Err(fail("usage", "--keep mine, theirs or both").hint("omn sync resolve FOLDER/doc.xml --keep both")),
            };
            let records: Vec<_> = conflict::pending(&home.data, &link.key, &link.path).into_iter().filter(|p| p.path == rel).collect();
            if records.is_empty() { return Err(fail("not_found", format!("{rel} has nothing to review")).hint("`omn sync conflicts` lists what has")) }
            for p in &records { conflict::settle(&link.path, &p.record, pick).map_err(err)? }
            *out += &if json_out { format!("{}\n", json!({ "folder": name_of(&link.path), "path": rel, "settled": records.len() })) }
                else { format!("{}/{rel}: kept {}{}\n", name_of(&link.path), match pick { Pick::Mine => "this device's", Pick::Theirs => "theirs", Pick::Both => "both" }, if records.len() > 1 { format!(" ({} records)", records.len()) } else { String::new() }) };
            Ok(())
        }
        "history" => {
            let run = run(&home)?;
            let (link, rel) = doc(&home, arg(1, "a document")?)?;
            let vs = api(&home).history(&link.library, &rel).map_err(|e| noting(&home, e))?;
            let _ = run;
            if json_out { *out += &format!("{}\n", json!({ "path": rel, "versions": vs })); return Ok(()) }
            if vs.is_empty() { *out += "no versions in the cloud yet\n"; }
            for (i, v) in vs.iter().enumerate() {
                *out += &format!("{}\t{}\t{}\t{}\t{}\n", i + 1, &v.commit[..12], fmt_time(v.time), v.device_name, v.sha.as_ref().map_or("removed".to_string(), |_| size_b(v.size)));
            }
            Ok(())
        }
        "restore" => {
            let run = run(&home)?;
            let (link, rel) = doc(&home, arg(1, "a document")?)?;
            let which = arg(2, "a version (from `omn sync history DOC`)")?;
            let vs = api(&home).history(&link.library, &rel).map_err(|e| noting(&home, e))?;
            let v: &FileVersion = match which.parse::<usize>() {
                Ok(n) if n >= 1 && n <= vs.len() && which.len() < 6 => &vs[n - 1],
                _ => vs.iter().find(|v| v.commit.starts_with(which)).ok_or_else(|| fail("not_found", format!("no version {which:?} of {rel}")).hint("`omn sync history DOC` lists them"))?,
            };
            if v.sha.is_none() { return Err(fail("bad_args", "that version is the file's removal").hint("pick an earlier one")) }
            let bytes = local::version(&run, &link.library, &v.commit, &rel).map_err(|e| noting(&home, e))?;
            fdl_core::remote::engine::Folder::write(&fdl_core::remote::engine::Dir(link.path.clone()), &rel, &bytes).map_err(err)?;
            let mut text = String::new();
            sync_one(&run, &link, &mut text)?;
            *out += &if json_out { format!("{}\n", json!({ "path": rel, "restored": v.commit })) } else { format!("{rel} is back as it was {} (from {}); the change went up as a new version\n", fmt_time(v.time), v.device_name) };
            Ok(())
        }
        "export" => {
            let run = run(&home)?;
            let dest = std::path::absolute(arg(1, "where to put it")?).map_err(|e| fail("bad_args", e.to_string()))?;
            local::empty_dest(&dest).map_err(err)?;
            let libs = api(&home).libraries().map_err(|e| noting(&home, e))?;
            let mut done = vec![];
            for l in &libs {
                let mut name = l.name.replace(['/', '\\', ':'], "_");
                let mut n = 2;
                while dest.join(&name).exists() { name = format!("{} ({n})", l.name); n += 1 }
                let files = local::download_to(&run, &l.id, None, &dest.join(&name)).map_err(|e| noting(&home, e))?;
                if !json_out { *out += &format!("{}\t{files} files\n", dest.join(&name).display()); }
                done.push(json!({ "library": l.id, "path": dest.join(&name), "files": files }));
            }
            if json_out { *out += &format!("{}\n", json!({ "exported": done })); }
            Ok(())
        }
        "space" => {
            run(&home)?;
            space(&home, a, json_out, out)
        }
        "storage" | "backends" => storage_cmd(a, input, out),
        x => Err(fail("usage", format!("unknown sync command {x:?}")).hint("`omn help sync` lists them")),
    }
}

fn space(home: &Home, a: &Args, json_out: bool, out: &mut String) -> R<()> {
    let ap = api(home);
    let sp = ap.space().map_err(|e| noting(home, e))?;
    let arg = |i: usize, what: &str| a.pos.get(i).map(String::as_str).ok_or_else(|| fail("usage", format!("missing {what}")).hint("`omn help sync` shows how to call it"));
    let find = |spec: &str, gone: bool| -> R<api::LibrarySpace> {
        let pool = if gone { &sp.deleted } else { &sp.libraries };
        let hits: Vec<&api::LibrarySpace> = pool.iter().filter(|l| l.id == spec || l.name.eq_ignore_ascii_case(spec)).collect();
        match hits.len() {
            1 => Ok(hits[0].clone()),
            0 if gone => Err(fail("not_found", format!("no library {spec:?} removed from the cloud")).hint("`omn sync space` lists them")),
            0 => Err(fail("not_found", format!("no library {spec:?} in the cloud")).hint("`omn sync space` lists them")),
            _ => Err(fail("ambiguous", format!("several libraries are called {spec:?}")).hint("pass its id (`omn sync space --json`)")),
        }
    };
    match a.pos.get(1).map(String::as_str) {
        None => {
            if json_out { *out += &format!("{}\n", json!(sp)); return Ok(()) }
            let u = sp.usage;
            let used = u.current + u.history;
            *out += &format!("{} of {} used ({} files, {} version history), {} left\n", size_b(used), size_b(u.quota), size_b(u.current), size_b(u.history), size_b(u.quota.saturating_sub(used)));
            if u.quota > 0 && used >= u.quota { *out += "the cloud space is full: new edits stay on this computer until some is freed\n" }
            else if u.quota > 0 && used * 5 >= u.quota * 4 { *out += "the cloud space is nearly full\n" }
            for l in &sp.libraries {
                *out += &format!("\n{}\t{}\n  files\t{} in {}\n", l.name, l.id, size_b(l.current.bytes), l.current.files);
                let t = &l.types;
                for (what, x) in [("documents", t.documents), ("pictures", t.pictures), ("attachments", t.files), ("tables", t.tables), ("trash", t.trash), ("index and settings", t.internal)] {
                    if x.files > 0 { *out += &format!("    {what}\t{} in {}\n", size_b(x.bytes), x.files) }
                }
                *out += &format!("  version history\t{}\n", size_b(l.history.bytes));
                if l.history_deleted.bytes > 0 { *out += &format!("    of deleted files\t{} (`omn sync space clear {} --deleted`)\n", size_b(l.history_deleted.bytes), l.name) }
                let ag = l.history_age;
                for (d, b) in [(7, ag.d7), (30, ag.d30), (90, ag.d90)] { if b > 0 { *out += &format!("    older than {d} days\tabout {} (`--older-than {d}d`)\n", size_b(b)) } }
                if l.duplicates.groups > 0 { *out += &format!("  duplicates\t{} files in {} groups, {} (stored once in the cloud)\n", l.duplicates.files, l.duplicates.groups, size_b(l.duplicates.bytes)) }
            }
            if !sp.deleted.is_empty() { *out += "\nremoved from the cloud (`omn sync space purge LIBRARY` deletes one for good):\n" }
            for l in &sp.deleted { *out += &format!("{}\t{}\t{}\tremoved {}\n", l.name, l.id, size_b(l.current.bytes + l.history.bytes), l.deleted.map(fmt_time).unwrap_or_default()) }
            Ok(())
        }
        Some("clear") => {
            let l = find(arg(2, "a library (`omn sync space`)")?, false)?;
            let mut what = api::ClearHistory { paths: a.all("path").to_vec(), deleted: a.has("deleted"), internal: a.has("internal"), ..Default::default() };
            if let Some(o) = a.get("older-than") {
                if !what.all() { return Err(fail("usage", "--older-than goes alone").hint("clear files' history in a second call")) }
                what.before = Some(fdl_core::remote::cloud::now().saturating_sub(age(o)?));
            }
            let before = sp.libraries.iter().find(|x| x.id == l.id).map_or(0, |x| x.history.bytes);
            let after = ap.clear(&l.id, &what).map_err(|e| noting(home, e))?;
            let now = after.libraries.iter().find(|x| x.id == l.id).map_or(0, |x| x.history.bytes);
            *out += &if json_out { format!("{}\n", json!({ "library": l.id, "cleared": what, "history_before": before, "history_after": now })) }
                else { format!("cleared; {}'s version history is {} now (was {}); the space comes back within a few minutes\n", l.name, size_b(now), size_b(before)) };
            Ok(())
        }
        Some("remove") => {
            let l = find(arg(2, "a library (`omn sync space`)")?, false)?;
            if home.load().folders.iter().any(|f| f.library == l.id) { return Err(fail("synced_here", format!("{} syncs with a folder on this computer", l.name)).hint("`omn sync off FOLDER` first")) }
            ap.remove(&l.id).map_err(|e| noting(home, e))?;
            *out += &if json_out { format!("{}\n", json!({ "removed": l.id })) } else { format!("{} is removed from the cloud; it can be brought back for 30 days\n", l.name) };
            Ok(())
        }
        Some("purge") => {
            let l = find(arg(2, "a library removed from the cloud (`omn sync space`)")?, true)?;
            ap.purge(&l.id).map_err(|e| noting(home, e))?;
            *out += &if json_out { format!("{}\n", json!({ "purged": l.id })) } else { format!("{} is deleted for good\n", l.name) };
            Ok(())
        }
        Some(spec) => {
            let l = find(spec, false)?;
            let list = if a.has("duplicates") { api::SpaceList::Duplicates } else if a.has("history") { api::SpaceList::History } else { api::SpaceList::Files };
            let kind = match a.get("type") {
                None | Some("all") => None,
                Some(t) => Some([api::SpaceType::Documents, api::SpaceType::Pictures, api::SpaceType::Files, api::SpaceType::Tables].into_iter().find(|k| k.key() == t || (t == "attachments" && *k == api::SpaceType::Files))
                    .ok_or_else(|| fail("bad_args", format!("no type {t:?}")).hint("pictures, attachments, documents or tables"))?),
            };
            let sort = match a.get("sort") {
                None => api::SpaceSort::Size,
                Some(t) => [api::SpaceSort::Size, api::SpaceSort::Name, api::SpaceSort::Time, api::SpaceSort::Versions].into_iter().find(|k| k.key() == t)
                    .ok_or_else(|| fail("bad_args", format!("no sort {t:?}")).hint("size, name, time or versions"))?,
            };
            let num = |k: &str, d: u64| a.get(k).map_or(Ok(d), |v| v.parse::<u64>().map_err(|_| fail("bad_args", format!("--{k} takes a number"))));
            let (limit, offset) = (num("limit", 20)?.clamp(1, 200), num("offset", 0)?);
            let got = ap.space_files(&l.id, list, kind, sort, offset, limit).map_err(|e| noting(home, e))?;
            if json_out { *out += &format!("{}\n", json!({ "library": l.id, "list": list, "total": got.total, "items": got.items })); return Ok(()) }
            if got.items.is_empty() { *out += "nothing here\n" }
            for it in &got.items {
                let line = match list {
                    api::SpaceList::Files => format!("{}\t{}\t{}", size_b(it.size), fmt_time(it.time), it.path),
                    api::SpaceList::History => format!("{}\t{} versions\t{}{}", size_b(it.history_bytes), it.versions, it.path, if it.deleted { "\t(deleted)" } else { "" }),
                    api::SpaceList::Duplicates => format!("{}\t{} copies\t{}", size_b(it.size), it.copies, it.path),
                };
                *out += &line; *out += "\n";
            }
            let shown = offset + got.items.len() as u64;
            if shown < got.total { *out += &format!("{} of {}; --offset {shown} shows more\n", shown, got.total) }
            Ok(())
        }
    }
}

fn age(s: &str) -> R<u64> {
    let (n, unit) = s.find(|c: char| !c.is_ascii_digit()).map_or((s, "d"), |i| s.split_at(i));
    let n: u64 = n.parse().map_err(|_| fail("bad_args", format!("--older-than {s:?}")).hint("like 30d, 12h or 2w"))?;
    let h = match unit { "h" => 1, "d" => 24, "w" => 24 * 7, _ => return Err(fail("bad_args", format!("--older-than {s:?}")).hint("like 30d, 12h or 2w")) };
    Ok(n * h * 3_600_000)
}

pub(crate) fn fmt_time(ms: u64) -> String {
    let (y, mo, d, h, mi) = fdl_core::time::civil(ms / 1000);
    format!("{y}-{mo:02}-{d:02} {h:02}:{mi:02}")
}

fn size_b(b: u64) -> String { if b < 1024 { format!("{b} B") } else if b < 1 << 20 { format!("{:.1} KB", b as f64 / 1024.) } else { size(b) } }

fn library(home: &Home, spec: &str) -> R<Library> {
    let mut libs = api(home).libraries().map_err(|e| noting(home, e))?;
    if libs.iter().all(|l| l.id != spec) { home.open_names(&api(home), &mut libs, &mut Default::default()) }
    let hits: Vec<Library> = libs.into_iter().filter(|l| l.id == spec || l.name == spec).collect();
    match hits.len() {
        1 => Ok(hits.into_iter().next().unwrap()),
        0 => Err(fail("not_found", format!("no library {spec:?} in the cloud")).hint("`omn sync list-remote` lists them")),
        _ => Err(fail("ambiguous", format!("several libraries are called {spec:?}")).hint("pass its id (`omn sync list-remote`)")),
    }
}

fn doc(home: &Home, spec: &str) -> R<(Link, String)> {
    let c = home.load();
    let on_disk = std::path::absolute(spec).ok().filter(|p| p.is_file()).map(|p| p.canonicalize().unwrap_or(p));
    for l in &c.folders {
        let root = l.path.canonicalize().unwrap_or(l.path.clone());
        let rel = match &on_disk {
            Some(p) => p.strip_prefix(&root).ok().map(|r| r.to_string_lossy().replace('\\', "/")),
            None => spec.split_once('/').filter(|(f, _)| name_of(&l.path).eq_ignore_ascii_case(f) || *f == l.key).map(|(_, r)| r.to_string()),
        };
        let Some(rel) = rel else { continue };
        let rel = if l.path.join(&rel).is_file() || on_disk.is_some() { rel } else { ["xml", "md", "excalidraw", "sqlite"].iter().map(|e| format!("{rel}.{e}")).find(|r| l.path.join(r).is_file()).unwrap_or(rel) };
        return Ok((l.clone(), rel));
    }
    Err(fail("not_found", format!("{spec:?} isn't in a synced folder")).hint("write it as FOLDER/path/to/doc.xml, or give its path on disk"))
}

fn check_clone_dest(dest: &Path) -> Result<bool, Error> {
    match std::fs::read_dir(dest) {
        Ok(mut rd) => {
            if rd.next().is_some() {
                return Err(Error::Local(format!("{} is not empty", dest.display())));
            }
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(Error::Local(format!("{}: {e}", dest.display()))),
    }
}

fn commit_staged_dir(stage: &Path, dest: &Path, dest_existed: bool) -> Result<(), Error> {
    if dest_existed {
        std::fs::remove_dir(dest).map_err(|e| Error::Local(format!("{}: {e}", dest.display())))?;
    } else if dest.exists() {
        return Err(Error::Local(format!("{} already exists", dest.display())));
    }
    if let Err(e) = std::fs::rename(stage, dest) {
        if dest_existed {
            let _ = std::fs::create_dir(dest);
        }
        return Err(Error::Local(format!("{}: {e}", dest.display())));
    }
    Ok(())
}

fn clone(run: &Run, lib: &Library, dest: &Path, entries: Vec<TopFolderEntry>) -> Result<String, Error> {
    let dest_existed = check_clone_dest(dest)?;
    let parent = dest.parent().ok_or_else(|| Error::Local(format!("{} has no parent directory", dest.display())))?;
    std::fs::create_dir_all(parent).map_err(|e| Error::Local(format!("{}: {e}", parent.display())))?;
    let mut tops = TopFolders::open_with(entries, false, crate::session::open_top);
    tops.check(dest).map_err(|e| Error::Local(e.to_string()))?;
    let base_name = dest.file_name().and_then(|n| n.to_str()).filter(|n| !n.is_empty()).unwrap_or("clone");
    let temp = format!("clone-{}", uuid::Uuid::new_v4().simple());
    let stage = parent.join(format!(".{base_name}.omn-{temp}"));
    std::fs::create_dir_all(&stage).map_err(|e| Error::Local(format!("{}: {e}", stage.display())))?;
    let cleanup = |stage: &Path, temp: &str| {
        let _ = std::fs::remove_dir_all(stage);
        let _ = std::fs::remove_dir_all(run.home.state_dir(temp));
        let _ = std::fs::remove_file(run.home.dir().join("folders").join(format!("{temp}.lock")));
    };
    let link = Link { key: temp.clone(), path: stage.clone(), library: lib.id.clone(), merge: false, paused: false, apart: false };
    let first = local::sync_folder(run, &link, &|| false, &|_, d, t, _| if t > 0 { eprintln!("downloading {d}/{t}") });
    if let Err(e) = first {
        cleanup(&stage, &temp);
        return Err(e);
    }
    if let Err(e) = commit_staged_dir(&stage, dest, dest_existed) {
        cleanup(&stage, &temp);
        return Err(e);
    }
    let key = match tops.add(dest) {
        Ok(k) => k,
        Err(e) => {
            let _ = std::fs::remove_dir_all(dest);
            if dest_existed {
                let _ = std::fs::create_dir(dest);
            }
            cleanup(&stage, &temp);
            return Err(Error::Local(e.to_string()));
        }
    };
    let state = run.home.state_dir(&key);
    if let Some(p) = state.parent() { let _ = std::fs::create_dir_all(p); }
    let _ = std::fs::remove_dir_all(&state);
    std::fs::rename(run.home.state_dir(&temp), &state).map_err(|e| Error::Local(e.to_string()))?;
    let _ = std::fs::remove_file(run.home.dir().join("folders").join(format!("{temp}.lock")));
    let link = Link { key: key.clone(), path: dest.to_path_buf(), ..link };
    run.home.update(|c| { c.folders.retain(|x| x.key != key); c.folders.push(link) })?;
    run.home.set_last_state(&key, &SyncState::Synced { at: fdl_core::remote::cloud::now() });
    Ok(key)
}

pub fn status(home: &Home) -> CloudStatus {
    let c = home.load();
    let account = match (&c.user, home.token()) {
        (Some(u), Some(_)) if !c.expired => AccountState::SignedIn { email: u.email.clone(), name: u.name.clone(), picture: u.picture.clone() },
        (Some(u), _) => AccountState::Expired { email: u.email.clone() },
        _ => AccountState::SignedOut,
    };
    let signed_in = matches!(account, AccountState::SignedIn { .. });
    let api = api(home);
    let usage = signed_in.then(|| api.me().ok().map(|m| m.usage)).flatten();
    let libs = if signed_in { api.libraries().unwrap_or_default() } else { vec![] };
    let (entries, _) = TopFolders::entries();
    let folders = entries.iter().map(|e| {
        let link = c.link(&e.key);
        let state = match link {
            None if home.other_sync(&e.key) => SyncState::Attention(Reason::OtherSync),
            None => SyncState::Off,
            Some(_) => home.last_state(&e.key).unwrap_or(SyncState::Syncing { phase: Phase::Checking, done: 0, total: 0, bytes: None }),
        };
        FolderSync { key: e.key.clone(), name: name_of(&e.path), library: link.map(|l| l.library.clone()), state, conflicts: home.conflicts(&e.key) }
    }).collect();
    let elsewhere = libs.into_iter().filter(|l| !c.folders.iter().any(|x| x.library == l.id)).collect();
    let server = home.self_hosted().then(|| OwnServer { base: home.base.clone(), info: api.status().ok().and_then(|s| s.server), cloudflare: false });
    CloudStatus { account, usage, folders, elsewhere, server, sync_off: local::switched_off(&home.data), ..Default::default() }
}

fn resolve_storage_library(a: &Args) -> R<std::path::PathBuf> {
    if let Some(lib) = a.get("library") {
        return std::path::absolute(lib).map_err(|e| fail("bad_args", e.to_string()));
    }
    if let Some(spec) = a.get("in") {
        return Ok(top(spec)?.path);
    }
    let (entries, _) = TopFolders::entries();
    if let Some(first) = entries.first() {
        return Ok(first.path.clone());
    }
    Ok(fdl_core::store::Store::active_dir())
}

fn find_storage_profile<'a>(
    profiles: &'a [fdl_core::remote::storage_sync::SyncProfile],
    spec: &str,
) -> R<&'a fdl_core::remote::storage_sync::SyncProfile> {
    if let Some(p) = profiles.iter().find(|p| p.id == spec) {
        return Ok(p);
    }
    let hits: Vec<_> = profiles
        .iter()
        .filter(|p| p.id.starts_with(spec) || p.name.eq_ignore_ascii_case(spec))
        .collect();
    match hits.as_slice() {
        [p] => Ok(p),
        [] => Err(fail("not_found", format!("no storage sync backend {spec:?}")).hint("`omn sync storage status` lists configured backends")),
        _ => Err(fail("ambiguous", format!("several storage sync backends match {spec:?}")).hint("pass its full id (`omn sync storage status --json`)")),
    }
}

fn format_storage_outcome(o: &fdl_core::remote::storage_sync::SyncOutcome) -> String {
    let s = &o.summary;
    let mut parts = Vec::new();
    if s.uploaded > 0 { parts.push(format!("{} up", s.uploaded)); }
    if s.downloaded > 0 { parts.push(format!("{} down", s.downloaded)); }
    if o.merged > 0 { parts.push(format!("{} merged", o.merged)); }
    if s.deleted_local > 0 { parts.push(format!("{} local del", s.deleted_local)); }
    if s.deleted_remote > 0 { parts.push(format!("{} remote del", s.deleted_remote)); }
    if s.conflicts > 0 { parts.push(format!("{} conflict(s)", s.conflicts)); }
    if parts.is_empty() { "up to date".to_string() } else { parts.join(", ") }
}

fn storage_cmd(a: &Args, input: &mut crate::Input, out: &mut String) -> R<()> {
    let cfg_path = fdl_core::remote::storage_sync::MultiSyncConfig::config_path();
    let library_dir = resolve_storage_library(a)?;
    let secrets = fdl_core::remote::storage_sync::SecretStore::system();
    storage_cmd_with_input(a, &cfg_path, &library_dir, &secrets, input, out)
}

#[cfg(test)]
fn storage_cmd_with(
    a: &Args,
    cfg_path: &Path,
    library_dir: &Path,
    secrets: &fdl_core::remote::storage_sync::SecretStore,
    out: &mut String,
) -> R<()> {
    storage_cmd_with_input(a, cfg_path, library_dir, secrets, &mut crate::Input::buffered(None), out)
}

fn parse_bool_opt(key: &str, raw: &str) -> R<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Ok(true),
        "off" | "false" | "0" | "no" => Ok(false),
        _ => Err(fail("bad_args", format!("--set {key}={raw}: expected on or off"))),
    }
}

fn storage_cmd_with_input(
    a: &Args,
    cfg_path: &Path,
    library_dir: &Path,
    secrets: &fdl_core::remote::storage_sync::SecretStore,
    input: &mut crate::Input,
    out: &mut String,
) -> R<()> {
    use fdl_core::remote::storage_sync::{
        self, ConflictStrategy, EncryptionMode, ExportSelection, MultiSyncConfig, SpaceBindings, SyncDirection,
        SyncError, SyncRunOptions,
    };
    let json_out = a.has("json");
    let sub = a.pos.get(1).map(String::as_str).unwrap_or("status");
    let bindings_path = cfg_path
        .parent()
        .map(|p| p.join(storage_sync::SPACE_BINDINGS_FILE))
        .unwrap_or_else(SpaceBindings::file_path);
    let bindings = if bindings_path.is_file() {
        SpaceBindings::load_from(&bindings_path)
    } else if cfg_path == MultiSyncConfig::config_path() {
        SpaceBindings::load()
    } else {
        SpaceBindings::default()
    };
    match sub {
        "status" | "ls" => {
            let cfg = MultiSyncConfig::try_load_from(cfg_path, secrets).map_err(|e| fail("config_invalid", e))?;
            let mut resolved_cfg = cfg.clone();
            let state_root = bindings.resolve_for_library_dir(library_dir, &mut resolved_cfg);
            let states = storage_sync::load_all_backend_states(&state_root, library_dir, &resolved_cfg);
            let items: Vec<Value> = cfg.profiles.iter().map(|p| {
                let st = states.get(&p.id);
                json!({
                    "id": p.id,
                    "name": p.name,
                    "kind": p.backend.kind_name(),
                    "enabled": p.enabled,
                    "last_success_at": st.and_then(|s| s.last_success_at),
                    "last_error": st.and_then(|s| s.last_error.clone()),
                    "last_error_at": st.and_then(|s| s.last_error_at),
                    "last_summary": st.and_then(|s| s.last_summary.clone()),
                })
            }).collect();
            if json_out {
                *out += &format!("{}\n", json!({
                    "vault_path": cfg.vault_path,
                    "library_dir": library_dir,
                    "settings": cfg.settings,
                    "show_status_bar": cfg.settings.show_status_bar,
                    "backends": items,
                }));
                return Ok(());
            }
            if cfg.profiles.is_empty() {
                *out += "no storage sync backends configured (add one in Settings › Sync or `omn sync storage import`)\n";
                return Ok(());
            }
            for p in &cfg.profiles {
                let st = states.get(&p.id);
                let flag = if p.enabled { "on" } else { "off" };
                let last = match st.and_then(|s| s.last_success_at) {
                    Some(ts) => format!("last ok {}", fmt_time(ts.saturating_mul(1000))),
                    None => "never synced".to_string(),
                };
                let err_part = st
                    .and_then(|s| s.last_error.as_deref())
                    .map(|e| format!("\terror: {e}"))
                    .unwrap_or_default();
                let label = if p.name.trim().is_empty() { p.backend.kind_name() } else { p.name.as_str() };
                *out += &format!("{}\t{}\t{}\t{flag}\t{last}{err_part}\n", p.id, label, p.backend.kind_name());
            }
            Ok(())
        }
        "settings" => {
            let mut cfg = MultiSyncConfig::try_load_from(cfg_path, secrets).map_err(|e| fail("config_invalid", e))?;
            let mut changed = false;
            for kv in a.all("set") {
                let (k, v) = kv
                    .split_once('=')
                    .ok_or_else(|| fail("bad_args", format!("--set {kv:?}: write KEY=VALUE")))?;
                let key = k.trim();
                let val = v.trim();
                match key {
                    "direction" => {
                        cfg.settings.direction = match val {
                            "bidirectional" => SyncDirection::Bidirectional,
                            "incremental_push_only" | "push_only" => SyncDirection::IncrementalPushOnly,
                            "incremental_pull_only" | "pull_only" => SyncDirection::IncrementalPullOnly,
                            "incremental_push_and_delete" | "push_delete" => SyncDirection::IncrementalPushAndDelete,
                            "incremental_pull_and_delete" | "pull_delete" => SyncDirection::IncrementalPullAndDelete,
                            _ => return Err(fail("bad_args", format!("unknown direction {val:?}"))),
                        };
                    }
                    "conflict" => {
                        cfg.settings.conflict = match val {
                            "smart_merge" => ConflictStrategy::SmartMerge,
                            "keep_both" => ConflictStrategy::KeepBoth,
                            "keep_newer" => ConflictStrategy::KeepNewer,
                            "keep_larger" => ConflictStrategy::KeepLarger,
                            "keep_local" => ConflictStrategy::KeepLocal,
                            "keep_remote" => ConflictStrategy::KeepRemote,
                            _ => return Err(fail("bad_args", format!("unknown conflict strategy {val:?}"))),
                        };
                    }
                    "protect_modify_percentage" | "protect" => {
                        let pct: u8 = val.parse().map_err(|_| fail("bad_args", format!("--set {key}={val}: expected 1..100")))?;
                        if pct == 0 || pct > 100 {
                            return Err(fail("bad_args", format!("--set {key}={val}: must be between 1 and 100")));
                        }
                        cfg.settings.protect_modify_percentage = pct;
                    }
                    "accurate_mtime" => cfg.settings.accurate_mtime = parse_bool_opt(key, val)?,
                    "sync_underscore_items" | "underscore" => cfg.settings.sync_underscore_items = parse_bool_opt(key, val)?,
                    "auto_sync_mins" => {
                        cfg.settings.auto_sync_mins = val.parse().map_err(|_| fail("bad_args", format!("--set {key}={val}: expected integer minutes")))?;
                    }
                    "sync_on_save" => cfg.settings.sync_on_save = parse_bool_opt(key, val)?,
                    "sync_on_save_delay_secs" | "save_delay" => {
                        let secs: u64 = val.parse().map_err(|_| fail("bad_args", format!("--set {key}={val}: expected positive seconds")))?;
                        if secs == 0 {
                            return Err(fail("bad_args", format!("--set {key}={val}: must be at least 1")));
                        }
                        cfg.settings.sync_on_save_delay_secs = secs;
                    }
                    "show_status_bar" => cfg.settings.show_status_bar = parse_bool_opt(key, val)?,
                    "prefer_remote_history" => {
                        cfg.settings.prefer_remote_history = parse_bool_opt(key, val)?;
                        if cfg.settings.prefer_remote_history && cfg.settings.local_history_keep_count == 0 {
                            cfg.settings.local_history_keep_count = storage_sync::DEFAULT_LOCAL_HISTORY_KEEP_COUNT;
                        }
                    }
                    "local_history_keep_count" | "history_keep" => {
                        let count: u32 = val.parse().map_err(|_| fail("bad_args", format!("--set {key}={val}: expected positive integer")))?;
                        if count == 0 {
                            return Err(fail("bad_args", format!("--set {key}={val}: must be at least 1")));
                        }
                        cfg.settings.local_history_keep_count = count;
                    }
                    "encryption" | "encryption_mode" => {
                        cfg.settings.encryption.mode = match val {
                            "none" | "off" => EncryptionMode::None,
                            "omn_e2ee" | "e2ee" => EncryptionMode::OmnE2ee,
                            _ => return Err(fail("bad_args", format!("unknown encryption mode {val:?}"))),
                        };
                    }
                    "encrypt_filenames" => cfg.settings.encryption.encrypt_filenames = parse_bool_opt(key, val)?,
                    other => return Err(fail("bad_args", format!("unknown storage sync setting {other:?}"))),
                }
                changed = true;
            }
            if let Some(pw) = a.get("passphrase") {
                secrets.set_global_passphrase(pw).map_err(|e| fail("io", e))?;
                changed = true;
            }
            if changed {
                cfg.settings.validate().map_err(|e| fail("bad_args", e))?;
                cfg.save_to(cfg_path, secrets).map_err(|e| fail("io", e))?;
            }
            let has_passphrase = secrets.get_global_passphrase().ok().flatten().is_some();
            if json_out {
                *out += &format!("{}\n", json!({
                    "settings": cfg.settings,
                    "has_passphrase": has_passphrase,
                }));
                return Ok(());
            }
            let s = &cfg.settings;
            *out += &format!(
                "direction\t{:?}\nconflict\t{:?}\nprotect_modify_percentage\t{}%\naccurate_mtime\t{}\nsync_underscore_items\t{}\nencryption\t{:?} (filenames={}, passphrase={})\nauto_sync_mins\t{}\nsync_on_save\t{} (delay={}s)\nshow_status_bar\t{}\nprefer_remote_history\t{} (keep_local={})\n",
                s.direction,
                s.conflict,
                s.protect_modify_percentage,
                s.accurate_mtime,
                s.sync_underscore_items,
                s.encryption.mode,
                s.encryption.encrypt_filenames,
                if has_passphrase { "set" } else { "unset" },
                s.auto_sync_mins,
                s.sync_on_save,
                s.sync_on_save_delay_secs,
                s.show_status_bar,
                s.prefer_remote_history,
                s.local_history_keep_count,
            );
            Ok(())
        }
        "now" => {
            let cfg = MultiSyncConfig::try_load_from(cfg_path, secrets).map_err(|e| fail("config_invalid", e))?;
            if cfg.profiles.is_empty() {
                return Err(fail("not_configured", "no storage sync backends configured").hint("configure one in Settings › Sync or `omn sync storage import`"));
            }
            if !a.has("force") && !cfg.matches_vault(library_dir) && bindings.find_space_id_for_dir(library_dir).is_none() {
                return Err(fail("vault_mismatch", format!("configured vault ({}) differs from active library ({})", cfg.vault_path, library_dir.display()))
                    .hint("pass --in FOLDER / --library DIR for that vault, or --force to sync anyway"));
            }
            let single = a.pos.get(2).map(String::as_str);
            let only_backends = match single {
                Some(spec) => {
                    let p = find_storage_profile(&cfg.profiles, spec)?;
                    if !p.enabled && !a.has("force") {
                        return Err(fail("disabled", format!("backend {:?} is disabled", p.name)).hint("enable it in Settings › Sync or pass --force"));
                    }
                    Some(vec![p.id.clone()])
                }
                None => None,
            };
            let mut run_cfg = cfg.clone();
            let state_root = bindings.resolve_for_library_dir(library_dir, &mut run_cfg);
            if let Some(ids) = &only_backends {
                for p in &mut run_cfg.profiles {
                    if ids.contains(&p.id) { p.enabled = true; }
                }
            }
            let opts = SyncRunOptions {
                override_protect: a.has("override-protect"),
                only_backends,
                max_passes: 2,
                ..Default::default()
            };
            let report = storage_sync::sync_multi(library_dir, &state_root, &run_cfg, secrets, &opts);
            if report.results.is_empty() {
                if json_out {
                    *out += &format!("{}\n", json!(report));
                } else {
                    *out += "no enabled storage sync backends\n";
                }
                return Ok(());
            }
            if json_out {
                *out += &format!("{}\n", json!(report));
            } else {
                for r in &report.results {
                    let label = if r.backend_name.trim().is_empty() { r.backend_id.as_str() } else { r.backend_name.as_str() };
                    match &r.outcome {
                        Ok(o) => *out += &format!("{label}\t{}\n", format_storage_outcome(o)),
                        Err(e) => *out += &format!("{label}\terror: {e}\n"),
                    }
                }
            }
            if single.is_some()
                && let Some(first) = report.results.first()
                && let Err(e) = &first.outcome
            {
                let f = match e {
                    SyncError::ProtectAborted { .. } => fail("protect_aborted", e.to_string()).hint("review the changes and pass --override-protect to proceed once"),
                    SyncError::AuthRequired(_) => fail("auth_required", e.to_string()).hint("reconnect the OAuth backend in Settings › Sync"),
                    SyncError::EncryptionMismatch(_) => fail("encryption_mismatch", e.to_string()),
                    SyncError::ConfigInvalid(_) => fail("config_invalid", e.to_string()),
                    _ => fail("sync", e.to_string()),
                };
                return Err(f);
            }
            if !report.all_ok() {
                let failed = report.results.iter().filter(|r| r.outcome.is_err()).count();
                let total = report.results.len();
                let any_protect = report.results.iter().any(|r| matches!(r.outcome, Err(SyncError::ProtectAborted { .. })));
                let msg = if failed == total {
                    "every storage backend failed to sync".to_string()
                } else {
                    format!("{failed} of {total} storage backends failed to sync")
                };
                let mut f = fail("sync", msg);
                if any_protect { f = f.hint("one or more backends tripped protect_modify_percentage; pass --override-protect to proceed once"); }
                return Err(f);
            }
            Ok(())
        }
        "test" => {
            let cfg = MultiSyncConfig::try_load_from(cfg_path, secrets).map_err(|e| fail("config_invalid", e))?;
            let mut run_cfg = cfg.clone();
            let _ = bindings.resolve_for_library_dir(library_dir, &mut run_cfg);
            let spec = a.pos.get(2).map(String::as_str).ok_or_else(|| fail("usage", "missing a backend id or name").hint("`omn sync storage status` lists them"))?;
            let p = find_storage_profile(&run_cfg.profiles, spec)?;
            storage_sync::test_profile(p, &run_cfg.settings, secrets).map_err(|e| fail("sync", e))?;
            *out += &if json_out {
                format!("{}\n", json!({ "id": p.id, "name": p.name, "ok": true }))
            } else {
                format!("{}\tok\n", if p.name.is_empty() { p.id.as_str() } else { p.name.as_str() })
            };
            Ok(())
        }
        "export" => {
            let cfg = MultiSyncConfig::try_load_from(cfg_path, secrets).map_err(|e| fail("config_invalid", e))?;
            let mut backend_ids = Vec::new();
            for spec in a.all("backend") {
                backend_ids.push(find_storage_profile(&cfg.profiles, spec)?.id.clone());
            }
            let include_backends = !matches!(a.get("backends"), Some("none" | "false" | "0"));
            let sel = ExportSelection {
                backend_ids,
                include_backends,
                include_sync_options: !a.has("no-options"),
                include_encryption_settings: !a.has("no-encryption"),
                include_secrets: a.has("include-secrets"),
                include_status_bar: !a.has("no-status-bar"),
                encrypt_bundle_passphrase: a.get("passphrase").map(String::from),
            };
            let as_uri = a.has("uri") || a.has("qr");
            if as_uri {
                let uri = storage_sync::export_partial_uri(&cfg, secrets, &sel).map_err(|e| fail("sync", e))?;
                if json_out {
                    *out += &format!("{}\n", json!({ "uri": uri, "includes_secrets": sel.include_secrets, "encrypted": sel.encrypt_bundle_passphrase.as_deref().is_some_and(|s| !s.is_empty()) }));
                } else {
                    if a.has("qr") {
                        *out += &format!("{}\n", local::qr_text(&uri));
                    }
                    *out += &format!("{uri}\n");
                }
            } else {
                let payload = storage_sync::export_partial_json(&cfg, secrets, &sel).map_err(|e| fail("sync", e))?;
                *out += &format!("{payload}\n");
            }
            Ok(())
        }
        "import" => {
            let spec = a.pos.get(2).map(String::as_str).unwrap_or("-");
            let raw = if spec == "-" {
                input.prompt_or_stdin("a sync settings JSON or ohmynotes://sync-import URI")?
            } else if Path::new(spec).is_file() {
                std::fs::read_to_string(spec).map_err(|e| fail("io", format!("read {spec}: {e}")))?
            } else {
                spec.to_string()
            };
            let preview = storage_sync::parse_import_payload(&raw, a.get("passphrase"))
                .map_err(|e| fail("bad_args", e))?;
            if a.has("dry-run") {
                if json_out {
                    *out += &format!("{}\n", json!({
                        "dry_run": true,
                        "exported_at": preview.exported_at,
                        "includes_secrets": preview.includes_secrets,
                        "was_encrypted": preview.was_encrypted,
                        "settings": preview.settings,
                        "show_status_bar": preview.settings.show_status_bar,
                        "profiles": preview.profiles.iter().map(|p| json!({
                            "id": p.id, "name": p.name, "kind": p.backend.kind_name(), "enabled": p.enabled,
                        })).collect::<Vec<_>>(),
                    }));
                } else {
                    *out += &format!(
                        "preview: {} backend(s), global_settings={}, secrets={}, encrypted={}\n",
                        preview.profiles.len(),
                        !preview.settings.is_empty(),
                        preview.includes_secrets,
                        preview.was_encrypted
                    );
                    for p in &preview.profiles {
                        *out += &format!("  {}\t{}\t{}\n", p.id, p.name, p.backend.kind_name());
                    }
                }
                return Ok(());
            }
            let mut cfg = MultiSyncConfig::try_load_from(cfg_path, secrets).map_err(|e| fail("config_invalid", e))?;
            let report = storage_sync::apply_import(&mut cfg, secrets, &preview)
                .map_err(|e| fail("sync", e))?;
            if cfg.vault_path.is_empty() {
                cfg.vault_path = library_dir.display().to_string();
            }
            cfg.save_to(cfg_path, secrets).map_err(|e| fail("io", e))?;
            if json_out {
                *out += &format!("{}\n", json!({
                    "added": report.added,
                    "updated": report.updated,
                    "updated_global_settings": report.updated_global_settings,
                    "preserved_secrets": report.preserved_secrets,
                    "was_encrypted": preview.was_encrypted,
                }));
            } else {
                *out += &format!(
                    "imported: {} added, {} updated, global_settings={}, {} existing secret(s) preserved\n",
                    report.added, report.updated, report.updated_global_settings, report.preserved_secrets
                );
            }
            Ok(())
        }
        other => Err(fail("usage", format!("no `omn sync storage {other}`")).hint("status, settings, now, test, export or import")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn times_print_in_the_local_zone_once() {
        let t = fdl_core::time::local_to_unix(2026, 12, 5, 7, 46) as u64;
        assert_eq!(super::fmt_time(t * 1000 + 59_999), "2026-12-05 07:46");
    }

    #[test]
    fn clone_staging_keeps_dest_clean_for_idempotent_retry() {
        let tmp = fdl_core::vfs::TestDir::new("omn-cli-clone-stage");
        std::fs::create_dir_all(&*tmp).unwrap();

        let fresh = tmp.join("fresh");
        assert!(!super::check_clone_dest(&fresh).unwrap());
        let stage1 = tmp.join(".fresh.omn-clone-1");
        std::fs::create_dir_all(&stage1).unwrap();
        std::fs::write(stage1.join("partial.xml"), "half").unwrap();
        std::fs::remove_dir_all(&stage1).unwrap();
        assert!(!fresh.exists());
        assert!(!super::check_clone_dest(&fresh).unwrap());

        let stage2 = tmp.join(".fresh.omn-clone-2");
        std::fs::create_dir_all(&stage2).unwrap();
        std::fs::write(stage2.join("done.xml"), "full").unwrap();
        super::commit_staged_dir(&stage2, &fresh, false).unwrap();
        assert!(!stage2.exists());
        assert_eq!(std::fs::read_to_string(fresh.join("done.xml")).unwrap(), "full");
        assert!(super::check_clone_dest(&fresh).is_err());

        let empty = tmp.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(super::check_clone_dest(&empty).unwrap());
        let stage3 = tmp.join(".empty.omn-clone-3");
        std::fs::create_dir_all(&stage3).unwrap();
        std::fs::write(stage3.join("ok.xml"), "ok").unwrap();
        super::commit_staged_dir(&stage3, &empty, true).unwrap();
        assert_eq!(std::fs::read_to_string(empty.join("ok.xml")).unwrap(), "ok");
    }

    #[test]
    fn deploy_and_sync_errors_include_actionable_cloudflare_hints() {
        use fdl_core::remote::Error;
        let auth = super::deploy_err(Error::Auth("bad token".into()), true);
        assert!(auth.hint.as_deref().unwrap_or("").contains("10000") && auth.hint.as_deref().unwrap_or("").contains("wrangler@4 login"));
        let sub = super::deploy_err(Error::Other("Cloudflare: not found (workers/subdomain)".into()), true);
        assert!(sub.hint.as_deref().unwrap_or("").contains("workers.dev"));
        let tls = super::deploy_err(Error::Offline("https://sync.example.workers.dev doesn't answer yet".into()), false);
        assert!(tls.hint.as_deref().unwrap_or("").contains("TLS certificate"));
        let limit = super::deploy_err(Error::Other("Cloudflare error 1027".into()), false);
        assert!(limit.hint.as_deref().unwrap_or("").contains("1027") && limit.hint.as_deref().unwrap_or("").contains("00:00 UTC"));
        let rate = super::err(Error::RateLimited { reset: None });
        assert!(rate.hint.as_deref().unwrap_or("").contains("1027"));
    }

    #[test]
    fn storage_cli_status_settings_export_and_import_roundtrip() {
        use fdl_core::remote::s3::S3Config;
        use fdl_core::remote::storage_sync::{
            BackendConfig, ConflictStrategy, GlobalSyncSettings, MULTI_CONFIG_VERSION, MultiSyncConfig, SecretStore,
            SyncDirection, SyncProfile,
        };
        let tmp = std::env::temp_dir().join(format!("omn-cli-storage-{}", uuid::Uuid::new_v4()));
        let vault = tmp.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        let cfg_path = tmp.join("storage-sync.json");
        let secrets = SecretStore::memory();

        let mut s3 = S3Config::default();
        s3.endpoint = "https://s3.example.com".into();
        s3.bucket = "notes".into();
        s3.access_key = "AK_CLI".into();
        s3.secret_key = "SK_CLI".into();
        let mut prof = SyncProfile::new("Work S3", BackendConfig::S3(s3));
        prof.id = "p-s3".into();
        let cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: vault.display().to_string(),
            settings: GlobalSyncSettings {
                direction: SyncDirection::IncrementalPushOnly,
                conflict: ConflictStrategy::KeepNewer,
                show_status_bar: true,
                ..Default::default()
            },
            profiles: vec![prof],
        };
        cfg.save_to(&cfg_path, &secrets).unwrap();

        let mut out = String::new();
        let a = crate::parse(["storage", "status", "--json"].into_iter().map(String::from).collect()).unwrap();
        super::storage_cmd_with(&a, &cfg_path, &vault, &secrets, &mut out).unwrap();
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["backends"].as_array().unwrap().len(), 1);
        assert_eq!(v["backends"][0]["id"], "p-s3");
        assert_eq!(v["settings"]["direction"], "incremental_push_only");
        assert_eq!(v["settings"]["conflict"], "keep_newer");

        let mut set_out = String::new();
        let a_set = crate::parse([
            "storage", "settings",
            "--set", "protect_modify_percentage=35",
            "--set", "sync_on_save=on",
            "--set", "sync_on_save_delay_secs=10",
            "--set", "sync_underscore_items=off",
            "--set", "prefer_remote_history=on",
            "--set", "local_history_keep_count=5",
            "--json",
        ].into_iter().map(String::from).collect()).unwrap();
        super::storage_cmd_with(&a_set, &cfg_path, &vault, &secrets, &mut set_out).unwrap();
        let sv: serde_json::Value = serde_json::from_str(&set_out).unwrap();
        assert_eq!(sv["settings"]["protect_modify_percentage"], 35);
        assert_eq!(sv["settings"]["sync_on_save"], true);
        assert_eq!(sv["settings"]["sync_on_save_delay_secs"], 10);
        assert_eq!(sv["settings"]["sync_underscore_items"], false);
        assert_eq!(sv["settings"]["prefer_remote_history"], true);
        assert_eq!(sv["settings"]["local_history_keep_count"], 5);

        let mut uri_out = String::new();
        let a_exp = crate::parse(["storage", "export", "--backend", "Work S3", "--uri", "--passphrase", "secret123"].into_iter().map(String::from).collect()).unwrap();
        super::storage_cmd_with(&a_exp, &cfg_path, &vault, &secrets, &mut uri_out).unwrap();
        let uri = uri_out.trim().to_string();
        assert!(uri.starts_with("ohmynotes://sync-import?v=1&d="));

        let dst_cfg = tmp.join("dst-sync.json");
        let dst_secrets = SecretStore::memory();
        let mut dry_out = String::new();
        let a_dry = crate::parse(["storage", "import", &uri, "--passphrase", "secret123", "--dry-run", "--json"].into_iter().map(String::from).collect()).unwrap();
        super::storage_cmd_with(&a_dry, &dst_cfg, &vault, &dst_secrets, &mut dry_out).unwrap();
        let dry: serde_json::Value = serde_json::from_str(&dry_out).unwrap();
        assert_eq!(dry["dry_run"], true);
        assert_eq!(dry["was_encrypted"], true);
        assert_eq!(dry["settings"]["protect_modify_percentage"], 35);
        assert!(!dst_cfg.exists());

        let mut imp_out = String::new();
        let a_imp = crate::parse(["storage", "import", &uri, "--passphrase", "secret123", "--json"].into_iter().map(String::from).collect()).unwrap();
        super::storage_cmd_with(&a_imp, &dst_cfg, &vault, &dst_secrets, &mut imp_out).unwrap();
        let imp: serde_json::Value = serde_json::from_str(&imp_out).unwrap();
        assert_eq!(imp["added"], 1);
        assert_eq!(imp["updated_global_settings"], true);
        let reloaded = MultiSyncConfig::load_from(&dst_cfg, &dst_secrets);
        assert_eq!(reloaded.profiles.len(), 1);
        assert_eq!(reloaded.settings.direction, SyncDirection::IncrementalPushOnly);
        assert_eq!(reloaded.settings.conflict, ConflictStrategy::KeepNewer);
        assert_eq!(reloaded.settings.protect_modify_percentage, 35);
        assert!(reloaded.settings.sync_on_save);
        assert_eq!(reloaded.settings.sync_on_save_delay_secs, 10);
        assert!(!reloaded.settings.sync_underscore_items);
        assert!(reloaded.settings.prefer_remote_history);
        assert_eq!(reloaded.settings.local_history_keep_count, 5);

        let corrupt_cfg = tmp.join("corrupt-sync.json");
        std::fs::write(&corrupt_cfg, b"{broken json").unwrap();
        let mut corrupt_out = String::new();
        let a_corrupt = crate::parse(["storage", "status"].into_iter().map(String::from).collect()).unwrap();
        let err = super::storage_cmd_with(&a_corrupt, &corrupt_cfg, &vault, &secrets, &mut corrupt_out).unwrap_err();
        assert_eq!(err.code, "config_invalid");
        assert_eq!(std::fs::read(&corrupt_cfg).unwrap(), b"{broken json");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn storage_cli_now_returns_error_on_partial_backend_failure_and_uses_space_bindings() {
        use fdl_core::remote::storage_sync::{
            BackendConfig, MULTI_CONFIG_VERSION, MultiSyncConfig, SPACE_BINDINGS_FILE, SecretStore, SpaceBindings,
            SyncProfile,
        };
        use fdl_core::remote::webdav::WebDavConfig;
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen_paths: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_bg = seen_paths.clone();
        let handle = std::thread::spawn(move || {
            listener.set_nonblocking(false).unwrap();
            for stream in listener.incoming().take(6) {
                let Ok(mut s) = stream else { break };
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first = req.lines().next().unwrap_or("");
                let mut parts = first.split_whitespace();
                let method = parts.next().unwrap_or("");
                let target = parts.next().unwrap_or("").to_string();
                seen_bg.lock().unwrap().push(format!("{method} {target}"));
                let resp = match method {
                    "REPORT" => "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                    "PROPFIND" => {
                        let xml = format!(
                            "<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>{target}</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"
                        );
                        format!("HTTP/1.1 207 Multi-Status\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{xml}", xml.len())
                    }
                    _ => "HTTP/1.1 201 Created\r\nETag: \"e1\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                };
                let _ = s.write_all(resp.as_bytes());
                let _ = s.flush();
            }
        });

        let tmp = std::env::temp_dir().join(format!("omn-cli-partial-{}", uuid::Uuid::new_v4()));
        let vault = tmp.join("Research");
        std::fs::create_dir_all(&vault).unwrap();
        let cfg_path = tmp.join("storage-sync.json");
        let secrets = SecretStore::memory();

        let mut ok_p = SyncProfile::new(
            "Local DAV",
            BackendConfig::WebDav(WebDavConfig {
                url: format!("http://127.0.0.1:{port}/dav"),
                remote_path: String::new(),
                username: "u".into(),
                password: "p".into(),
            }),
        );
        ok_p.id = "p-ok".into();
        let mut bad_p = SyncProfile::new(
            "Broken DAV",
            BackendConfig::WebDav(WebDavConfig {
                url: "not-a-valid-url".into(),
                remote_path: String::new(),
                username: String::new(),
                password: String::new(),
            }),
        );
        bad_p.id = "p-bad".into();

        let mut bindings = SpaceBindings::default();
        bindings.reconcile_space(&mut MultiSyncConfig::default(), "sp-cli", &vault);
        bindings.sync_profile_bindings("sp-cli", "Notes", &vault, &[ok_p.clone(), bad_p.clone()]);
        bindings.save_to(&tmp.join(SPACE_BINDINGS_FILE)).unwrap();

        let cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: vault.display().to_string(),
            profiles: vec![ok_p, bad_p],
            ..Default::default()
        };
        cfg.save_to(&cfg_path, &secrets).unwrap();

        let mut out = String::new();
        let a_now = crate::parse(["storage", "now"].into_iter().map(String::from).collect()).unwrap();
        let err = super::storage_cmd_with(&a_now, &cfg_path, &vault, &secrets, &mut out).unwrap_err();
        assert!(err.message.contains("1 of 2"), "partial failure must return error: {err:?}");
        assert!(
            seen_paths.lock().unwrap().iter().any(|p| p.contains("/dav/Notes")),
            "CLI must resolve SpaceBindings auto-bound remote folder 'Notes', saw: {:?}",
            seen_paths.lock().unwrap()
        );
        drop(handle);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
