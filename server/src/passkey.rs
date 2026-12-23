//! Passkeys (WebAuthn) for the admin: the checks of what the browser sends when a passkey is made
//! and when one signs in with it. Only ES256 keys (P-256), which every passkey provider makes
//! (iCloud Keychain, Google, 1Password, Windows Hello). No attestation: who made the key does not
//! matter, only that the same key signs in later.

use ring::{
    digest::{SHA256, digest},
    signature::{ECDSA_P256_SHA256_ASN1, UnparsedPublicKey},
};
use serde::Deserialize;

/// COSE id of ES256 (`getPublicKeyAlgorithm()`).
pub const ES256: i64 = -7;
/// DER of a P-256 public key (SubjectPublicKeyInfo) up to the 65-byte point.
const P256_SPKI: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d,
    0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];
/// Authenticator data flags: the person was present, verified (Face ID, Touch ID, PIN), a new key follows.
const UP: u8 = 0x01;
const UV: u8 = 0x04;
const AT: u8 = 0x40;

/// Where it happens: the relying party id (the admin's domain) and the page's origin.
pub struct Place<'a> {
    pub rp_id: &'a str,
    pub origin: &'a str,
}

#[derive(Deserialize)]
struct ClientData {
    #[serde(rename = "type")]
    kind: String,
    challenge: String,
    origin: String,
    #[serde(rename = "crossOrigin", default)]
    cross_origin: bool,
}

/// The challenge the browser signed (to find the sign-in it belongs to; checked again below).
pub fn challenge_of(client_data: &[u8]) -> Option<String> {
    serde_json::from_slice::<ClientData>(client_data).ok().map(|c| c.challenge)
}

fn check_client_data(raw: &[u8], kind: &str, challenge: &str, place: &Place) -> Result<(), String> {
    let c: ClientData = serde_json::from_slice(raw).map_err(|_| "bad clientDataJSON")?;
    if c.kind != kind {
        return Err(format!("{} instead of {kind}", c.kind));
    }
    if challenge.is_empty() || c.challenge != challenge {
        return Err("signed another challenge".into());
    }
    if c.origin != place.origin {
        return Err(format!("made on {} instead of {}", c.origin, place.origin));
    }
    if c.cross_origin {
        return Err("made in a frame of another site".into());
    }
    Ok(())
}

/// `rpIdHash(32) flags(1) signCount(4) …`: returns what follows.
fn check_auth_data<'a>(data: &'a [u8], place: &Place, need: u8) -> Result<&'a [u8], String> {
    if data.len() < 37 {
        return Err("short authenticator data".into());
    }
    if data[..32] != *digest(&SHA256, place.rp_id.as_bytes()).as_ref() {
        return Err("a key of another site".into());
    }
    if data[32] & need != need {
        return Err("the person was not verified".into());
    }
    Ok(&data[37..])
}

#[derive(Debug)]
pub struct NewKey {
    pub id: Vec<u8>,
    /// The 65-byte P-256 point.
    pub public_key: Vec<u8>,
    /// Who made it (all zeros when the browser does not say).
    pub aaguid: [u8; 16],
}

/// A passkey being made: `clientDataJSON`, `getAuthenticatorData()`, `getPublicKey()` (SPKI),
/// `getPublicKeyAlgorithm()` and the credential's `rawId`.
pub fn check_new_key(
    client_data: &[u8],
    auth_data: &[u8],
    spki: &[u8],
    alg: i64,
    raw_id: &[u8],
    challenge: &str,
    place: &Place,
) -> Result<NewKey, String> {
    check_client_data(client_data, "webauthn.create", challenge, place)?;
    let rest = check_auth_data(auth_data, place, UP | UV | AT)?;
    // attested credential data: aaguid(16) idLength(2) id …
    if rest.len() < 18 {
        return Err("no key in authenticator data".into());
    }
    let len = usize::from(u16::from_be_bytes([rest[16], rest[17]]));
    let id = rest.get(18..18 + len).ok_or("bad key id")?;
    if id.is_empty() || len > 1023 || id != raw_id {
        return Err("key id does not match".into());
    }
    if alg != ES256 {
        return Err(format!("key type {alg} is not supported"));
    }
    let point = spki.strip_prefix(&P256_SPKI[..]).filter(|p| p.len() == 65 && p[0] == 4).ok_or("not a P-256 key")?;
    let mut aaguid = [0u8; 16];
    aaguid.copy_from_slice(&rest[..16]);
    Ok(NewKey { id: id.to_vec(), public_key: point.to_vec(), aaguid })
}

/// A sign-in: `clientDataJSON`, `authenticatorData` and `signature`, against the key made before.
pub fn check_sign_in(
    client_data: &[u8],
    auth_data: &[u8],
    signature: &[u8],
    public_key: &[u8],
    challenge: &str,
    place: &Place,
) -> Result<(), String> {
    check_client_data(client_data, "webauthn.get", challenge, place)?;
    check_auth_data(auth_data, place, UP | UV)?;
    let mut signed = auth_data.to_vec();
    signed.extend_from_slice(digest(&SHA256, client_data).as_ref());
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, public_key).verify(&signed, signature).map_err(|_| "bad signature")?;
    Ok(())
}

/// The name people know the key's maker by, from its AAGUID.
pub fn maker(aaguid: &[u8; 16]) -> Option<&'static str> {
    let hex: String = aaguid.iter().map(|b| format!("{b:02x}")).collect();
    Some(match hex.as_str() {
        "fbfc3007154e4ecc8c0b6e020557d7bd" | "dd4ec289e01d41c9bb8970fa845d4bf2" => "Связка ключей iCloud",
        "ea9b8d664d011d213ce4b6b48cb575d4" => "Google",
        "bada5566a7aa401fbd9645619a55120d" => "1Password",
        "d548826e79b4db40a3d811116f7e8349" => "Bitwarden",
        "531126d6e717415c93203d9aa6981239" => "Dashlane",
        "08987058cadc4b81b6e130de50dcbe96" | "9ddd1817af5a4672a2b93e3dd95000a9" | "6028b017b1d44c02b4b3afcdafc96bb2" => {
            "Windows Hello"
        }
        _ => return None,
    })
}

/// An authenticator for tests: a P-256 key, and what a browser would send with it.
#[cfg(test)]
#[allow(dead_code)]
pub mod testkey {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use ring::{
        digest::{SHA256, digest},
        rand::SystemRandom,
        signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair},
    };
    use serde_json::{Value, json};

    pub const ICLOUD: [u8; 16] = [0xfb, 0xfc, 0x30, 0x07, 0x15, 0x4e, 0x4e, 0xcc, 0x8c, 0x0b, 0x6e, 0x02, 0x05, 0x57, 0xd7, 0xbd];

    pub struct Authenticator {
        pair: EcdsaKeyPair,
        pub id: Vec<u8>,
    }

    impl Authenticator {
        pub fn new(id: &[u8]) -> Self {
            let rng = SystemRandom::new();
            let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
            let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng).unwrap();
            Self { pair, id: id.to_vec() }
        }

        pub fn id_b64(&self) -> String {
            URL_SAFE_NO_PAD.encode(&self.id)
        }

        pub fn point(&self) -> Vec<u8> {
            self.pair.public_key().as_ref().to_vec()
        }

        pub fn spki(&self) -> Vec<u8> {
            let mut v = super::P256_SPKI.to_vec();
            v.extend_from_slice(self.pair.public_key().as_ref());
            v
        }

        pub fn client_data(kind: &str, challenge: &str, origin: &str) -> Vec<u8> {
            json!({ "type": kind, "challenge": challenge, "origin": origin, "crossOrigin": false }).to_string().into_bytes()
        }

        /// Authenticator data for `rp_id` with these flags; with the new key's data when making it.
        pub fn auth_data(&self, rp_id: &str, flags: u8, new: bool) -> Vec<u8> {
            let mut d = digest(&SHA256, rp_id.as_bytes()).as_ref().to_vec();
            d.push(flags | if new { 0x40 } else { 0 });
            d.extend_from_slice(&[0, 0, 0, 0]);
            if new {
                d.extend_from_slice(&ICLOUD);
                d.extend_from_slice(&u16::try_from(self.id.len()).unwrap().to_be_bytes());
                d.extend_from_slice(&self.id);
                d.extend_from_slice(&[0xa5]); // the COSE key would follow; not read
            }
            d
        }

        pub fn sign(&self, auth_data: &[u8], client_data: &[u8]) -> Vec<u8> {
            let mut m = auth_data.to_vec();
            m.extend_from_slice(digest(&SHA256, client_data).as_ref());
            self.pair.sign(&SystemRandom::new(), &m).unwrap().as_ref().to_vec()
        }

        /// The JSON the admin page posts when making this key.
        pub fn new_key_json(&self, challenge: &str, rp_id: &str, origin: &str) -> Value {
            let b = |v: &[u8]| URL_SAFE_NO_PAD.encode(v);
            json!({ "id": self.id_b64(), "clientDataJSON": b(&Self::client_data("webauthn.create", challenge, origin)),
                    "authenticatorData": b(&self.auth_data(rp_id, 0x05, true)), "publicKey": b(&self.spki()), "alg": -7 })
        }

        /// The JSON the sign-in page posts when signing in with this key.
        pub fn sign_in_json(&self, challenge: &str, rp_id: &str, origin: &str) -> Value {
            let b = |v: &[u8]| URL_SAFE_NO_PAD.encode(v);
            let cd = Self::client_data("webauthn.get", challenge, origin);
            let ad = self.auth_data(rp_id, 0x05, false);
            json!({ "id": self.id_b64(), "clientDataJSON": b(&cd), "authenticatorData": b(&ad), "signature": b(&self.sign(&ad, &cd)) })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{testkey::Authenticator, *};

    const PLACE: Place = Place { rp_id: "tools.example.com", origin: "https://tools.example.com" };

    #[test]
    fn makes_a_key_and_signs_in() {
        let a = Authenticator::new(b"key-1");
        let cd = Authenticator::client_data("webauthn.create", "ch1", "https://tools.example.com");
        let key = check_new_key(&cd, &a.auth_data("tools.example.com", UP | UV, true), &a.spki(), ES256, b"key-1", "ch1", &PLACE).unwrap();
        assert_eq!((key.id.as_slice(), key.public_key.len()), (&b"key-1"[..], 65));
        assert_eq!(maker(&key.aaguid), Some("Связка ключей iCloud"));
        assert_eq!(maker(&[0; 16]), None);

        let cd = Authenticator::client_data("webauthn.get", "ch2", "https://tools.example.com");
        let ad = a.auth_data("tools.example.com", UP | UV, false);
        let sig = a.sign(&ad, &cd);
        check_sign_in(&cd, &ad, &sig, &key.public_key, "ch2", &PLACE).unwrap();
        assert_eq!(challenge_of(&cd).as_deref(), Some("ch2"));
    }

    #[test]
    fn refuses_what_does_not_fit() {
        let a = Authenticator::new(b"key-1");
        let spki = a.spki();
        let make = |kind: &str, ch: &str, origin: &str, rp: &str, flags: u8, id: &[u8], alg: i64| {
            let cd = Authenticator::client_data(kind, ch, origin);
            check_new_key(&cd, &a.auth_data(rp, flags, true), &spki, alg, id, "ch", &PLACE)
        };
        assert!(make("webauthn.create", "ch", "https://tools.example.com", "tools.example.com", UP | UV, b"key-1", ES256).is_ok());
        for (why, r) in [
            ("kind", make("webauthn.get", "ch", "https://tools.example.com", "tools.example.com", UP | UV, b"key-1", ES256)),
            ("challenge", make("webauthn.create", "other", "https://tools.example.com", "tools.example.com", UP | UV, b"key-1", ES256)),
            ("origin", make("webauthn.create", "ch", "https://evil.example", "tools.example.com", UP | UV, b"key-1", ES256)),
            ("rp", make("webauthn.create", "ch", "https://tools.example.com", "evil.example", UP | UV, b"key-1", ES256)),
            ("not verified", make("webauthn.create", "ch", "https://tools.example.com", "tools.example.com", UP, b"key-1", ES256)),
            ("id", make("webauthn.create", "ch", "https://tools.example.com", "tools.example.com", UP | UV, b"key-2", ES256)),
            ("alg", make("webauthn.create", "ch", "https://tools.example.com", "tools.example.com", UP | UV, b"key-1", -257)),
        ] {
            assert!(r.is_err(), "{why}");
        }
        let cd = Authenticator::client_data("webauthn.create", "ch", "https://tools.example.com");
        assert!(check_new_key(&cd, &a.auth_data("tools.example.com", UP | UV, true), &spki[1..], ES256, b"key-1", "ch", &PLACE).is_err());

        let key = a.point();
        let sign_in = |ch: &str, origin: &str, rp: &str, flags: u8, signer: &Authenticator| {
            let cd = Authenticator::client_data("webauthn.get", ch, origin);
            let ad = signer.auth_data(rp, flags, false);
            let sig = signer.sign(&ad, &cd);
            check_sign_in(&cd, &ad, &sig, &key, "ch", &PLACE)
        };
        assert!(sign_in("ch", "https://tools.example.com", "tools.example.com", UP | UV, &a).is_ok());
        let other = Authenticator::new(b"key-1");
        for (why, r) in [
            ("challenge", sign_in("old", "https://tools.example.com", "tools.example.com", UP | UV, &a)),
            ("origin", sign_in("ch", "https://photos.example.org", "tools.example.com", UP | UV, &a)),
            ("rp", sign_in("ch", "https://tools.example.com", "photos.example.org", UP | UV, &a)),
            ("not verified", sign_in("ch", "https://tools.example.com", "tools.example.com", UP, &a)),
            ("another key", sign_in("ch", "https://tools.example.com", "tools.example.com", UP | UV, &other)),
        ] {
            assert!(r.is_err(), "{why}");
        }
    }
}
