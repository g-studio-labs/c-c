//! PKCE and the `state` of signing in through a browser, apart from the
//! loopback that receives the answer (`browser_sign_in.rs`): the web has no
//! sockets, and a phone comes back by a deep link.

use sha2::{Digest, Sha256};

const BASE64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url sin relleno (RFC 4648 §5), como `base64.RawURLEncoding` de Go.
fn base64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(BASE64URL[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// The way back. `None` if a character is not of the alphabet.
pub(crate) fn from_base64url(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut pending, mut bits) = (0u32, 0u32);
    for byte in text.bytes() {
        let value = BASE64URL.iter().position(|known| *known == byte)?;
        pending = (pending << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((pending >> bits) as u8);
            pending &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn random_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).expect("el sistema no da aleatorios");
    base64url(&bytes)
}

/// `BASE64URL(SHA256(verifier))`, el método S256 (RFC 7636 §4.2).
pub fn challenge_of(verifier: &str) -> String {
    base64url(&Sha256::digest(verifier.as_bytes()))
}

/// Un verifier (32 bytes aleatorios: 43 caracteres) y su challenge.
pub fn pkce_pair() -> (String, String) {
    let verifier = random_token();
    let challenge = challenge_of(&verifier);
    (verifier, challenge)
}

/// El `state`: lo genera la app, el servidor lo devuelve y la app lo compara.
pub fn random_state() -> String {
    random_token()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El vector de RFC 7636 (apéndice B). **El mismo que
    /// `RFC7636Verifier` / `RFC7636Challenge` del backend**
    /// (`domain/desktop_sign_in_test.go`): si cambia uno, cambia el otro.
    ///
    /// Rotura que atrapa: base64 con relleno o con `+/`, o un SHA mal hecho:
    /// el servidor rechazaría cada canje.
    #[test]
    fn pkce_matches_the_rfc_vector() {
        assert_eq!(challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn base64url_comes_back_whole() {
        for bytes in [&b""[..], b"f", b"fo", b"foo", b"foob", &[0xfb, 0xff, 0x00, 0x10]] {
            assert_eq!(from_base64url(&base64url(bytes)).as_deref(), Some(bytes));
        }
        assert_eq!(from_base64url("a+b"), None);
    }

    #[test]
    fn base64url_has_no_padding() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }

    /// Rotura que atrapa: un verifier que el servidor no acepta (largo o
    /// alfabeto de RFC 7636 §4.1) o uno fijo.
    #[test]
    fn a_verifier_is_43_url_safe_chars_and_never_repeats() {
        let (first, challenge) = pkce_pair();
        let (second, _) = pkce_pair();
        assert_eq!(first.len(), 43);
        assert!(first.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'), "{first}");
        assert_ne!(first, second);
        assert_eq!(challenge, challenge_of(&first));
        assert_eq!(random_state().len(), 43);
        assert_ne!(random_state(), random_state());
    }
}
