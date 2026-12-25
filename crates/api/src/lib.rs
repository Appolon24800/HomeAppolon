//! Typed requests and answers of Radarr, Sonarr, Lidarr, Prowlarr and Bazarr.
//!
//! [`Arr`] names a server. What the four Servarr applications share are methods on it, and what
//! belongs to one application is a function in its module:
//!
//! ```
//! # let id = model::ServerId("a".into());
//! let arr = api::Arr::new(&id, model::AppType::Radarr);
//! let queue = arr.queue(&api::Paging::first(50));
//! let movies = api::radarr::movies(&arr);
//! let indexers = arr.list::<api::Indexer>();
//! ```
//!
//! A [`List`] and a [`Page`] skip records they cannot read. A record written back in an edit
//! returns every field the server sent, known here or not.

mod activity;
pub mod bazarr;
mod config;
pub mod lidarr;
mod media;
mod profiles;
mod providers;
pub mod prowlarr;
pub mod radarr;
mod request;
pub mod sonarr;
mod system;
mod wire;

pub use activity::*;
pub use config::*;
pub use lidarr::types::*;
pub use media::*;
pub use profiles::*;
pub use providers::*;
pub use prowlarr::types::*;
pub use radarr::types::*;
pub use request::*;
pub use sonarr::types::*;
pub use system::*;
pub use wire::{
    Field, Found, List, Page, Rest, When, civil_from_days, days_from_civil, iso, parse_time,
};

mod prelude {
    pub(crate) use std::collections::BTreeMap;

    pub(crate) use model::{Get, Write};
    pub(crate) use serde_json::{Value, json};

    pub(crate) use crate::wire::{names, record, wire_name};
    pub(crate) use crate::*;
}

#[cfg(test)]
mod tests;
