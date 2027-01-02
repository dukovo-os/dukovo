// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words of the cards an AI client is asked about with (ADR 1048):
//! what each says around the card's data, which buttons it has, and what
//! each button answers.
//!
//! Every text a program chose goes through [`plain`] and stands apart, as
//! a name, a path, a quote or a line of its own, so none of it reads as the
//! card's own words: a name is always a [`Words::name`], and is in no label
//! under Details. A text too long for its place is cut there, and whole
//! under Details. An address is never cut, and neither is a command that
//! would reach an app's data: a yes is for the whole of it.

use consent::{
    App, Asks, Card, Change, Client, DESKTOP, Data, Item, Line, Marked, Note, Offer, Over, Piece,
    Reach, Read, Rule, Wants, plain, plain_address,
};
use display::screen_link::ago;
use window_frame::consent::Icon;
use window_protocols::consent::Answer;

use crate::cards::{Button, Choice, Part, Sheet, Words};

mod acts;
#[cfg(test)]
mod of_acts;
#[cfg(test)]
mod tests;

pub use acts::Said;

/// How many letters of a program's text show in its place at the most.
const SHOWN_MOST: usize = 160;

/// What the strip of the cards says.
const ABOUT: &str = "AI client";

const STOP_ASKING: &str = "Don't allow, and stop asking";

/// The box of a card whose lasting yes ends with the client's connection.
const BRIEFLY: &str = "Don't ask again, for this conversation only";

/// A card in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worded {
    /// What it says.
    pub sheet: Sheet,
    /// What each of its buttons answers.
    pub means: Vec<Answer>,
}

/// The card `card` in words, where `said` is what its acts are for. If it
/// `follows` one the person said yes to, it says that the request changed.
pub fn worded(card: &Card, said: &[Said], follows: bool) -> Worded {
    let mut writes = Writes::default();
    let mut says = says(&mut writes, &card.client, &card.asks, said);
    if follows {
        let words = "What was asked for changed since your answer. This is what it is now.";
        says.parts.insert(0, warns(Words::new().say(words)));
    }
    let details: Vec<_> = details(&card.client).into_iter().chain(writes.whole).collect();
    if !details.is_empty() {
        says.parts.push(Part::Details(details));
    }
    let Says { about, icon, locked, parts, buttons } = says;
    let default = buttons.iter().position(|(_, _, default)| *default).unwrap_or(0);
    let sheet = Sheet {
        about,
        locked,
        icon,
        parts,
        buttons: buttons.iter().map(|(button, _, _)| *button).collect(),
        default,
        takes_key: false,
    };
    let means = buttons.iter().map(|(_, answer, _)| *answer).collect();
    Worded { sheet, means }
}

/// A button, what it answers, and whether it is the default.
type Means = (Button, Answer, bool);

/// What a card says, before its details.
struct Says {
    about: &'static str,
    icon: Icon<'static>,
    locked: bool,
    parts: Vec<Part>,
    buttons: Vec<Means>,
}

impl Says {
    fn new(icon: Icon<'static>, parts: Vec<Part>, buttons: Vec<Means>) -> Says {
        Says { about: ABOUT, icon, locked: false, parts, buttons }
    }
}

/// A yes, a no and a lasting no.
fn allows() -> Vec<Means> {
    let mut buttons = once("Allow");
    buttons.push((Button::no(STOP_ASKING), Answer::Never, false));
    buttons
}

/// The yes `yes`, and the no that every card for a client has: one word for
/// one answer.
fn once(yes: &'static str) -> Vec<Means> {
    let no = Button::no("Don't allow");
    vec![(Button::yes(yes), Answer::Allowed, false), (no, Answer::Refused, true)]
}

/// The one button of a card that offers no yes.
fn close() -> Means {
    (Button::no("Close"), Answer::Closed, true)
}

fn warns(words: Words) -> Part {
    Part::Flag { warns: true, words }
}

fn text(words: &str) -> Part {
    Part::Text(Words::new().say(words))
}

/// The line over a quote of the app `app`: that it `does` what follows.
fn whose(app: &str, does: &str) -> Words {
    Words::new().name(app).say(format!(" {does}:"))
}

/// `text` as a card shows it: [`plain`], and never nothing, which would
/// have the words around it say something else.
pub fn shown(text: &str) -> String {
    let text = plain(text);
    if text.trim().is_empty() { "(no name)".to_owned() } else { text }
}

/// What `client` is called in a sentence, which `begins` with it or has it
/// further on.
fn called(client: &Client, begins: bool) -> Words {
    let words = Words::new();
    match client {
        Client::App { app } => words.name(short(&app.name)),
        Client::Typed { terminal, window } => {
            let words = words.say(if begins { "What you type in " } else { "what you type in " });
            words.name(short(&terminal.name)).say(format!(" window {window}"))
        }
        Client::Program { owner, .. } => words.name(short(&owner.name)).say("'s client"),
        Client::Plugin { app, name } => words.name(short(name)).say(" in ").name(short(&app.name)),
        Client::Page { .. } => words.say(if begins { "The page" } else { "the page" }),
        Client::Boxed { program, name, .. } => {
            words.name(short(program)).say(" in the box ").name(short(name))
        }
        Client::Remote { .. } => words.say(if begins { "The client" } else { "the client" }),
    }
}

/// `text` cut to [`SHOWN_MOST`] letters, if it has more.
fn cut(text: &str) -> Option<String> {
    let (at, _) = text.char_indices().nth(SHOWN_MOST)?;
    Some(format!("{}…", &text[..at]))
}

/// What the card's details say of `client`: the program it is, and the
/// command line it says it was started with, whose words are its own to
/// choose.
fn details(client: &Client) -> Vec<(String, String)> {
    if let Client::Boxed { path, .. } = client {
        return vec![("Program".to_owned(), shown(path))];
    }
    let (Client::Program { path, command, .. } | Client::Remote { path, command, .. }) = client
    else {
        return Vec::new();
    };
    let mut details = vec![("Program".to_owned(), shown(path))];
    if !command.is_empty() {
        details.push(("Command line, as the program says".to_owned(), shown(command)));
    }
    details
}

/// `text` for its place on a card, where its whole is of no use or shows
/// elsewhere.
pub(super) fn short(text: &str) -> String {
    let text = shown(text);
    cut(&text).unwrap_or(text)
}

/// `app`'s name inside a sentence. The desktop's is words of ours and no name
/// of its own, so a capital there would read as one. An app that calls itself
/// so keeps the name it chose.
fn inside(app: &App) -> String {
    if app.id == DESKTOP { "the desktop".to_owned() } else { short(&app.name) }
}

/// The line that says who `client` is, from what the system knows of it.
/// An app that is the client itself, and the person, are named in the
/// sentence.
fn who(client: &Client) -> Option<Part> {
    let words = Words::new();
    let (icon, words, tag) = match client {
        Client::App { .. } | Client::Typed { .. } => return None,
        Client::Program { owner, terminal, path, .. } => {
            let says = if *terminal { "A program you ran in " } else { "A program of " };
            let words = words.say(says).name(short(&owner.name)).say(": ");
            (Icon::Client, words.code(short(path)), None)
        }
        Client::Plugin { app, name } => {
            let words = words.name(short(name)).say(", a plug-in of ").name(short(&app.name));
            (Icon::Client, words, None)
        }
        Client::Page { app, site } => {
            let words = words.say("A page in ").name(short(&app.name));
            // The secure way is the usual one, and any other has to show.
            let site = site.strip_prefix("https://").unwrap_or(site);
            let words = if site.is_empty() { words } else { words.say(": ").code(short(site)) };
            (Icon::Client, words, None)
        }
        Client::Boxed { name, path, .. } => {
            let words = words.say("A program in your box ").name(short(name)).say(": ");
            (Icon::Client, words.code(short(path)), None)
        }
        Client::Remote { user, over, from, path, .. } => {
            let (began, then) = match over {
                Over::Ssh => ("Someone signed in as ", ", over SSH: "),
                Over::Web => ("Someone signed in as ", ", in the web console: "),
                Over::Console => ("Someone signed in as ", ", at a text console: "),
                Over::Job => ("A job the timer service started for ", ": "),
                Over::Other => ("A program of another session of ", ": "),
            };
            let words = words.say(began).name(short(user));
            let words = if from.is_empty() { words } else { words.say(" from ").code(short(from)) };
            (Icon::Person, words.say(then).code(short(path)), Some("Remote"))
        }
    };
    Some(Part::Who { icon, words, tag })
}

/// What a card's words leave for its details: each text that was cut.
#[derive(Default)]
struct Writes {
    whole: Vec<(String, String)>,
}

impl Writes {
    /// `text` for its place on the card. If it is cut there, it is whole
    /// under Details, as `label`.
    fn short(&mut self, label: &str, text: &str) -> String {
        let text = shown(text);
        match cut(&text) {
            Some(short) => {
                self.whole.push((label.to_owned(), text));
                short
            }
            None => text,
        }
    }

    /// An app's sentence, with each name in it apart. If a piece is cut,
    /// the sentence is whole under Details.
    fn sentence(&mut self, pieces: &[Piece]) -> Words {
        let mut long = false;
        let mut short = |text: &str| {
            let text = plain(text);
            let cut = cut(&text);
            long |= cut.is_some();
            cut.unwrap_or(text)
        };
        let words = pieces.iter().fold(Words::new(), |words, piece| match piece {
            Piece::Words(text) => words.say(short(text)),
            Piece::Name(text) => words.name(short(text)),
        });
        if long {
            let whole = pieces.iter().map(|piece| match piece {
                Piece::Words(text) | Piece::Name(text) => plain(text),
            });
            self.whole.push(("In full".to_owned(), whole.collect()));
        }
        words
    }

    /// The arguments the sentence did not place, and what the person
    /// should know of them.
    fn below(&mut self, parts: &mut Vec<Part>, asker: &Words, lines: &[Line], notes: &[Note]) {
        for Line { label, value } in lines {
            let label = short(label);
            // An argument may be empty, and the card says that it is.
            let value =
                if value.is_empty() { "(empty)".to_owned() } else { self.short(&label, value) };
            parts.push(Part::Line { label, value });
        }
        parts.extend(notes.iter().map(|note| self.note(asker, note)));
    }

    fn note(&mut self, asker: &Words, note: &Note) -> Part {
        let words = Words::new();
        warns(match note {
            Note::ReadFrom { app, ago: seconds } => {
                let words = words.and_all(asker.clone()).say(" read from ").name(short(app));
                words.say(format!(" {}; this may come from there.", ago(*seconds)))
            }
            Note::Changed { client, item, ago: seconds } => {
                let words = words.name(short(client)).say(" changed ");
                words.name(self.short("Name", item)).say(format!(" {}.", ago(*seconds)))
            }
            Note::Renamed { client, item, was, ago: seconds } => {
                let words = words.name(self.short("Name", item)).say(" was renamed by ");
                let words = words.name(short(client)).say(format!(" {}; was: ", ago(*seconds)));
                words.name(self.short("Name before", was))
            }
            Note::Offers { app, added } => {
                return self.offers("the app", &short(app), added);
            }
            Note::Often { changes } => {
                let words = words.and_all(asker.clone());
                let made = " changes in the last minute that you were not asked about.";
                words
                    .say(format!(" made {changes}{made} Allow this one if you mean them to go on."))
            }
        })
    }

    /// That `app`, or `which` under Details, offers the actions `added`
    /// since an update.
    fn offers(&mut self, which: &str, app: &str, added: &[String]) -> Part {
        let titles: Vec<String> = added.iter().map(|title| shown(title)).collect();
        let titles = self.short(&format!("What {which} now also offers"), &titles.join(", "));
        Part::Text(Words::new().name(app).say(" now also offers: ").name(titles))
    }
}

/// What the card says that asks `asks` for `client`.
fn says(writes: &mut Writes, client: &Client, asks: &Asks, said: &[Said]) -> Says {
    // On its first card and where an app's own data is asked for, a client
    // is told of before anything it chose. On the others its short name
    // does, but for one the person may not know of and for a page, whose
    // site is what matters.
    let first = matches!(asks, Asks::Use { .. } | Asks::Data(_) | Asks::Remotes);
    let who = who(client)
        .filter(|_| first || matches!(client, Client::Remote { .. } | Client::Page { .. }));
    let (asker, wants) = match (&who, client) {
        (Some(_), Client::Remote { over: Over::Ssh | Over::Web | Over::Console, .. }) if first => {
            (Words::new().say("They"), " want to ")
        }
        (Some(_), _) if first => (Words::new().say("It"), " wants to "),
        _ => (called(client, true), " wants to "),
    };
    let mut says = match asks {
        Asks::Use { rule } => to_use(client, asker.say(wants), *rule),
        Asks::Grant { query, apps } => grant(writes, called(client, false), query, apps),
        Asks::NoMatch { query, kept } => no_match(writes, asker, query, kept),
        Asks::Change(asks) if !said.is_empty() => desktop(writes, &asker, asks, said),
        Asks::Change(asks) => change(writes, client, &asker, asks),
        Asks::Read(asks) => read(writes, &asker, asks),
        Asks::Link { address } => link(asker, address),
        Asks::Marked(asks) => marked(writes, asks),
        Asks::Data(asks) => data(asker.say(wants), asks),
        Asks::Remotes => {
            let asks = asker.say(wants);
            let asks = asks.say("let AI clients outside this desktop ask to use your apps.");
            let such = "Such a client runs in a sign-in over SSH, in the web console, at a text \
                        console or as a timer's job. Its cards show here, and say Remote.";
            let parts = vec![Part::Sentence(asks), text(such)];
            Says::new(Icon::Person, parts, once("Allow"))
        }
    };
    // Whose work an app's own is, its card says in its sentence.
    if !matches!(asks, Asks::Marked(_)) {
        says.parts.splice(..0, who);
    }
    says
}

/// A client's first card, which begins with `wants`.
fn to_use(client: &Client, wants: Words, rule: Rule) -> Says {
    let mut parts = vec![Part::Sentence(wants.say("use your apps with an AI client."))];
    if let Client::App { app } = client {
        let words = " declared itself an actions client when it was installed.";
        parts.push(Part::Quiet(Words::new().name(short(&app.name)).say(words)));
    }
    match rule {
        Rule::Allowed => Says::new(Icon::Client, parts, allows()),
        Rule::Ask => {
            parts.push(text("On this account, a manager allows AI clients first."));
            let mut buttons = allows();
            buttons[0] = (Button::yes("Ask a manager"), Answer::AskManager, false);
            Says::new(Icon::Client, parts, buttons)
        }
        Rule::Never => {
            let never = "This account has a rule that never allows AI clients, so there is \
                         nothing to answer.";
            parts.push(text(never));
            Says { locked: true, ..Says::new(Icon::Lock, parts, vec![close()]) }
        }
    }
}

/// The client `asker` asked with the words `query` for an app, and `apps`
/// match.
fn grant(writes: &mut Writes, asker: Words, query: &str, apps: &[Offer]) -> Says {
    let lets = Words::new().say("Let ").and_all(asker);
    let mut parts = Vec::new();
    if let [offer] = apps {
        let app = short(&offer.app.name);
        parts.push(Part::Sentence(lets.say(" use ").name(inside(&offer.app)).say("?")));
        if !offer.says.is_empty() {
            let words = writes.short("What the app says of itself", &offer.says);
            parts.push(Part::Quote { whose: whose(&app, "says"), words });
        }
        let may = " offers and ask to make changes, which you approve one by one.";
        let can = Words::new().say("It can read what ").name(inside(&offer.app)).say(may);
        parts.push(Part::Text(can));
        parts.extend(also(writes, "the app", offer));
    } else {
        let query = writes.short("The words it asked with", query);
        let asks = lets.say(" use an app for “").name(query).say("”?");
        parts.push(Part::Sentence(asks));
        parts.push(text("Several of your apps match. Choose the one it may use."));
        let choice = |(offer, which): (&Offer, &String)| {
            let says = if offer.says.is_empty() {
                String::new()
            } else {
                writes.short(&format!("What {which} says of itself"), &offer.says)
            };
            Choice { name: short(&offer.app.name), says }
        };
        // An app's name is its own to choose, so its place says which one
        // is meant under Details.
        let which: Vec<String> =
            (1..=apps.len()).map(|at| format!("app {at} of the list")).collect();
        parts.push(Part::Pick(apps.iter().zip(&which).map(choice).collect()));
        let may = "It can read what that app offers and ask to make changes, which you approve \
                   one by one.";
        parts.push(text(may));
        for (offer, which) in apps.iter().zip(&which) {
            parts.extend(also(writes, which, offer));
        }
    }
    let leaves = "What it reads can leave this computer through the client.";
    parts.push(Part::Flag { warns: false, words: Words::new().say(leaves) });
    Says::new(Icon::Client, parts, allows())
}

/// What else a client gets with the app of `offer`, which the details call
/// `which`.
fn also(writes: &mut Writes, which: &str, offer: &Offer) -> Vec<Part> {
    let app = short(&offer.app.name);
    let mut also = Vec::new();
    if !offer.events.is_empty() {
        let told = " runs, the client is told when something happens in it.";
        also.push(Part::Text(Words::new().say("While ").name(inside(&offer.app)).say(told)));
        let words = writes.short(&format!("What {which} says it tells of"), &offer.events);
        also.push(Part::Quote { whose: whose(&app, "says it tells of"), words });
    }
    if offer.skills {
        let ships = " ships skills for AI clients: advice on how to use it.";
        also.push(Part::Text(Words::new().name(&app).say(ships)));
    }
    if !offer.added.is_empty() {
        also.push(writes.offers(which, &app, &offer.added));
    }
    also
}

/// The client `asker` asked with the words `query` for an app, and none
/// matches but `kept`, which the person chose not to be asked about.
fn no_match(writes: &mut Writes, asker: Words, query: &str, kept: &[String]) -> Says {
    let query = writes.short("The words it asked with", query);
    if kept.is_empty() {
        let asked = asker.say(" asked for an app for “").name(query);
        let parts = vec![Part::Sentence(asked.say("”; none of your apps matches."))];
        let buttons = vec![close(), (Button::no(STOP_ASKING), Answer::Never, false)];
        return Says::new(Icon::Blocked, parts, buttons);
    }
    let mut asked = asker.say(" asked again for an app for “").name(query);
    asked = asked.say("”; you chose not to be asked about ");
    for (at, name) in kept.iter().enumerate() {
        let between = match at {
            0 => "",
            _ if at + 1 == kept.len() => " or ",
            _ => ", ",
        };
        asked = asked.say(between).name(short(name));
    }
    let parts = vec![Part::Sentence(asked.say(" again."))];
    Says::new(Icon::Blocked, parts, vec![close()])
}

/// The client `asker` would have the desktop do what `said` says. The words
/// are the card's own, and nothing of what the desktop's app says shows.
fn desktop(writes: &mut Writes, asker: &Words, asks: &Change, said: &[Said]) -> Says {
    let mut parts = writes.acts(asker, said);
    writes.below(&mut parts, asker, &[], &asks.notes);
    let about = "The desktop";
    if !asks.managed.is_empty() {
        parts.push(text("Someone else set this, so there is nothing to answer."));
        let says = Says::new(Icon::Lock, parts, vec![close()]);
        return Says { about, locked: true, ..says };
    }
    if asks.relaxes {
        parts.push(Part::Tick(if asks.briefly { BRIEFLY } else { acts::tick(said) }));
    }
    let icon = if acts::ends(said) { Icon::Warning } else { Icon::Client };
    let mut buttons = allows();
    buttons[0].0 = Button::yes(acts::yes(said));
    Says { about, ..Says::new(icon, parts, buttons) }
}

/// The client `asker` would have an app do something.
fn change(writes: &mut Writes, client: &Client, asker: &Words, asks: &Change) -> Says {
    let app = short(&asks.app.name);
    let mut parts = vec![
        Part::Sentence(asker.clone().say(" wants ").name(inside(&asks.app)).say(" to:")),
        Part::Action(writes.sentence(&asks.does)),
    ];
    writes.below(&mut parts, asker, &asks.lines, &asks.notes);
    if !asks.through.is_empty() {
        let who = if matches!(client, Client::Page { .. }) { "page" } else { "client" };
        let through = Words::new().say(format!("The {who} called ")).name(short(&asks.through));
        parts.push(Part::Text(through.say(", which asks for this.")));
    }
    if !asks.question.is_empty() {
        let words = writes.short("What the app asks", &asks.question);
        parts.push(Part::Quote { whose: whose(&app, "asks"), words });
    }
    if !asks.managed.is_empty() {
        let words = writes.short("What the app says of it", &asks.managed);
        parts.push(Part::Quote { whose: whose(&app, "says"), words });
        parts.push(text("Someone else set this, so there is nothing to answer."));
        return Says { locked: true, ..Says::new(Icon::Lock, parts, vec![close()]) };
    }
    if asks.lasting {
        parts.push(text("You can't undo this."));
    }
    if asks.relaxes {
        let lasts = "Don't ask again for this action from this client";
        parts.push(Part::Tick(if asks.briefly { BRIEFLY } else { lasts }));
    }
    let icon = if asks.lasting { Icon::Warning } else { Icon::Client };
    Says::new(icon, parts, allows())
}

/// The client `asker` would read something of an app's.
fn read(writes: &mut Writes, asker: &Words, asks: &Read) -> Says {
    let from = asker.clone().say(" wants to read from ").name(inside(&asks.app));
    let mut parts = vec![Part::Sentence(from.say(":")), Part::Action(writes.sentence(&asks.reads))];
    if asks.stays {
        parts.push(text("It keeps reading this as it changes."));
    }
    writes.below(&mut parts, asker, &asks.lines, &asks.notes);
    if asks.relaxes {
        let lasts = "Don't ask again for this query from this client";
        parts.push(Part::Tick(if asks.briefly { BRIEFLY } else { lasts }));
    }
    Says::new(Icon::Client, parts, allows())
}

/// An app's own work would use what clients changed.
fn marked(writes: &mut Writes, asks: &Marked) -> Says {
    let (does, with) = match asks.wants {
        Wants::Send => ("send ", ""),
        // The address is shown apart.
        Wants::Open => ("open ", ""),
        Wants::Copy => ("copy ", ""),
        Wants::Notify => ("show ", " as a notification"),
        Wants::Share => ("give ", " to another app"),
        Wants::Print => ("print ", ""),
        Wants::Camera => ("use the camera with ", ""),
        Wants::Microphone => ("use the microphone with ", ""),
        Wants::Location => ("use this computer's location with ", ""),
        Wants::Screen => ("record the screen with ", ""),
        Wants::Elevate => ("make changes to this computer with ", ""),
    };
    let wants = Words::new().name(short(&asks.app.name)).say(" wants to ");
    let changed = |words: Words, item: &Item| {
        let words = words.name(short(&item.client)).say(" changed through ");
        words.name(short(&item.through)).say(format!(" {}.", ago(item.ago)))
    };
    let mut one = |words: Words, item: &Item| {
        changed(words.name(writes.short("Name", &item.name)).say(with).say(", which "), item)
    };
    let mut parts = Vec::new();
    // What is asked, and what may be behind it, which an address says in a
    // sentence of its own.
    let begins = match &asks.address {
        Some(address) => {
            parts.push(Part::Sentence(wants.say("open this address in the browser:")));
            parts.extend(whole_address(address));
            Words::new().say("It may lead there because of ")
        }
        None => wants.say(does),
    };
    let part = if asks.address.is_some() { Part::Text } else { Part::Sentence };
    if let [item] = &asks.items[..] {
        parts.push(part(one(begins, item)));
    } else {
        let number = asks.items.len();
        parts.push(part(begins.say(format!("{number} things{with} that AI clients changed:"))));
        parts.extend(asks.items.iter().map(|item| Part::Text(one(Words::new(), item))));
    }
    let mut buttons = allows();
    if asks.always {
        buttons.insert(1, (Button::yes("Always allow"), Answer::Always, false));
    }
    Says::new(Icon::Client, parts, buttons)
}

/// A command would reach an app's own data, for a client that `wants` it.
/// The command is framed as an address is, its program in the place of the
/// site, and it and the folder it runs in show whole.
fn data(wants: Words, asks: &Data) -> Says {
    let app = short(&asks.app.name);
    let sentence = match &asks.reach {
        Reach::Read => wants.say("read ").name(&app).say("'s data with this command:"),
        Reach::Change => wants.say("read and change ").name(&app).say("'s data with this command:"),
        Reach::Snapshot(name) => {
            let words = wants.say("read ").name(&app).say("'s data, as the snapshot ");
            words.name(shown(name)).say(" has it, with this command:")
        }
        Reach::Arguments { .. } => wants.say("run ").name(&app).say(" with these arguments:"),
    };
    let args = if asks.args.is_empty() { String::new() } else { format!(" {}", asks.args) };
    let mut parts = vec![
        Part::Sentence(sentence),
        Part::Address {
            before: String::new(),
            host: plain_address(&asks.program),
            after: plain_address(&args),
        },
        Part::Line { label: "In the folder".to_owned(), value: shown(&asks.folder) },
    ];
    let of_it = |words: &str| Part::Text(Words::new().name(&app).say(words));
    parts.push(match &asks.reach {
        Reach::Read | Reach::Snapshot(_) => {
            text("The command can read all the app keeps, and give it to other programs.")
        }
        Reach::Change => text("The command can read, change and delete all the app keeps."),
        Reach::Arguments { .. } => {
            of_it(" gives out or changes your data as its arguments say, without asking you.")
        }
    });
    let again = match asks.reach {
        Reach::Arguments { once: true } => {
            of_it(" then runs with any arguments for this program, until the program ends.")
        }
        _ => text("You are asked each time a program wants this."),
    };
    parts.push(again);
    Says { about: "App data", ..Says::new(Icon::Note, parts, once("Allow")) }
}

/// The client `asker` would open `address`, which shows whole.
fn link(asker: Words, address: &str) -> Says {
    let mut parts = vec![Part::Sentence(asker.say(" wants to open this address:"))];
    parts.extend(whole_address(address));
    Says::new(Icon::Address, parts, once("Open"))
}

/// `address`, whole, with what the person should know of its site.
fn whole_address(address: &str) -> Vec<Part> {
    // The site is found in the address itself: the escapes it is shown
    // with hold a backslash, which ends a site's name.
    let site = Site::of(address);
    let host = &address[site.start..site.end];
    let mut parts = vec![Part::Address {
        before: plain_address(&address[..site.start]),
        host: plain_address(host),
        after: plain_address(&address[site.end..]),
    }];
    if host.is_empty() {
        parts.push(text("The whole address is shown."));
    } else {
        let words = Words::new().say("The site is ").name(plain_address(host));
        parts.push(Part::Text(words.say(". The whole address is shown.")));
    }
    if site.names_someone {
        let words = "What stands before the @ is a name given to the site, and not the site.";
        parts.push(warns(Words::new().say(words)));
    }
    if looks_like_another(host) {
        let words = "The site's name is written in a way that can look like another site's.";
        parts.push(warns(Words::new().say(words)));
    }
    parts
}

/// Whether the site's name `host` can read as another's: with letters
/// beyond ASCII, which a browser may show for the `xn--` they are sent as,
/// with ones written as their numbers, or with a space or a control, some
/// of which a browser leaves out.
fn looks_like_another(host: &str) -> bool {
    let encoded =
        |part: &str| part.get(..4).is_some_and(|start| start.eq_ignore_ascii_case("xn--"));
    let odd = |letter: char| !letter.is_ascii_graphic() || letter == '%';
    host.contains(odd) || host.split('.').any(encoded)
}

/// Whether a browser leaves `letter` out of an address, wherever it stands.
fn left_out(letter: char) -> bool {
    matches!(letter, '\t' | '\n' | '\r')
}

/// What of `rest` follows the slash a browser reads it to begin with.
fn past_a_slash(rest: &str) -> Option<&str> {
    rest.trim_start_matches(left_out).strip_prefix('/')
}

/// Where in an address the name of its site stands.
#[derive(Debug, PartialEq, Eq)]
struct Site {
    start: usize,
    end: usize,
    /// Whether a user's name stands before it.
    names_someone: bool,
}

impl Site {
    /// Where the site's name stands in `address`, as a browser reads it:
    /// after the user's name, before the port, with a backslash read as a
    /// slash, any number of either before it for a web address, and line
    /// breaks and tabs left out. It is empty, at the start, for an address
    /// that names no site.
    fn of(address: &str) -> Site {
        let none = Site { start: 0, end: 0, names_someone: false };
        let slash = |letter: char| matches!(letter, '/' | '\\');
        let Some(colon) = address.find(':') else { return none };
        let scheme: String = address[..colon].chars().filter(|letter| !left_out(*letter)).collect();
        let scheme = scheme.trim_start_matches(|letter| letter <= ' ');
        let web = ["http", "https", "ws", "wss", "ftp"]
            .iter()
            .any(|name| scheme.eq_ignore_ascii_case(name));
        let rest = &address[colon + 1..];
        let after = if web {
            Some(rest.trim_start_matches(|letter| slash(letter) || left_out(letter)))
        } else {
            past_a_slash(rest).and_then(past_a_slash)
        };
        let Some(after) = after else { return none };
        let from = address.len() - after.len();
        let most = after.find(|letter| slash(letter) || matches!(letter, '?' | '#'));
        let authority = &after[..most.unwrap_or(after.len())];
        let user = authority.rfind('@').map_or(0, |at| at + 1);
        let name = &authority[user..];
        // The colons of an IPv6 address stand in brackets.
        let bracket = name.rfind(']').unwrap_or(0);
        let port = name[bracket..].find(':').map_or(name.len(), |at| bracket + at);
        let start = from + user;
        Site { start, end: start + port, names_someone: user > 0 }
    }
}
