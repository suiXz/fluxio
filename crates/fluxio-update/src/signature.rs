//! What proves that a release comes from its author: an Ed25519 signature.

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use ring::rand::SystemRandom;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};

/// The public half of the key, which every Fluxio carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey(Vec<u8>);

impl PublicKey {
    /// Reads a key in base 64; `None` when it is not one.
    pub fn read(text: &str) -> Option<Self> {
        let bytes = BASE64_STANDARD.decode(text.trim()).ok()?;
        (bytes.len() == 32).then_some(Self(bytes))
    }

    /// Whether the owner of the key signed this text.
    pub fn signed(&self, text: &str, signature: &str) -> bool {
        let Ok(signature) = BASE64_STANDARD.decode(signature) else {
            return false;
        };
        let key = UnparsedPublicKey::new(&ED25519, &self.0);
        key.verify(text.as_bytes(), &signature).is_ok()
    }
}

/// The private half, which only the one who publishes has.
pub struct PrivateKey(Ed25519KeyPair);

impl PrivateKey {
    /// Makes a key; the text is all there is to keep. `None` when the system gives no randomness.
    pub fn make() -> Option<String> {
        let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).ok()?;
        Some(BASE64_STANDARD.encode(key.as_ref()))
    }

    pub fn read(text: &str) -> Option<Self> {
        let bytes = BASE64_STANDARD.decode(text.trim()).ok()?;
        Ed25519KeyPair::from_pkcs8(&bytes).ok().map(Self)
    }

    /// The public half, as `PublicKey::read` takes it.
    pub fn public(&self) -> String {
        BASE64_STANDARD.encode(self.0.public_key())
    }

    pub fn sign(&self, text: &str) -> String {
        BASE64_STANDARD.encode(self.0.sign(text.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> (PrivateKey, PublicKey) {
        let private = PrivateKey::read(&PrivateKey::make().unwrap()).unwrap();
        let public = PublicKey::read(&private.public()).unwrap();
        (private, public)
    }

    #[test]
    fn a_text_signed_with_the_key_is_accepted() {
        let (private, public) = keys();
        assert!(public.signed("1.0.0", &private.sign("1.0.0")));
    }

    #[test]
    fn another_text_or_another_key_is_refused() {
        let (private, public) = keys();
        let (other, _) = keys();
        assert!(!public.signed("1.0.1", &private.sign("1.0.0")));
        assert!(!public.signed("1.0.0", &other.sign("1.0.0")));
        for signature in ["", "not base 64!", "AAAA"] {
            assert!(!public.signed("1.0.0", signature), "{signature}");
        }
    }

    #[test]
    fn what_is_not_a_key_is_not_read() {
        for text in ["", "none yet", "AAAA"] {
            assert_eq!(PublicKey::read(text), None, "{text}");
            assert!(PrivateKey::read(text).is_none(), "{text}");
        }
    }
}
