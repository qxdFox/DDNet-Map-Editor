//! Everything between the map file and the user interface.
//!
//! Every edit is an [`Op`]. Applying one yields its inverse, which gives undo, and sending it to
//! others gives coop editing. [`Session`] ties both together.

pub mod append;
mod arena;
pub mod automap;
pub mod brush;
pub mod check;
pub mod diff;
pub mod game_tiles;
pub mod history;
pub mod layers;
pub mod net;
pub mod numbers;
mod op;
pub mod relay;
pub mod relay_host;
mod secure;
mod session;
pub mod settings;
pub mod shapes;
pub mod tiles;
pub mod typing;
mod udp;

pub use op::Op;
pub use session::{Change, Session};
