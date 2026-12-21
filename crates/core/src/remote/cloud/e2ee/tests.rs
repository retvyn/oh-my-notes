use super::keys::*;
use super::log::*;
use super::pair::*;
use super::recovery::*;
use super::*;
use crate::remote::cloud::Kind;
use ed25519_dalek::SigningKey;

fn lib() -> LibraryKey { LibraryKey::derive(&[7; 32], "l_test", 1) }

#[test]
fn sealed_objects_padding_meta_rows_and_wrapped_keys_reject_tamper() {
    let k = lib();
    let refs = vec!["ab".repeat(20), "cd".repeat(20)];
    let (id, env) = k.seal_object(Kind::Tree, b"a tree", &refs);
    assert_eq!(id.len(), 40);
    assert_eq!(id, k.object_id(Kind::Tree, b"a tree"));
    let o = k.open_object(&id, &env).unwrap();
    assert_eq!((o.kind, o.refs.clone(), o.plain.as_slice()), (Kind::Tree, refs.clone(), &b"a tree"[..]));
    let h = Header::parse(&env).unwrap();
    assert_eq!((h.kind, h.epoch, h.refs), (Kind::Tree, 1, refs));
    for i in 0..env.len() {
        let mut bad = env.clone();
        bad[i] ^= 1;
        assert!(k.open_object(&id, &bad).is_err(), "byte {i}");
    }
    let (other, _) = k.seal_object(Kind::Tree, b"another", &[]);
    assert!(k.open_object(&other, &env).is_err());
    assert!(LibraryKey::derive(&[7; 32], "l_other", 1).open_object(&id, &env).is_err());
    assert!(LibraryKey::derive(&[7; 32], "l_test", 2).open_object(&id, &env).is_err());
    assert!(LibraryKey::derive(&[8; 32], "l_test", 1).open_object(&id, &env).is_err());
    assert_ne!(k.object_id(Kind::Blob, b"a tree"), id);

    let a = LibraryKey::derive(&[1; 32], "l", 1).object_id(Kind::Blob, b"known");
    let b = LibraryKey::derive(&[2; 32], "l", 1).object_id(Kind::Blob, b"known");
    assert_ne!(a, b);
    assert_ne!(a, crate::remote::cloud::object::object_sha(Kind::Blob, b"known"));

    for n in [0usize, 1, 2, 3, 100, 1000, 4095, 4096, 65537, 1 << 20, (1 << 20) + 1, 10_000_000] {
        let p = padme(n);
        assert!(p >= n && (p - n) as f64 <= n as f64 * 0.12 + 1.0, "{n} → {p}");
        if n <= 65537 { assert_eq!(unpad(pad(&vec![0xAA; n])).unwrap().len(), n); }
    }
    assert_eq!(padme(1000), 1024);
    assert_eq!(pad(&[1; 9000]).len(), pad(&[1; 9100]).len());
    assert_eq!(unpad(pad(&[0, 0, 0])).unwrap().as_slice(), &[0, 0, 0]);

    let m = k.seal_meta(b"{\"name\":\"Notes\"}");
    assert_eq!(k.open_meta(&m).unwrap().as_slice(), b"{\"name\":\"Notes\"}");
    assert!(LibraryKey::derive(&[7; 32], "l_x", 1).open_meta(&m).is_err());
    let tag = k.path_tag("a/b.md");
    assert_eq!(tag, k.path_tag("a/b.md"));
    assert_ne!(tag, k.path_tag("a/c.md"));
    assert_ne!(tag, LibraryKey::derive(&[7; 32], "l_test", 2).path_tag("a/b.md"));
    let r = k.seal_row(&tag, "c1", b"row");
    assert_eq!(k.open_row(&tag, "c1", &r).unwrap().as_slice(), b"row");
    assert!(k.open_row(&tag, "c2", &r).is_err());
    assert!(k.open_row(&k.path_tag("x"), "c1", &r).is_err());

    let ark = secret();
    let lk = new_library_key();
    let w = wrap_library_key(&ark, "l1", 3, &lk);
    assert_eq!(*unwrap_library_key(&ark, "l1", 3, &w).unwrap(), *lk);
    assert!(unwrap_library_key(&ark, "l2", 3, &w).is_err());
    assert!(unwrap_library_key(&ark, "l1", 4, &w).is_err());
    assert!(unwrap_library_key(&secret(), "l1", 3, &w).is_err());
}

#[test]
fn x_wing_draft_vectors_and_sealed_boxes() {
    let me = xwing::PrivateKey::generate();
    let pk = me.public();
    assert_eq!(pk.to_bytes().len(), xwing::PK_BYTES);
    assert!(xwing::Public::from_bytes(&pk.to_bytes()).unwrap() == pk);
    let (ct, ss) = pk.encapsulate();
    assert_eq!(ct.len(), xwing::CT_BYTES);
    assert_eq!(*me.decapsulate(&ct).unwrap(), *ss);
    assert!(xwing::PrivateKey::from_seed(me.seed()).public() == pk);
    let b = xwing::seal_to(&pk, "root 1", b"the root key");
    assert_eq!(xwing::open_box(&me, "root 1", &b).unwrap().as_slice(), b"the root key");
    assert!(xwing::open_box(&me, "root 2", &b).is_err());
    assert!(xwing::open_box(&xwing::PrivateKey::generate(), "root 1", &b).is_err());
    let mut bad = b.clone();
    bad[5] ^= 1;
    assert!(xwing::open_box(&me, "root 1", &bad).is_err());

    let v: Vec<serde_json::Value> = serde_json::from_str(include_str!("xwing-vectors.json")).unwrap();
    for t in v {
        let h = |k: &str| unhex(t[k].as_str().unwrap()).unwrap();
        let k = xwing::PrivateKey::from_seed(&h("sk").try_into().unwrap());
        assert_eq!(k.public().to_bytes(), h("pk"));
        let e = h("eseed");
        let (ct, ss) = k.public().encapsulate_from(&e[..32].try_into().unwrap(), &e[32..].try_into().unwrap());
        assert_eq!(ct, h("ct"));
        assert_eq!(ss.to_vec(), h("ss"));
        assert_eq!(k.decapsulate(&ct).unwrap().to_vec(), h("ss"));
    }
}

#[test]
fn recovery_codes_words_and_passwords_validate_and_reject_typos() {
    let r = RecoveryKey::generate();
    let code = r.code().unwrap();
    assert_eq!(code.len(), 34);
    assert!(code.split('-').all(|g| g.len() == 4) && code.split('-').count() == 7, "{code}");
    assert!(code.chars().all(|c| c == '-' || c.is_ascii_digit() || (c.is_ascii_uppercase() && !"ILOU".contains(c))), "{code}");
    let same = |t: &str| RecoveryKey::parse(t).map(|k| k.bytes() == r.bytes()).unwrap_or(false);
    for variant in [code.clone(), code.to_lowercase(), code.replace('-', ""), format!("  {}  ", code.replace('-', " ")), code.replace('0', "O").replace('1', "l"), code.replace('1', "I")] {
        assert!(same(&variant), "{variant}");
    }
    assert_eq!(RecoveryKey::parse(&code).unwrap().code().unwrap(), code);
    assert!(RecoveryKey::random().code().is_none() && RecoveryKey::from_bytes(*r.bytes()).code().is_none());
    let flat = code.replace('-', "");
    assert_eq!(RecoveryKey::parse(&flat[1..]).err().unwrap().0, "27 characters, not 28");
    assert_eq!(RecoveryKey::parse(&format!("U{}", &flat[1..])).err().unwrap().0, "character 1 isn't in the code");
    let mut misses = 0;
    for i in 0..40u8 {
        let k = RecoveryKey::from_code_bytes_for_test([i; 16]);
        let f = k.code().unwrap().replace('-', "");
        let mut changed: Vec<char> = f.chars().collect();
        changed[3] = if changed[3] == 'A' { 'B' } else { 'A' };
        let mut swapped: Vec<char> = f.chars().collect();
        swapped.swap(5, 6);
        for t in [changed.into_iter().collect::<String>(), swapped.into_iter().collect()] {
            if t == f { continue }
            match RecoveryKey::parse(&t) { Err(e) => assert_eq!(e.0, "a character is wrong: the check doesn't add up"), Ok(o) => { misses += 1; assert!(o.bytes() != k.bytes()) } }
        }
    }
    assert!(misses <= 1, "{misses}");

    let rw = RecoveryKey::random();
    let en = rw.words(false);
    assert_eq!(en.len(), 24);
    let back = RecoveryKey::parse(&en.join(" ").to_uppercase()).unwrap();
    assert!(back.recipient().public() == rw.recipient().public());
    assert_eq!(back.signer().verifying_key(), rw.signer().verifying_key());
    assert!(RecoveryKey::parse(&rw.words(true).concat()).unwrap().recipient().public() == rw.recipient().public());
    assert!(RecoveryKey::parse(&format!("  {}  ", en.join(",  "))).is_ok());
    let mut typo = en.clone();
    typo[4] = "notaword".into();
    assert_eq!(RecoveryKey::parse(&typo.join(" ")).err().unwrap().0, "word 5 isn't on the list");
    for i in 1..=16u8 {
        let w = RecoveryKey::from_bytes([i; 32]).words(false);
        let mut swapped = w.clone();
        swapped.swap(0, 1);
        if swapped != w { assert!(RecoveryKey::parse(&swapped.join(" ")).is_err(), "key {i}") }
    }
    assert!(RecoveryKey::parse(&en[..23].join(" ")).is_err());

    let p = PasswordParams { m: 19 * 1024, t: 2, p: 1, salt: vec![9; 16] };
    let a = password_recipient("correct horse battery", &p).unwrap();
    assert!(password_recipient("correct horse battery", &p).unwrap().public() == a.public());
    assert!(password_recipient("correct horse batterz", &p).unwrap().public() != a.public());
    assert!(password_recipient("short", &p).is_err());
    assert!(password_recipient("correct horse battery", &PasswordParams { m: 1024, ..p }).is_err());
    assert_eq!(PasswordParams::new().m, 128 * 1024);
}

fn body(seq: u64, prev: &str, signer: &SigningKey, action: Action) -> Body {
    Body { seq, prev: prev.into(), signer: hex(signer.verifying_key().as_bytes()), time: 0, action }
}

fn device(id: &str) -> (SigningKey, Action) {
    let s = SigningKey::from_bytes(&random());
    let x = xwing::PrivateKey::generate();
    let a = Action::AddDevice { device: id.into(), sign: hex(s.verifying_key().as_bytes()), xwing: b64::enc(&x.public().to_bytes()), name: String::new() };
    (s, a)
}

#[test]
fn device_log_enforces_signatures_links_cosigs_and_escrow_limits() {
    let held = |k: &RecoveryKey, kind: &str| Recipient { kind: kind.into(), sign: hex(k.signer().verifying_key().as_bytes()), xwing: b64::enc(&k.recipient().public().to_bytes()), params: None };
    let r = RecoveryKey::generate();
    let rs = r.signer();
    let rsign = hex(rs.verifying_key().as_bytes());
    let mut log = vec![Record::sign(&body(0, "", &rs, Action::Genesis { recovery: held(&r, "recovery"), check: "c".into() }), &rs)];
    let (a, add_a) = device("a");
    log.push(Record::sign(&body(1, &log[0].hash(), &rs, add_a), &rs));
    let (b, add_b) = device("b");
    log.push(Record::sign(&body(2, &log[1].hash(), &a, add_b), &a));
    let m = verify(&log, Some(&rsign), None).unwrap();
    assert_eq!((m.devices.len(), m.recipients().len()), (2, 3));
    let seen = m.last.clone();
    log.push(Record::sign(&body(3, &log[2].hash(), &a, Action::Revoke { device: "b".into() }), &a));
    log.push(Record::sign(&body(4, &log[3].hash(), &a, Action::Rotate { epoch: 2, check: "h".into() }), &a));
    let m = verify(&log, Some(&rsign), Some(&seen)).unwrap();
    assert_eq!((m.epoch, m.recipients().len()), (2, 2));
    assert!(m.signer_at(&hex(b.verifying_key().as_bytes()), 2).is_some() && m.signer_at(&hex(b.verifying_key().as_bytes()), 3).is_none());
    let mut by_b = log.clone();
    by_b.push(Record::sign(&body(5, &log[4].hash(), &b, Action::Rotate { epoch: 3, check: "h".into() }), &b));
    assert!(verify(&by_b, None, None).is_err());
    assert!(verify(&log[..2], None, Some(&seen)).is_err());
    let mut fork = log[..2].to_vec();
    let (_, add_c) = device("c");
    fork.push(Record::sign(&body(2, &log[1].hash(), &rs, add_c), &rs));
    assert!(verify(&fork, None, Some(&seen)).is_err());
    let mut broken = log.clone();
    broken.remove(2);
    assert!(verify(&broken, None, None).is_err());
    let mut forged = log.clone();
    forged[3] = Record { body: forged[3].body.replace("\"b\"", "\"a\""), sig: forged[3].sig.clone(), cosig: None };
    assert!(verify(&forged, None, None).is_err());
    assert!(verify(&log, Some(&hex(SigningKey::from_bytes(&random()).verifying_key().as_bytes())), None).is_err());
    let mut skip = log[..4].to_vec();
    skip.push(Record::sign(&body(4, &log[3].hash(), &a, Action::Rotate { epoch: 3, check: "h".into() }), &a));
    assert!(verify(&skip, None, None).is_err());
    let mut outsider = log.clone();
    let x = SigningKey::from_bytes(&random());
    outsider.push(Record::sign(&body(5, &log[4].hash(), &x, Action::Revoke { device: "a".into() }), &x));
    assert!(verify(&outsider, None, None).is_err());

    let real = RecoveryKey::generate();
    let mine = RecoveryKey::generate();
    let ms = mine.signer();
    let mut rec_log = vec![Record::sign(&body(0, "", &ms, Action::Genesis { recovery: held(&mine, "recovery"), check: "c".into() }), &ms)];
    rec_log.push(Record::sign(&body(1, &rec_log[0].hash(), &ms, Action::Recipient { recipient: held(&real, "recovery") }), &ms));
    assert!(verify(&rec_log, None, None).is_err());
    rec_log[1].cosig = Record::sign(&body(1, "other", &ms, Action::Recipient { recipient: held(&real, "recovery") }), &ms).cosign(&real.signer()).cosig;
    assert!(verify(&rec_log, None, None).is_err());
    rec_log[1] = Record::sign(&body(1, &rec_log[0].hash(), &ms, Action::Recipient { recipient: held(&real, "recovery") }), &ms).cosign(&real.signer());
    assert_eq!(verify(&rec_log, None, None).unwrap().recovery.unwrap().sign, held(&real, "recovery").sign);

    let esc = RecoveryKey::generate();
    let mut elog = log[..2].to_vec();
    elog.push(Record::sign(&body(2, &elog[1].hash(), &a, Action::Recipient { recipient: held(&esc, "escrow") }), &a).cosign(&esc.signer()));
    let (_, add_b2) = device("b");
    let mut ok = elog.clone();
    ok.push(Record::sign(&body(3, &elog[2].hash(), &esc.signer(), add_b2), &esc.signer()));
    let m = verify(&ok, None, None).unwrap();
    assert_eq!((m.devices["a"].via, m.devices["b"].via, m.recipients().len()), ("device", "escrow", 3));
    let (_, add_d) = device("d");
    let mut twice = ok.clone();
    twice.push(Record::sign(&body(4, &ok[3].hash(), &esc.signer(), add_d), &esc.signer()));
    assert!(verify(&twice, None, None).is_err());
    for action in [Action::Revoke { device: "a".into() }, Action::Rotate { epoch: 2, check: "h".into() }, Action::Recipient { recipient: held(&RecoveryKey::generate(), "recovery") }] {
        let mut bad = elog.clone();
        bad.push(Record::sign(&body(3, &elog[2].hash(), &esc.signer(), action), &esc.signer()).cosign(&esc.signer()));
        assert!(verify(&bad, None, None).is_err());
    }
    let mut off = elog.clone();
    off.push(Record::sign(&body(3, &elog[2].hash(), &a, Action::Recipient { recipient: Recipient { kind: "escrow".into(), sign: String::new(), xwing: String::new(), params: None } }), &a));
    assert_eq!(verify(&off, None, None).unwrap().recipients().len(), 2);
    let (_, add_e) = device("e");
    off.push(Record::sign(&body(4, &off[3].hash(), &esc.signer(), add_e), &esc.signer()));
    assert!(verify(&off, None, None).is_err());
}

fn finish_pairing(holder_base: Base, newcomer_base: Base) -> (Channel, Channel) {
    let (msg, newcomer) = newcomer_base.newcomer();
    let (hc, reply) = holder_base.holder(&msg).unwrap();
    (hc, newcomer.finish(&reply).unwrap())
}

#[test]
fn pairing_qr_typed_and_allow_resist_mitm_and_digit_grinding() {
    let show = Show::new("p_1");
    let scan = Scan::parse(&show.uri()).unwrap();
    assert_eq!(scan.pairing, "p_1");
    let (hello, scanner) = scan.hello();
    let (holder, newcomer) = finish_pairing(scanner, show.accept(&hello).unwrap());
    assert_eq!(holder.digits(), newcomer.digits());
    assert_eq!(newcomer.open(&holder.seal(b"the root key")).unwrap().as_slice(), b"the root key");

    let show_fake = Show::new("p_1");
    let (fake_hello, _) = Scan::parse(&Show::new("p_1").uri()).unwrap().hello();
    assert!(show_fake.accept(&fake_hello).is_err());
    let show2 = Show::new("p_2");
    let (mut tampered, _) = Scan::parse(&show2.uri()).unwrap().hello();
    tampered[..32].copy_from_slice(&random::<32>());
    assert!(show2.accept(&tampered).is_err());

    let code = new_code(7);
    assert_eq!(code.split('-').count(), 4);
    let (a, ma) = Typed::start("p_9", &code);
    let (b, mb) = Typed::start("p_9", &format!("  {} ", code.to_uppercase().replace('-', " ")));
    let (holder, newcomer) = finish_pairing(a.finish(&mb).unwrap(), b.finish(&ma).unwrap());
    assert_eq!(holder.digits(), newcomer.digits());
    assert_eq!(newcomer.open(&holder.seal(b"k")).unwrap().as_slice(), b"k");
    let (a, ma) = Typed::start("p_9", &code);
    let (b, mb) = Typed::start("p_9", "7-wrong-guess-here");
    let (ka, kb) = (a.finish(&mb).unwrap(), b.finish(&ma).unwrap());
    assert!(ka.holder(&kb.newcomer().0).is_err());

    let (req, commit) = Request::new("p_a");
    let (ans, hkey) = Answer::new("p_a", &commit).unwrap();
    let (revealed, nb) = req.reveal(&hkey).unwrap();
    let hb = ans.finish(&revealed).unwrap();
    assert_eq!(hb.digits(), nb.digits());
    let (h, n) = finish_pairing(hb, nb);
    assert_eq!(h.digits(), n.digits());

    let (nreq, ncommit) = Request::new("p_n");
    let (sans, skey) = Answer::new("p_n", &ncommit).unwrap();
    let (nrev, nbase) = nreq.reveal(&skey).unwrap();
    let sbase = sans.finish(&nrev).unwrap();
    let on_n = nbase.digits();
    let (kem, _) = nbase.newcomer();
    let mut sbase = Some(sbase);
    let mut tried = std::collections::BTreeSet::new();
    for _ in 0..100 {
        let b = sbase.take().unwrap();
        let again = b.clone_for_test();
        tried.insert(b.holder(&kem).unwrap().0.digits());
        sbase = Some(again);
    }
    assert_eq!(tried.into_iter().collect::<Vec<_>>(), vec![on_n]);

    let (req, commit) = Request::new("p_c");
    let (ans, hkey) = Answer::new("p_c", &commit).unwrap();
    let _ = req.reveal(&hkey).unwrap();
    let (other, _) = Request::new("p_c").0.reveal(&hkey).unwrap();
    assert!(ans.finish(&other).is_err());
}
