<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

Section: In every image
| [aes](https://github.com/RustCrypto/block-ciphers) 0.9.3, [argon2](https://github.com/RustCrypto/password-hashes) 0.6.0, [pbkdf2](https://github.com/RustCrypto/password-hashes) 0.13.0, [hmac](https://github.com/RustCrypto/MACs) 0.13.0, [sha1](https://github.com/RustCrypto/hashes) 0.11.0, [sha2](https://github.com/RustCrypto/hashes) 0.11.1 and [p256](https://github.com/RustCrypto/elliptic-curves) 0.14.0 by the RustCrypto developers, and [rayon](https://github.com/rayon-rs/rayon) 1 by Niko Matsakis and Josh Stone, from crates.io | Encrypted volumes and the TPM: the keys of a LUKS volume's keyslots, derived from a passphrase, in unlock(8) and encrypt(8), and the encrypted and checked conversation with the TPM of the `tpm2` crate ([ADR 0975](docs/adr/0975-encrypted-volumes-are-luks2-with-our-own-code.md)) | MIT OR Apache-2.0 |
