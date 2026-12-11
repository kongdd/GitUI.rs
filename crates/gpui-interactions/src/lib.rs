//! Shared caret navigation, range selection, and compact menu items for GPUI.

mod menu;
mod navigation;
mod readonly_text;
mod selectable_line;
mod selection;

pub use menu::compact_menu_item;
pub use navigation::{TextMotion, TextNavigation};
pub use readonly_text::copy_selection;
pub use selectable_line::{CARET_COLOR, SelectableLine};
pub use selection::{RangeSelection, SelectionChange};
