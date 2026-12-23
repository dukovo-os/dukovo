//! stub
use crate::commands::AtlasCommand;
use crate::window::Atlas;
use dukui::prelude::*;
use file_kit::list::Item;
use std::sync::Arc;
#[derive(Clone, Debug, PartialEq)]
pub struct RenameMany {
    items: Vec<Arc<Item>>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum OnNames {
    Leave,
}
impl OnNames {
    pub fn words(&self) -> Option<Text> {
        None
    }
}
impl RenameMany {
    pub fn new(items: &[Arc<Item>], _now: DateTime) -> RenameMany {
        RenameMany { items: items.to_vec() }
    }
    pub fn is_ready(&self) -> bool {
        true
    }
    pub fn dialog(&self) -> Dialog<AtlasCommand> {
        task_dialog(Text::verbatim(""))
    }
}
impl Atlas {
    pub(crate) fn in_names(&mut self, _said: OnNames, _cx: &mut Cx<Atlas>) {
        self.sheet = None;
    }
}
