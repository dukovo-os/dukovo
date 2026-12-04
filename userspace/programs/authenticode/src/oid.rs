// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The object identifiers this crate writes and looks for, each as the
//! content of its DER `OBJECT IDENTIFIER`, with its dotted form above it.
//! A test encodes each dotted form and compares.

/// 2.16.840.1.101.3.4.2.1, SHA-256.
pub(crate) const SHA256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
/// 1.2.840.113549.1.1.1, an RSA key, and a PKCS #1 v1.5 signature in
/// PKCS #7's signer information.
pub(crate) const RSA_ENCRYPTION: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
/// 1.2.840.113549.1.1.11, a PKCS #1 v1.5 signature over SHA-256, as a
/// certificate is signed.
pub(crate) const SHA256_WITH_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b];
/// 1.2.840.113549.1.7.1, PKCS #7's plain data.
pub(crate) const DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x01];
/// 1.2.840.113549.1.7.2, PKCS #7's signed data.
pub(crate) const SIGNED_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x02];
/// 1.2.840.113549.1.9.3, the signed attribute that names the content's
/// type.
pub(crate) const CONTENT_TYPE: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x03];
/// 1.2.840.113549.1.9.4, the signed attribute that holds the content's
/// digest.
pub(crate) const MESSAGE_DIGEST: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x04];
/// 1.3.6.1.4.1.311.2.1.4, Authenticode's `SpcIndirectDataContent`.
pub(crate) const SPC_INDIRECT_DATA: &[u8] =
    &[0x2b, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x01, 0x04];
/// 1.3.6.1.4.1.311.2.1.12, Authenticode's `SpcSpOpusInfo`, the program's
/// name and address, which Dukovo leaves empty.
pub(crate) const SPC_SP_OPUS_INFO: &[u8] =
    &[0x2b, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x01, 0x0c];
/// 1.3.6.1.4.1.311.2.1.15, Authenticode's `SpcPeImageData`: what is
/// signed is a PE file.
pub(crate) const SPC_PE_IMAGE_DATA: &[u8] =
    &[0x2b, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x01, 0x0f];
/// 2.5.4.3, a name's common name.
pub(crate) const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
/// 2.5.29.14, the subject key identifier extension.
pub(crate) const SUBJECT_KEY_ID: &[u8] = &[0x55, 0x1d, 0x0e];
/// 2.5.29.15, the key usage extension.
pub(crate) const KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x0f];
/// 2.5.29.19, the basic constraints extension.
pub(crate) const BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13];
/// 2.5.29.35, the authority key identifier extension.
pub(crate) const AUTHORITY_KEY_ID: &[u8] = &[0x55, 0x1d, 0x23];
/// 2.5.29.37, the extended key usage extension.
pub(crate) const EXTENDED_KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x25];
/// 1.3.6.1.5.5.7.3.3, the extended key usage of a key that signs code.
pub(crate) const CODE_SIGNING: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x03];

#[cfg(test)]
mod tests {
    use super::*;

    /// The content of the `OBJECT IDENTIFIER` whose dotted form is
    /// `dotted`: the first two arcs in one byte, then each arc in base 128,
    /// the high bit set on every byte but its last.
    fn encode(dotted: &str) -> Vec<u8> {
        let arcs: Vec<u64> = dotted.split('.').map(|arc| arc.parse().unwrap()).collect();
        let mut out = vec![u8::try_from(arcs[0] * 40 + arcs[1]).unwrap()];
        for &arc in &arcs[2..] {
            let mut digits = vec![(arc & 0x7f) as u8];
            let mut rest = arc >> 7;
            while rest != 0 {
                digits.push(0x80 | (rest & 0x7f) as u8);
                rest >>= 7;
            }
            out.extend(digits.iter().rev());
        }
        out
    }

    #[test]
    fn each_identifier_is_its_dotted_form() {
        for (bytes, dotted) in [
            (SHA256, "2.16.840.1.101.3.4.2.1"),
            (RSA_ENCRYPTION, "1.2.840.113549.1.1.1"),
            (SHA256_WITH_RSA, "1.2.840.113549.1.1.11"),
            (DATA, "1.2.840.113549.1.7.1"),
            (SIGNED_DATA, "1.2.840.113549.1.7.2"),
            (CONTENT_TYPE, "1.2.840.113549.1.9.3"),
            (MESSAGE_DIGEST, "1.2.840.113549.1.9.4"),
            (SPC_INDIRECT_DATA, "1.3.6.1.4.1.311.2.1.4"),
            (SPC_SP_OPUS_INFO, "1.3.6.1.4.1.311.2.1.12"),
            (SPC_PE_IMAGE_DATA, "1.3.6.1.4.1.311.2.1.15"),
            (COMMON_NAME, "2.5.4.3"),
            (SUBJECT_KEY_ID, "2.5.29.14"),
            (KEY_USAGE, "2.5.29.15"),
            (BASIC_CONSTRAINTS, "2.5.29.19"),
            (AUTHORITY_KEY_ID, "2.5.29.35"),
            (EXTENDED_KEY_USAGE, "2.5.29.37"),
            (CODE_SIGNING, "1.3.6.1.5.5.7.3.3"),
        ] {
            assert_eq!(bytes, encode(dotted), "{dotted}");
        }
    }
}
