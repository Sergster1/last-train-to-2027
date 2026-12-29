//! Joining without a secret to paste: the program makes its own random key, asks the server, and shows a code for the host.
//! The owner accepts the code; from then on the key works like any ticket. See "Joining without a secret" in CAMERAS.md.
use crate::config::{Ticket, name};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use windows::Win32::Security::Cryptography::{BCRYPT_HMAC_SHA256_ALG_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, BCryptHash};

/// Who we are to the server. Only `key` is secret.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Identity {
    #[serde(skip)]
    pub key: String,
    pub key_protected: String,
    /// NEON-OWL-42, while a request is open and after it was accepted.
    pub code: String,
    /// The camera's number once accepted, else 0.
    pub n: u8,
}

impl Identity {
    pub fn ticket(&self) -> Option<Ticket> { if self.n == 0 { None } else { Ticket::parse(&format!("{}-{}", self.n, self.key)) } }
    pub fn joined(&self) -> bool { self.n != 0 }
    pub fn fresh() -> Option<Identity> { Some(Identity { key: random_key()?, ..Default::default() }) }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Join { #[default] Nothing, Asking, Waiting, Accepted, /** The owner said no. */ Refused(String), /** Ran out, withdrawn, left or removed. */ Gone(String), /** Did not work this time; tries again by itself. */ Trouble(String) }

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

/// 32 random bytes from Windows, as 64 characters.
pub fn random_key() -> Option<String> {
    let mut b = [0u8; 32];
    unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG).ok().ok()? };
    b.iter().any(|x| *x != 0).then(|| hex(&b))
}

pub fn sha256(s: &str) -> Option<String> {
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, s.as_bytes(), &mut out).ok().ok()? };
    Some(hex(&out))
}

/// HMAC-SHA256.
pub fn sign(key: &str, s: &str) -> Option<String> {
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(key.as_bytes()), s.as_bytes(), &mut out).ok().ok()? };
    Some(hex(&out))
}

pub fn code_ok(c: &str) -> bool {
    let p: Vec<&str> = c.split('-').collect();
    let word = |w: &str| (3..=6).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_uppercase());
    p.len() == 3 && word(p[0]) && word(p[1]) && p[2].len() == 2 && p[2].bytes().all(|b| b.is_ascii_digit()) && !p[2].starts_with('0')
}

pub fn request(key: &str, operator: &str, place: &str) -> Option<Value> {
    Some(json!({"key_sha256": sha256(key)?, "name": name(operator, 24), "place": name(place, 40), "note": "", "program": crate::VERSION}))
}

#[derive(Debug, PartialEq)]
pub enum Answer { Waiting(Option<String>), Accepted(u8), Refused(String), Gone(String), Retry(String) }

/// A sentence of the server, ready to stand before another one. Empty if it said nothing.
pub fn sentence(s: &str) -> String {
    let m = name(s, 160).replace("director", "host"); // one word for one person
    if m.is_empty() || m.ends_with(['.', '!', '?']) { m } else { m + "." }
}

/// What the server's answer to asking or looking means.
pub fn read(code: u16, v: &Value) -> Answer {
    let or = |k: &str, d: &str| { let m = sentence(v[k].as_str().unwrap_or("")); if m.is_empty() { d.to_string() } else { m } };
    let said = |d: &str| or("message", d);
    match (v["state"].as_str(), code) {
        (Some("waiting"), 200..=299) => Answer::Waiting(v["code"].as_str().filter(|c| code_ok(c)).map(str::to_string)),
        (Some("accepted"), 200..=299) => match v["n"].as_u64() { Some(n @ 1..=20) => Answer::Accepted(n as u8), _ => Answer::Retry("The server's answer made no sense.".into()) },
        (Some("refused"), _) => Answer::Refused(said("The host said no to this request.")),
        (Some("gone"), _) => Answer::Gone(said("This request is gone.")),
        (_, 409) => Answer::Refused(said("The host said no to this request.")),
        (_, 403) => Answer::Retry("The host takes no requests at the moment.".into()),
        (_, 429) => Answer::Retry(or("error", "Too many requests just now.")),
        (_, 400) if v["error"].as_str().is_some_and(|e| e.contains("name")) => Answer::Retry("Your name needs at least one letter or number.".into()),
        (_, 400 | 426) => Answer::Retry(or("error", "The server did not understand the request.")),
        (_, c) => Answer::Retry(format!("The server answered {c}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys() {
        let (a, b) = (random_key().unwrap(), random_key().unwrap());
        assert!(a != b && a.len() == 64 && a.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)));
        assert_eq!(sha256("abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(sign("Jefe", "what do ya want for nothing?").unwrap(), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"); // RFC 4231
        let i = Identity { key: a.clone(), n: 17, code: "NEON-OWL-42".into(), ..Default::default() };
        assert!(i.ticket().unwrap().full() == format!("17-{a}"));
        assert!(Identity { key: a.clone(), ..Default::default() }.ticket().is_none());
        assert!(!request(&a, "Mina", "Rooftop").unwrap().to_string().contains(&a), "the key itself is not in the request");
    }
    #[test]
    fn answers() {
        assert_eq!(read(200, &json!({"state": "waiting", "code": "NEON-OWL-42"})), Answer::Waiting(Some("NEON-OWL-42".into())));
        assert_eq!(read(200, &json!({"state": "waiting", "code": "<b>"})), Answer::Waiting(None));
        assert_eq!(read(200, &json!({"state": "accepted", "n": 7})), Answer::Accepted(7));
        assert!(matches!(read(200, &json!({"state": "accepted", "n": 21})), Answer::Retry(_)));
        assert_eq!(read(404, &json!({"state": "gone", "message": "It ran out."})), Answer::Gone("It ran out.".into()));
        assert_eq!(read(200, &json!({"state": "gone", "message": "You have left"})), Answer::Gone("You have left.".into()));
        assert_eq!(read(429, &json!({"error": "Too many tries, wait a minute"})), Answer::Retry("Too many tries, wait a minute.".into()));
        assert_eq!(read(400, &json!({"error": "name is missing"})), Answer::Retry("Your name needs at least one letter or number.".into()));
        assert!(matches!(read(409, &Value::Null), Answer::Refused(_)) && matches!(read(403, &Value::Null), Answer::Retry(_)) && matches!(read(500, &Value::Null), Answer::Retry(_)));
        for bad in ["NEON-OWL-02", "neon-owl-42", "NEON-OWL", "NEON-OWL-421", "NE-OWL-42", "NEON-OWL-42-1"] { assert!(!code_ok(bad), "{bad}"); }
    }
}
