/*
 * SPDX-FileCopyrightText: 2026 The Dukovo contributors
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 *
 * The DSDT of the simulated machine the crate's tests run uACPI on
 * (src/tests.rs). dsdt.aml is made from it by ACPICA's compiler:
 *
 *     iasl -p dsdt dsdt.asl
 *
 * Its methods write what they did to I/O ports the test reads back. Its
 * embedded controller keeps a battery, an AC adapter and a lid; its GPIO
 * controller has events; its I2C controller is a PCI function, with a
 * touchpad on it. Its processors, a legacy Processor object and a
 * processor device, list idle and performance states, and take what the
 * kernel tells them through _OSC and _PDC. Its VM Generation IDs are
 * those of several hosts.
 */
DefinitionBlock ("dsdt.aml", "DSDT", 2, "DUKOVO", "TESTDSDT", 1)
{
    OperationRegion (DBG, SystemIO, 0x700, 4)
    Field (DBG, ByteAcc, NoLock, Preserve)
    {
        INIT, 8,    // _INI writes 0x42
        PTS, 8,     // _PTS writes the sleep state
        GPE, 8,     // _L00 counts its runs
        EVT, 8,     // GPI0's event methods write the pin
    }

    Name (_S5, Package () { 5, 5, 0, 0 })

    Method (_PTS, 1)
    {
        PTS = Arg0
    }

    Mutex (MTX0, 0)

    Scope (_GPE)
    {
        Method (_L00)
        {
            GPE += 1
        }
    }

    Scope (_SB)
    {
        // The platform-wide _OSC grants only APEI support (bit 4); WHEA's
        // gives the buffer back as it came; any other UUID is refused
        // with "unrecognized UUID" (bit 2).
        Method (_OSC, 4, Serialized)
        {
            CreateDWordField (Arg3, 0, CDW1)
            If (Arg0 == ToUUID ("0811b06e-4a27-44f9-8d60-3cbbc22e7b48"))
            {
                CreateDWordField (Arg3, 4, CDW2)
                CDW2 &= 0x10
                Return (Arg3)
            }

            If (Arg0 == ToUUID ("ed855e0c-6c90-47bf-a62a-26de0fc5ad5c"))
            {
                Return (Arg3)
            }

            CDW1 |= 0x04
            Return (Arg3)
        }

        Device (DEV0)
        {
            Name (_HID, "DKV0001")

            Method (_STA)
            {
                Return (0x0F)
            }

            Method (_INI)
            {
                INIT = 0x42
            }
        }

        Device (PCI0)
        {
            Name (_HID, EisaId ("PNP0A08"))
            Name (_CID, EisaId ("PNP0A03"))
            Name (_BBN, 0)

            // The host bridge's function, 00:00.0.
            Device (HB00)
            {
                Name (_ADR, 0)

                OperationRegion (CFG, PCI_Config, 0, 0x100)
                Field (CFG, WordAcc, NoLock, Preserve)
                {
                    VID, 16,
                    DID, 16,
                }

                Method (VEND)
                {
                    Return (VID)
                }
            }
        }

        // The embedded controller, at Linux's usual ports, raising GPE 1.
        Device (EC0)
        {
            Name (_HID, EisaId ("PNP0C09"))
            Name (_GPE, 1)
            Name (_CRS, ResourceTemplate ()
            {
                IO (Decode16, 0x62, 0x62, 0, 1)
                IO (Decode16, 0x66, 0x66, 0, 1)
            })

            // _REG(3, 1) once the kernel serves its region.
            Name (REGD, 0)
            Method (_REG, 2)
            {
                If (Arg0 == 3)
                {
                    REGD = Arg1
                }
            }

            OperationRegion (ECR, EmbeddedControl, 0, 0x100)
            Field (ECR, ByteAcc, NoLock, Preserve)
            {
                Offset (0x10),
                ACON, 1,    // the AC adapter is plugged in
                LIDO, 1,    // the lid is open
                    , 6,
                BSTA, 8,    // the battery's state bits
                BRTE, 16,   // its rate
                BREM, 16,   // what it has left
                BVOL, 16,   // its voltage
            }

            Method (_Q01)
            {
                Notify (\_SB.BAT0, 0x80)
            }

            Method (_Q02)
            {
                Notify (\_SB.LID0, 0x80)
            }

            // Stops charging: a write through the controller.
            Method (STOP)
            {
                BSTA = 0
                Return (BSTA)
            }
        }

        Device (BAT0)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Name (_UID, 0)

            Method (_STA)
            {
                Return (0x1F)
            }

            Name (BIXP, Package ()
            {
                1, 0, 50000, 48000, 1, 11400, 5000, 2000, 42, 95000,
                0xFFFFFFFF, 0xFFFFFFFF, 0xFFFFFFFF, 0xFFFFFFFF, 10, 10,
                "TEST 0001", "1234", "LION", "DUKOVO", 1
            })

            Method (_BIX)
            {
                Return (BIXP)
            }

            Method (_BST, 0, Serialized)
            {
                Name (PKG, Package (4) { 0, 0, 0, 0 })
                PKG [0] = \_SB.EC0.BSTA
                PKG [1] = \_SB.EC0.BRTE
                PKG [2] = \_SB.EC0.BREM
                PKG [3] = \_SB.EC0.BVOL
                Return (PKG)
            }
        }

        Device (ADP1)
        {
            Name (_HID, "ACPI0003")

            Method (_PSR)
            {
                Return (\_SB.EC0.ACON)
            }
        }

        Device (LID0)
        {
            Name (_HID, EisaId ("PNP0C0D"))

            Method (_LID)
            {
                Return (\_SB.EC0.LIDO)
            }
        }

        // A GPIO controller whose pins' events the firmware takes: an
        // edge on pin 9 runs _E09, and pin 0x2A's level _EVT.
        Device (GPI0)
        {
            Name (_HID, "AMDI0030")
            Name (_CRS, ResourceTemplate ()
            {
                Interrupt (ResourceConsumer, Level, ActiveLow, Shared, ,, ) {7}
                Memory32Fixed (ReadWrite, 0xFED81500, 0x00000400)
            })
            Name (_AEI, ResourceTemplate ()
            {
                GpioInt (Edge, ActiveLow, Exclusive, PullNone, 0x0000,
                    "\\_SB.GPI0", 0x00, ResourceConsumer, ,) {9}
                GpioInt (Level, ActiveHigh, Exclusive, PullNone, 0x0000,
                    "\\_SB.GPI0", 0x00, ResourceConsumer, ,) {0x2A}
            })

            Method (_E09)
            {
                EVT = 9
            }

            Method (_EVT, 1)
            {
                EVT = Arg0
            }
        }

        // An I2C controller on a PCI bus, found by its _ADR, and the
        // devices on it: a touchpad, and one that is not there.
        Scope (PCI0)
        {
            Device (I2C1)
            {
                Name (_ADR, 0x00150001)
                Device (TPD0)
                {
                    Name (_HID, EisaId ("PNP0C50"))
                    Name (_CRS, ResourceTemplate ()
                    {
                        I2cSerialBusV2 (0x002C, ControllerInitiated, 400000,
                            AddressingMode7Bit, "\\_SB.PCI0.I2C1", 0x00,
                            ResourceConsumer, , Exclusive, )
                    })

                    // HID over I2C's: its HID descriptor's register.
                    Method (_DSM, 4, Serialized)
                    {
                        If (Arg0 == ToUUID ("3cdff6f7-4267-4555-ad05-b30a3d8938de"))
                        {
                            If ((Arg1 == 1) && (Arg2 == 1))
                            {
                                Return (0x20)
                            }
                        }

                        Return (Buffer (1) { 0 })
                    }
                }
                Device (TPD1)
                {
                    Name (_HID, "SYNA0000")
                    Method (_STA)
                    {
                        Return (0)
                    }
                }
            }
        }

        // A legacy processor, ID 3, and a processor device, UID 5, both
        // with the idle and performance states of an Intel processor:
        // C1 and C3 by MWAIT, C2 by a read of a port.
        Processor (CPU0, 3, 0x00001810, 6)
        {
            Name (_CST, Package ()
            {
                3,
                Package ()
                {
                    ResourceTemplate () { Register (FFixedHW, 1, 2, 0x00, 1) },
                    1, 1, 1000
                },
                Package ()
                {
                    ResourceTemplate () { Register (SystemIO, 8, 0, 0x814, 1) },
                    2, 100, 500
                },
                Package ()
                {
                    ResourceTemplate () { Register (FFixedHW, 1, 2, 0x20, 1) },
                    3, 87, 350
                }
            })

            Name (_PSS, Package ()
            {
                Package () { 2400, 35000, 10, 10, 0x1800, 0x1800 },
                Package () { 1800, 20000, 10, 10, 0x1200, 0x1200 },
                Package () { 800, 8000, 10, 10, 0x0800, 0x0800 }
            })

            Name (_PCT, Package ()
            {
                ResourceTemplate () { Register (FFixedHW, 64, 0, 0x199, 4) },
                ResourceTemplate () { Register (FFixedHW, 64, 0, 0x198, 4) }
            })

            Method (_PPC)
            {
                Return (1)
            }

            // The kernel's capabilities, kept, less the MWAIT for C2 and C3.
            Name (OSCB, Buffer (16) {})
            Method (_OSC, 4, Serialized)
            {
                OSCB = Arg3
                CreateDWordField (Arg3, 4, CAPS)
                CAPS &= 0xFFFFFDFF
                Return (Arg3)
            }

            Name (PDCB, Buffer (8) {})
            Method (_PDC, 1)
            {
                PDCB = Arg0
            }
        }

        Device (CPU1)
        {
            Name (_HID, "ACPI0007")
            Name (_UID, 5)

            Method (_CST)
            {
                Return (\_SB.CPU0._CST)
            }

            Method (_PSS)
            {
                Return (\_SB.CPU0._PSS)
            }

            Method (_PCT)
            {
                Return (\_SB.CPU0._PCT)
            }

            Method (_PPC)
            {
                Return (0)
            }

            Name (OSCB, Buffer (16) {})
            Method (_OSC, 4, Serialized)
            {
                OSCB = Arg3
                CreateDWordField (Arg3, 4, CAPS)
                CAPS &= 0xFFFFFDFF
                Return (Arg3)
            }

            Name (PDCB, Buffer (8) {})
            Method (_PDC, 1)
            {
                PDCB = Arg0
            }
        }

        // A processor device that is not there, found by its _CID.
        Device (CPU2)
        {
            Name (_HID, "DKV0002")
            Name (_CID, "ACPI0007")
            Name (_UID, 6)
            Method (_STA)
            {
                Return (0)
            }
        }

        // The VM Generation ID, as hosts name it: QEMU, whose method makes
        // the package of what the firmware wrote into VGIA; one that has
        // the _CID in capitals; and Hyper-V, with both of its _CIDs.
        Device (VGN0)
        {
            Name (_HID, "DKV0003")
            Name (_CID, "VM_Gen_Counter")
            Name (VGIA, 0x7F9EF000)
            Method (_STA)
            {
                If (VGIA == 0)
                {
                    Return (0)
                }

                Return (0x0F)
            }

            Method (ADDR, 0, Serialized)
            {
                Local0 = Package (2) {}
                Local0 [0] = VGIA + 0x28
                Local0 [1] = 0
                Return (Local0)
            }
        }

        Device (VGN1)
        {
            Name (_HID, "DKV0004")
            Name (_CID, "VM_GEN_COUNTER")
            Name (ADDR, Package () { 0x28, 0x12 })
        }

        Device (VGN2)
        {
            Name (_HID, "DKV0005")
            Name (_CID, Package () { "VMGENCTR", "VM_Gen_Counter" })
            Name (ADDR, Package () { 0xFFFFFFF8, 1 })
        }

        // One whose host has no number to show.
        Device (VGN3)
        {
            Name (_HID, "DKV0006")
            Name (_CID, "VMGENCTR")
            Name (_STA, 0)
            Name (ADDR, Package () { 0, 0 })
        }

        OperationRegion (MEM, SystemMemory, 0xFED00000, 0x10)
        Field (MEM, DWordAcc, NoLock, Preserve)
        {
            REG0, 32,
        }

        Method (MEMR)
        {
            Return (REG0)
        }

        // Takes a mutex ten times, which uACPI makes a semaphore of, and
        // sleeps a millisecond.
        Method (SUM, 0, Serialized)
        {
            Local0 = 0
            Local1 = 1
            While (Local1 <= 10)
            {
                Acquire (MTX0, 0xFFFF)
                Local0 += Local1
                Release (MTX0)
                Local1++
            }

            Sleep (1)
            Return (Local0)
        }
    }
}
