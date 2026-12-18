use super::{Error, Result, Secret, fail, hkdf, xwing};
use bip39::{Language, Mnemonic};
use sha2::Digest;
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct RecoveryKey(Secret, Option<Zeroizing<[u8; 16]>>);

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
pub const CODE_LEN: usize = 28;

impl RecoveryKey {
    pub fn generate() -> RecoveryKey { Self::from_code_bytes(super::random::<16>()) }
    pub fn random() -> RecoveryKey { RecoveryKey(super::secret(), None) }
    pub fn from_bytes(b: [u8; 32]) -> RecoveryKey { RecoveryKey(Zeroizing::new(b), None) }
    #[cfg(test)]
    pub fn from_code_bytes_for_test(c: [u8; 16]) -> RecoveryKey { Self::from_code_bytes(c) }
    fn from_code_bytes(c: [u8; 16]) -> RecoveryKey { RecoveryKey(hkdf::<32>(&c, b"", b"ohmynote/e2ee/1/recovery/code"), Some(Zeroizing::new(c))) }
    pub fn bytes(&self) -> &[u8; 32] { &self.0 }

    pub fn code(&self) -> Option<String> {
        let c = self.1.as_ref()?;
        let check = sha2::Sha256::digest(&c[..]);
        let mut bits: Vec<bool> = c.iter().chain(&check[..2]).flat_map(|b| (0..8).rev().map(move |i| b >> i & 1 == 1)).collect();
        bits.truncate(CODE_LEN * 5);
        let chars: Vec<char> = bits.chunks(5).map(|g| ALPHABET[g.iter().fold(0usize, |a, &b| a << 1 | b as usize)] as char).collect();
        Some(chars.chunks(4).map(|g| g.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
    }

    pub fn words(&self, chinese: bool) -> Vec<String> {
        let lang = if chinese { Language::SimplifiedChinese } else { Language::English };
        Mnemonic::from_entropy_in(lang, &*self.0).expect("32 bytes make 24 words").words().map(String::from).collect()
    }

    pub fn parse(text: &str) -> Result<RecoveryKey> {
        let compact: String = text.chars().filter(|c| !(c.is_whitespace() || matches!(c, '-' | '–' | '—' | '_' | '.' | ',' | '，'))).collect();
        if compact.chars().all(|c| c.is_ascii_alphanumeric()) && (CODE_LEN - 6..=CODE_LEN + 6).contains(&compact.len()) { return Self::parse_code(&compact) }
        Self::parse_words(text)
    }

    fn parse_code(compact: &str) -> Result<RecoveryKey> {
        if compact.len() != CODE_LEN { return fail(&format!("{} characters, not {CODE_LEN}", compact.len())) }
        let mut bits = Vec::with_capacity(CODE_LEN * 5);
        for (i, c) in compact.chars().enumerate() {
            let c = match c.to_ascii_uppercase() { 'O' => '0', 'I' | 'L' => '1', c => c };
            let Some(v) = ALPHABET.iter().position(|&a| a as char == c) else { return fail(&format!("character {} isn't in the code", i + 1)) };
            bits.extend((0..5).rev().map(|k| v >> k & 1 == 1));
        }
        let byte = |i: usize| bits[i * 8..i * 8 + 8].iter().fold(0u8, |a, &b| a << 1 | b as u8);
        let c: [u8; 16] = std::array::from_fn(byte);
        let check = sha2::Sha256::digest(c);
        let got = bits[128..140].iter().fold(0u16, |a, &b| a << 1 | b as u16);
        if got != (u16::from(check[0]) << 4 | u16::from(check[1]) >> 4) { return fail("a character is wrong: the check doesn't add up") }
        Ok(Self::from_code_bytes(c))
    }

    fn parse_words(text: &str) -> Result<RecoveryKey> {
        let words = split(text);
        if words.len() != 24 { return fail(&format!("{} words, not 24", words.len())) }
        let joined = words.join(" ");
        for lang in [Language::English, Language::SimplifiedChinese] {
            if let Ok(m) = Mnemonic::parse_in_normalized(lang, &joined) {
                let e = m.to_entropy();
                return Ok(Self::from_bytes(e.as_slice().try_into().map_err(|_| Error("not 24 words".into()))?));
            }
        }
        for lang in [Language::English, Language::SimplifiedChinese] {
            let list = lang.word_list();
            if words.iter().filter(|w| list.contains(&w.as_str())).count() * 2 > words.len() {
                return match words.iter().position(|w| !list.contains(&w.as_str())) {
                    Some(i) => fail(&format!("word {} isn't on the list", i + 1)),
                    None => fail("a word is wrong: the check doesn't add up"),
                };
            }
        }
        fail("not a recovery code")
    }

    pub fn recipient(&self) -> xwing::PrivateKey { xwing::PrivateKey::from_seed(&hkdf::<32>(&*self.0, b"", b"ohmynote/e2ee/1/recovery/recipient")) }
    pub fn signer(&self) -> ed25519_dalek::SigningKey { ed25519_dalek::SigningKey::from_bytes(&hkdf::<32>(&*self.0, b"", b"ohmynote/e2ee/1/recovery/sign")) }
}

fn split(text: &str) -> Vec<String> {
    let mut out = vec![];
    for w in text.split(|c: char| c.is_whitespace() || c == ',' || c == '，' || c == '、' || c == '-') {
        if w.is_empty() { continue }
        if w.chars().all(|c| c as u32 >= 0x3400) { out.extend(w.chars().map(String::from)) } else { out.push(w.to_lowercase()) }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PasswordParams {
    pub m: u32,
    pub t: u32,
    pub p: u32,
    #[serde(with = "super::b64::serde_bytes")]
    pub salt: Vec<u8>,
}

impl PasswordParams {
    pub fn new() -> PasswordParams { PasswordParams { m: 128 * 1024, t: 3, p: 1, salt: super::random::<16>().to_vec() } }
}

impl Default for PasswordParams { fn default() -> Self { PasswordParams::new() } }

pub const MIN_PASSWORD: usize = 12;

pub fn password_recipient(password: &str, p: &PasswordParams) -> Result<xwing::PrivateKey> { Ok(password_key(password, p)?.recipient()) }

pub fn password_key(password: &str, p: &PasswordParams) -> Result<RecoveryKey> {
    if password.chars().count() < MIN_PASSWORD { return fail("the password is too short") }
    if p.m < 19 * 1024 || p.t < 2 || p.salt.len() < 16 { return fail("parameters weaker than allowed") }
    let params = argon2::Params::new(p.m, p.t, p.p, Some(32)).map_err(|e| Error(format!("Argon2 parameters: {e}")))?;
    let a = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut seed = Zeroizing::new([0u8; 32]);
    a.hash_password_into(password.as_bytes(), &p.salt, &mut *seed).map_err(|e| Error(format!("Argon2: {e}")))?;
    Ok(RecoveryKey::from_bytes(*seed))
}
