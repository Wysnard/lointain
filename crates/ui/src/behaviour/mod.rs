//! What a component does, apart from how it looks: nothing here knows a colour, a font or a size.
//!
//! A component is made of three layers. A behaviour, made here on Rune's own (`rune-headless`), says
//! what a key or a press means. The component's file in this crate gives it its look, as parts that
//! read one state. The screen puts the parts together and says what they do to its own state.

mod list_keys;
mod popup;
pub mod wizard;

pub use list_keys::{Hit, Item, List, ListKeys, is_chord};
pub use popup::{MENUS, Popup};
