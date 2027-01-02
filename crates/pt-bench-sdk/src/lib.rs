//! The contract of pt-bench: the types of its results, the trait of its API, and a client of the REST API of its gear.
//!
//! Inside of a server the gear puts a `dyn PtBenchClient` into the `ClientHub`. Another program uses `RestClient` of the
//! feature `rest-client`, which talks to `/pt-bench/v1` of a server.
mod api;
mod error;
pub mod models;
pub mod paths;
#[cfg(feature = "rest-client")]
mod rest;

pub use api::PtBenchClient;
pub use error::PtBenchError;
pub use models::*;
#[cfg(feature = "rest-client")]
pub use rest::RestClient;
