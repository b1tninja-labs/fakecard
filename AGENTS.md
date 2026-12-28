# Instructions for coding agents

`fakecard` is a Rust crate (edition 2024, MSRV 1.85): a fake PIV card for testing PC/SC clients. See `README.md`.
It sits in a workspace of sibling repositories, so read the workspace root `AGENTS.md` too. Read `docs/layout.md`
before adding modules.

## Commands

Run these from this directory; all four must pass before a change is done.

    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    cargo test
    cargo doc --no-deps

A change to the card or the battery also needs a battery run (`README.md`), and `ROADMAP.md` updated to what it showed.

## Scope

- The PIV card is `../cardkit/crates/piv-applet`, a path dependency, **read-only** from here. Card behaviour belongs
  there; report a defect to that project. This crate holds what `cardkit` will not: cryptography, the `vpcd` link,
  the container and the client battery.
- It is not `vsckit`, the TPM-backed virtual PIV card. Do not copy it or change it from here.

## Invariants

- Public test PINs and keys only. No option takes a secret. Connect to loopback only.
- A `[ok]` row needs a test or battery check that ran and passed; claim nothing about a client that was not run.
- `unsafe` is forbidden by the lint table in `Cargo.toml`; do not relax it to make something compile.
- Never run `cargo fmt` or `cargo clippy --fix` outside this directory.
- Do not raise `rust-version` without updating `clippy.toml`, `docs/msrv.md` and CI together.
- Do not add a dependency without saying why in the commit message.
- Write scratch output outside the repository; `git add -A` will commit it.
- A test that cannot fail is not a test: break the code once, watch it fail, revert.
- Commit messages carry no AI attribution trailer.
