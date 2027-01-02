// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Members in memory, and swtpm.

use luks::{KdfChoice, Memory, Options, Secret, Volume};
use tpm2::swtpm::Chip;

use super::*;
use crate::members::{find_among, open_all};
use crate::tokens::Root;

const UUID: &str = "0f9e7c52-8f0a-4a5d-9e8c-1f2e3d4c5b6a";
const PASSPHRASE: Secret<'_> = Secret::Passphrase(b"correct horse");
const MEMORY: u64 = 1 << 20;

/// The members of a mirror, opened with its passphrase.
fn mirror() -> Vec<Member<Memory>> {
    let fast = KdfChoice::Fixed(luks::Kdf::Pbkdf2 { hash: luks::Hash::Sha256, iterations: 1000 });
    let member = |name: &str| {
        let store = Memory::from(vec![0; 32 << 20]);
        let (mut volume, key) = Volume::create(&store, &Options::default()).unwrap();
        volume.add_slot(&store, &key, PASSPHRASE, &fast).unwrap();
        let root = Root { uuid: UUID.into(), ..Root::default() };
        Member::made(name.into(), store, volume, key, root).unwrap()
    };
    vec![member("sda3"), member("sdb3")]
}

/// The members as a start reads them: closed.
fn restarted(members: Vec<Member<Memory>>) -> Vec<Member<Memory>> {
    let read = |member: Member<Memory>| Member::read(member.name, member.store).unwrap();
    members.into_iter().map(read).collect()
}

fn wanted(tpm: &mut Tpm, slot: Slot) -> Wanted {
    Wanted { slot, values: held(tpm).unwrap() }
}

#[test]
fn a_mirror_opens_with_what_its_tpm_gives_back() {
    let Some(mut chip) = Chip::new() else { return };
    for how in [machine::Tpm::default(), machine::Tpm::with_pin("2468").unwrap()] {
        chip.restart();
        let (mut tpm, mut members) = (chip.open(), mirror());
        assert_eq!(find(&members, &held(&mut tpm).unwrap()), Found::None);
        let a = wanted(&mut tpm, Slot::A);
        tpm.extend(11, b"another system").unwrap();
        let b = wanted(&mut tpm, Slot::B);
        reseal(&mut tpm, &mut members, &[a, b], &how).unwrap();
        // All there: nothing is written again.
        let before = members[0].store.bytes();
        reseal(&mut tpm, &mut members, &[a, b], &how).unwrap();
        assert!(before == members[0].store.bytes());

        let mut members = restarted(members);
        let now = held(&mut tpm).unwrap();
        let Found::Secrets(secrets) = find(&members, &now) else { panic!() };
        // One secret for both.
        let [secret] = &secrets[..] else { panic!() };
        assert_eq!(secret.slot, Slot::B);
        if how.pin.is_some() {
            assert!(matches!(unseal(&mut tpm, secret, "2469"), Err(tpm2::Error::Pin)));
        }
        let secret = unseal(&mut tpm, secret, "2468").unwrap();
        assert_eq!(open_all(&mut members, Secret::Random(&secret), MEMORY).unwrap(), 2);

        // Another start: none of them is for it, and it says why.
        tpm.extend(4, b"another program").unwrap();
        let now = held(&mut tpm).unwrap();
        assert_eq!(find(&members, &now), Found::Differs(Differs::Startup));
        assert!(matches!(unseal(&mut tpm, &secrets[0], "2468"), Err(tpm2::Error::State)));
        tpm.extend(7, b"other keys").unwrap();
        let now = held(&mut tpm).unwrap();
        assert_eq!(find(&members, &now), Found::Differs(Differs::SecureBoot));
    }
}

#[test]
fn resealing_leaves_only_what_is_wanted() {
    let Some(chip) = Chip::new() else { return };
    let (mut tpm, mut members) = (chip.open(), mirror());
    let plain = machine::Tpm::default();
    let slots = |members: &[Member<Memory>]| -> Vec<Vec<Slot>> {
        members.iter().map(|member| secrets(member).iter().map(|s| s.slot).collect()).collect()
    };
    let old = wanted(&mut tpm, Slot::A);
    reseal(&mut tpm, &mut members, &[old], &plain).unwrap();
    tpm.extend(11, b"next").unwrap();
    let new = wanted(&mut tpm, Slot::B);
    add(&mut tpm, &mut members, &[new], &plain).unwrap();
    assert_eq!(slots(&members), [[Slot::A, Slot::B], [Slot::A, Slot::B]]);
    reseal(&mut tpm, &mut members, &[new], &plain).unwrap();
    assert_eq!(slots(&members), [[Slot::B], [Slot::B]]);

    // A disk of the mirror that was replaced gets its own, and a PIN that
    // was set makes all of them anew.
    members[1].remove(|token| matches!(token, Token::Tpm(_))).unwrap();
    reseal(&mut tpm, &mut members, &[new], &plain).unwrap();
    assert_eq!(slots(&members), [[Slot::B], [Slot::B]]);
    let Found::Secrets(two) = find(&members, &new.values) else { panic!() };
    assert_eq!(two.len(), 2);
    let pin = machine::Tpm::with_pin("2468").unwrap();
    reseal(&mut tpm, &mut members, &[new], &pin).unwrap();
    let Found::Secrets(one) = find(&members, &new.values) else { panic!() };
    assert!(one.len() == 1 && one[0].pin_salt.is_some());

    // A TPM that was cleared seals under another key.
    tpm.clear().unwrap();
    assert!(matches!(unseal(&mut tpm, &one[0], "2468"), Err(tpm2::Error::OtherTpm)));
    let now = Wanted { slot: Slot::B, values: held(&mut tpm).unwrap() };
    reseal(&mut tpm, &mut members, &[now], &pin).unwrap();
    let Found::Secrets(again) = find(&members, &now.values) else { panic!() };
    assert!(again.len() == 1 && unseal(&mut tpm, &again[0], "2468").is_ok());

    forget(&mut members).unwrap();
    assert_eq!(slots(&members), [[], []] as [[Slot; 0]; 2]);
    for member in &members {
        assert_eq!(member.volume.slots().len(), 1);
        assert_eq!(member.passphrases(), [0]);
    }
}

#[test]
fn members_are_told_by_their_token() {
    let members = mirror();
    let plain = Memory::from(vec![0; 32 << 20]);
    let none = Member::read("sdc1".into(), plain);
    assert!(matches!(none, Err(luks::Error::NotLuks)));
    let other = {
        let store = Memory::from(vec![0; 32 << 20]);
        let (_, _) = Volume::create(&store, &Options::default()).unwrap();
        Member::read("sdd1".into(), store)
    };
    assert!(matches!(other, Err(luks::Error::NotLuks)));
    assert_eq!(find_among(members, Some(UUID)).len(), 2);
    assert_eq!(find_among(mirror(), None).len(), 2);
    assert!(find_among(mirror(), Some("0")).is_empty());

    let mut closed = restarted(mirror());
    assert!(!closed[0].is_open() && matches!(closed[0].key(), Err(Error::Locked(_))));
    assert!(matches!(
        open_all(&mut closed, Secret::Passphrase(b"wrong"), MEMORY),
        Err(luks::Error::WrongSecret)
    ));
    assert_eq!(open_all(&mut closed, PASSPHRASE, MEMORY).unwrap(), 2);
}

#[test]
fn the_machines_key_opens_all_or_none() {
    let mut members = mirror();
    let key = machine::make_key(&mut members).unwrap().unwrap();
    assert!(machine::make_key(&mut members).unwrap().is_none());
    // A disk that came new to the mirror: all get another.
    members[1].remove(|token| token.keyslot().is_some()).unwrap();
    let next = machine::make_key(&mut members).unwrap().unwrap();
    let mut closed = restarted(members);
    assert!(open_all(&mut closed, Secret::Random(&key[..]), MEMORY).is_err());
    assert_eq!(open_all(&mut closed, Secret::Random(&next[..]), MEMORY).unwrap(), 2);
    closed[1].remove(|token| matches!(token, Token::Machine(_))).unwrap();
    let mut closed = restarted(closed);
    assert!(machine::make_key(&mut closed).unwrap().is_none());
}
