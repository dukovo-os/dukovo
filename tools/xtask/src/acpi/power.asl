/*
 * SPDX-FileCopyrightText: 2026 The Dukovo contributors
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 *
 * The SSDT the `acpi-power` boot test gives QEMU (-acpitable), which has
 * no battery, AC adapter, lid or power button of the namespace of its
 * own: a battery three quarters full, an adapter, a lid, a power button,
 * and a video bus with a panel on QEMU's own graphics device. power.aml
 * is made from it by ACPICA's compiler (20230628 makes the committed
 * file byte for byte):
 *
 *     iasl -p power power.asl
 *
 * What each device answers is kept in a Name: the lid is open (LIDS is
 * 1), the adapter unplugged (ONLN is 0), so that the battery, with 36 Wh
 * left (LEFT), discharges at 9 W, and the panel's backlight is at 60 percent (BRLV). `\_SB.TEST`
 * has the methods a boot test runs through the kernel's test hook
 * (/kernel/test/acpi-method), each of which changes a Name and says so
 * with a Notify, as a laptop's embedded controller does:
 *
 *     LIDC, LIDO   the lid closes, opens (Notify 0x80 on LID0)
 *     ACON, ACOF   the adapter is plugged in, pulled (Notify 0x80 on ADP1;
 *                  the battery is not notified, as on much firmware)
 *     BATE         the battery is almost empty, at 2 percent (Notify 0x80
 *                  on BAT0)
 *     BRUP, BRDN   a brightness key (Notify 0x86, 0x87 on LCD0); the
 *                  level changes when the kernel writes it with _BCM
 *
 * The video bus is a Scope on the device QEMU names S08 for its graphics
 * card, 00:01.0 of the q35 machine the boot tests run: Device (S08) of
 * \_SB.PCI0 in QEMU 8.2's DSDT (`_ADR` 0x00010000).
 */
DefinitionBlock ("power.aml", "SSDT", 2, "DUKOVO", "POWER", 1)
{
    External (\_SB.PCI0.S08, DeviceObj)

    Scope (\_SB)
    {
        Device (BAT0)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Name (_UID, 1)
            Name (LEFT, 36000)

            Method (_STA)
            {
                Return (0x1F)
            }

            Method (_BIX)
            {
                Return (Package ()
                {
                    1, 0, 50000, 48000, 1, 11400, 5000, 2000, 42, 95000,
                    0xFFFFFFFF, 0xFFFFFFFF, 0xFFFFFFFF, 0xFFFFFFFF, 10, 10,
                    "DUKOVO TEST", "0042", "LION", "Dukovo", 1
                })
            }

            Method (_BST, 0, Serialized)
            {
                Name (STAT, Package () { 1, 9000, 0, 12100 })
                Store (LEFT, Index (STAT, 2))
                If (\_SB.ADP1.ONLN)
                {
                    Store (2, Index (STAT, 0))
                }

                Return (STAT)
            }
        }

        Device (ADP1)
        {
            Name (_HID, "ACPI0003")
            Name (ONLN, 0)

            Method (_PSR)
            {
                Return (ONLN)
            }
        }

        Device (LID0)
        {
            Name (_HID, EisaId ("PNP0C0D"))
            Name (LIDS, 1)

            Method (_LID)
            {
                Return (LIDS)
            }
        }

        Device (PWRB)
        {
            Name (_HID, EisaId ("PNP0C0C"))
        }

        Device (TEST)
        {
            Name (_HID, "DUKV0003")

            Method (LIDC)
            {
                Store (0, \_SB.LID0.LIDS)
                Notify (\_SB.LID0, 0x80)
            }

            Method (LIDO)
            {
                Store (1, \_SB.LID0.LIDS)
                Notify (\_SB.LID0, 0x80)
            }

            Method (ACON)
            {
                Store (1, \_SB.ADP1.ONLN)
                Notify (\_SB.ADP1, 0x80)
            }

            Method (ACOF)
            {
                Store (0, \_SB.ADP1.ONLN)
                Notify (\_SB.ADP1, 0x80)
            }

            Method (BATE)
            {
                Store (960, \_SB.BAT0.LEFT)
                Notify (\_SB.BAT0, 0x80)
            }

            Method (BRUP)
            {
                Notify (\_SB.PCI0.S08.LCD0, 0x86)
            }

            Method (BRDN)
            {
                Notify (\_SB.PCI0.S08.LCD0, 0x87)
            }
        }
    }

    Scope (\_SB.PCI0.S08)
    {
        Name (DOSV, 0)

        Method (_DOS, 1)
        {
            Store (Arg0, DOSV)
        }

        Method (_DOD)
        {
            Return (Package () { 0x80000100 })
        }

        Device (LCD0)
        {
            Name (_ADR, 0x0100)
            Name (BRLV, 60)

            Method (_BCL)
            {
                Return (Package () { 80, 40, 30, 10, 20, 20, 40, 60, 80, 100 })
            }

            Method (_BCM, 1)
            {
                Store (Arg0, BRLV)
            }

            Method (_BQC)
            {
                Return (BRLV)
            }
        }
    }
}
