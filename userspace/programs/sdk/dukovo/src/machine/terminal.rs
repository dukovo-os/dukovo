// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What needs the developer's terminal: the questions of signing in and the
//! shell on a machine.
//!
//! A question is written to standard error, as `ssh` writes its own, and is
//! asked only of a person at the terminal: `--yes` does not answer for one
//! about a key nobody has seen.

use std::io::{BufRead, IsTerminal, Read, Write};
use std::path::Path;
use std::time::Duration;

use app_build::{Context, Error, Result};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use russh::ChannelMsg;
use tokio::sync::mpsc;

use crate::machine::ssh::{Ask, Client};

/// The longest passphrase or password typed.
const SECRET_MAX: usize = 1024;
/// How often the shell looks whether the terminal changed its size.
const RESIZE_EVERY: Duration = Duration::from_millis(250);

/// The person at the terminal.
#[derive(Debug)]
pub struct Terminal {
    present: bool,
}

impl Terminal {
    /// The one at standard input, if a person is there.
    #[must_use]
    pub fn new() -> Terminal {
        Terminal { present: std::io::stdin().is_terminal() }
    }
}

impl Ask for Terminal {
    fn trust(&self, who: &str, algorithm: &str, fingerprint: &str) -> bool {
        if !self.present {
            return false;
        }
        let mut output = std::io::stderr().lock();
        let _ = writeln!(
            output,
            "The host {who} is not known yet.\n{algorithm} key fingerprint is {fingerprint}."
        );
        loop {
            let _ = write!(output, "Are you sure you want to continue connecting (yes/no)? ");
            let _ = output.flush();
            let mut line = String::new();
            let read = std::io::stdin().lock().read_line(&mut line);
            match (read, line.trim()) {
                (Ok(0) | Err(_), _) | (_, "no") => return false,
                (_, "yes") => return true,
                _ => {}
            }
        }
    }

    fn passphrase(&self, file: &Path) -> Option<String> {
        self.secret(&format!("Enter passphrase for key '{}': ", file.display()))
    }

    fn password(&self, who: &str) -> Option<String> {
        self.secret(&format!("{who}'s password: "))
    }
}

impl Terminal {
    /// What the person types, unseen, after `prompt`. None if they give up.
    fn secret(&self, prompt: &str) -> Option<String> {
        if !self.present {
            return None;
        }
        let _ = write!(std::io::stderr(), "{prompt}");
        let raw = Raw::enter().ok()?;
        let mut typed = String::new();
        let secret = loop {
            let Ok(event) = crossterm::event::read() else { break None };
            match event {
                Event::Key(key) if key.kind != KeyEventKind::Release => match key.code {
                    KeyCode::Enter => break Some(typed),
                    KeyCode::Esc => break None,
                    KeyCode::Char('c' | 'd') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        break None;
                    }
                    KeyCode::Backspace => {
                        typed.pop();
                    }
                    KeyCode::Char(c) if typed.len() < SECRET_MAX => typed.push(c),
                    _ => {}
                },
                _ => {}
            }
        };
        drop(raw);
        let _ = writeln!(std::io::stderr());
        secret
    }
}

/// The terminal passing each key on as it is typed, until dropped.
struct Raw;

impl Raw {
    fn enter() -> std::io::Result<Raw> {
        crossterm::terminal::enable_raw_mode()?;
        Ok(Raw)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        // Nothing can be done if the terminal is gone.
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

/// An interactive shell on the machine of `client`, and its exit code.
///
/// # Errors
///
/// If standard input is no terminal, or the connection is lost.
pub fn shell(client: &Client) -> Result<i32> {
    if !std::io::stdin().is_terminal() {
        return Err(Error::new("a shell needs a terminal"));
    }
    let size = || crossterm::terminal::size().unwrap_or((80, 24));
    let kind = std::env::var("TERM").unwrap_or_else(|_| "xterm-256color".to_string());
    client.block_on(async {
        let mut channel = client.channel().await?;
        let (mut columns, mut rows) = size();
        channel
            .request_pty(true, &kind, columns.into(), rows.into(), 0, 0, &[])
            .await
            .context(|| client.lost())?;
        channel.request_shell(true).await.context(|| client.lost())?;
        let _raw = Raw::enter().context(|| "setting up the terminal".to_string())?;
        let mut input = typed();
        let mut resize = tokio::time::interval(RESIZE_EVERY);
        let mut output = std::io::stdout();
        let mut code = None;
        let mut typing = true;
        loop {
            tokio::select! {
                message = channel.wait() => match message {
                    None | Some(ChannelMsg::Close) => break,
                    Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                        output
                            .write_all(&data)
                            .and_then(|()| output.flush())
                            .context(|| "writing to the terminal".to_string())?;
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => {
                        code = Some(i32::try_from(exit_status).unwrap_or(255));
                    }
                    Some(ChannelMsg::ExitSignal { .. }) => code = Some(255),
                    Some(_) => {}
                },
                bytes = input.recv(), if typing => match bytes {
                    Some(bytes) => channel.data_bytes(bytes).await.context(|| client.lost())?,
                    None => {
                        typing = false;
                        channel.eof().await.context(|| client.lost())?;
                    }
                },
                _ = resize.tick() => {
                    let now = size();
                    if now != (columns, rows) {
                        (columns, rows) = now;
                        channel
                            .window_change(columns.into(), rows.into(), 0, 0)
                            .await
                            .context(|| client.lost())?;
                    }
                }
            }
        }
        code.ok_or_else(|| Error::new(client.lost()))
    })
}

/// What is typed, as the bytes a terminal sends.
fn typed() -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel(16);
    // A read of standard input cannot be stopped, so it has a thread of its
    // own, which ends with the program.
    std::thread::spawn(move || {
        if cfg!(windows) {
            read_events(&sender);
        } else {
            read_bytes(&sender);
        }
    });
    receiver
}

fn read_bytes(sender: &mpsc::Sender<Vec<u8>>) {
    let mut chunk = [0; 4096];
    loop {
        let count = std::io::stdin().lock().read(&mut chunk).unwrap_or(0);
        if count == 0 || sender.blocking_send(chunk[..count].to_vec()).is_err() {
            return;
        }
    }
}

/// Windows' console gives keys, not the bytes a terminal sends for them.
fn read_events(sender: &mpsc::Sender<Vec<u8>>) {
    // Asking turns on the console's reading of ANSI sequences in output.
    #[cfg(windows)]
    let _ = crossterm::ansi_support::supports_ansi();
    while let Ok(event) = crossterm::event::read() {
        let bytes = match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => key_bytes(key),
            _ => continue,
        };
        if !bytes.is_empty() && sender.blocking_send(bytes).is_err() {
            return;
        }
    }
}

/// What xterm sends for `key`.
fn key_bytes(key: KeyEvent) -> Vec<u8> {
    let sequence: &[u8] = match key.code {
        KeyCode::Char(c) => {
            let mut bytes = Vec::new();
            if key.modifiers.contains(KeyModifiers::ALT) {
                bytes.push(0x1b);
            }
            if key.modifiers.contains(KeyModifiers::CONTROL) && c.is_ascii() {
                // A control key is its letter's low five bits.
                bytes.push((c as u8) & 0x1f);
            } else {
                bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
            }
            return bytes;
        }
        KeyCode::Enter => b"\r",
        KeyCode::Tab => b"\t",
        KeyCode::BackTab => b"\x1b[Z",
        KeyCode::Backspace => b"\x7f",
        KeyCode::Esc => b"\x1b",
        KeyCode::Up => b"\x1b[A",
        KeyCode::Down => b"\x1b[B",
        KeyCode::Right => b"\x1b[C",
        KeyCode::Left => b"\x1b[D",
        KeyCode::Home => b"\x1b[H",
        KeyCode::End => b"\x1b[F",
        KeyCode::Insert => b"\x1b[2~",
        KeyCode::Delete => b"\x1b[3~",
        KeyCode::PageUp => b"\x1b[5~",
        KeyCode::PageDown => b"\x1b[6~",
        _ => b"",
    };
    sequence.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_sent_as_a_terminal_sends_it() {
        let sent = |code, modifiers| key_bytes(KeyEvent::new(code, modifiers));
        assert_eq!(sent(KeyCode::Char('é'), KeyModifiers::NONE), "é".as_bytes());
        assert_eq!(sent(KeyCode::Char('c'), KeyModifiers::CONTROL), [3]);
        assert_eq!(sent(KeyCode::Char('b'), KeyModifiers::ALT), [0x1b, b'b']);
        assert_eq!(sent(KeyCode::Up, KeyModifiers::NONE), b"\x1b[A");
        assert_eq!(sent(KeyCode::Enter, KeyModifiers::NONE), b"\r");
    }
}
