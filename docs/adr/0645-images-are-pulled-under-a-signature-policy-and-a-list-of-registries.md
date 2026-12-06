<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0645. Images are pulled under a signature policy and a list of registries

- Status: Accepted
- Date: 2026-12-05

## Context

An image is code the machine is about to run, from a registry that anyone
may push to. A person who pulls `nginx` trusts the registry that name
resolves to, the name's owner and the network between. Podman's libraries
(containers/image and containers/common) have the means to say what may be
pulled: a policy file that states, for each registry, repository or
transport, whether an image is accepted as it is, refused, or accepted only
with a signature that a named key made (a GPG key, or a sigstore key or
certificate), and a registries file that says which registries a name
without one is searched in and what a short name stands for.

Those files are read from a person's `~/.config/containers`, the machine's
`/etc/containers` and the place the program's own package keeps them. On
Dukovo the bundle of a person's Podman is in their own `applications`
folder (ADR 0223), so the third place is found from the program's path
(ADR 0641), and `/etc/containers` is a link to `/system/settings/containers`
(ADR 0113), which the administrator owns.

Signature checks have two paths. The GPG one is C in a default Podman
build (gpgme); the sigstore one is Go. Dukovo ships no gpgme, and a Podman
that could not check a GPG signature would refuse a policy that asks for
one.

## Decision

- **The policy is Podman's libraries' own, with their default file**:
  `policy.json` in the bundle's `share/containers` is containers/image's
  `default-policy.json`, which accepts every image (`insecureAcceptAnything`)
  and has the same entry for a Docker daemon's transport, so that a machine
  pulls what a person asks and refuses nothing until its administrator adds
  a rule. The rules are the administrator's, or a person's in their own
  folder: `podman image trust set` writes `signedBy` (a GPG key) and
  `sigstoreSigned` (a sigstore key) requirements, and `reject`, for a
  registry or a repository, and the file can be edited by hand. A
  requirement may also say what identity the signature must claim for the
  image (`signedIdentity`). The first file found of a person's, the
  machine's and the bundle's is the policy.
- **Both ways of checking a signature work without C.** The build has the
  tag `containers_image_openpgp`, so GPG signatures are checked by Go's
  OpenPGP code, and sigstore signatures by containers/image's own Go. The
  man page of the policy, containers-policy.json(5), and the pages of the
  registries and signature files come with the bundle.
- **The registries are the list the bundle ships**: `registries.conf` says
  `unqualified-search-registries = ["docker.io"]` and `short-name-mode =
  "enforcing"`, so that a name with no registry is searched on Docker Hub
  alone, which leaves no ambiguity to ask about, and a short name that
  matches one of the aliases is the full name they give. The aliases are
  containers/shortnames' list as it stood when the port was made
  (`registries.conf.d/00-shortnames.conf`, Apache-2.0, credited), such as
  `alpine` for `docker.io/library/alpine` and `fedora` for
  `registry.fedoraproject.org/fedora`. A person or an administrator adds a
  registry, a mirror, a blocked registry or an alias in their own file,
  or a file of the drop-in folder.
- **A service names its image in full** (ADR 0646): a short name's
  resolution can ask a question, which no service can answer.

## Consequences

- A person on a fresh machine pulls any image from any registry, as with
  any Podman, and the first rule an administrator adds, for example
  `podman image trust set -t sigstoreSigned --pubkeysfile KEY registry.example.com/team`
  and a default of `reject`, makes the machine pull only images that key
  signed from that place.
- A signature is read from the registry that serves the image: the
  signatures of the image's own repository (sigstore attachments) or a
  lookaside server named in a `registries.d` file.
- Docker Hub is the only registry a bare name is searched in; a second one
  in the list makes an unaliased short name ask, and refuse when there is
  no terminal.
- The shortnames list is a copy; a newer Podman release brings a newer
  copy with it when the port is moved.
- The policy and the registries' files are checked by their loaders at each
  run: a file with a syntax error stops every pull and says which file.
- **Not yet:** no boot test checks a signature. A `podman load` of an
  `oci-archive` carries none, so a signed pull needs a registry or a
  signature store; `docs/deferred.md` has the row. The policy's default
  file and the short-name list are what the boot cases run with.
