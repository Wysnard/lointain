//! Lointain's browser model: spaces, tabs, the command bar's ranking, theme and config.
//! Nothing here draws or talks to Chromium, so all of it is tested on its own.

pub mod cli;
pub mod commands;
pub mod config;
pub mod config_edit;
pub mod import;
pub mod keys;
pub mod model;
pub mod scope;
pub mod session;
pub mod settings;
pub mod suggest;
pub mod theme;
pub mod toast;
pub mod url;
pub mod window;

pub use model::{Axis, Browser, Refused, Side, Space, SpaceColor, SpaceId, Split, Tab, TabId};
