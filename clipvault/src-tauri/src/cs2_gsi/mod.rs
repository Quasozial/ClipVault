//! Counter-Strike 2 Game State Integration: CS2 POSTs its game state to a
//! localhost HTTP endpoint listed in a cfg file in its `cfg` folder.
//! `state` turns those posts into kill / round events.

pub mod install;
pub mod server;
pub mod state;
