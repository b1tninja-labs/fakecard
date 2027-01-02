//! Named ready-made cards: what is preloaded, the retries left and whether Yubico's clients can select the card.
//!
//! The preloaded keys are **public test values**, not secrets: each is the P-256 private scalar made of its key
//! reference repeated 32 times (`9A9A..9A`). `certs/<slot>.der` is the self-signed certificate of that key,
//! made once with OpenSSL, with the subject `CN=fakecard PUBLIC TEST KEY <slot>`.

use piv_model::DataObject;

use crate::card::RETRIES;

/// Key reference, certificate object and certificate of each preloaded key, SP 800-73-5 Part 1 §3.1, §3.2.
pub(crate) const KEYS: [(u8, DataObject, &[u8]); 4] = [
    (
        0x9A,
        DataObject::PivAuthCert,
        include_bytes!("certs/9a.der"),
    ),
    (
        0x9C,
        DataObject::SignatureCert,
        include_bytes!("certs/9c.der"),
    ),
    (
        0x9D,
        DataObject::KeyManagementCert,
        include_bytes!("certs/9d.der"),
    ),
    (
        0x9E,
        DataObject::CardAuthCert,
        include_bytes!("certs/9e.der"),
    ),
];

/// A ready-made card. Every profile has the CHUID, the public PIN, PUK and management key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    /// No asymmetric key or certificate.
    #[default]
    Default,
    /// P-256 keys and certificates in `9A`, `9C`, `9D` and `9E`.
    Provisioned,
    /// [`Profile::Provisioned`] without the Discovery Object and what Yubico's clients need.
    Standard,
    /// [`Profile::Provisioned`] with one PIN retry left.
    PinLastTry,
    /// [`Profile::Provisioned`] with the PIN blocked; the PUK unblocks it.
    PinBlocked,
    /// [`Profile::Provisioned`] with the PIN and the PUK blocked.
    Locked,
}

impl Profile {
    /// The profile named `name` on the command line.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "default" => Some(Self::Default),
            "provisioned" => Some(Self::Provisioned),
            "standard" => Some(Self::Standard),
            "pin-last-try" => Some(Self::PinLastTry),
            "pin-blocked" => Some(Self::PinBlocked),
            "locked" => Some(Self::Locked),
            _ => None,
        }
    }

    /// The PIN and PUK retries left on a new card.
    pub(crate) const fn retries_left(self) -> (u8, u8) {
        match self {
            Self::PinLastTry => (1, RETRIES),
            Self::PinBlocked => (0, RETRIES),
            Self::Locked => (0, 0),
            Self::Default | Self::Provisioned | Self::Standard => (RETRIES, RETRIES),
        }
    }
}
