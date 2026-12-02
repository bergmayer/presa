//! Handler modules for the event loop.
//!
//! Dispatch functions receive state and the resources needed for their actions.
//!
//! The terminal-ui feature enables keyboard and pointer adapters for the
//! standalone and embedded terminals. Shared navigation operations live in
//! browse_drill and view_options.

pub mod events;
mod events_playlist;
mod events_radio;
pub mod helpers;
#[cfg(feature = "terminal-ui")]
pub mod key_input;
pub mod lazy_art;
#[cfg(feature = "terminal-ui")]
pub mod mouse_input;

pub mod dispatch_browse;
pub mod dispatch_data;
pub mod dispatch_miller;
pub mod dispatch_navigation;
pub mod dispatch_playback;
pub mod dispatch_queue;
pub mod dispatch_radio;
pub mod dispatch_search;
pub mod dispatch_settings;
pub mod dispatch_system;
