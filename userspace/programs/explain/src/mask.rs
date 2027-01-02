// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Secrets in a command line: values of secret-named variables, options
//! and Git settings, passwords and tokens in a URL, and headers that sign
//! in. They are hidden before anything is shown, asked or kept.

use crate::lex::{Kind, Lexeme, lex};
use crate::{base, runs_another};

/// The words names that hold secrets have.
const SECRET_NAMES: &[&str] =
    &["PASSWORD", "PASSWD", "PASS", "TOKEN", "SECRET", "KEY", "CREDENTIAL", "AUTH"];

/// Options whose argument is a secret, whatever the program.
const SECRET_OPTIONS: &[&str] = &[
    "--password",
    "--passwd",
    "--pass",
    "--passphrase",
    "--token",
    "--secret",
    "--client-secret",
    "--api-key",
    "--api-token",
    "--auth",
    "--auth-token",
    "--access-token",
    "--oauth2-bearer",
];

/// A short option whose argument is a secret in some programs, where others
/// have another use for the letter: `ssh -p 22`.
struct Short {
    programs: &'static [&'static str],
    /// The word of the command that it belongs to, where not to all.
    sub: Option<&'static str>,
    option: &'static str,
    /// Whether the secret may be the next word, and not only joined on.
    apart: bool,
}

const SECRET_SHORTS: &[Short] = &[
    Short {
        programs: &[
            "mysql",
            "mysqladmin",
            "mysqldump",
            "mysqlimport",
            "mariadb",
            "mariadb-admin",
            "mariadb-dump",
            "7z",
            "7za",
            "7zz",
        ],
        sub: None,
        option: "-p",
        apart: false,
    },
    Short { programs: &["sshpass"], sub: None, option: "-p", apart: true },
    Short {
        programs: &["buildah", "docker", "helm", "nerdctl", "podman", "skopeo"],
        sub: Some("login"),
        option: "-p",
        apart: true,
    },
    Short { programs: &["redis-cli"], sub: None, option: "-a", apart: true },
    Short { programs: &["zip", "unzip"], sub: None, option: "-P", apart: true },
    Short {
        programs: &["ldapadd", "ldapdelete", "ldapmodify", "ldapsearch", "ldapwhoami"],
        sub: None,
        option: "-w",
        apart: true,
    },
];

/// Options of curl whose argument is `name:password`.
const SIGN_IN_OPTIONS: &[&str] = &["-u", "-U", "--user", "--proxy-user"];

/// Options whose argument is a header.
const HEADER_OPTIONS: &[&str] = &["-H", "--header", "--proxy-header"];

/// How the names of Git's secret settings end.
const SECRET_SETTINGS: &[&str] = &["password", "token", "secret", "extraheader"];

/// How the tokens of large services begin, which say by themselves that they
/// are secret.
const TOKEN_STARTS: &[&str] =
    &["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", "glpat-", "xoxb-", "xoxp-"];

/// How long a name in a URL is at least for it to be taken for a token.
const TOKEN_LENGTH: usize = 20;

pub(crate) const MASK: &str = "•••";

/// How deep a quoted command line inside a word is looked into.
const DEPTH: u8 = 8;

/// Whether `s` is a variable's name.
pub(crate) fn is_name(s: &str) -> bool {
    !s.starts_with(|c: char| c.is_ascii_digit())
        && !s.is_empty()
        && s.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
}

/// Whether a variable's name looks like it holds a secret.
fn secret_name(name: &str) -> bool {
    let upper = name.to_uppercase();
    SECRET_NAMES.iter().any(|s| upper.split('_').any(|part| part == *s) || upper.ends_with(s))
}

/// Whether a Git setting of this name holds a secret.
fn secret_setting(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key.contains('.') && SECRET_SETTINGS.iter().any(|s| key.ends_with(s))
}

/// Whether a header of this name signs in.
fn secret_header(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    name.ends_with("authorization")
        || name.ends_with("cookie")
        || secret_name(&name.replace('-', "_"))
}

/// Whether a name alone in a URL is a token that signs in.
fn token(name: &str) -> bool {
    TOKEN_STARTS.iter().any(|start| name.starts_with(start))
        || (name.len() >= TOKEN_LENGTH && name.contains(|c: char| c.is_ascii_digit()))
}

/// `line` with its secrets masked.
#[must_use]
pub fn mask(line: &str) -> String {
    mask_at(line, 0)
}

/// Whether `line` holds a secret that [`mask`] would hide.
#[must_use]
pub fn holds_secret(line: &str) -> bool {
    mask(line) != line
}

fn mask_at(line: &str, depth: u8) -> String {
    let lexemes = lex(line);
    let instead = instead(&lexemes);
    let mut out = String::with_capacity(line.len());
    let mut done = 0;
    for (lexeme, instead) in lexemes.iter().zip(instead) {
        if matches!(lexeme.kind, Kind::Op(_)) {
            continue;
        }
        let raw = &line[lexeme.word.clone()];
        out.push_str(&line[done..lexeme.word.start]);
        out.push_str(&instead.unwrap_or_else(|| quoted(raw, depth)));
        done = lexeme.word.end;
    }
    out.push_str(&line[done..]);
    out
}

/// A word as written, its quotes kept around what is masked inside.
fn quoted(raw: &str, depth: u8) -> String {
    let Some(quote) = raw.chars().next().filter(|c| matches!(c, '\'' | '"')) else {
        return conceal(raw, depth);
    };
    let inner = &raw[1..];
    match inner.strip_suffix(quote) {
        Some(inner) => format!("{quote}{}{quote}", conceal(inner, depth)),
        None => format!("{quote}{}", conceal(inner, depth)),
    }
}

/// What the next word is, as an option or a setting before it says.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Next {
    Open,
    Secret,
    /// `name:password`.
    SignIn,
    Header,
}

/// What stands in the place of each lexeme that the words around it make a
/// secret: one after a secret option or the name of a secret Git setting, or
/// one joined to a short option that only some programs have.
fn instead(lexemes: &[Lexeme]) -> Vec<Option<String>> {
    let mut out = vec![None; lexemes.len()];
    let mut next = Next::Open;
    let (mut program, mut config) = (None, false);
    // The words of the command so far that a short option may belong to.
    let mut login = false;
    for (i, lexeme) in lexemes.iter().enumerate() {
        match lexeme.kind {
            Kind::Op(_) => (next, program, config, login) = (Next::Open, None, false, false),
            Kind::Redirect(_) => {}
            Kind::Word => {
                let word = lexeme.value.as_str();
                match std::mem::replace(&mut next, Next::Open) {
                    Next::Open => {}
                    Next::Secret => {
                        out[i] = Some(MASK.to_string());
                        continue;
                    }
                    Next::SignIn => {
                        out[i] = sign_in(word);
                        continue;
                    }
                    Next::Header => {
                        out[i] = header(word);
                        // A quote that is part of the word parts a header
                        // from its value.
                        if word.strip_suffix(':').is_some_and(secret_header) {
                            next = Next::Secret;
                        }
                        continue;
                    }
                }
                let Some(name) = program else {
                    if !runs_another(word) {
                        program = Some(base(word));
                    }
                    continue;
                };
                config |= name == "git" && word == "config";
                login |= word == "login";
                let short = SECRET_SHORTS.iter().find(|short| {
                    word.starts_with(short.option)
                        && short.programs.contains(&name)
                        && (short.sub.is_none() || login)
                });
                if let Some(short) = short {
                    if word.len() > short.option.len() {
                        out[i] = Some(format!("{}{MASK}", short.option));
                    } else if short.apart {
                        next = Next::Secret;
                    }
                } else if name == "curl" && SIGN_IN_OPTIONS.contains(&word) {
                    next = Next::SignIn;
                } else if name == "curl"
                    && let Some(joined) = word.strip_prefix("-u")
                {
                    out[i] = sign_in(joined).map(|masked| format!("-u{masked}"));
                } else if HEADER_OPTIONS.contains(&word) {
                    next = Next::Header;
                } else if SECRET_OPTIONS.contains(&word)
                    || (config && !word.contains('=') && secret_setting(word))
                {
                    next = Next::Secret;
                }
            }
        }
    }
    out
}

/// `name:password` with the password masked; `None` without one.
fn sign_in(word: &str) -> Option<String> {
    let (name, password) = word.split_once(':')?;
    (!password.is_empty()).then(|| format!("{name}:{MASK}"))
}

/// A header with its value masked, if it signs in.
fn header(word: &str) -> Option<String> {
    let (name, value) = word.split_once(':')?;
    (secret_header(name) && !value.trim().is_empty()).then(|| format!("{name}: {MASK}"))
}

/// A word with the secrets inside it masked.
fn conceal(word: &str, depth: u8) -> String {
    if let Some((name, value)) = word.split_once('=')
        && !value.is_empty()
    {
        let secret = (name.starts_with("--") && SECRET_OPTIONS.contains(&name))
            || (!name.starts_with('-') && is_name(name) && secret_name(name))
            || (!name.contains(char::is_whitespace) && secret_setting(name));
        if secret {
            return format!("{name}={MASK}");
        }
        if HEADER_OPTIONS.contains(&name)
            && let Some(masked) = header(value)
        {
            return format!("{name}={masked}");
        }
    }
    if word.len() >= TOKEN_LENGTH && TOKEN_STARTS.iter().any(|start| word.starts_with(start)) {
        return MASK.to_string();
    }
    let mut word = word.to_string();
    // A command line quoted into one word, as `sh -c` takes it.
    if depth < DEPTH && word.contains(char::is_whitespace) {
        let inner = lex(&word);
        if inner.len() > 1 || inner.first().is_some_and(|l| l.word != (0..word.len())) {
            word = mask_at(&word, depth + 1);
        }
    }
    if let Some(at) = word.to_ascii_lowercase().find("authorization:") {
        let end = at + "authorization:".len();
        if !word[end..].trim().is_empty() {
            word = format!("{} {MASK}", &word[..end]);
        }
    }
    mask_pairs(&mask_urls(&word))
}

/// Every `scheme://user:pass@host` of a word with the password masked, and
/// a user's name that is a token itself.
fn mask_urls(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let mut rest = word;
    while let Some(start) = rest.find("://") {
        let (head, tail) = rest.split_at(start + "://".len());
        out.push_str(head);
        rest = tail;
        let Some(at) = sign_in_end(tail) else { continue };
        let (user, password) = match tail[..at].split_once(':') {
            Some((user, password)) => (user, Some(password)),
            None => (&tail[..at], None),
        };
        out.push_str(if token(user) { MASK } else { user });
        if password.is_some() {
            out.push(':');
            out.push_str(MASK);
        }
        rest = &tail[at..];
    }
    out.push_str(rest);
    out
}

/// Where the `@` after a URL's user stands, `url` being what follows its
/// scheme.
fn sign_in_end(url: &str) -> Option<usize> {
    let end = url.find(['/', '?', '#']).unwrap_or(url.len());
    let host = &url[..end];
    if let Some(at) = host.rfind('@') {
        return Some(at);
    }
    // A password with a `/` in it that was not written as `%2F`: what stands
    // after the colon is no port.
    let (_, port) = host.split_once(':').filter(|_| !host.starts_with('['))?;
    let next = url.find("://").unwrap_or(url.len());
    (!port.bytes().all(|b| b.is_ascii_digit())).then(|| url[..next].rfind('@')).flatten()
}

/// The values of secret names inside a word: `?token=x&page=1`,
/// `user=me\npassword=x`, `{"password":"x"}`.
fn mask_pairs(word: &str) -> String {
    let named = |c: char| c == '_' || c == '-' || c.is_ascii_alphanumeric();
    let mut out = String::with_capacity(word.len());
    let mut done = 0;
    for (at, sign) in word.match_indices(['=', ':']) {
        if at < done {
            continue;
        }
        let before = word[done..at].trim_end();
        let after = word[at + 1..].trim_start();
        // JSON has its names and words in quotes.
        let before = match before.strip_suffix('"') {
            Some(before) => before,
            None if sign == "=" => before,
            None => continue,
        };
        let name = before.rsplit(|c| !named(c)).next().unwrap_or_default();
        if name.starts_with('-') || !secret_name(&name.replace('-', "_")) {
            continue;
        }
        let from = word.len() - after.len();
        let (from, end) = match after.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            Some(quote) => (from + 1, after[1..].find(quote)),
            None if sign == "=" => {
                (from, after.find(|c: char| "&;,#\\\"'".contains(c) || c.is_whitespace()))
            }
            None => continue,
        };
        let end = end.map_or(word.len(), |length| from + length);
        if from < end {
            out.push_str(&word[done..from]);
            out.push_str(MASK);
            done = end;
        }
    }
    out.push_str(&word[done..]);
    out
}

/// The lexemes of `line` with every secret masked in their values.
pub(crate) fn masked_lexemes(line: &str) -> Vec<Lexeme> {
    let mut lexemes = lex(line);
    let instead = instead(&lexemes);
    for (lexeme, instead) in lexemes.iter_mut().zip(instead) {
        lexeme.value = instead.unwrap_or_else(|| conceal(&lexeme.value, 0));
    }
    lexemes
}
