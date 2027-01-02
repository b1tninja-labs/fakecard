//! One fake card: the applet, its public default references and its Answer-to-Reset.

use piv_applet::{MAX_RESPONSE_LEN, PivApplet};
use piv_model::DataObject;

use crate::backend::SoftKeys;
use crate::profile::{KEYS, Profile};
use crate::store::MemoryStore;

/// The public test PIN.
pub const PIN: &[u8] = b"123456";
/// The public test PIN Unblocking Key.
pub const PUK: &[u8; 8] = b"12345678";
/// The firmware version GET VERSION reports to Yubico's clients.
const VERSION: [u8; 3] = [5, 2, 4];
/// The retry value of both.
pub const RETRIES: u8 = 3;

/// The default: a T=1 Answer-to-Reset whose historical bytes spell `fakecard`, so that no client takes it for a
/// product it knows.
pub const ATR_FAKE: [u8; 13] = [
    0x3B, 0x88, 0x80, 0x01, b'f', b'a', b'k', b'e', b'c', b'a', b'r', b'd', 0x14,
];
/// An Answer-to-Reset whose `T0` has the high nibble `F`, which yubikey-manager 5.7.1 reads as a card on USB.
pub const ATR_USB: [u8; 10] = [0x3B, 0xF0, 0x11, 0x00, 0x00, 0x81, 0x31, 0xFE, 0x45, 0xEA];
/// The shortest T=1 Answer-to-Reset. `OpenSC` 0.26.1 lists it as a `PivKey` card, and for one it offers no elliptic
/// curve and no administrator authentication.
pub const ATR_PIVKEY: [u8; 5] = [0x3B, 0x80, 0x80, 0x01, 0x01];

/// The longest Answer-to-Reset: `TS` and 32 more characters (ISO/IEC 7816-3:2006 §8.2.1).
const MAX_ATR_LEN: usize = 33;

/// The Answer-to-Reset named by `name`: `fake`, `usb`, `pivkey`, or its bytes in hexadecimal.
#[must_use]
pub fn parse_atr(name: &str) -> Option<Vec<u8>> {
    match name {
        "fake" => Some(ATR_FAKE.to_vec()),
        "usb" => Some(ATR_USB.to_vec()),
        "pivkey" => Some(ATR_PIVKEY.to_vec()),
        hex => {
            let digits = hex.as_bytes();
            if digits.len() < 4
                || digits.len() % 2 != 0
                || digits.len() > 2 * MAX_ATR_LEN
                || !digits.iter().all(u8::is_ascii_hexdigit)
            {
                return None;
            }
            (0..digits.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
                .collect()
        }
    }
}

/// A constructed CHUID, not one of a real card: FASC-N, GUID, expiry, an empty signature and the error
/// detection code (SP 800-73-5 Part 1 §3.1.2).
fn chuid() -> Vec<u8> {
    let mut value = vec![0x30, 25];
    value.extend([0xD4; 25]);
    value.extend([0x34, 16]);
    value.extend([0x11; 16]);
    value.extend([0x35, 8]);
    value.extend(*b"20350101");
    value.extend([0x3E, 0, 0xFE, 0]);
    value
}

/// The value of a certificate object: the certificate, `CertInfo` of an uncompressed one and the empty error
/// detection code (SP 800-73-5 Part 1 Appendix A).
fn certificate_object(der: &[u8]) -> Vec<u8> {
    let length = u16::try_from(der.len()).expect("a short certificate");
    let mut value = vec![0x70, 0x82];
    value.extend(length.to_be_bytes());
    value.extend(der);
    value.extend([0x71, 1, 0, 0xFE, 0]);
    value
}

/// A card that is powered: commands go in, responses come out.
pub struct Card {
    applet: PivApplet<'static, SoftKeys, MemoryStore>,
    atr: Vec<u8>,
}

impl Card {
    /// A new card with the public defaults, a constructed CHUID and no asymmetric key or certificate, with the
    /// Discovery Object and `piv-applet`'s setting for Yubico's clients, which cannot select the card without it.
    ///
    /// # Panics
    ///
    /// If `piv-applet` refuses the constant PIN or PUK, which would be a defect.
    #[must_use]
    pub fn new(atr: Vec<u8>) -> Self {
        Self::with_profile(Profile::Default, atr, false)
    }

    /// The same card with neither: no Discovery Object, no Yubico instruction and no five-byte AID.
    ///
    /// # Panics
    ///
    /// As [`Card::new`].
    #[must_use]
    pub fn standard(atr: Vec<u8>) -> Self {
        Self::with_profile(Profile::Default, atr, true)
    }

    /// A new card as `profile` describes it. `standard` leaves out the Discovery Object and what Yubico's
    /// clients need from any profile; [`Profile::Standard`] leaves them out without it.
    ///
    /// # Panics
    ///
    /// As [`Card::new`].
    #[must_use]
    pub fn with_profile(profile: Profile, atr: Vec<u8>, standard: bool) -> Self {
        let mut store = MemoryStore::default();
        let mut keys = SoftKeys::default();
        store.insert(DataObject::Chuid, chuid());
        if profile != Profile::Default {
            for (key, object, der) in KEYS {
                keys.hold_test_key(key);
                store.insert(object, certificate_object(der));
            }
        }
        let (pin_left, puk_left) = profile.retries_left();
        let applet = PivApplet::new()
            .with_pin_retries_left(PIN, RETRIES, pin_left)
            .expect("the test PIN is valid")
            .with_puk_retries_left(PUK, RETRIES, puk_left)
            .expect("the test PUK is valid");
        let plain = standard || profile == Profile::Standard;
        let applet = if plain {
            applet
        } else {
            applet.with_discovery().with_yubikey_compatibility(VERSION)
        };
        Self {
            applet: applet.with_backend(keys).with_store(store),
            atr,
        }
    }

    /// The Answer-to-Reset this card was made with.
    #[must_use]
    pub fn atr(&self) -> &[u8] {
        &self.atr
    }

    /// Power off, power on or reset: security statuses are cleared; keys, objects and counters stay.
    pub fn reset(&mut self) {
        self.applet.reset();
    }

    /// Answers one command APDU. A failure of the applet itself is `6F00`.
    pub fn transmit(&mut self, command: &[u8]) -> Vec<u8> {
        let mut out = [0; MAX_RESPONSE_LEN];
        match self.applet.process(command, &mut out) {
            Ok(n) => out[..n].to_vec(),
            Err(_) => vec![0x6F, 0x00],
        }
    }
}
