use super::{Error, Result, b64, fail, hex, xwing};
use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub body: String,
    pub sig: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cosig: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Body {
    pub seq: u64,
    pub prev: String,
    pub signer: String,
    pub time: u64,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Genesis { recovery: Recipient, check: String },
    AddDevice { device: String, sign: String, xwing: String, name: String },
    Revoke { device: String },
    Rotate { epoch: u32, check: String },
    Recipient { recipient: Recipient },
    Seen { library: String, commit: String, n: u64 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipient {
    pub kind: String,
    pub sign: String,
    pub xwing: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<super::recovery::PasswordParams>,
}

impl Record {
    pub fn sign(body: &Body, key: &SigningKey) -> Record {
        let text = serde_json::to_string(body).expect("a log entry encodes");
        let sig = key.sign(&signed(&text));
        Record { body: text, sig: b64::enc(&sig.to_bytes()), cosig: None }
    }

    pub fn cosign(mut self, key: &SigningKey) -> Record {
        self.cosig = Some(b64::enc(&key.sign(&cosigned(&self.body)).to_bytes()));
        self
    }

    pub fn hash(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.body.as_bytes());
        h.update([0]);
        h.update(self.sig.as_bytes());
        hex(&h.finalize())
    }

    pub fn body(&self) -> Result<Body> { serde_json::from_str(&self.body).map_err(|e| Error(format!("a log entry that doesn't read: {e}"))) }
}

pub fn ark_check(ark: &[u8; 32], epoch: u32) -> String { hex(&*super::hkdf::<16>(ark, b"", format!("ohmynote/e2ee/1/ark-check/{epoch}").as_bytes())) }

impl Members {
    pub fn check_ark(&self, epoch: u32, ark: &[u8; 32]) -> Result<()> {
        match self.checks.get(&epoch) {
            Some(c) if *c == ark_check(ark, epoch) => Ok(()),
            Some(_) => fail(&format!("the root key of epoch {epoch} isn't the one the device log names: not taken")),
            None => fail(&format!("the device log names no root key for epoch {epoch}")),
        }
    }
}

fn signed(text: &str) -> Vec<u8> { [b"QX1 device log\0".as_slice(), text.as_bytes()].concat() }
fn cosigned(text: &str) -> Vec<u8> { [b"QX1 device log cosign\0".as_slice(), text.as_bytes()].concat() }

fn check_sig(hex_key: &str, msg: &[u8], sig_b64: &str) -> Result<()> {
    let sig: [u8; 64] = b64::dec(sig_b64)?.try_into().map_err(|_| Error("a signature of the wrong size".into()))?;
    key(hex_key)?.verify(msg, &ed25519_dalek::Signature::from_bytes(&sig)).map_err(|_| Error("a bad signature".into()))
}

fn key(hex_key: &str) -> Result<VerifyingKey> {
    let b: [u8; 32] = super::unhex(hex_key)?.try_into().map_err(|_| Error("a signing key of the wrong size".into()))?;
    VerifyingKey::from_bytes(&b).map_err(|_| Error("a bad signing key".into()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub sign: String,
    pub xwing: String,
    pub name: String,
    pub added: u64,
    pub time: u64,
    pub revoked: Option<u64>,
    pub via: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Members {
    pub devices: BTreeMap<String, Device>,
    pub recovery: Option<Recipient>,
    pub escrow: Option<Recipient>,
    pub password: Option<Recipient>,
    pub recovery_by: String,
    pub epoch: u32,
    pub checks: BTreeMap<u32, String>,
    pub seen: Vec<(String, String, u64, String)>,
    pub last: (u64, String),
}

impl Members {
    fn may_sign(&self, signer: &str, action: &Action) -> bool {
        let on = |r: &Option<Recipient>| r.as_ref().is_some_and(|r| !r.sign.is_empty() && r.sign == signer);
        self.devices.values().any(|d| d.revoked.is_none() && d.sign == signer) || on(&self.recovery)
            || ((on(&self.escrow) || on(&self.password)) && matches!(action, Action::AddDevice { .. }))
    }

    fn via(&self, signer: &str) -> &'static str {
        let is = |r: &Option<Recipient>| r.as_ref().is_some_and(|r| !r.sign.is_empty() && r.sign == signer);
        if is(&self.recovery) { "recovery" } else if is(&self.escrow) { "escrow" } else if is(&self.password) { "password" } else { "device" }
    }

    pub fn signer_at(&self, signer: &str, seq: u64) -> Option<&Device> {
        self.devices.values().find(|d| d.sign == signer && d.added <= seq && d.revoked.is_none_or(|r| r > seq))
    }

    pub fn recipients(&self) -> Vec<(String, xwing::Public)> {
        let mut out: Vec<(String, xwing::Public)> = vec![];
        let mut add = |name: String, key: &str| { if let Ok(k) = b64::dec(key).and_then(|b| xwing::Public::from_bytes(&b)) { out.push((name, k)) } };
        for d in self.devices.values().filter(|d| d.revoked.is_none()) { add(format!("device:{}", d.id), &d.xwing) }
        if let Some(r) = self.recovery.as_ref().filter(|r| !r.xwing.is_empty()) { add("recovery".into(), &r.xwing) }
        if let Some(r) = self.escrow.as_ref().filter(|r| !r.xwing.is_empty()) { add("escrow".into(), &r.xwing) }
        if let Some(p) = self.password.as_ref().filter(|p| !p.xwing.is_empty()) { add("password".into(), &p.xwing) }
        out
    }
}

pub fn verify(records: &[Record], genesis_signer: Option<&str>, trusted: Option<&(u64, String)>) -> Result<Members> {
    let mut m = Members::default();
    let mut prev = String::new();
    for (i, r) in records.iter().enumerate() {
        let b = r.body()?;
        if b.seq != i as u64 || b.prev != prev { return fail("the device log's entries don't follow each other") }
        let sig: [u8; 64] = b64::dec(&r.sig)?.try_into().map_err(|_| Error("a signature of the wrong size".into()))?;
        key(&b.signer)?.verify(&signed(&r.body), &ed25519_dalek::Signature::from_bytes(&sig)).map_err(|_| Error(format!("entry {i} of the device log isn't signed by its signer")))?;
        match (&b.action, i) {
            (Action::Genesis { recovery, check }, 0) => {
                if recovery.kind != "recovery" || recovery.sign != b.signer { return fail("the genesis isn't signed by the recovery key") }
                if genesis_signer.is_some_and(|g| g != b.signer) { return fail("the genesis isn't this recovery key's") }
                m.recovery = Some(recovery.clone());
                m.recovery_by = b.signer.clone();
                m.epoch = 1;
                m.checks.insert(1, check.clone());
            }
            (Action::Genesis { .. }, _) => return fail("a second genesis"),
            (_, 0) => return fail("the device log doesn't start with a genesis"),
            (a, _) => {
                if !m.may_sign(&b.signer, a) { return fail(&format!("entry {i} is signed by a key not on the log, or one that may not sign it")) }
                let via = if i == 1 { "device" } else { m.via(&b.signer) };
                match a {
                    Action::AddDevice { device, sign, xwing, name } => {
                        if m.devices.contains_key(device) { return fail("a device added twice") }
                        key(sign)?;
                        m.devices.insert(device.clone(), Device { id: device.clone(), sign: sign.clone(), xwing: xwing.clone(), name: name.clone(), added: b.seq, time: b.time, revoked: None, via });
                        if via == "escrow" && let Some(e) = m.escrow.as_mut() { e.sign.clear(); e.xwing.clear(); }
                    }
                    Action::Revoke { device } => match m.devices.get_mut(device) {
                        Some(d) if d.revoked.is_none() => d.revoked = Some(b.seq),
                        _ => return fail("revoking a device that isn't on the log"),
                    },
                    Action::Rotate { epoch, check } => {
                        if *epoch != m.epoch + 1 { return fail("a rotation that skips an epoch") }
                        m.epoch = *epoch;
                        m.checks.insert(*epoch, check.clone());
                    }
                    Action::Recipient { recipient } => {
                        let off = recipient.sign.is_empty() && recipient.xwing.is_empty();
                        if !off && !(recipient.kind == "password" && recipient.sign.is_empty()) {
                            let cosig = r.cosig.as_deref().ok_or_else(|| Error(format!("entry {i} brings in a {} key without its signature", recipient.kind)))?;
                            check_sig(&recipient.sign, &cosigned(&r.body), cosig).map_err(|_| Error(format!("entry {i}'s {} key didn't sign it", recipient.kind)))?;
                        }
                        match recipient.kind.as_str() {
                            "recovery" => { m.recovery = Some(recipient.clone()); m.recovery_by = b.signer.clone() }
                            "escrow" => m.escrow = Some(recipient.clone()),
                            "password" => m.password = Some(recipient.clone()),
                            _ => return fail("an unknown recipient"),
                        }
                    }
                    Action::Seen { library, commit, n } => m.seen.push((library.clone(), commit.clone(), *n, b.signer.clone())),
                    Action::Genesis { .. } => unreachable!(),
                }
            }
        }
        prev = r.hash();
        m.last = (b.seq, prev.clone());
    }
    if records.is_empty() { return fail("an empty device log") }
    if let Some((seq, hash)) = trusted {
        match records.get(*seq as usize) {
            None => return fail("the device log is shorter than this device last saw: rolled back"),
            Some(r) if r.hash() != *hash => return fail("the device log isn't the one this device saw: forked"),
            _ => {}
        }
    }
    Ok(m)
}
