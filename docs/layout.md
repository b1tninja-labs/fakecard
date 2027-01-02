# Crate layout

A single crate.

| Path | Holds |
|---|---|
| `src/backend.rs` | software keys behind `piv_applet::KeyBackend` |
| `src/store.rs` | the in-memory `ObjectStore` |
| `src/card.rs` | one card: applet setup (default and standard), public defaults, ATRs |
| `src/profile.rs` | the named profiles and their public test keys |
| `src/certs/` | the certificates of those keys (DER) |
| `src/vpcd.rs` | the `vpcd` framing and serve loop |
| `src/fault.rs` | fault injection rules: the file format and which rule applies |
| `src/main.rs` | arguments and the TCP connection |
| `docker/` | the image, `battery.sh` and the piv-go checks |

- Integration tests live in `tests/` and use only the public API. Unit tests sit beside the code in
  `#[cfg(test)]` modules.
- Lints are configured in the manifest (`[lints]`), not with `#![...]` attributes scattered in files.
