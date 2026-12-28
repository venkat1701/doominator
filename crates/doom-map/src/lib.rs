//! What a change means: which named pieces of code it adds, removes or
//! reshapes, and how that affects somebody else's change to the same code.
//!
//! Pure functions of their inputs. No disk, no network and no AI.

mod clash;
mod language;
mod symbols;

pub use clash::{Change, Clash, Effect, Kind, Level, changes, clashes};
