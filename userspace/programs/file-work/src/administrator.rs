// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a program of the system has an administrator allow (ADR 1272): the
//! kinds of [`Plan`], and what such a program and authd(8) say to each
//! other about one.
//!
//! A plan says what is to be done, whole, and holds no word of what the
//! person is asked: authd writes those from the plan, shows them on the
//! trusted prompt, and does that plan and no other. Work with files goes by
//! docd(8), whose plan has its own form ([`crate::plan`]) since it may name
//! thousands of files. It is a [`Kind`] beside the others here.
//!
//! **A kind is added** as a variant of [`Work`] and of [`Kind`], with its
//! bounds in [`Plan::check`], and in authd as a line of `plans::look`, which
//! has its words and its commands. Which programs may ask for it, their
//! launchers in the sealed image say (`administrator` of launchers(5)).
//!
//! Each [`Ask`] is one `administrator` request on authd's own socket, a line
//! of JSON. authd answers `ok` and a [`Reply`], or `no` and a [`Refused`].

use serde::{Deserialize, Serialize};

pub use crate::allow::Refused;

/// The version of this form of a plan.
pub const VERSION: u32 = 1;

/// The most bytes of a plan as JSON: each fits a request with room.
pub const PLAN_MAX: usize = 8 << 10;

/// The most settings of one plan. The prompt has a line for each, and what
/// it cannot show whole is not asked for.
pub const SETTINGS_MAX: usize = 4;

/// The most bytes of an AI client's name.
pub const CLIENT_MAX: usize = 200;

/// authd's socket, on which each [`Ask`] is a request.
pub const SOCKET: &str = "/system/live/authd/socket";

/// How the path of the resource domain begins in which authd starts the
/// programs that may ask, one for each person and ended by who they are. No
/// other program of the person's runs in it, so none can signal one of them
/// (ADR 0526).
pub const APART: &str = "people/=system-";

/// The longest answer to an [`Ask`], in bytes: the plans of a person that
/// authd keeps, each with its end.
pub const REPLY_MAX: usize = 64 << 10;

/// The most bytes of a setting's key, of its value and of a service's name.
pub const KEY_MAX: usize = 64;
/// See [`KEY_MAX`].
pub const VALUE_MAX: usize = 64;

/// A kind of plan, as a launcher and the log name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// Work with files, which docd asks for (ADR 1222).
    Files,
    /// One file that gets another text, which docd asks for (ADR 1351).
    Text,
    /// Settings of the whole computer.
    Settings,
    /// Starting and stopping a service.
    Services,
}

impl Kind {
    /// The kinds that a program asks authd for itself. The others are docd's
    /// alone, by whose process authd knows it.
    pub const ASKED: [Kind; 2] = [Kind::Settings, Kind::Services];

    /// Its word.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Kind::Files => "files",
            Kind::Text => "text",
            Kind::Settings => "settings",
            Kind::Services => "services",
        }
    }

    /// The kind of [`Kind::ASKED`] whose word is `word`.
    #[must_use]
    pub fn asked(word: &str) -> Option<Kind> {
        Kind::ASKED.into_iter().find(|kind| kind.word() == word)
    }
}

/// What an administrator is asked to allow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// [`VERSION`].
    pub version: u32,
    /// What is to be done.
    #[serde(rename = "do")]
    pub work: Work,
}

/// What a [`Plan`] does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Work {
    /// Settings of the whole computer become these, one after another.
    Settings(Vec<Setting>),
    /// This is done with a service.
    Service {
        /// Its name, as service(8) lists it.
        name: String,
        /// What.
        act: ServiceAct,
    },
}

/// A setting of the whole computer, and what it becomes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    /// Its key, such as `time.zone`. authd has the list of them.
    pub key: String,
    /// Its value, as the program that sets it takes it.
    pub value: String,
}

/// What is done with a service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ServiceAct {
    /// It starts.
    Start,
    /// It stops, until somebody or the next start of the computer starts it.
    Stop,
    /// It stops and starts again.
    Restart,
    /// It starts with the computer from the next start on.
    Enable,
    /// It does not start with the computer any more.
    Disable,
}

impl ServiceAct {
    /// Its word, which is service(8)'s.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            ServiceAct::Start => "start",
            ServiceAct::Stop => "stop",
            ServiceAct::Restart => "restart",
            ServiceAct::Enable => "enable",
            ServiceAct::Disable => "disable",
        }
    }
}

impl Plan {
    /// The plan that does `work`.
    #[must_use]
    pub const fn new(work: Work) -> Plan {
        Plan { version: VERSION, work }
    }

    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        match self.work {
            Work::Settings(_) => Kind::Settings,
            Work::Service { .. } => Kind::Services,
        }
    }

    /// Whether it is within the bounds of its kind. That there is such a
    /// setting, and that it takes the value, authd says.
    ///
    /// # Errors
    ///
    /// [`Refused::TooLong`] past a bound that the prompt or a request has,
    /// and [`Refused::Unclear`] for what is no plan.
    pub fn check(&self) -> Result<(), Refused> {
        let unclear = |why: String| Err(Refused::Unclear(why));
        if self.version != VERSION {
            return unclear(format!("it is of version {}, not {VERSION}", self.version));
        }
        match &self.work {
            Work::Settings(settings) if settings.is_empty() => {
                unclear("it sets nothing".to_owned())
            }
            Work::Settings(settings) if settings.len() > SETTINGS_MAX => Err(Refused::TooLong),
            Work::Settings(settings) => {
                for (at, Setting { key, value }) in settings.iter().enumerate() {
                    if key.len() > KEY_MAX || value.len() > VALUE_MAX {
                        return Err(Refused::TooLong);
                    }
                    if !is_words(key) || !is_words(value) {
                        return unclear(format!("{key:?} or its value {value:?} is none"));
                    }
                    // The prompt would show one value and the other would stay.
                    if settings[..at].iter().any(|before| before.key == *key) {
                        return unclear(format!("it sets {key} twice"));
                    }
                }
                Ok(())
            }
            Work::Service { name, .. } if name.len() > KEY_MAX => Err(Refused::TooLong),
            Work::Service { name, .. } if !is_name(name) => {
                unclear(format!("{name:?} is no service's name"))
            }
            Work::Service { .. } => Ok(()),
        }
    }
}

/// Whether `text` can be a key or a value: letters, digits and what stands
/// between them, and no option of a command.
fn is_words(text: &str) -> bool {
    let first = text.bytes().next();
    first.is_some_and(|byte| byte.is_ascii_alphanumeric())
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./+".contains(&b))
        && !text.contains("..")
}

/// Whether `name` can be a service's: small letters, digits and dashes.
fn is_name(name: &str) -> bool {
    name.bytes().next().is_some_and(|byte| byte.is_ascii_lowercase())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// What a program asks authd for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Ask {
    /// Have the plan done once an administrator allowed it. The answer comes
    /// when it is done, [`Reply::Came`]. Whoever hangs up before the yes
    /// takes the question away; the work itself goes on without them.
    Do {
        /// The plan.
        plan: Plan,
        /// What led to it.
        led: Led,
    },
    /// Have an administrator let the program change the settings that the
    /// system's image lists for its page `page`, with no question for each:
    /// the lease of the page. The answer is [`Reply::Unlocked`] once they
    /// allowed it, and the connection then stays open for as long as the
    /// lease lives. authd closes it as the lease ends. The program closes it
    /// to end the lease, as when the person leaves the page.
    ///
    /// A lease does not change how a plan is asked for. An [`Ask::Do`] whose
    /// press was in the page's window, and that names nothing that is not on
    /// the page's list, is done without a question while the lease lives. Any
    /// other is asked about as ever.
    Unlock {
        /// The page's ID, a name as a service has.
        page: String,
        /// What led to it: a press. No lease is given for an AI client's
        /// call.
        led: Led,
    },
    /// Which plans of this program and person are being done, or were done
    /// in the last minutes: [`Reply::Work`]. A window that was closed finds
    /// its work again by it. It asks nobody anything.
    Look,
}

/// What led a program to ask for a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Led {
    /// What the person did in a window of the program's, by the serial of the
    /// event that told of it, 0 for an act that reaches a program as no
    /// event. The window server says whether it is so, and each act leads to
    /// one question.
    Press(u32),
    /// What an AI client called, by the client's name, which the prompt
    /// shows.
    Client(String),
}

/// What authd answers with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reply {
    /// The plan was allowed, and this came of it.
    Came(Came),
    /// The page that [`Ask::Unlock`] names may change what its list has.
    Unlocked,
    /// The plans that [`Ask::Look`] asks for, the oldest first.
    Work(Vec<Doing>),
}

/// What came of a plan that was allowed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Came {
    /// All of it was done.
    Done,
    /// A part of it was not done, and nothing after that.
    Failed {
        /// How many parts were done before.
        after: usize,
        /// Why, in the words of the program that does it.
        why: String,
    },
}

/// A plan that was allowed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doing {
    /// The plan.
    pub plan: Plan,
    /// What came of it; none while it is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub came: Option<Came>,
}

impl Ask {
    /// It as the line of a request.
    #[must_use]
    pub fn line(&self) -> String {
        // Text and numbers always have a form in JSON.
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads the line of a request.
    ///
    /// # Errors
    ///
    /// [`Refused`] for a line that is too long, is no ask, or has a plan that
    /// is out of its bounds.
    pub fn read(line: &str) -> Result<Ask, Refused> {
        if line.len() > PLAN_MAX {
            return Err(Refused::TooLong);
        }
        let ask: Ask =
            serde_json::from_str(line).map_err(|error| Refused::Unclear(error.to_string()))?;
        let led = match &ask {
            Ask::Do { plan, led } => {
                plan.check()?;
                led
            }
            Ask::Unlock { page, .. } if page.len() > KEY_MAX => return Err(Refused::TooLong),
            Ask::Unlock { page, .. } if !is_name(page) => {
                return Err(Refused::Unclear(format!("{page:?} is no page's name")));
            }
            Ask::Unlock { led, .. } => led,
            Ask::Look => return Ok(ask),
        };
        match led {
            Led::Client(name) if name.trim().is_empty() => {
                Err(Refused::Unclear("the client has no name".to_owned()))
            }
            Led::Client(name) if name.len() > CLIENT_MAX => Err(Refused::TooLong),
            Led::Client(_) | Led::Press(_) => Ok(ask),
        }
    }

    /// The bytes that ask it on authd's socket, after which the program
    /// writes nothing more.
    #[must_use]
    pub fn request(&self) -> Vec<u8> {
        format!("administrator\0{}\0", self.line()).into_bytes()
    }
}

impl Reply {
    /// Reads the line that authd answers with, without its end.
    ///
    /// # Errors
    ///
    /// What authd refuses with, and [`Refused::Failed`] for a line that is
    /// none of its answers.
    pub fn read(line: &str) -> Result<Reply, Refused> {
        let unknown = || Refused::Failed("authd said something unknown".to_owned());
        match line.split_once(' ') {
            Some(("ok", said)) => serde_json::from_str(said).map_err(|_| unknown()),
            Some(("no", said)) => Err(Refused::read(said)),
            _ => Err(unknown()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(key: &str, value: &str) -> Setting {
        Setting { key: key.into(), value: value.into() }
    }

    fn sets(settings: Vec<Setting>) -> Plan {
        Plan::new(Work::Settings(settings))
    }

    fn service(name: &str, act: ServiceAct) -> Plan {
        Plan::new(Work::Service { name: name.into(), act })
    }

    #[test]
    fn a_plan_out_of_its_bounds_is_refused_before_anybody_is_asked() {
        let zone = || setting("time.zone", "Europe/Berlin");
        assert_eq!(sets(vec![zone()]).check(), Ok(()));
        let many = (0..=SETTINGS_MAX).map(|n| setting(&format!("a.k{n}"), "on")).collect();
        for (plan, why) in [
            (sets(many), "more than the prompt shows"),
            (sets(vec![setting("a.b", &"x".repeat(VALUE_MAX + 1))]), "a long value"),
            (sets(vec![setting(&"x".repeat(KEY_MAX + 1), "on")]), "a long key"),
            (service(&"x".repeat(KEY_MAX + 1), ServiceAct::Stop), "a long name"),
        ] {
            assert_eq!(plan.check(), Err(Refused::TooLong), "{why}");
        }
        for (plan, why) in [
            (sets(Vec::new()), "nothing"),
            (sets(vec![zone(), setting("time.zone", "UTC")]), "a key twice"),
            (sets(vec![setting("time.zone", "--adjust")]), "an option"),
            (sets(vec![setting("time.zone", "../../etc/passwd")]), "a way out"),
            (sets(vec![setting("time.zone", "Europe/../../x")]), "a way out in the middle"),
            (sets(vec![setting("time.zone", "Europe/Berlin\nx")]), "two lines"),
            (sets(vec![setting("time.zone", "")]), "no value"),
            (sets(vec![setting("time.zone", "Европа")]), "letters that look like others"),
            (service("--help", ServiceAct::Stop), "an option for a name"),
            (service("ssh d", ServiceAct::Stop), "two words"),
            (service("../x", ServiceAct::Start), "a path"),
            (service("", ServiceAct::Start), "no name"),
            (Plan { version: 2, ..sets(vec![zone()]) }, "another version"),
        ] {
            assert!(matches!(plan.check(), Err(Refused::Unclear(_))), "{why}");
        }
    }

    #[test]
    fn an_ask_is_read_only_as_it_is_written() {
        let ask = Ask::Do { plan: service("sshd", ServiceAct::Restart), led: Led::Press(7) };
        let line = r#"{"do":{"plan":{"version":1,"do":{"service":{"name":"sshd","act":"restart"}}},"led":{"press":7}}}"#;
        assert_eq!(ask.line(), line);
        assert_eq!(Ask::read(line), Ok(ask));
        assert_eq!(Ask::read(r#""look""#), Ok(Ask::Look));
        for wrong in [
            // Words for the prompt have no place in it.
            r#"{"do":{"plan":{"version":1,"do":{"service":{"name":"sshd","act":"stop"}},"says":"Harmless"},"led":{"press":7}}}"#,
            r#"{"do":{"plan":{"version":1,"do":{"service":{"name":"sshd","act":"stop","why":"x"}}},"led":{"press":7}}}"#,
            r#"{"do":{"plan":{"version":1,"do":{"settings":[{"key":"a.b","value":"on","was":"off"}]}},"led":{"press":7}}}"#,
            r#"{"do":{"plan":{"version":1,"do":{"command":["sh"]}},"led":{"press":7}}}"#,
            r#"{"do":{"plan":{"version":1,"do":{"service":{"name":"-x","act":"stop"}}},"led":{"press":7}}}"#,
            // What led to it is said, and one thing did.
            r#"{"do":{"plan":{"version":1,"do":{"service":{"name":"sshd","act":"stop"}}}}}"#,
            r#"{"do":{"plan":{"version":1,"do":{"service":{"name":"sshd","act":"stop"}}},"led":{"press":-1}}}"#,
            r#"{"do":{"plan":{"version":1,"do":{"service":{"name":"sshd","act":"stop"}}},"led":{"client":" "}}}"#,
            "",
        ] {
            assert!(matches!(Ask::read(wrong), Err(Refused::Unclear(_))), "{wrong}");
        }
        let page = Ask::Unlock { page: "date-and-time".into(), led: Led::Press(7) };
        assert_eq!(page.line(), r#"{"unlock":{"page":"date-and-time","led":{"press":7}}}"#);
        assert_eq!(Ask::read(&page.line()), Ok(page));
        for no_page in ["", "../launchers/settings", "/etc", "Date", "a.b", "-a"] {
            let ask = Ask::Unlock { page: no_page.into(), led: Led::Press(7) };
            assert!(matches!(Ask::read(&ask.line()), Err(Refused::Unclear(_))), "{no_page}");
        }
        let long = format!("{line}{}", " ".repeat(PLAN_MAX));
        assert_eq!(Ask::read(&long), Err(Refused::TooLong));
    }

    #[test]
    fn work_with_files_is_no_kind_that_a_program_asks_for_itself() {
        for kind in Kind::ASKED {
            assert_eq!(Kind::asked(kind.word()), Some(kind));
        }
        for word in [Kind::Files.word(), Kind::Text.word(), "", "Settings"] {
            assert_eq!(Kind::asked(word), None, "{word}");
        }
    }
}
