//! The card through its public API: commands as a host sends them, keys checked with the public half.

use des::TdesEde3;
use des::cipher::{BlockCipherDecrypt, KeyInit};
use fakecard::backend::MANAGEMENT_KEY;
use fakecard::card::{ATR_FAKE, ATR_PIVKEY, ATR_USB, Card, parse_atr};
use fakecard::profile::Profile;
use rsa::{BigUint, RsaPublicKey, traits::PublicKeyParts};

/// SELECT of the PIV application by its AID without the version, SP 800-73-5 Part 2 §3.1.1.
const SELECT: [u8; 15] = [
    0x00, 0xA4, 0x04, 0x00, 0x09, 0xA0, 0, 0, 0x03, 0x08, 0, 0, 0x10, 0, 0x00,
];
/// VERIFY of the public test PIN, padded as SP 800-73-5 Part 2 §2.4.3 says.
const VERIFY: [u8; 13] = [
    0x00, 0x20, 0x00, 0x80, 0x08, b'1', b'2', b'3', b'4', b'5', b'6', 0xFF, 0xFF,
];

fn selected() -> Card {
    let mut card = Card::new(ATR_FAKE.to_vec());
    let r = card.transmit(&SELECT);
    assert!(r.ends_with(&[0x90, 0x00]), "{r:02X?}");
    card
}

/// Follows `61 xx` with GET RESPONSE and returns the whole data; the final word must be `9000`.
fn exchange(card: &mut Card, command: &[u8]) -> Vec<u8> {
    let mut r = card.transmit(command);
    let mut data = Vec::new();
    loop {
        let (body, sw) = r.split_at(r.len() - 2);
        data.extend_from_slice(body);
        match sw {
            [0x90, 0x00] => return data,
            [0x61, le] => r = card.transmit(&[0x00, 0xC0, 0x00, 0x00, *le]),
            sw => panic!("status {sw:02X?}"),
        }
    }
}

/// The value of the first TLV with the one-byte `tag`, and what follows it.
fn tlv(tag: u8, bytes: &[u8]) -> (&[u8], &[u8]) {
    assert_eq!(bytes[0], tag);
    let (len, at) = match bytes[1] {
        0x81 => (usize::from(bytes[2]), 3),
        0x82 => (usize::from(u16::from_be_bytes([bytes[2], bytes[3]])), 4),
        n => (usize::from(n), 2),
    };
    bytes[at..].split_at(len)
}

/// Mutual authentication of the administrator with `9B`, SP 800-73-5 Part 2 Appendix A.1.
fn authenticate_admin(card: &mut Card) {
    let witness = exchange(
        card,
        &[0x00, 0x87, 0x03, 0x9B, 0x04, 0x7C, 0x02, 0x80, 0x00, 0x00],
    );
    let (template, _) = tlv(0x7C, &witness);
    let (encrypted, _) = tlv(0x80, template);
    let mut block: [u8; 8] = encrypted.try_into().unwrap();
    TdesEde3::new(&MANAGEMENT_KEY.into()).decrypt_block((&mut block).into());

    let mut command = vec![0x00, 0x87, 0x03, 0x9B, 0x16, 0x7C, 0x14, 0x80, 0x08];
    command.extend(block);
    command.extend([0x81, 0x08, 1, 2, 3, 4, 5, 6, 7, 8, 0x00]);
    exchange(card, &command);
}

/// GENERATE ASYMMETRIC KEY PAIR of `mechanism` in `9A`; returns the value of `7F49`.
fn generate(card: &mut Card, mechanism: u8) -> Vec<u8> {
    let r = exchange(
        card,
        &[
            0x00, 0x47, 0x00, 0x9A, 0x05, 0xAC, 0x03, 0x80, 0x01, mechanism, 0x00,
        ],
    );
    assert_eq!(&r[..2], [0x7F, 0x49]);
    tlv(0x49, &r[1..]).0.to_vec()
}

#[test]
fn the_named_atrs_and_hex() {
    assert_eq!(parse_atr("fake").unwrap(), ATR_FAKE);
    assert_eq!(parse_atr("pivkey").unwrap(), ATR_PIVKEY);
    assert_eq!(parse_atr("usb").unwrap(), ATR_USB);
    assert_eq!(
        parse_atr("3b8080010a").unwrap(),
        [0x3B, 0x80, 0x80, 0x01, 0x0A]
    );
    assert_eq!(parse_atr("3b8"), None);
    assert_eq!(parse_atr("+3+3"), None);
    assert_eq!(parse_atr(&"3B".repeat(34)), None);
}

#[test]
fn the_named_atrs_end_in_a_right_check_byte() {
    // ISO/IEC 7816-3:2006 §8.2.5: TCK makes the exclusive-or from T0 to TCK zero.
    for atr in [&ATR_FAKE[..], &ATR_USB[..], &ATR_PIVKEY[..]] {
        assert_eq!(atr[1..].iter().fold(0, |a, b| a ^ b), 0, "{atr:02X?}");
    }
}

#[test]
fn a_p256_signature_verifies() {
    use p256::ecdsa::signature::hazmat::PrehashVerifier;
    let mut card = selected();
    authenticate_admin(&mut card);
    let public = generate(&mut card, 0x11);
    let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(tlv(0x86, &public).0).unwrap();
    exchange(&mut card, &VERIFY);

    let hash = [0x5A; 32];
    let mut command = vec![
        0x00, 0x87, 0x11, 0x9A, 0x26, 0x7C, 0x24, 0x82, 0x00, 0x81, 0x20,
    ];
    command.extend(hash);
    command.push(0x00);
    let r = exchange(&mut card, &command);
    let signature = tlv(0x82, tlv(0x7C, &r).0).0;
    let signature = p256::ecdsa::Signature::from_der(signature).unwrap();
    key.verify_prehash(&hash, &signature).unwrap();
}

#[test]
fn an_rsa_2048_private_operation_inverts_the_public_one() {
    let mut card = selected();
    authenticate_admin(&mut card);
    let public = generate(&mut card, 0x07);
    let (modulus, rest) = tlv(0x81, &public);
    let exponent = tlv(0x82, rest).0;
    let key = RsaPublicKey::new(
        BigUint::from_bytes_be(modulus),
        BigUint::from_bytes_be(exponent),
    )
    .unwrap();
    exchange(&mut card, &VERIFY);

    // 256 bytes of block in a chain of two, SP 800-73-5 Part 2 §3.2.4.
    let mut data = vec![0x7C, 0x82, 0x01, 0x06, 0x82, 0x00, 0x81, 0x82, 0x01, 0x00];
    let block = vec![0x42; 256];
    data.extend(&block);
    let (first, last) = data.split_at(200);
    let mut command = vec![0x10, 0x87, 0x07, 0x9A, 200];
    command.extend(first);
    exchange(&mut card, &command);
    let mut command = vec![0x00, 0x87, 0x07, 0x9A, u8::try_from(last.len()).unwrap()];
    command.extend(last);
    command.push(0x00);
    let r = exchange(&mut card, &command);

    let result = BigUint::from_bytes_be(tlv(0x82, tlv(0x7C, &r).0).0);
    let back = result.modpow(key.e(), key.n()).to_bytes_be();
    assert_eq!(back, block);
}

#[test]
fn put_data_is_read_back_and_survives_a_reset() {
    let mut card = selected();
    authenticate_admin(&mut card);
    // PUT DATA of the certificate object of 9A (tag 5FC105), a constructed value.
    exchange(
        &mut card,
        &[
            0x00, 0xDB, 0x3F, 0xFF, 0x0A, 0x5C, 0x03, 0x5F, 0xC1, 0x05, 0x53, 0x03, 1, 2, 3,
        ],
    );
    card.reset();
    exchange(&mut card, &SELECT);
    let r = exchange(
        &mut card,
        &[
            0x00, 0xCB, 0x3F, 0xFF, 0x05, 0x5C, 0x03, 0x5F, 0xC1, 0x05, 0x00,
        ],
    );
    assert_eq!(r, [0x53, 0x03, 1, 2, 3]);
}

#[test]
fn only_the_default_card_answers_what_yubico_clients_send() {
    // SELECT by the five-byte AID, as yubico-piv-tool and piv-go send it.
    let select = [0x00, 0xA4, 0x04, 0x00, 0x05, 0xA0, 0, 0, 0x03, 0x08, 0x00];
    let r = Card::new(ATR_FAKE.to_vec()).transmit(&select);
    assert!(r.ends_with(&[0x90, 0x00]), "{r:02X?}");
    let r = Card::standard(ATR_FAKE.to_vec()).transmit(&select);
    assert_eq!(r, [0x6A, 0x82]);
}

/// The certificate of the object with the last tag byte `tag` (`5FC1xx`), or the status word.
fn certificate(card: &mut Card, tag: u8) -> Vec<u8> {
    let command = [
        0x00, 0xCB, 0x3F, 0xFF, 0x05, 0x5C, 0x03, 0x5F, 0xC1, tag, 0x00,
    ];
    let object = exchange(card, &command);
    tlv(0x70, tlv(0x53, &object).0).0.to_vec()
}

/// The P-256 point in a certificate: what follows `BIT STRING, 66 bytes, no unused bits`.
fn point(der: &[u8]) -> &[u8] {
    let at = der.windows(4).position(|w| w == [0x03, 0x42, 0x00, 0x04]);
    &der[at.unwrap() + 3..][..65]
}

fn profiled(profile: Profile) -> Card {
    let mut card = Card::with_profile(profile, ATR_FAKE.to_vec(), false);
    exchange(&mut card, &SELECT);
    card
}

#[test]
fn the_profiles_are_named() {
    for (name, profile) in [
        ("default", Profile::Default),
        ("provisioned", Profile::Provisioned),
        ("standard", Profile::Standard),
        ("pin-last-try", Profile::PinLastTry),
        ("pin-blocked", Profile::PinBlocked),
        ("locked", Profile::Locked),
    ] {
        assert_eq!(Profile::parse(name), Some(profile));
    }
    assert_eq!(Profile::parse("Default"), None);
}

#[test]
fn the_preloaded_signature_keys_match_their_certificates() {
    use p256::ecdsa::signature::hazmat::PrehashVerifier;
    let mut card = profiled(Profile::Provisioned);
    for (key, tag) in [(0x9A, 0x05), (0x9C, 0x0A), (0x9E, 0x01)] {
        let public = certificate(&mut card, tag);
        let public = p256::ecdsa::VerifyingKey::from_sec1_bytes(point(&public)).unwrap();
        // `9C` asks for a VERIFY right before each use.
        exchange(&mut card, &VERIFY);
        let hash = [0x5A; 32];
        let mut command = vec![
            0x00, 0x87, 0x11, key, 0x26, 0x7C, 0x24, 0x82, 0x00, 0x81, 0x20,
        ];
        command.extend(hash);
        command.push(0x00);
        let r = exchange(&mut card, &command);
        let signature = tlv(0x82, tlv(0x7C, &r).0).0;
        let signature = p256::ecdsa::Signature::from_der(signature).unwrap();
        public.verify_prehash(&hash, &signature).unwrap();
    }
}

#[test]
fn the_preloaded_key_management_key_matches_its_certificate() {
    use p256::elliptic_curve::sec1::ToEncodedPoint;
    let mut card = profiled(Profile::Provisioned);
    let public = certificate(&mut card, 0x0B);
    let public = p256::PublicKey::from_sec1_bytes(point(&public)).unwrap();
    let host = p256::SecretKey::from_slice(&[0x42; 32]).unwrap();
    exchange(&mut card, &VERIFY);

    let mut command = vec![
        0x00, 0x87, 0x11, 0x9D, 0x47, 0x7C, 0x45, 0x82, 0x00, 0x85, 0x41,
    ];
    command.extend(host.public_key().to_encoded_point(false).as_bytes());
    command.push(0x00);
    let r = exchange(&mut card, &command);
    let shared = p256::ecdh::diffie_hellman(host.to_nonzero_scalar(), public.as_affine());
    assert_eq!(tlv(0x82, tlv(0x7C, &r).0).0, &shared.raw_secret_bytes()[..]);
}

#[test]
fn only_the_default_profile_holds_no_certificate() {
    let mut card = selected();
    let get = [
        0x00, 0xCB, 0x3F, 0xFF, 0x05, 0x5C, 0x03, 0x5F, 0xC1, 0x05, 0x00,
    ];
    assert_eq!(card.transmit(&get), [0x6A, 0x82]);
    for profile in [
        Profile::Provisioned,
        Profile::Standard,
        Profile::PinLastTry,
        Profile::PinBlocked,
        Profile::Locked,
    ] {
        certificate(&mut profiled(profile), 0x05);
    }
}

#[test]
fn a_profile_sets_the_retries_left() {
    let query = [0x00, 0x20, 0x00, 0x80];
    let mut wrong = VERIFY;
    wrong[5] = b'9';
    // RESET RETRY COUNTER with the public PUK and the public PIN, SP 800-73-5 Part 2 §3.2.3.
    let mut unblock = vec![0x00, 0x2C, 0x00, 0x80, 0x10];
    unblock.extend(b"12345678123456\xFF\xFF");

    let mut card = profiled(Profile::PinLastTry);
    assert_eq!(card.transmit(&query), [0x63, 0xC1]);
    assert_eq!(card.transmit(&wrong), [0x63, 0xC0]);
    assert_eq!(card.transmit(&VERIFY), [0x69, 0x83]);
    assert_eq!(
        profiled(Profile::PinLastTry).transmit(&VERIFY),
        [0x90, 0x00]
    );

    let mut card = profiled(Profile::PinBlocked);
    assert_eq!(card.transmit(&VERIFY), [0x69, 0x83]);
    assert_eq!(card.transmit(&unblock), [0x90, 0x00]);
    assert_eq!(card.transmit(&VERIFY), [0x90, 0x00]);

    let mut card = profiled(Profile::Locked);
    assert_eq!(card.transmit(&VERIFY), [0x69, 0x83]);
    assert_eq!(card.transmit(&unblock), [0x69, 0x83]);

    assert_eq!(
        profiled(Profile::Provisioned).transmit(&query),
        [0x63, 0xC3]
    );
}

#[test]
fn the_standard_profile_and_flag_leave_out_what_yubico_clients_send() {
    let select = [0x00, 0xA4, 0x04, 0x00, 0x05, 0xA0, 0, 0, 0x03, 0x08, 0x00];
    for (profile, standard, answers) in [
        (Profile::Provisioned, false, true),
        (Profile::Provisioned, true, false),
        (Profile::Standard, false, false),
        (Profile::Standard, true, false),
    ] {
        let r = Card::with_profile(profile, ATR_FAKE.to_vec(), standard).transmit(&select);
        assert_eq!(
            r.ends_with(&[0x90, 0x00]),
            answers,
            "{profile:?} {standard}"
        );
    }
    let card = Card::with_profile(Profile::Locked, ATR_USB.to_vec(), false);
    assert_eq!(card.atr(), ATR_USB);
}
