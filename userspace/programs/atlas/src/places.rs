//! stub
use crate::commands::AtlasCommand;
use crate::pane::Pane;
use crate::window::Atlas;
use dukui::prelude::*;
pub fn computer(_atlas: &Atlas, _pane: &Pane) -> Element<AtlasCommand> {
    Element::empty()
}
