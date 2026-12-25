//! Pictures: one picture the person chose, or opened with the app, which the
//! window shows at the size they zoom it to.

#![forbid(unsafe_code)]

#[cfg(test)]
mod previews;
#[cfg(test)]
mod tests;

use dukui::image::Image;
use dukui::prelude::*;

/// The steps of the zoom, in percent of the picture's own size.
const ZOOMS: [u16; 8] = [25, 50, 75, 100, 150, 200, 300, 400];

/// The most bytes read of a picture's file: more than a camera writes.
const MOST_BYTES: u64 = 64 << 20;

/// The most pixels of a side kept: a larger picture is decoded smaller, so
/// that it takes 64 MiB at most.
const MOST_SIDE: u16 = 4096;

/// What a person can do in the window.
#[derive(Commands)]
#[commands(prefix = "pictures")]
enum PicturesCommand {
    /// Chooses a picture to show.
    #[command(standard = Open)]
    Open,
    /// Shows the picture larger.
    #[command(standard = ZoomIn)]
    ZoomIn,
    /// Shows the picture smaller.
    #[command(standard = ZoomOut)]
    ZoomOut,
    /// Shows the picture at its own size.
    #[command(standard = ZoomReset)]
    ZoomReset,
    /// The person chose a file, or closed the chooser.
    #[command(internal)]
    Chosen(Option<FileRef>),
    /// The chosen file was read, its name and the picture in it, or could
    /// not be.
    #[command(internal)]
    Loaded(Carried<Result<(String, Image), Text>>),
}

/// The picture on screen.
struct Shown {
    name: String,
    image: Image,
}

struct Pictures {
    /// The file to show once the window is made.
    first: Option<FileRef>,
    shown: Option<Shown>,
    /// Where in `ZOOMS` the zoom is.
    zoom: usize,
    /// Why the last file could not be shown.
    error: Option<Text>,
}

/// The step of the picture's own size.
const OWN_SIZE: usize = 3;

impl Pictures {
    fn new(first: Option<FileRef>) -> Pictures {
        Pictures {
            first,
            shown: None,
            zoom: OWN_SIZE,
            error: None,
        }
    }

    /// Reads and decodes `file` off the window's thread. A later choice
    /// replaces one still being read.
    fn load(file: FileRef, cx: &mut Cx<Pictures>) {
        cx.spawn_blocking(move || Carried::new(read(&file)), PicturesCommand::Loaded)
            .replacing("picture");
    }

    fn picture(&self) -> Element<PicturesCommand> {
        let Some(shown) = &self.shown else {
            return text(t!("pictures-none")).caption().center();
        };
        let percent = f64::from(ZOOMS[self.zoom]) / 100.0;
        let picture = image(shown.image.clone(), Text::data(&shown.name))
            .fit(Fit::Fill)
            .into_element()
            .width(Length::Fixed(f64::from(shown.image.width()) * percent))
            .height(Length::Fixed(f64::from(shown.image.height()) * percent));
        scroll(picture).height(Length::Fill).into_element()
    }
}

/// The name of `file` and the picture in it, or why there is none, in words
/// for the person.
fn read(file: &FileRef) -> Result<(String, Image), Text> {
    let info = file.metadata_blocking().map_err(|error| error.reason())?;
    if info.size() > MOST_BYTES {
        return Err(t!("pictures-too-large"));
    }
    let bytes = file.read_blocking().map_err(|error| error.reason())?;
    let image =
        Image::decode_within(&bytes, MOST_SIDE, MOST_SIDE).map_err(|error| error.reason())?;
    Ok((file.name(), image))
}

impl Component for Pictures {
    type Command = PicturesCommand;

    fn view(&self) -> Element<PicturesCommand> {
        col![
            wrap![
                button(PicturesCommand::Open),
                button(PicturesCommand::ZoomOut),
                text(t!("pictures-zoom", percent = ZOOMS[self.zoom])),
                button(PicturesCommand::ZoomIn),
                button(PicturesCommand::ZoomReset),
            ],
            self.error
                .clone()
                .map(|reason| info_bar(InfoKind::Error, reason)),
            self.picture(),
        ]
        .padding(Space::Margin)
        .window_title(self.shown.as_ref().map(|shown| Text::data(&shown.name)))
    }

    fn run(&mut self, command: PicturesCommand, cx: &mut Cx<Pictures>) {
        match command {
            PicturesCommand::Open => cx.choose_file(
                FileRequest::open().kinds([FileKind::Image]),
                PicturesCommand::Chosen,
            ),
            PicturesCommand::ZoomIn => self.zoom = (self.zoom + 1).min(ZOOMS.len() - 1),
            PicturesCommand::ZoomOut => self.zoom = self.zoom.saturating_sub(1),
            PicturesCommand::ZoomReset => self.zoom = OWN_SIZE,
            PicturesCommand::Chosen(Some(file)) => Self::load(file, cx),
            PicturesCommand::Chosen(None) => {}
            PicturesCommand::Loaded(read) => match read.into_inner() {
                Ok((name, image)) => {
                    self.shown = Some(Shown { name, image });
                    self.zoom = OWN_SIZE;
                    self.error = None;
                }
                Err(reason) => self.error = Some(reason),
            },
        }
    }

    fn command_state(&self, command: &PicturesCommand) -> CommandState {
        let no_picture = self.shown.is_none();
        match command {
            PicturesCommand::ZoomIn | PicturesCommand::ZoomOut | PicturesCommand::ZoomReset
                if no_picture =>
            {
                CommandState::unavailable(t!("pictures-none"))
            }
            PicturesCommand::ZoomIn if self.zoom == ZOOMS.len() - 1 => {
                CommandState::unavailable(t!("pictures-largest"))
            }
            PicturesCommand::ZoomOut if self.zoom == 0 => {
                CommandState::unavailable(t!("pictures-smallest"))
            }
            _ => CommandState::available(),
        }
    }

    fn start(&self, cx: &mut Cx<Pictures>) {
        if let Some(file) = &self.first {
            Self::load(file.clone(), cx);
        }
    }
}

fn pictures() -> App {
    App::new("org.example.pictures")
        .window(|| Pictures::new(None))
        .opens_files(|file| Window::new(Pictures::new(Some(file.clone()))).unique(file))
}

fn main() -> dukui::Result {
    pictures().launch()
}
