// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The connection to the desktop, on which windowd(1) offers
//! `dukovo_consent_v1` to this service alone (ADR 1048): the cards that ask
//! the person, the marks that show a client at work, and what only the
//! desktop knows of the session.

use std::collections::BTreeMap;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;

use consent::{Act, DESKTOP, write_loosened};
use wayland_client::backend::WaylandError;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use window_protocols::client::{CardTold, Consent, ConsentCard, ConsentTold, NotSent};
use window_protocols::consent::{Answer, CONSENT};

use crate::broker::Heard;
use crate::links::Gone;
use crate::report::report;
use crate::state::{CardNumber, Does};

/// What the registry says of the protocol.
#[derive(Debug, Default)]
struct Offered {
    /// The global's number and version.
    consent: Option<(u32, u32)>,
}

impl Dispatch<WlRegistry, ()> for Offered {
    fn event(
        offered: &mut Offered,
        _registry: &WlRegistry,
        event: wl_registry::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Offered>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = event
            && interface == CONSENT.name
        {
            offered.consent = Some((name, version));
        }
    }
}

/// The desktop.
#[derive(Debug)]
pub struct Desktop {
    connection: Connection,
    queue: EventQueue<Offered>,
    consent: Consent,
    /// The cards that are out.
    cards: BTreeMap<CardNumber, ConsentCard>,
    /// The connection to the desktop's own app that came last, until it is
    /// taken.
    handed: Option<UnixStream>,
    /// Whether some of what was sent waits for the connection to take more.
    waits: bool,
}

impl Desktop {
    /// The desktop at the other end of `stream`. This waits for its first
    /// answer: without the desktop there is nobody to ask.
    ///
    /// # Errors
    ///
    /// Why the service cannot go on.
    pub fn new(stream: UnixStream) -> Result<Desktop, String> {
        let connection = Connection::from_socket(stream).map_err(|error| error.to_string())?;
        let mut queue = connection.new_event_queue();
        let registry = connection.display().get_registry(&queue.handle(), ());
        let mut offered = Offered::default();
        let unanswered = |error| format!("the desktop does not answer: {error}");
        queue.roundtrip(&mut offered).map_err(unanswered)?;
        let global = offered.consent.ok_or("the desktop has no cards to ask the person on")?;
        let consent = Consent::bind(&connection.backend(), &registry.id(), global)?;
        Ok(Desktop {
            connection,
            queue,
            consent,
            cards: BTreeMap::new(),
            handed: None,
            waits: false,
        })
    }

    /// The connection, to be polled.
    pub fn stream(&self) -> BorrowedFd<'_> {
        self.connection.as_fd()
    }

    /// Whether something waits to be written.
    pub fn wants_write(&self) -> bool {
        self.waits
    }

    /// Does what `does` says, if it is the desktop's to do: false for
    /// anything else.
    ///
    /// # Errors
    ///
    /// [`Gone`] when the connection is.
    pub fn does(&mut self, does: &Does) -> Result<bool, Gone> {
        let consent = &self.consent;
        let sent = match does {
            Does::Start { serial, app, how } => consent.start(*serial, app, *how),
            Does::Typed { serial, process, terminal } => {
                consent.typed(*serial, *process, *terminal)
            }
            Does::DidPress { serial, process, press } => {
                consent.person_did(*serial, *process, *press)
            }
            Does::AskRule { serial, client } => consent.ask_rule(*serial, client),
            Does::Withdraw { card } => {
                // Its end takes it back.
                self.cards.remove(card);
                Ok(())
            }
            Does::Client { client, name, doing } => consent.client(*client, name, doing),
            Does::ClientKey { client, key } => consent.client_key(*client, key),
            Does::ClientGone { client } => consent.client_gone(*client),
            Does::Acts { client, process, surface } => consent.acts(*client, *process, *surface),
            Does::Done { client, process, surface } => consent.done(*client, *process, *surface),
            Does::Stopped { heard, stopped } => consent.is_stopped(*heard, *stopped),
            Does::Left { serial, left: Some(left) } => {
                let ago = u32::try_from(left.ago).unwrap_or(u32::MAX);
                consent.who_asked(*serial, &left.name, &left.command, ago)
            }
            Does::Left { serial, left: None } => consent.who_asked(*serial, "", "", 0),
            _ => return Ok(false),
        };
        match sent {
            Ok(()) => Ok(true),
            Err(NotSent::Gone) => Err(Gone::Ended),
            // Every text is cut before it comes here, so this is a fault of
            // the service's own. The person goes without a mark for it.
            Err(why) => {
                report(&format!("the desktop is not told of {does:?}: {why}"));
                Ok(true)
            }
        }
    }

    /// Has the card `shows` shown for `client`.
    ///
    /// # Errors
    ///
    /// Why it cannot be: nobody will answer it.
    pub fn card(
        &mut self,
        card: CardNumber,
        client: u32,
        follows: bool,
        shows: &consent::Card,
    ) -> io::Result<()> {
        let bytes = shows.write().map_err(io::Error::other)?;
        self.cards.insert(card, self.consent.card(client, follows, &bytes)?);
        Ok(())
    }

    /// Asks for a serial for `acts`, which need no card, for `client`.
    ///
    /// # Errors
    ///
    /// Why it cannot be asked for: nothing will answer.
    pub fn loosened(&mut self, request: u32, client: u32, acts: &[Act]) -> io::Result<()> {
        let bytes = write_loosened(acts).map_err(io::Error::other)?;
        self.consent.loosened(request, client, &bytes)
    }

    /// The connection to the desktop's own app, if a new one came since this
    /// was last asked: the last of them, for the ones before are over.
    pub fn handed(&mut self) -> Option<UnixStream> {
        self.handed.take()
    }

    /// Writes what the connection takes now.
    ///
    /// # Errors
    ///
    /// [`Gone`] when it is over.
    pub fn write(&mut self) -> Result<(), Gone> {
        self.waits = match self.connection.flush() {
            Ok(()) => false,
            Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => true,
            Err(error) => return Err(over(&error)),
        };
        Ok(())
    }

    /// Reads what came, and gives it in the order it came: a yes that the
    /// person gave just before they locked the session ends with the lock.
    ///
    /// # Errors
    ///
    /// [`Gone`] when the connection is over.
    pub fn read(&mut self) -> Result<Vec<Heard>, Gone> {
        if let Some(guard) = self.connection.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(over(&error)),
            }
        }
        self.queue
            .dispatch_pending(&mut Offered::default())
            .map_err(|error| Gone::Protocol(format!("the desktop: {error}")))?;
        let mut heard: Vec<(u64, Heard)> = Vec::new();
        for (place, said) in self.consent.told_in_places() {
            match said {
                ConsentTold::AppConnection { app, connection } => {
                    // The window server has no other app to hand over.
                    if app == DESKTOP
                        && let Some(connection) = connection.take()
                    {
                        self.handed = Some(connection.into());
                    }
                }
                said => heard.extend(told(said).map(|told| (place, told))),
            }
        }
        self.cards.retain(|card, shown| {
            let mut waits = true;
            for (place, told) in shown.told_in_places() {
                let told = match told {
                    CardTold::Shown => Heard::Shown(*card),
                    CardTold::MayAct(serial) => Heard::MayAct { card: *card, serial },
                    CardTold::Answered { answer, choice } => {
                        waits = false;
                        Heard::Answered { card: *card, answer, choice }
                    }
                };
                heard.push((place, told));
            }
            waits
        });
        heard.sort_unstable_by_key(|(place, _)| *place);
        Ok(heard.into_iter().map(|(_, heard)| heard).collect())
    }
}

fn over(error: &WaylandError) -> Gone {
    match error {
        // Its other end was closed, as when the session ends.
        WaylandError::Io(error) if error.kind() == io::ErrorKind::BrokenPipe => Gone::Ended,
        WaylandError::Io(error) => Gone::Failed(error.kind()),
        WaylandError::Protocol(error) => Gone::Protocol(format!("the desktop: {error}")),
    }
}

/// What the desktop said of the session, as the broker hears it.
fn told(told: ConsentTold) -> Option<Heard> {
    Some(match told {
        ConsentTold::Session(session) => Heard::Session(session),
        ConsentTold::Terminal(process) => Heard::Terminal(process),
        ConsentTold::Locked(locked) => Heard::Locked(locked),
        ConsentTold::Stopped { number, stopped } => Heard::Stopped { number, stopped },
        ConsentTold::Started { serial, process: 0, why } => {
            Heard::Started { serial, started: Err(why) }
        }
        ConsentTold::Started { serial, process, .. } => {
            Heard::Started { serial, started: Ok(process) }
        }
        ConsentTold::WasTyped { serial, typed } => Heard::WasTyped { serial, typed },
        ConsentTold::Did { serial, did } => Heard::DidPress { serial, did },
        ConsentTold::Rule { serial, rule } => Heard::Ruled { serial, rule },
        ConsentTold::WhoAsks { serial, app } => Heard::WhoAsks { serial, app },
        ConsentTold::AppWants(process) => Heard::AppWants { process },
        ConsentTold::MayActLoosened { request, serial } => {
            Heard::MayActLoosened { request, serial }
        }
        // The call says itself that its picture is not there.
        ConsentTold::Picture { serial, png } => Heard::Picture { serial, png: png? },
        // Its descriptor is taken as it comes.
        ConsentTold::AppConnection { .. } => return None,
    })
}

/// What a card that cannot be shown is answered with: as one that did not
/// come to be shown, which a client may ask about again.
pub const NOT_SHOWN: Answer = Answer::Waited;
