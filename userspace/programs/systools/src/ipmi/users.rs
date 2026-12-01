// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The BMC's accounts (IPMI 2.0 sections 22.26 to 22.30): Get User Access
//! for what each may do on a channel and how many the BMC keeps, Get and
//! Set User Name, Set User Password to set or test a password and to turn
//! an account on or off, and Set User Access for what it may do.
//!
//! An account is a number from 1 to the most the BMC keeps. Number 1 is
//! the anonymous account, which has no name and is never listed or
//! changed here; a number whose name is empty is free. A name is 16 bytes
//! of ASCII, and a password 16 or, in IPMI 2.0's longer form, 20, each
//! filled out with zeros. A password is only ever written or tested: the
//! BMC never gives one back.
//!
//! Testing the maker's password of the maker's account tells whether a
//! BMC is still as it came: Set User Password's test answers whether the
//! password matches, and nothing changes.

use super::{Error, NETFN_APP, Result, Transport, command};

/// Set User Access.
const SET_USER_ACCESS: u8 = 0x43;
/// Get User Access.
const GET_USER_ACCESS: u8 = 0x44;
/// Set User Name.
const SET_USER_NAME: u8 = 0x45;
/// Get User Name.
const GET_USER_NAME: u8 = 0x46;
/// Set User Password.
const SET_USER_PASSWORD: u8 = 0x47;

/// The most bytes of a name.
pub(crate) const NAME_MAX: usize = 16;
/// The most bytes of a password, in the longer form.
pub(crate) const PASSWORD_MAX: usize = 20;
/// The bytes of a password in the shorter form, which every BMC takes.
const SHORT: usize = 16;

/// The anonymous account.
const ANONYMOUS: u8 = 1;

/// What Set User Password does (table 22-30, byte 2 bits 1:0).
#[derive(Clone, Copy)]
enum Operation {
    Disable = 0b00,
    Enable = 0b01,
    Set = 0b10,
    Test = 0b11,
}

/// The completion codes of a test that did not match (table 22-30): the
/// password is wrong, or was sent in the other form than the one kept.
const WRONG_PASSWORD: u8 = 0x80;
const WRONG_SIZE: u8 = 0x81;

/// The answer to a field the BMC does not take, which some give for an
/// account number past the ones they keep.
const INVALID_DATA_FIELD: u8 = 0xCC;

/// What an account may do on a channel: its privilege limit (table 22-28,
/// byte 3; the levels of table 6-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Privilege {
    /// User: reads the sensors and the log.
    Look,
    /// Operator: also turns the machine on and off and uses its console.
    Operate,
    /// Administrator: also changes the BMC and its accounts.
    Administer,
    /// No access.
    None,
    /// Callback, OEM or a reserved level, by its number.
    Other(u8),
}

impl Privilege {
    fn of(level: u8) -> Privilege {
        match level & 0x0F {
            2 => Privilege::Look,
            3 => Privilege::Operate,
            4 => Privilege::Administer,
            0x0F => Privilege::None,
            other => Privilege::Other(other),
        }
    }

    fn level(self) -> u8 {
        match self {
            Privilege::Look => 2,
            Privilege::Operate => 3,
            Privilege::Administer => 4,
            Privilege::None => 0x0F,
            Privilege::Other(level) => level & 0x0F,
        }
    }

    /// The word for it, as `bmc users` takes and gives it.
    pub(crate) fn name(self) -> String {
        match self {
            Privilege::Look => "look".into(),
            Privilege::Operate => "operate".into(),
            Privilege::Administer => "administer".into(),
            Privilege::None => "none".into(),
            Privilege::Other(level) => format!("other {level}"),
        }
    }

    /// The level a person gives an account by its word.
    pub(crate) fn named(word: &str) -> Option<Privilege> {
        match word {
            "look" => Some(Privilege::Look),
            "operate" => Some(Privilege::Operate),
            "administer" => Some(Privilege::Administer),
            _ => None,
        }
    }
}

/// One account the BMC keeps, as Get User Name and Get User Access say it
/// for a channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct User {
    pub id: u8,
    pub name: String,
    pub privilege: Privilege,
    /// Whether it may sign in: None when the BMC does not say, as an IPMI
    /// 1.5 BMC does not.
    pub enabled: Option<bool>,
}

/// What Get User Access says of one account, and of all of them.
struct Access {
    /// The most accounts the BMC keeps, the anonymous one too.
    most: u8,
    enabled: Option<bool>,
    privilege: Privilege,
}

fn access(link: &mut dyn Transport, channel: u8, id: u8) -> Result<Access> {
    let reply = command(link, NETFN_APP, GET_USER_ACCESS, &[channel & 0x0F, id & 0x3F])?;
    let [most, enabled, _fixed, limits, ..] = reply[..] else {
        return Err(Error::Malformed("the account's access is cut short"));
    };
    // Bits 7:6 of the second byte (table 22-28): unspecified, enabled or
    // disabled by Set User Password, or reserved.
    let enabled = match enabled >> 6 {
        0b01 => Some(true),
        0b10 => Some(false),
        _ => None,
    };
    Ok(Access { most: most & 0x3F, enabled, privilege: Privilege::of(limits) })
}

/// The name of account `id`: empty for a free number.
fn name(link: &mut dyn Transport, id: u8) -> Result<String> {
    let reply = match command(link, NETFN_APP, GET_USER_NAME, &[id & 0x3F]) {
        Ok(reply) => reply,
        Err(Error::Completion(INVALID_DATA_FIELD)) => return Ok(String::new()),
        Err(error) => return Err(error),
    };
    let bytes = reply.get(..NAME_MAX).ok_or(Error::Malformed("the account's name is cut short"))?;
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());
    Ok(String::from_utf8_lossy(&bytes[..end]).into_owned())
}

/// The accounts on `channel`, the anonymous one and the free numbers left
/// out, in the order of their numbers.
///
/// # Errors
///
/// If the BMC refuses a read.
pub(crate) fn users(link: &mut dyn Transport, channel: u8) -> Result<Vec<User>> {
    let most = access(link, channel, ANONYMOUS)?.most;
    let mut found = Vec::new();
    for id in ANONYMOUS + 1..=most {
        let name = name(link, id)?;
        if name.is_empty() {
            continue;
        }
        let access = access(link, channel, id)?;
        found.push(User { id, name, privilege: access.privilege, enabled: access.enabled });
    }
    Ok(found)
}

/// Refuses a name the BMC cannot keep: 1 to 16 bytes of printable ASCII.
///
/// # Errors
///
/// A name that is empty, longer, or not printable ASCII, in words.
pub(crate) fn check_name(name: &str) -> Result<()> {
    let printable = name.bytes().all(|byte| (0x21..=0x7E).contains(&byte));
    if name.is_empty() || name.len() > NAME_MAX || !printable {
        return Err(Error::Refused(format!(
            "an account's name is 1 to {NAME_MAX} printable ASCII characters, with no space"
        )));
    }
    Ok(())
}

/// Refuses a password the BMC cannot keep: 1 to 20 bytes of printable
/// ASCII.
///
/// # Errors
///
/// A password that is empty, longer, or holds anything else, in words.
pub(crate) fn check_password(password: &[u8]) -> Result<()> {
    let printable = password.iter().all(|byte| (0x20..=0x7E).contains(byte));
    if password.is_empty() || password.len() > PASSWORD_MAX || !printable {
        return Err(Error::Refused(format!(
            "a BMC password is 1 to {PASSWORD_MAX} letters, digits, spaces and the signs on a \
             US keyboard"
        )));
    }
    Ok(())
}

/// Set User Password for account `id`: `operation`, with `password` in
/// the form `long` says, filled out with zeros. The request is the whole
/// form even with no password, as some BMCs want it.
fn set_password_request(
    link: &mut dyn Transport,
    id: u8,
    operation: Operation,
    password: &[u8],
    long: bool,
) -> Result<()> {
    let size = if long { PASSWORD_MAX } else { SHORT };
    let mut request = vec![0u8; 2 + size];
    request[0] = id & 0x3F | if long { 0x80 } else { 0 };
    request[1] = operation as u8;
    request[2..2 + password.len()].copy_from_slice(password);
    let answer = command(link, NETFN_APP, SET_USER_PASSWORD, &request).map(|_| ());
    accounts::wipe(&mut request);
    answer
}

/// The form a password of `password`'s length is sent in: the longer one
/// past 16 bytes.
fn long(password: &[u8]) -> bool {
    password.len() > SHORT
}

/// Sets the password of account `id`.
///
/// # Errors
///
/// If the password is not one a BMC keeps, or the BMC refuses it.
pub(crate) fn set_password(link: &mut dyn Transport, id: u8, password: &[u8]) -> Result<()> {
    check_password(password)?;
    set_password_request(link, id, Operation::Set, password, long(password))
}

/// Whether `password` is the password of account `id`: None when the BMC
/// does not say, as one that does not test passwords, or keeps it in a
/// form that neither size matches.
///
/// # Errors
///
/// If the BMC does not answer.
pub(crate) fn test_password(
    link: &mut dyn Transport,
    id: u8,
    password: &[u8],
) -> Result<Option<bool>> {
    check_password(password)?;
    let first = long(password);
    // A password kept in the longer form is tested in it, and a short one
    // may be kept in either: the other form is tried when the BMC says the
    // size was wrong.
    for long in [first, !first] {
        if !long && password.len() > SHORT {
            break;
        }
        match set_password_request(link, id, Operation::Test, password, long) {
            Ok(()) => return Ok(Some(true)),
            Err(Error::Completion(WRONG_PASSWORD)) => return Ok(Some(false)),
            Err(Error::Completion(WRONG_SIZE)) => {}
            Err(Error::Completion(_)) => return Ok(None),
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

/// Lets account `id` sign in, or stops it.
///
/// # Errors
///
/// If the BMC refuses.
pub(crate) fn enable(link: &mut dyn Transport, id: u8, on: bool) -> Result<()> {
    let operation = if on { Operation::Enable } else { Operation::Disable };
    set_password_request(link, id, operation, &[], false)
}

/// Sets what account `id` may do on `channel`, with IPMI messaging on, so
/// that it signs in over the network.
///
/// # Errors
///
/// If the BMC refuses.
pub(crate) fn set_privilege(
    link: &mut dyn Transport,
    channel: u8,
    id: u8,
    privilege: Privilege,
) -> Result<()> {
    // Byte 1 (table 22-27): bit 7 changes bits 6:4, which are no callback
    // only, no link authentication, and IPMI messaging on.
    let request = [0x80 | 0x10 | channel & 0x0F, id & 0x3F, privilege.level()];
    command(link, NETFN_APP, SET_USER_ACCESS, &request).map(|_| ())
}

/// Sets the name of account `id`, or frees the number with an empty one.
fn set_name(link: &mut dyn Transport, id: u8, name: &str) -> Result<()> {
    let mut request = [0u8; 1 + NAME_MAX];
    request[0] = id & 0x3F;
    request[1..=name.len()].copy_from_slice(name.as_bytes());
    command(link, NETFN_APP, SET_USER_NAME, &request).map(|_| ())
}

/// The number of the account named `name` on `channel`.
///
/// # Errors
///
/// If there is none, or the BMC refuses a read.
pub(crate) fn find(link: &mut dyn Transport, channel: u8, name: &str) -> Result<u8> {
    users(link, channel)?
        .into_iter()
        .find(|user| user.name == name)
        .map(|user| user.id)
        .ok_or_else(|| Error::Refused(format!("the BMC has no account named {name}")))
}

/// Adds the account `name` in the first free number, with `password`,
/// allowed to do `privilege` on `channel`, and turned on; gives its
/// number. When a step fails, the number is freed again.
///
/// # Errors
///
/// If the name or password is not one a BMC keeps, the name is taken, no
/// number is free, or the BMC refuses a step.
pub(crate) fn add(
    link: &mut dyn Transport,
    channel: u8,
    name: &str,
    privilege: Privilege,
    password: &[u8],
) -> Result<u8> {
    check_name(name)?;
    check_password(password)?;
    let most = access(link, channel, ANONYMOUS)?.most;
    let mut free = None;
    for id in ANONYMOUS + 1..=most {
        let taken = self::name(link, id)?;
        if taken == name {
            return Err(Error::Refused(format!("the BMC has an account named {name} already")));
        }
        if taken.is_empty() && free.is_none() {
            free = Some(id);
        }
    }
    let id = free.ok_or_else(|| {
        Error::Refused(format!("the BMC keeps {} accounts and has no room for another", most - 1))
    })?;
    set_name(link, id, name)?;
    let made = set_password(link, id, password)
        .and_then(|()| set_privilege(link, channel, id, privilege))
        .and_then(|()| enable(link, id, true));
    if let Err(error) = made {
        // What was set goes; a BMC that refuses this too keeps a named
        // account that cannot sign in.
        let _ = enable(link, id, false);
        let _ = set_name(link, id, "");
        return Err(error);
    }
    Ok(id)
}

/// The account a maker's BMC comes with, and its password, by the maker's
/// IANA number: Dell's, Supermicro's and Lenovo's.
pub(crate) fn factory_account(manufacturer: u32) -> Option<(&'static str, &'static str)> {
    match manufacturer {
        674 => Some(("root", "calvin")),
        10876 => Some(("ADMIN", "ADMIN")),
        19046 => Some(("USERID", "PASSW0RD")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::sim::Sim;
    use super::*;

    /// A BMC of 10 accounts: the anonymous one, `root` (administrator,
    /// on, password `calvin`) and `ops` (operator, off).
    fn bmc() -> Sim {
        let mut bmc = Sim::new();
        bmc.add_user(2, "root", 4, Some(true), b"calvin");
        bmc.add_user(3, "ops", 3, Some(false), b"a longer password 20");
        bmc
    }

    #[test]
    fn the_accounts_are_listed_without_the_anonymous_one_and_the_free_numbers() {
        let mut bmc = bmc();
        let users = users(&mut bmc, 1).unwrap();
        assert_eq!(
            users,
            [
                User {
                    id: 2,
                    name: "root".into(),
                    privilege: Privilege::Administer,
                    enabled: Some(true)
                },
                User {
                    id: 3,
                    name: "ops".into(),
                    privilege: Privilege::Operate,
                    enabled: Some(false)
                },
            ]
        );
        assert_eq!(Privilege::of(0x0F).name(), "none");
        assert_eq!(Privilege::of(0x05).name(), "other 5");
        assert_eq!(Privilege::of(0x12).name(), "look", "the high bits are not the level");
    }

    #[test]
    fn a_bmc_that_does_not_say_whether_an_account_is_on_says_neither() {
        let mut bmc = bmc();
        bmc.add_user(4, "old", 2, None, b"x");
        assert_eq!(users(&mut bmc, 1).unwrap()[2].enabled, None);
    }

    #[test]
    fn a_name_with_no_zero_after_it_and_a_number_the_bmc_does_not_keep_are_read() {
        let mut bmc = bmc();
        bmc.add_user(5, "sixteen-letters1", 2, Some(true), b"x");
        bmc.refuse_user_name = Some(6);
        let names: Vec<String> = users(&mut bmc, 1).unwrap().into_iter().map(|u| u.name).collect();
        assert_eq!(names, ["root", "ops", "sixteen-letters1"]);
    }

    #[test]
    fn the_maker_s_password_is_tested_in_the_form_the_bmc_keeps_it() {
        let mut bmc = bmc();
        assert_eq!(test_password(&mut bmc, 2, b"calvin").unwrap(), Some(true));
        assert_eq!(test_password(&mut bmc, 2, b"calvin2").unwrap(), Some(false));
        // Kept in the longer form: the short test is the wrong size, and the
        // long one answers.
        bmc.long_passwords.insert(2);
        assert_eq!(test_password(&mut bmc, 2, b"calvin").unwrap(), Some(true));
        let forms: Vec<bool> = bmc.password_requests.iter().map(|r| r.0 & 0x80 != 0).collect();
        assert_eq!(forms[forms.len() - 2..], [false, true]);
        // Nothing changed.
        assert_eq!(bmc.users[&2].password, b"calvin");
        assert_eq!(bmc.users[&2].enabled, Some(true));
    }

    #[test]
    fn a_bmc_that_does_not_test_passwords_does_not_say() {
        let mut bmc = bmc();
        bmc.no_password_test = true;
        assert_eq!(test_password(&mut bmc, 2, b"calvin").unwrap(), None);
    }

    #[test]
    fn a_password_is_sent_in_the_short_form_up_to_16_bytes_and_in_the_long_past_that() {
        let mut bmc = bmc();
        set_password(&mut bmc, 2, b"sixteen bytes 16").unwrap();
        let (first, request) = bmc.password_requests.last().unwrap().clone();
        assert_eq!((first, request.len()), (0x02, 17));
        assert_eq!(&request[1..], b"sixteen bytes 16");
        set_password(&mut bmc, 2, b"seventeen bytes 17").unwrap();
        let (first, request) = bmc.password_requests.last().unwrap().clone();
        assert_eq!((first, request.len()), (0x82, 21));
        assert_eq!(&request[1..19], b"seventeen bytes 17");
        assert_eq!(request[19..], [0, 0]);
        assert_eq!(bmc.users[&2].password, b"seventeen bytes 17");
    }

    #[test]
    fn a_password_a_bmc_cannot_keep_is_refused_before_anything_is_sent() {
        let mut bmc = bmc();
        for password in
            [&b""[..], b"twenty-one bytes long", b"caf\xc3\xa9", b"tab\t", b"nl\n", b"\0"]
        {
            let error = set_password(&mut bmc, 2, password).unwrap_err();
            assert!(error.to_string().contains("1 to 20"), "{error}");
        }
        assert!(bmc.password_requests.is_empty());
    }

    #[test]
    fn an_account_is_added_in_the_first_free_number_and_turned_on() {
        let mut bmc = bmc();
        bmc.users.remove(&3);
        let id = add(&mut bmc, 1, "lab-ops", Privilege::Operate, b"lab-bmc-pass-1").unwrap();
        assert_eq!(id, 3);
        let user = &bmc.users[&3];
        assert_eq!(user.name, "lab-ops");
        assert_eq!(user.password, b"lab-bmc-pass-1");
        assert_eq!((user.level, user.enabled, user.messaging), (3, Some(true), true));
        assert_eq!(
            users(&mut bmc, 1).unwrap()[1],
            User {
                id: 3,
                name: "lab-ops".into(),
                privilege: Privilege::Operate,
                enabled: Some(true)
            }
        );
    }

    #[test]
    fn a_name_that_is_taken_or_a_full_bmc_is_refused_and_changes_nothing() {
        let mut bmc = bmc();
        let error = add(&mut bmc, 1, "ops", Privilege::Look, b"x").unwrap_err();
        assert_eq!(error.to_string(), "the BMC has an account named ops already");
        for id in 4..=10 {
            bmc.add_user(id, &format!("user{id}"), 2, Some(true), b"x");
        }
        let error = add(&mut bmc, 1, "lab", Privilege::Look, b"x").unwrap_err();
        assert_eq!(error.to_string(), "the BMC keeps 9 accounts and has no room for another");
        assert!(bmc.password_requests.is_empty());
        for name in ["", "seventeen-letters", "lab ops", "caf\u{e9}"] {
            assert!(add(&mut bmc, 1, name, Privilege::Look, b"x").is_err(), "{name:?}");
        }
    }

    #[test]
    fn an_account_whose_password_the_bmc_refuses_is_taken_back() {
        let mut bmc = bmc();
        bmc.users.remove(&3);
        bmc.refuse_password_set = true;
        assert!(add(&mut bmc, 1, "lab-ops", Privilege::Operate, b"lab-bmc-pass-1").is_err());
        assert!(!bmc.users.contains_key(&3) || bmc.users[&3].name.is_empty());
        assert_eq!(users(&mut bmc, 1).unwrap().len(), 1);
    }

    #[test]
    fn an_account_is_turned_off_and_on_and_given_what_it_may_do() {
        let mut bmc = bmc();
        enable(&mut bmc, 2, false).unwrap();
        assert_eq!(bmc.users[&2].enabled, Some(false));
        enable(&mut bmc, 2, true).unwrap();
        assert_eq!(bmc.users[&2].enabled, Some(true));
        // The password stays as it was.
        assert_eq!(bmc.users[&2].password, b"calvin");
        set_privilege(&mut bmc, 1, 3, Privilege::Look).unwrap();
        assert_eq!(bmc.users[&3].level, 2);
        assert_eq!(find(&mut bmc, 1, "ops").unwrap(), 3);
        assert_eq!(
            find(&mut bmc, 1, "nobody").unwrap_err().to_string(),
            "the BMC has no account named nobody"
        );
        assert_eq!(Privilege::named("administer"), Some(Privilege::Administer));
        assert_eq!(Privilege::named("none"), None);
    }

    #[test]
    fn the_makers_accounts_are_known_by_their_numbers() {
        assert_eq!(factory_account(674), Some(("root", "calvin")));
        assert_eq!(factory_account(10876), Some(("ADMIN", "ADMIN")));
        assert_eq!(factory_account(19046), Some(("USERID", "PASSW0RD")));
        assert_eq!(factory_account(343), None);
    }
}
