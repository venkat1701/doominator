//! The rules of doominator's shared state, with no disk, network or clock.
//!
//! Everything here is a pure function of its inputs, so any failure found by
//! the simulator can be replayed exactly.

pub mod area;
pub mod claim;
pub mod event;
pub mod log;
pub mod state;
pub mod talk;
