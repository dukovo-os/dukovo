<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Settings files Dukovo knows

The Text editor knows these settings files. In each it says what a key is
for when you rest on it, offers the values a key takes, and marks what is
wrong as you type. `sshd_config` and a service's file are also checked by
their programs before they are saved. After a save the editor says when the
change counts, and gives the command to copy where one is needed.

A `*` stands for one name, `~` for your home folder, and `bundle.toml` is
the file of that name in any folder. Each file has its manual page: `man`
and the name before the brackets.

| File | Manual | What it sets | When a change counts |
| --- | --- | --- | --- |
| `/system/settings/spark/services/*.toml` | service.toml(5) | A service | Once the service is started again |
| `/system/settings/sysupdate/updates.toml` | updates.toml(5) | How updates are installed | At the next round of checks |
| `/system/settings/shares.toml` | shares.toml(5) | What is shared on the network | By itself |
| `/system/settings/session.toml` | session.toml(5) | Signing in, locking and power | Once sessiond is started again, which locks every session |
| `/system/settings/windowd.json` | windowd.json(5) | Screens, look, pointer and keyboard, for everyone | By itself |
| `~/.config/windowd.json` | windowd.json(5) | The same, for one person | By itself |
| `/system/settings/backup/*.toml` | backup.toml(5) | A backup destination | At the next round, within an hour |
| `/system/settings/jobs.toml` | authd(8) | Jobs while their owner is signed out | From the next job on |
| `/system/settings/admin.toml` | admin.toml(5) | Signing in to the web console | Within 30 seconds; a new port or certificate once admind is started again |
| `/system/settings/alerts.toml` | alerts.toml(5) | Where alerts are sent | Once alertd is reloaded |
| `/system/settings/blocking.toml` | blocking.toml(5) | Blocking addresses that guess passwords | By itself |
| `/system/settings/logforward.toml` | logforward.toml(5) | Where the log is sent | Once logforward is reloaded |
| `/system/settings/metrics.toml` | metrics.toml(5) | Metrics and early warnings | Once metricsd is reloaded |
| `/system/settings/report.toml` | report.toml(5) | Where reports are sent | Once reportd is started again |
| `/system/settings/snap.toml` | snap.toml(5) | Snapshots | At the next round, within an hour |
| `/system/settings/tune.toml` | tune(8) | The performance profile | Once the tune service is started again |
| `/system/settings/nukesh/settings.toml` | settings.toml(5) | The shell, for everyone | In the next shell |
| `~/.config/nukesh/settings.toml` | settings.toml(5) | The shell, for one person | In the next shell |
| `/system/settings/desktop.json` | desktop.json(5) | The desktop, for everyone | By itself |
| `~/.config/desktop.json` | desktop.json(5) | The desktop, for one person | By itself |
| `/system/settings/files.json` | files.json(5) | Files and drives, for everyone | By itself |
| `~/.config/files.json` | files.json(5) | Files, for one person | By itself |
| `bundle.toml` | bundle.toml(5) | What an app says of itself | At the next build |
| `/system/settings/ssh/sshd_config` | sshd_config(5) | Signing in over SSH | Once sshd is reloaded |
