//! stub
use crate::common::Common;
use dukui::prelude::*;
use file_kit::list::Item;
use std::sync::Arc;
#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    Drive(String),
    Items { folder: String, items: Vec<Arc<Item>> },
    Folder(String),
}
pub struct Properties {
    common: Shared<Common>,
    of: Of,
    now: DateTime,
}
#[derive(Commands)]
#[commands(prefix = "atlas-properties")]
pub enum PropertiesCommand {
    /// Closes.
    #[command(internal)]
    Close,
}
impl Properties {
    pub fn window(common: Shared<Common>, of: Of, now: DateTime) -> Window<Properties> {
        Window::new(Properties { common, of, now })
    }
}
impl Component for Properties {
    type Command = PropertiesCommand;
    fn view(&self) -> Element<PropertiesCommand> {
        Element::empty()
    }
    fn run(&mut self, _c: PropertiesCommand, _cx: &mut Cx<Properties>) {}
}
