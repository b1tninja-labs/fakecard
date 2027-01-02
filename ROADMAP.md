# fakecard roadmap: the obligation matrix

Written 2026-12-27, updated 2026-12-28. Rows are `Status | Obligation | Anchor | Test`. `[ok]` is a row whose named test or battery check
passed; `[open]` is unbuilt, unseen, or seen not to work.

A client row claims only what was run, on 2026-12-28, in `docker/Dockerfile`'s container (Debian 13, pcsc-lite
2.3.3, vsmartcard 3.3), with the default ATR. with `cardkit` `c184288`. Two cards were run:

- **default**: with the Discovery Object and `piv-applet`'s setting for Yubico's clients.
- **standard** (`CARD=standard`): with neither.

Signatures, certificates and shared secrets named in an OpenSC, `ykcs11` or piv-go row were checked outside the card
(OpenSSL or Go). Elsewhere a check is the client's exit status.

## Card

| Status | Obligation | Anchor | Test |
|---|---|---|---|
| [ok] | `link.vpcd`: two-byte length framing; `00`, `01`, `02` reset the card; `04` returns the ATR; longer messages are commands | vsmartcard `vpcd` protocol | vpcd::controls_atr_and_commands [broke: reset removed; failed] |
| [ok] | `link.short`: a message cut short is an error | `src/vpcd.rs` | vpcd::a_message_cut_short_is_an_error [broke: short body accepted; failed] |
| [ok] | `cli.loopback`: only a loopback `vpcd` address is accepted | `AGENTS.md` | tests::only_loopback_is_accepted [broke: check removed; failed] |
| [ok] | `cli.args`: an unknown flag, a missing value or a bad ATR is refused | `src/main.rs` | tests::a_bad_argument_is_refused [broke: unknown flag ignored; failed] |
| [ok] | `atr.select`: `fake`, `usb`, `pivkey` or hexadecimal of at most 33 bytes | ISO/IEC 7816-3:2006 §8.2.1 | card::the_named_atrs_and_hex [broke: digit check removed; failed] |
| [ok] | `atr.tck`: each named ATR ends in a right check byte | ISO/IEC 7816-3:2006 §8.2.5 | card::the_named_atrs_end_in_a_right_check_byte [broke: TCK changed; failed] |
| [ok] | `key.ecc`: a P-256 signature by a generated key verifies | SP 800-73-5 Part 2 §3.2.4, §3.3.2 | card::a_p256_signature_verifies [broke: wrong hash signed; failed] |
| [ok] | `key.rsa`: the RSA 2048 private operation inverts the public one | SP 800-73-5 Part 2 Appendix A.4 | card::an_rsa_2048_private_operation_inverts_the_public_one [broke: public exponent used; failed] |
| [ok] | `store.put`: PUT DATA is read back, after a reset too | SP 800-73-5 Part 2 §3.3.1 | card::put_data_is_read_back_and_survives_a_reset [broke: commit dropped; failed] |
| [open] | `fault.rules`: inject status words, delays, cut replies and removal by rule | (no design yet) | (to be written) |
| [ok] | `prof.cards`: `--profile` picks `default`, `provisioned`, `standard`, `pin-last-try`, `pin-blocked` or `locked`, beside `--atr` and `--standard`; all use the `fake` ATR | `README.md` | card::the_profiles_are_named [broke: `locked` mapped to `pin-blocked`; failed]; tests::a_profile_is_chosen_by_name_beside_the_other_flags [broke: value given to `--atr`; failed] |
| [ok] | `prof.keys`: the preloaded P-256 keys in `9A`, `9C`, `9E` sign and the one in `9D` agrees, as their certificates' public keys say | SP 800-73-5 Part 2 §3.2.4 | card::the_preloaded_signature_keys_match_their_certificates, card::the_preloaded_key_management_key_matches_its_certificate [broke: another scalar held; both failed] |
| [ok] | `prof.empty`: `default` holds no certificate, the other profiles do | SP 800-73-5 Part 2 §3.1.2 | card::only_the_default_profile_holds_no_certificate [broke: every profile preloaded; failed] |
| [ok] | `prof.retries`: one PIN retry left; PIN blocked and unblocked by the PUK; PIN and PUK blocked | SP 800-73-5 Part 2 §3.2.1, §3.2.3 | card::a_profile_sets_the_retries_left [broke: two retries left; failed] |
| [ok] | `prof.standard`: `standard`, or `--standard` on a profile, refuses the five-byte AID | cardkit `piv-applet`, Yubico setting | card::the_standard_profile_and_flag_leave_out_what_yubico_clients_send [broke: flag ignored; failed] |
| [open] | `prof.clients`: OpenSC signs and derives with the preloaded keys and unblocks `pin-blocked`; `yubico-piv-tool` and `ykman` show the certificates and retries left; piv-go untried | the clients below | seen once by hand on 2027-01-01; no battery check |
| [ok] | `card.profile`: the default card answers the five-byte AID Yubico's clients send, the standard card does not | cardkit `piv-applet`, Yubico setting | card::only_the_default_card_answers_what_yubico_clients_send [broke: standard card given the setting; failed] |
| [open] | `host.windows`: the card behind a Windows `vpcd` reader | (not tried) | (not tried) |

## OpenSC 0.26.1 (both cards)

| Status | Obligation | Anchor | Test |
|---|---|---|---|
| [ok] | `opensc.identify`: reads the ATR, names a PIV card, lists four certificates and the objects | `opensc-tool`, `pkcs15-tool`, `pkcs11-tool` | battery opensc |
| [ok] | `opensc.provision`: `piv-tool` generates RSA 2048, RSA 3072, P-256 and P-384 keys and loads certificates (it exits 1 even so) | `piv-tool` | battery opensc |
| [ok] | `opensc.use`: RSA 2048 and 3072, P-256 and P-384 signatures, RSA decryption, ECDH P-256 | `opensc-pkcs11.so` | battery opensc |
| [ok] | `opensc.pin`: changes the PIN; unblocks with the PUK through `pkcs15-tool` | `pkcs11-tool`, `pkcs15-tool` | battery opensc |
| [open] | `opensc.unlock`: `pkcs11-tool --unlock-pin` fails: it sends CHANGE REFERENCE DATA with the PUK | `pkcs11-tool` | seen once by hand; no battery check |

## yubico-piv-tool 2.7.1 (default card)

| Status | Obligation | Anchor | Test |
|---|---|---|---|
| [ok] | `ypt.basic`: status, version, set-chuid, set-ccc, read and delete a certificate, PIN and PUK change, unblock | `yubico-piv-tool` | battery yubico |
| [ok] | `ypt.keys`: generates RSA 2048, P-256, P-384, self-signs, imports certificates, test-signature, test-decipher with `9D` (ECDH and RSA) | `yubico-piv-tool` | battery yubico |
| [open] | `ypt.kmk`: no self-signed certificate for the key management key: the card does not sign with `9D` | SP 800-73-5 Part 1 §5.1 | battery yubico (known limit) |
| [open] | `ypt.rsa3072`: generation fails with no command sent; inferred: the client gates it on the firmware version, and the card says 5.2.4 | `yubico-piv-tool` | battery yubico (known limit) |
| [open] | `ypt.retired`: GENERATE in retired slot `82` is `6A86` | `piv-applet` | battery yubico (known limit) |
| [open] | `ypt.vendor`: set-mgm-key, import-key and attest fail: not in the card | Yubico extensions | battery yubico (known limit) |

## ykcs11 2.7.1 (default card)

| Status | Obligation | Anchor | Test |
|---|---|---|---|
| [ok] | `ykcs11.use`: sees the token, lists a certificate, signs with RSA 2048 and P-256, generates a P-256 key | `libykcs11.so` | battery ykcs11 |
| [open] | `ykcs11.more`: decryption, derivation, PIN operations and object writes are untried | `libykcs11.so` | (to be written) |

## yubikey-manager 5.7.1 (default card)

| Status | Obligation | Anchor | Test |
|---|---|---|---|
| [ok] | `ykman.piv`: info; generates keys and certificates (P-256, RSA 2048); generates a P-384 key and imports a certificate for it; CHUID; PIN and PUK change, unblock | `ykman piv` | battery ykman |
| [open] | `ykman.mgm`: change-management-key fails: not in the card | `ykman piv access` | battery ykman (known limit) |
| [open] | `ykman.usb`: with the `usb` ATR every check fails; the card log shows SELECT of the OTP application, `6A82` | `ykman` | `-e ATR=usb`, by hand |

## piv-go 2.7.0 (default card)

| Status | Obligation | Anchor | Test |
|---|---|---|---|
| [ok] | `pivgo.use`: opens, reads version and retries; generates P-256, P-384, RSA 2048; signs; ECDH; stores a certificate; PIN and PUK change, unblock | `piv` package | battery pivgo |
| [open] | `pivgo.serial`: no serial number (`6D00`) | Yubico extension | battery pivgo (known limit) |
| [open] | `pivgo.mgm`: management key change is `6D00` | Yubico extension | battery pivgo (known limit) |

## Yubico's clients with the standard card

| Status | Obligation | Anchor | Test |
|---|---|---|---|
| [open] | `standard.select`: `yubico-piv-tool`, `ykcs11`, yubikey-manager and piv-go cannot select the card; piv-go reports `6A82` | SP 800-73-5 Part 2 §3.1.1 (the AID) | `CARD=standard`: battery yubico, ykcs11, ykman, pivgo |
