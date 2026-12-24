//! stub
use dukui::prelude::*;
pub struct EveryKey;
#[derive(Commands)]
#[commands(prefix = "atlas-keys")]
pub enum KeysCommand {
    /// Closes.
    #[command(internal)]
    Close,
}
impl EveryKey {
    pub fn window() -> Window<EveryKey> {
        Window::new(EveryKey)
    }
}
impl Component for EveryKey {
    type Command = KeysCommand;
    fn view(&self) -> Element<KeysCommand> {
        Element::empty()
    }
    fn run(&mut self, _c: KeysCommand, _cx: &mut Cx<EveryKey>) {}
}
