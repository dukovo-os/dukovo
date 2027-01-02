radix-tpm(4) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

radix-tpm - the TPM 2.0, the machine's security chip

# DESCRIPTION

A TPM (Trusted Platform Module) keeps keys that never leave it, holds the
measurements of what the machine started, and has a generator of random
numbers. The Radix kernel drives a TPM 2.0 through the FIFO interface (TIS)
of discrete chips or the command response buffer (CRB) of firmware TPMs,
such as Intel's PTT and AMD's fTPM (ADR 0972).

The kernel finds the TPM once at boot through the ACPI table _TPM2_, whose
start method may be the FIFO interface, the command response buffer, or
either with an ACPI method (_\_DSM_ of the device _MSFT0101_). A TPM that
the firmware did not start is started. The kernel mixes 32 bytes from it
into its random numbers, counting no entropy for them, and logs one line:

```
TPM: INTC 2.0, firmware 403.1.0.0, CRB at 0xFED40040
```

A TPM 1.2 is left alone, with the line *TPM: version 1.2, which Dukovo does
not use*. A TPM that does not answer is a warning that says why. A machine
with no TPM has no line, no device and no _/kernel/tpm_.

At power-off and restart, once the programs are gone, the kernel sends
Shutdown, so that the TPM does not count an unclean stop toward its
lockout. Suspend-to-idle keeps the TPM powered.

The flag *tpm=off* (*dukovo-boot*(7)) leaves the TPM alone.

# THE DEVICE

_/devices/tpm0_ (_/dev/tpm0_ through the link) is root's alone (mode 0600).
It takes and gives the bytes of the TPM 2.0 library specification, as
Linux's _/dev/tpm0_ does, so tpm2-tools work unchanged.

*write*(2)
	Takes one whole command, of 10 to 4096 bytes, whose size field is the
	write's length (else *EINVAL*), sends it and waits for the answer. An
	answer not yet read is dropped.

*read*(2)
	Gives the answer, in pieces if the buffer is short; what is read is
	wiped from the kernel. With no answer it gives 0 bytes.

*poll*(2)
	Finds the file readable while an answer waits.

The first open file to write holds the TPM until it is closed; a write
through another fails with *EBUSY*. There is no service that shares the TPM:
each program that uses it empties it of what the last one left, does its
work and closes (ADR 0972).

A command may run for two minutes, as making an RSA key can; then the
kernel cancels it and the write fails with *ETIMEDOUT*. A TPM that fails
the exchange gives *EIO*, and the log says why. A signal does not end the
wait: the chip takes nothing else until it has answered.

# FILES

_/kernel/tpm/_ (*radix-sysfs*(5)) says what TPM there is and whether a
program holds it, and gives root the firmware's event log of the start.

# SEE ALSO

*dukovo-boot*(7), *radix-files*(7), *radix-sysfs*(5)
