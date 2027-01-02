//! Software keys behind [`piv_applet::KeyBackend`]. They are not blinded, zeroed or protected in any way.

use des::TdesEde3;
use des::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use piv_applet::{KeyBackend, KeyError};
use piv_model::{AlgorithmId, KeyRef, MechanismId};
use rand_core::{OsRng, RngCore};
use rsa::traits::{PrivateKeyParts, PublicKeyParts};
use rsa::{BigUint, RsaPrivateKey};

/// The public test management key `9B` (3-key Triple DES): `0102030405060708` three times, the default of
/// Yubico's tools.
pub const MANAGEMENT_KEY: [u8; 24] = [
    1, 2, 3, 4, 5, 6, 7, 8, 1, 2, 3, 4, 5, 6, 7, 8, 1, 2, 3, 4, 5, 6, 7, 8,
];

/// The key reference of the PIV Card Application Administration Key, SP 800-73-5 Part 1 §5.1, Table 5.
const ADMIN: u8 = 0x9B;

enum Key {
    Rsa(Box<RsaPrivateKey>),
    P256(p256::SecretKey),
    P384(p384::SecretKey),
}

/// The keys of one card: the fixed management key, its profile's test keys and whatever has been generated.
#[derive(Default)]
pub struct SoftKeys {
    held: Vec<(u8, Key)>,
}

impl SoftKeys {
    /// Holds the public test key of `key`: the P-256 scalar that is the key reference 32 times over.
    pub(crate) fn hold_test_key(&mut self, key: u8) {
        let scalar = p256::SecretKey::from_slice(&[key; 32]).expect("below the order of P-256");
        self.held.push((key, Key::P256(scalar)));
    }

    fn find(&self, key: KeyRef) -> Result<&Key, KeyError> {
        self.held
            .iter()
            .find(|(k, _)| *k == key.value())
            .map(|(_, k)| k)
            .ok_or(KeyError::NoKey)
    }
}

fn put(out: &mut [u8], data: &[u8]) -> Result<usize, KeyError> {
    out.get_mut(..data.len())
        .ok_or(KeyError::Failed)?
        .copy_from_slice(data);
    Ok(data.len())
}

fn triple_des(
    key: KeyRef,
    algorithm: AlgorithmId,
    block: &[u8],
    out: &mut [u8],
    encrypt: bool,
) -> Result<usize, KeyError> {
    if key.value() != ADMIN {
        return Err(KeyError::NoKey);
    }
    // SP 800-78-5 §6.2, Table 9 prints both identifiers for 3-key Triple DES.
    if !matches!(
        algorithm,
        AlgorithmId::TripleDesEcb00 | AlgorithmId::TripleDesEcb03
    ) {
        return Err(KeyError::Algorithm);
    }
    let mut block: [u8; 8] = block.try_into().map_err(|_| KeyError::InvalidInput)?;
    let cipher = TdesEde3::new(&MANAGEMENT_KEY.into());
    if encrypt {
        cipher.encrypt_block((&mut block).into());
    } else {
        cipher.decrypt_block((&mut block).into());
    }
    put(out, &block)
}

impl KeyBackend for SoftKeys {
    fn generate(
        &mut self,
        key: KeyRef,
        mechanism: MechanismId,
        public: &mut [u8],
    ) -> Result<usize, KeyError> {
        use p256::elliptic_curve::sec1::ToEncodedPoint;
        let (made, bytes) = match mechanism.algorithm() {
            algorithm @ (AlgorithmId::Rsa2048 | AlgorithmId::Rsa3072) => {
                let bytes = algorithm.rsa_modulus_len().ok_or(KeyError::Algorithm)?;
                let k = RsaPrivateKey::new(&mut OsRng, bytes * 8).map_err(|_| KeyError::Failed)?;
                let modulus = k.n().to_bytes_be();
                (Key::Rsa(Box::new(k)), modulus)
            }
            AlgorithmId::EccP256 => {
                let k = p256::SecretKey::random(&mut OsRng);
                let point = k.public_key().to_encoded_point(false).as_bytes().to_vec();
                (Key::P256(k), point)
            }
            AlgorithmId::EccP384 => {
                let k = p384::SecretKey::random(&mut OsRng);
                let point = k.public_key().to_encoded_point(false).as_bytes().to_vec();
                (Key::P384(k), point)
            }
            _ => return Err(KeyError::Unsupported),
        };
        self.held.retain(|(k, _)| *k != key.value());
        self.held.push((key.value(), made));
        put(public, &bytes)
    }

    fn sign(
        &mut self,
        key: KeyRef,
        algorithm: AlgorithmId,
        input: &[u8],
        out: &mut [u8],
    ) -> Result<usize, KeyError> {
        match (self.find(key)?, algorithm) {
            (Key::Rsa(k), _) if algorithm.rsa_modulus_len() == Some(k.size()) => {
                let block = BigUint::from_bytes_be(input);
                if input.len() != k.size() || &block >= k.n() {
                    return Err(KeyError::InvalidInput);
                }
                let result = block.modpow(k.d(), k.n()).to_bytes_be();
                let mut whole = vec![0; k.size()];
                whole[k.size() - result.len()..].copy_from_slice(&result);
                put(out, &whole)
            }
            (Key::P256(k), AlgorithmId::EccP256) => {
                use p256::ecdsa::signature::hazmat::PrehashSigner;
                let signature: p256::ecdsa::Signature = p256::ecdsa::SigningKey::from(k)
                    .sign_prehash(input)
                    .map_err(|_| KeyError::InvalidInput)?;
                put(out, signature.to_der().as_bytes())
            }
            (Key::P384(k), AlgorithmId::EccP384) => {
                use p384::ecdsa::signature::hazmat::PrehashSigner;
                let signature: p384::ecdsa::Signature = p384::ecdsa::SigningKey::from(k)
                    .sign_prehash(input)
                    .map_err(|_| KeyError::InvalidInput)?;
                put(out, signature.to_der().as_bytes())
            }
            _ => Err(KeyError::Algorithm),
        }
    }

    fn agree(
        &mut self,
        key: KeyRef,
        algorithm: AlgorithmId,
        peer: &[u8],
        out: &mut [u8],
    ) -> Result<usize, KeyError> {
        match (self.find(key)?, algorithm) {
            (Key::P256(k), AlgorithmId::EccP256) => {
                let peer =
                    p256::PublicKey::from_sec1_bytes(peer).map_err(|_| KeyError::InvalidInput)?;
                let z = p256::ecdh::diffie_hellman(k.to_nonzero_scalar(), peer.as_affine());
                put(out, z.raw_secret_bytes())
            }
            (Key::P384(k), AlgorithmId::EccP384) => {
                let peer =
                    p384::PublicKey::from_sec1_bytes(peer).map_err(|_| KeyError::InvalidInput)?;
                let z = p384::ecdh::diffie_hellman(k.to_nonzero_scalar(), peer.as_affine());
                put(out, z.raw_secret_bytes())
            }
            _ => Err(KeyError::Algorithm),
        }
    }

    fn random(&mut self, out: &mut [u8]) -> Result<(), KeyError> {
        OsRng.try_fill_bytes(out).map_err(|_| KeyError::Failed)
    }

    fn encrypt_block(
        &mut self,
        key: KeyRef,
        algorithm: AlgorithmId,
        block: &[u8],
        out: &mut [u8],
    ) -> Result<usize, KeyError> {
        triple_des(key, algorithm, block, out, true)
    }

    fn decrypt_block(
        &mut self,
        key: KeyRef,
        algorithm: AlgorithmId,
        block: &[u8],
        out: &mut [u8],
    ) -> Result<usize, KeyError> {
        triple_des(key, algorithm, block, out, false)
    }
}
