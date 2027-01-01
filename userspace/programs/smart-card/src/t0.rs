// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! T=0 through a reader that exchanges TPDUs (ISO 7816-3 section 12.2). The
//! reader handles the procedure bytes; what is left is to shape each command
//! as one TPDU. The card's `61xx` and `6Cxx` are answered by
//! [`crate::apdu::transmit`], which all protocols share.

use zeroize::Zeroizing;

use crate::Error;

/// The TPDU that carries the short command `command`: a header of five bytes,
/// then the data, if any goes to the card.
///
/// # Errors
///
/// [`Error::Input`] for bytes that are no short command.
pub fn tpdu(command: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
    let data = command.get(4).map_or(0, |&length| usize::from(length));
    let length = match command.len() {
        // Case 1 has no P3, which is then 0.
        4 | 5 => command.len(),
        // Case 3, and case 4, whose Le does not go: the card says 61xx.
        whole if data > 0 && (whole == 5 + data || whole == 6 + data) => 5 + data,
        _ => return Err(Error::Input("an extended command over T=0")),
    };
    let mut tpdu = Zeroizing::new(command[..length].to_vec());
    tpdu.resize(length.max(5), 0);
    Ok(tpdu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_cases_become_one_tpdu_each() {
        assert_eq!(*tpdu(&[0, 1, 2, 3]).unwrap(), [0, 1, 2, 3, 0]);
        assert_eq!(*tpdu(&[0, 1, 2, 3, 8]).unwrap(), [0, 1, 2, 3, 8]);
        assert_eq!(*tpdu(&[0, 1, 2, 3, 2, 9, 9]).unwrap(), [0, 1, 2, 3, 2, 9, 9]);
        assert_eq!(*tpdu(&[0, 1, 2, 3, 2, 9, 9, 0]).unwrap(), [0, 1, 2, 3, 2, 9, 9]);
        assert!(tpdu(&[0, 1, 2]).is_err());
        assert!(tpdu(&[0, 1, 2, 3, 0, 0, 1]).is_err());
        assert!(tpdu(&[0, 1, 2, 3, 9, 1]).is_err());
    }
}
