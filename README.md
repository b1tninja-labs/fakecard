# fakecard

A fake PIV smart card for testing PC/SC clients. It serves [`piv-applet`](../cardkit/crates/piv-applet) over the
TCP protocol of the vsmartcard `vpcd` reader, with software keys and an in-memory object store.

**It protects nothing.** The PIN, PUK and management key are public, keys sit unprotected in an ordinary process,
nothing is persisted, and the log shows every command, the PIN included. Never put a real credential on it.

| | value |
|---|---|
| PIN | `123456` |
| PUK | `12345678` |
| Management key `9B` (3-key Triple DES) | `010203040506070801020304050607080102030405060708` |

## Run the client battery

Needs Docker and a `cardkit` checkout beside this one, at `0a79e07` or later.

```powershell
docker build -f docker/Dockerfile --build-context cardkit=../cardkit -t fakecard .
```

```powershell
docker run --rm --network none fakecard
```

The container holds `pcscd` (started with `--disable-polkit`), `vsmartcard-vpcd`, OpenSC, `yubico-piv-tool`,
`ykcs11`, yubikey-manager 5.7.1 and piv-go v2.7.0, and needs no network to run. Each client gets a new card.

**Yubico's clients need more.** Without `piv-applet`'s Yubico setting, `yubico-piv-tool`, `ykcs11`, yubikey-manager
and piv-go cannot select the card. The setting is in [cardkit pull request 17](https://github.com/b1tninja-labs/cardkit/pull/17),
not yet merged. With a checkout that has it, add `--build-arg FEATURES=yubico` to the build. Without it, those
four suites fail and the battery exits 1.

Name suites (`opensc yubico ykcs11 ykman pivgo`) after the image to run only those; `-e ATR=pivkey` picks another
Answer-to-Reset; `-e OUT=/out -v <dir>:/out` keeps the card and `pcscd` logs. What each client did is in
[`ROADMAP.md`](ROADMAP.md).

## Run the card alone

```powershell
cargo run --release
```

It connects to a `vpcd` on `127.0.0.1:35963` (waiting up to 10 s) and is the card until the link closes. It
connects only to loopback. `--vpcd <address:port>` and `--atr <name or hex>` change the defaults. The card has been
run this way only inside the container, on Linux.

| `--atr` | Answer-to-Reset | Seen |
|---|---|---|
| `fake` (default) | historical bytes `fakecard` | the best results |
| `usb` | `T0` high nibble `F` | yubikey-manager looks for Yubico's OTP application and fails every check |
| `pivkey` | `3B 80 80 01 01` | OpenSC takes it for a PivKey card and offers no elliptic curve |

## Develop

    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    cargo test
    cargo doc --no-deps

Minimum supported Rust version: 1.85 (see `docs/msrv.md`). Contributing: `CONTRIBUTING.md`.
