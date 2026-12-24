//! What keeps the server from reading anything. The password and the recovery
//! code each give two keys: `proof` tells the server who somebody is, `lock`
//! stays here and opens the key of the account, which opens everything else.
//! The README of SplashCloud has it in words.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

pub type Key = [u8; 32];

pub struct Pair {
    /// for the server, in hex
    pub proof: String,
    /// never leaves the device
    pub lock: Key,
}

/// As the server writes it: the same address is the same account.
pub fn email(e: &str) -> String {
    e.trim().to_lowercase()
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::getrandom(&mut b).expect("the system has random numbers");
    b
}

fn salt(address: &str) -> [u8; 32] {
    Sha256::digest(format!("splashos-account:{}", email(address))).into()
}

fn pair(secret: &[u8], address: &str, what: &str) -> Pair {
    let k = Hkdf::<Sha256>::new(Some(&salt(address)), secret);
    let part = |name: &str| {
        let mut out = [0; 32];
        k.expand(format!("splashos {what} {name}").as_bytes(), &mut out).expect("32 bytes are fine");
        out
    };
    Pair { proof: hex::encode(part("proof")), lock: part("lock") }
}

/// Slow on purpose: a third of a second and 64 MiB for every guess.
pub fn from_password(address: &str, password: &str) -> Pair {
    let mut master = [0; 32];
    let params = Params::new(64 * 1024, 3, 1, Some(32)).expect("these are fine");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password_into(password.as_bytes(), &salt(address), &mut master).expect("the lengths are fine");
    pair(&master, address, "password")
}

/// No I, L, O and U, which look like something else or make words.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE: usize = 28;

/// Seven times four letters: 140 bits, so nobody guesses it.
pub fn new_code() -> String {
    let all: Vec<char> = random::<CODE>().iter().map(|b| LETTERS[(b % 32) as usize] as char).collect();
    all.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// The code as somebody types it from paper. None: that is not one.
fn plain_code(code: &str) -> Option<String> {
    let c: String = code.to_uppercase().chars().filter(|c| !c.is_whitespace() && *c != '-').map(|c| match c {
        'O' => '0',
        'I' | 'L' => '1',
        c => c,
    }).collect();
    (c.len() == CODE && c.bytes().all(|b| LETTERS.contains(&b))).then_some(c)
}

pub fn from_code(address: &str, code: &str) -> Option<Pair> {
    Some(pair(plain_code(code)?.as_bytes(), address, "recovery"))
}

/// Locks something; `about` has to be the same to open it.
pub fn lock(key: &Key, about: &str, plain: &[u8]) -> String {
    STANDARD.encode(lock_bytes(key, about, plain))
}

pub fn open(key: &Key, about: &str, locked: &str) -> Option<Vec<u8>> {
    open_bytes(key, about, &STANDARD.decode(locked).ok()?)
}

/// The same for a file.
pub fn lock_bytes(key: &Key, about: &str, plain: &[u8]) -> Vec<u8> {
    let nonce = random::<24>();
    let sealed = XChaCha20Poly1305::new(key.into()).encrypt(XNonce::from_slice(&nonce), Payload { msg: plain, aad: about.as_bytes() }).expect("it is not that long");
    [&nonce[..], &sealed].concat()
}

pub fn open_bytes(key: &Key, about: &str, all: &[u8]) -> Option<Vec<u8>> {
    let (nonce, sealed) = all.split_at_checked(24)?;
    XChaCha20Poly1305::new(key.into()).decrypt(XNonce::from_slice(nonce), Payload { msg: sealed, aad: about.as_bytes() }).ok()
}

/// What the server calls an item, which says nothing about its name.
pub fn item(key: &Key, name: &str) -> String {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("any length is fine");
    m.update(b"splashos item ");
    m.update(name.as_bytes());
    hex::encode(&m.finalize().into_bytes()[..16])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords() {
        let a = from_password("ann@example.org", "a long password");
        // these may never change, for accounts depend on them; made with other
        // programs (argon2-cffi and Python's cryptography)
        assert_eq!((a.proof.as_str(), hex::encode(a.lock).as_str()), ("0bbaa89066d0944c4163e4f576562aa93e480c45b13b8888a6f2fb72646db39b", "db3fcc592f513814c49404aed484b7ee649d19a7d501c5c8ab3486d7d74a9c85"));
        assert_eq!(from_code("ann@example.org", "0123-4567-89AB-CDEF-GHJK-MNPQ-RSTV").unwrap().proof, "dbd7627a931ac9eb64d6b9baa1e0f5c1b5374d228419df2d9f8d658965ee164c");
        assert_eq!(a.proof, from_password(" Ann@Example.org ", "a long password").proof);
        assert_ne!(a.proof, hex::encode(a.lock));
        assert_ne!(a.proof, from_password("bob@example.org", "a long password").proof);
        assert_ne!(a.proof, from_password("ann@example.org", "a long passwore").proof);
    }

    #[test]
    fn codes() {
        let c = new_code();
        assert_eq!((c.len(), c.matches('-').count()), (34, 6));
        assert_ne!(c, new_code());
        let typed = c.to_lowercase().replace('-', " ").replace('0', "o").replace('1', "l");
        assert_eq!(from_code("a@b.c", &c).unwrap().proof, from_code("A@b.c", &typed).unwrap().proof);
        for bad in ["", "ABCD", &c[1..], &c.replace(c.chars().next().unwrap(), "U")] {
            assert!(from_code("a@b.c", bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn locks() {
        let (k, other) = (random(), random());
        let l = lock(&k, "x", b"secret");
        assert_ne!(l, lock(&k, "x", b"secret"));
        assert_eq!(open(&k, "x", &l).unwrap(), b"secret");
        assert!(open(&other, "x", &l).is_none() && open(&k, "y", &l).is_none() && open(&k, "x", "AAAA").is_none() && open(&k, "x", "?").is_none());
        // 32 bytes locked are what the server takes for a key
        assert!((40..=400).contains(&lock(&k, "key", &other).len()));
        assert!(item(&k, "a").len() == 32 && item(&k, "a") != item(&k, "b") && item(&k, "a") != item(&other, "a"));
    }
}
