# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# How much power a laptop draws from its battery, on Windows: measure.sh's
# runs, counted the same way and written in the same form, so that
# compare.sh puts them side by side. README.md says how the laptop is set
# up first.
#
#   powershell -ExecutionPolicy Bypass -File measure.ps1 idle MINUTES
#   powershell -ExecutionPolicy Bypass -File measure.ps1 asleep MINUTES
#
# It needs an administrator's window, and the PowerShell 5.1 every Windows
# has. The result is kept in the working folder as RUN-Windows-START.txt,
# START being the day and the time.

param(
    [Parameter(Mandatory)] [ValidateSet('idle', 'asleep')] [string] $Run,
    [Parameter(Mandatory)] [ValidateRange(1, 1440)] [int] $Minutes
)

$ErrorActionPreference = 'Stop'

Add-Type -Namespace Battery -Name Native -MemberDefinition @'
[DllImport("kernel32.dll")]
public static extern uint SetThreadExecutionState(uint flags);
[DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
public static extern IntPtr CreateWaitableTimerW(IntPtr attributes, bool manual, string name);
[DllImport("kernel32.dll", SetLastError = true)]
public static extern bool SetWaitableTimer(IntPtr timer, ref long due, int period, IntPtr routine, IntPtr argument, bool resume);
[DllImport("kernel32.dll")]
public static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);
[DllImport("powrprof.dll", SetLastError = true)]
public static extern bool SetSuspendState(bool hibernate, bool force, bool noWakeEvents);
[DllImport("powrprof.dll")]
public static extern bool GetPwrCapabilities(byte[] capabilities);
[DllImport("user32.dll")]
public static extern bool PostMessageW(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
'@

# The battery as its driver says it, in mWh.
function Get-Battery {
    $status = @(Get-CimInstance -Namespace root/wmi -ClassName BatteryStatus)
    if ($status.Count -eq 0) { throw 'this machine has no battery' }
    if ($status.Count -gt 1) { throw 'this laptop has two batteries, which it uses in turn' }
    $status[0]
}

function Get-Brightness {
    $panel = Get-CimInstance -Namespace root/wmi -ClassName WmiMonitorBrightness -ErrorAction SilentlyContinue
    if ($panel) { @($panel)[0].CurrentBrightness } else { 'none' }
}

# Whether Windows sleeps to idle on this laptop (Modern Standby), as its
# firmware offers no S3, the sixth of the capabilities.
function Test-ModernStandby {
    $capabilities = New-Object byte[] 128
    if (-not [Battery.Native]::GetPwrCapabilities($capabilities)) { throw 'cannot ask how the laptop sleeps' }
    $capabilities[5] -eq 0
}

# Sleeps until the clock says $End, or something else wakes the laptop.
function Invoke-Nap([datetime] $End) {
    $timer = [Battery.Native]::CreateWaitableTimerW([IntPtr]::Zero, $true, $null)
    $due = $End.ToFileTimeUtc()
    if (-not [Battery.Native]::SetWaitableTimer($timer, [ref] $due, 0, [IntPtr]::Zero, [IntPtr]::Zero, $true)) {
        throw 'cannot set the timer that wakes the laptop'
    }
    if ($script:Modern) {
        # The laptop sleeps to idle once its screen is off (SC_MONITORPOWER).
        [void][Battery.Native]::PostMessageW([IntPtr] 0xFFFF, 0x0112, [IntPtr] 0xF170, [IntPtr] 2)
        [void][Battery.Native]::WaitForSingleObject($timer, [uint32]::MaxValue)
    } elseif (-not [Battery.Native]::SetSuspendState($false, $false, $false)) {
        throw 'Windows did not go to sleep'
    }
}

$battery = Get-Battery
if ($battery.PowerOnline) { throw 'unplug the laptop first' }
$full = (Get-CimInstance -Namespace root/wmi -ClassName BatteryFullChargedCapacity).FullChargedCapacity
$charged = [math]::Floor($battery.RemainingCapacity * 100 / $full)
if ($charged -gt 95 -or $charged -lt 30) {
    throw "the battery is at $charged%: start between 30% and 95%"
}

$script:Modern = Test-ModernStandby
$light = Get-Brightness
$first = $battery.RemainingCapacity
$begun = [datetime]::UtcNow
$start = Get-Date -Format 'yyyyMMdd-HHmm'
$end = $begun.AddMinutes($Minutes)
$naps = 0
if ($Run -eq 'idle') {
    # The screen and the system stay on until this script ends
    # (ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED).
    [void][Battery.Native]::SetThreadExecutionState([uint32] 2147483651)
}
while (($left = ($end - [datetime]::UtcNow).TotalSeconds) -gt 0) {
    if ($Run -eq 'asleep') {
        Invoke-Nap $end
        $naps++
        if ($naps -gt 100) { throw 'the laptop does not stay asleep' }
    } else {
        Start-Sleep -Seconds ([math]::Min([math]::Ceiling($left), 60))
        if ((Get-Brightness) -ne $light) { throw "the screen's brightness changed on the way" }
    }
    if ((Get-Battery).PowerOnline) { throw 'the laptop was plugged in on the way' }
}
$took = [math]::Round(([datetime]::UtcNow - $begun).TotalSeconds)
$used = $first - (Get-Battery).RemainingCapacity
if ($used -le 0) { throw 'the battery says it gave nothing: measure for longer' }

$computer = Get-CimInstance Win32_ComputerSystem
$lines = @(
    "run = $Run"
    "system = $((Get-CimInstance Win32_OperatingSystem).Caption -replace '^Microsoft ', '')"
    "machine = $($computer.Manufacturer) $($computer.Model)"
    "seconds = $took"
    "used_mwh = $used"
    "full_mwh = $full"
    "naps = $naps"
)
Set-Content -Path "$Run-Windows-$start.txt" -Value $lines -Encoding ascii
$lines
