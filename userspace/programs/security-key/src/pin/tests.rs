// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Against the vectors of Yubico's python-fido2: the first protocol's from
//! its `tests/test_ctap2.py`, the second's computed by its `ctap2.pin` from
//! the same two key pairs.

use super::*;

/// This side's key pair, and the key's point.
const OURS: &str = "7452e599fee739d8a653f6a507343d12d382249108a651402520b72f24fe7684";
const OURS_X: &str = "44d78d7989b97e62ea993496c9ef6e8fd58b8b00715f9a89153ddd9c4657e47f";
const THEIRS_X: &str = "0501d5bc78da9252560a26cb08fcc60cbe0b6d3b8e1d1fcee514fac0af675168";
const THEIRS_Y: &str = "d551b3ed46f665731f95b4532939c25d91db7eb844bd96d4abd4083785f8df47";

fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<_> = text.chars().filter_map(|c| c.to_digit(16)).collect();
    // Two digits are a byte.
    digits.chunks(2).map(|pair| (pair[0] * 16 + pair[1]) as u8).collect()
}

fn agreed(protocol: Protocol) -> Shared {
    let word = |text| <[u8; 32]>::try_from(hex(text)).unwrap();
    let once = SecretKey::from_slice(&word(OURS)).unwrap();
    let theirs = Point { x: word(THEIRS_X), y: word(THEIRS_Y) };
    let (shared, ours) = Shared::agree_with(protocol, &theirs, &once).unwrap();
    assert_eq!(ours.x, word(OURS_X));
    shared
}

#[test]
fn the_first_protocol_agrees_and_hides_a_pin_as_python_fido2_does() {
    let shared = agreed(Protocol::One);
    let secret = "c42a039d548100dfba521e487debcbbb8b66bb7496f8b1862a7a395ed83e1a1c";
    assert_eq!(shared.encryption.to_vec(), hex(secret));
    assert_eq!(shared.pin_hash("1234").unwrap(), hex("afe8327ce416da8ee3d057589c2ce1a9"));
    let sealed = hex("7a9f98e31b77be90f9c64d12e9635040");
    let token = shared.token(&sealed).unwrap();
    assert_eq!(*token.token, hex("aff12c6dcfbf9df52f7a09211e8865cd"));

    let sealed = shared.new_pin("1234").unwrap();
    assert_eq!(
        sealed,
        hex("0222fc42c6dd76a274a7057858b9b29d98e8a722ec2dc6668476168c5320473c\
             ec9907b4cd76ce7943c96ba5683943211d84471e64d9c51e54763488cd66526a")
    );
    assert_eq!(shared.prove(&sealed), hex("7b40c084ccc5794194189ab57836475f"));

    // Changing 1234 to 4321 proves the new PIN and the old one's hash.
    let sealed = shared.new_pin("4321").unwrap();
    assert_eq!(
        sealed,
        hex("4280e14aac4fcbf02dd079985f0c0ffc9ea7d5f9c173fd1a4c843826f7590cb3\
             c2d080c6923e2fe6d7a52c31ea1309d3fcca3dedae8a2ef14b6330cafc79339e")
    );
    let proven = [sealed, shared.pin_hash("1234").unwrap()].concat();
    assert_eq!(shared.prove(&proven), hex("fb97e92f3724d7c85e001d7f93e6490a"));
}

#[test]
fn the_second_protocol_has_a_key_for_each_purpose() {
    let shared = agreed(Protocol::Two);
    let proof = "65ef955dd8cfcacab489ad582d64b872299cec1970aeffb10c90b9d9f4b4f1a7";
    let encryption = "46cc03964825ccbaf159fde1958b2063871bd5b66ecf28972eaac583214a22d8";
    assert_eq!(shared.proof.to_vec(), hex(proof));
    assert_eq!(shared.encryption.to_vec(), hex(encryption));
    let sealed = hex("63cc7ad7f0f54fb56b9bf52b80a8cef2f95a8b45f5dcb51ee9e833a16f01b260");
    assert_eq!(*shared.decrypt(&sealed).unwrap(), (0..16).collect::<Vec<u8>>());
    assert_eq!(
        shared.prove(b"message"),
        hex("455be5ded7cc07560ff3fb590cb53ddc8a6bfd4350337e4eb479c5373be59161")
    );

    // A new IV each time, so the same bytes never look the same twice.
    let (once, again) = (shared.encrypt(&[7; 32]).unwrap(), shared.encrypt(&[7; 32]).unwrap());
    assert_ne!(once, again);
    assert_eq!(*shared.decrypt(&again).unwrap(), [7; 32]);
}

#[test]
fn what_no_key_may_send_is_refused() {
    let off_the_curve = Point { x: [1; 32], y: [2; 32] };
    assert!(matches!(Shared::agree(Protocol::Two, &off_the_curve), Err(Error::Answer)));
    for (protocol, lengths) in [(Protocol::One, [0, 15, 48]), (Protocol::Two, [0, 15, 32])] {
        let shared = agreed(protocol);
        for length in lengths {
            let refused = shared.token(&vec![0; length]);
            assert!(matches!(refused, Err(Error::Answer)), "{protocol:?} {length}");
        }
    }
    let shared = agreed(Protocol::Two);
    for pin in ["123", "12\u{0}4", &"1".repeat(64)] {
        assert!(matches!(shared.new_pin(pin), Err(Error::PinLength)), "{}", pin.len());
    }
}
