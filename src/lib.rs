//! A fake PIV smart card for testing PC/SC clients: `piv-applet` with software keys, an in-memory object store
//! and the card end of the vsmartcard `vpcd` link.
//!
//! **It protects nothing.** The PIN, PUK and management key are public defaults, and keys live in the memory of
//! an ordinary process.

pub mod backend;
pub mod card;
pub mod fault;
pub mod profile;
pub mod store;
pub mod vpcd;
