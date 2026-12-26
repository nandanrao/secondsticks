//! Recognising proxies, linking each to its original (plan §5.4), and using a proxy when the original is
//! not known (§6.4).
//!
//! `rules` decides; `io` reads what it needs and saves the links. `scan` links proxies as it finds them.
//! A link is a `proxy_of` annotation on the proxy.

pub mod io;
pub mod rules;
