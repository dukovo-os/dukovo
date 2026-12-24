//! stub
use crate::common::Common;
use dukui::prelude::*;
pub struct WorkWindow {
    common: Shared<Common>,
}
#[derive(Commands)]
#[commands(prefix = "atlas-work")]
pub enum WorkCommand {
    /// Closes.
    #[command(internal)]
    Close,
}
impl WorkWindow {
    pub fn window(common: Shared<Common>) -> Window<WorkWindow> {
        Window::new(WorkWindow { common })
    }
}
impl Component for WorkWindow {
    type Command = WorkCommand;
    fn view(&self) -> Element<WorkCommand> {
        Element::empty()
    }
    fn run(&mut self, _c: WorkCommand, _cx: &mut Cx<WorkWindow>) {}
}
