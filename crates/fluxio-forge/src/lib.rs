//! The services that host repositories, each behind the `Forge` of `fluxio-core`.
//!
//! Nothing here runs, and nothing is asked, until the user signs in to a service.

mod http;

pub use http::{Http, Login, MAX_ANSWER};
