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

Needs Docker and a `cardkit` checkout beside this one, at `c184288` or later.

```powershell
docker build -f docker/Dockerfile --build-context cardkit=../cardkit -t fakecard .
```

```powershell
docker run --rm --network none fakecard
```

The container holds `pcscd` (started with `--disable-polkit`), `vsmartcard-vpcd`, OpenSC, `yubico-piv-tool`,
`ykcs11`, yubikey-manager 5.7.1 and piv-go v2.7.0, and needs no network to run. Each client gets a new card.

The card has `piv-applet`'s Discovery Object and its setting for Yubico's clients. `-e CARD=standard` runs it
without them; `yubico-piv-tool`, `ykcs11`, yubikey-manager and piv-go then cannot select it, those four suites
fail and the battery exits 1.

Name suites (`opensc yubico ykcs11 ykman pivgo`) after the image to run only those; `-e ATR=pivkey` picks another
Answer-to-Reset; `-e OUT=/out -v <dir>:/out` keeps the card and `pcscd` logs. What each client did is in
[`ROADMAP.md`](ROADMAP.md).

## Run the card alone

```powershell
cargo run --release
```

It connects to a `vpcd` on `127.0.0.1:35963` (waiting up to 10 s) and is the card until the link closes. It
connects only to loopback. `--vpcd <address:port>` and `--atr <name or hex>` change the defaults, `--standard` leaves out the Discovery
Object and what Yubico's clients need, `--profile <name>` picks a [ready-made card](#profiles), and `--faults <path>`
is described below. The card has been
run this way only inside the container, on Linux.

| `--atr` | Answer-to-Reset | Seen |
|---|---|---|
| `fake` (default) | historical bytes `fakecard` | the best results |
| `usb` | `T0` high nibble `F` | yubikey-manager looks for Yubico's OTP application and fails every check |
| `pivkey` | `3B 80 80 01 01` | OpenSC takes it for a PivKey card and offers no elliptic curve |

## Profiles

`--profile <name>` picks a ready-made card. Every profile has the CHUID and the public PIN, PUK and management key,
and answers with the `fake` ATR.

| `--profile` | keys and certificates | PIN / PUK retries left | Yubico's clients |
|---|---|---|---|
| `default` (without the flag) | none | 3 / 3 | yes |
| `provisioned` | P-256 in `9A`, `9C`, `9D`, `9E` | 3 / 3 | yes |
| `standard` | as `provisioned` | 3 / 3 | no |
| `pin-last-try` | as `provisioned` | 1 / 3 | yes |
| `pin-blocked` | as `provisioned` | 0 / 3; the PUK unblocks | yes |
| `locked` | as `provisioned` | 0 / 0 | yes |

The other flags apply on top of the profile, in any order: `--atr` replaces its ATR, and `--standard` takes the
Discovery Object and the Yubico setting from any profile. Nothing puts them back on `standard`. With `--atr pivkey`,
OpenSC offers no elliptic curve, which is all the preloaded keys are.

**The preloaded keys are public.** The private scalar of each is its key reference 32 times over (`9A9A..9A`), and
the certificate in `src/certs/` is self-signed, with the subject `CN=fakecard PUBLIC TEST KEY <slot>`, valid 2020 to
2049.

The battery does not take a profile.

## Fault injection

`--faults <path>` loads rules that make the card misbehave, to test how a client handles errors. There are none
without it, and nothing is random. One rule per line; `#` starts a comment:

```text
<cla> <ins> <p1> <p2> <action> [skip=<n>] [times=<n>]
```

```text
00 20 00 80 sw 6983 skip=1     # from the second VERIFY of the PIN on, answer "blocked"
00 87 *  *  delay 5000         # every GENERAL AUTHENTICATE answers 5 s late
00 CB *  *  truncate 1 times=1 # the first GET DATA gets one byte back
00 47 *  *  drop               # the link closes at GENERATE
00 DB *  *  remove 2000        # PUT DATA pulls the card for 2 s
```

The header bytes are two hexadecimal digits, or `*` for any value. A message shorter than four bytes matches
nothing.

| action | what the host gets | does the card get the command? |
|---|---|---|
| `sw <xxxx>` | the status word and no data | **no**: PIN counters, keys and objects do not change |
| `delay <ms>` | the card's reply, late | yes |
| `truncate <n>` | the first `n` bytes (at least 1) of the card's reply; a shorter reply goes whole | yes |
| `drop` | the link closes and `fakecard` exits 0 | no |
| `remove <ms>` | the link closes; after `ms` the card connects again, reset, with its keys and objects | no |

Every rule counts the commands its header matches, whether or not another rule took them. It applies from match
`skip + 1` on, `times` times (without `times`, every time). Of the rules that apply, the first in the file is used.
A malformed file is refused at start with its line number. A faulted command has a `!! faulted by line <n>` line in
the log, between the command and the reply.

Seen by hand with `pcsc-lite` 2.3.3 and vsmartcard 3.3, in the container:

- After `drop` or `remove`, the `SCardTransmit` of that command **succeeded with an empty reply**; it did not fail.
- `pcscd` only looks for the card now and then. `remove` of 200 ms or less went unnoticed: the old handle stayed
  usable, on a card that had been reset. From 300 ms the removal was seen, and the old handle got
  `SCARD_W_REMOVED_CARD`. Use 1000 or more.
- `vpcd` waits for a reply with no time limit (its source sets none), so a long `delay` holds the host's call.

## Develop

    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    cargo test
    cargo doc --no-deps

Minimum supported Rust version: 1.85 (see `docs/msrv.md`). Contributing: `CONTRIBUTING.md`.
