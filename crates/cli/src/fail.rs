use serde_json::{Value, json};

#[derive(Debug)]
pub struct Fail {
    pub code: std::borrow::Cow<'static, str>,
    pub message: String,
    pub hint: Option<String>,
}

pub type R<T> = Result<T, Fail>;

pub fn fail(code: impl Into<std::borrow::Cow<'static, str>>, message: impl Into<String>) -> Fail { Fail { code: code.into(), message: message.into(), hint: None } }

impl Fail {
    pub fn hint(mut self, h: impl Into<String>) -> Self { self.hint = Some(h.into()); self }

    pub fn exit(&self) -> i32 {
        match self.code.as_ref() {
            "usage" | "bad_args" | "bad_formula" => 2,
            "not_found" | "bad_ref" | "stale_ref" | "ambiguous" | "ambiguous_ref" => 3,
            "stale_rev" | "conflict" => 4,
            _ => 1,
        }
    }

    pub fn json(&self) -> Value { json!({ "error": { "code": self.code, "message": self.message, "hint": self.hint } }) }

    pub fn text(&self) -> String {
        let mut s = format!("error[{}]: {}", self.code, self.message);
        if let Some(h) = &self.hint { s.push_str(&format!("\nhint: {h}")); }
        s
    }
}

pub fn from_store(e: anyhow::Error, prefix: Option<&str>) -> Fail {
    if let Some(locked) = fdl_core::lock::LockedError::from_anyhow(&e) {
        return fail("locked", locked.to_string()).hint("unlock it first with `omn unlock ITEM`");
    }
    if let Some(crypto) = e.chain().find_map(|c| c.downcast_ref::<fdl_core::doc_crypto::CryptoError>()) {
        return fail("encrypted", crypto.to_string());
    }
    fail("io", match prefix { Some(p) => format!("{p}: {e:#}"), None => format!("{e:#}") })
}

impl From<anyhow::Error> for Fail {
    fn from(e: anyhow::Error) -> Self { from_store(e, None) }
}

impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Self { fail("io", e.to_string()) }
}
