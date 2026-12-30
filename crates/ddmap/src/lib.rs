//! Reading and writing of Teeworlds 0.6 / DDNet `.map` files.
//!
//! [`datafile`] is the generic container, [`Map`] the typed model the editor works on.

pub mod datafile;
mod load;
mod model;
pub mod runs;
mod save;
mod sizes;
mod tiles;

pub use model::*;
pub use sizes::{FileSizes, KnownSizes};
pub use tiles::{BLOCK, Tiles};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}

pub(crate) fn err<T>(message: impl Into<String>) -> Result<T, Error> {
    Err(Error(message.into()))
}
