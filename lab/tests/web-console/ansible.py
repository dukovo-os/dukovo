#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

"""The lab PC's side of web-console/ansible (ADR 0515, ADR 0545).

    ansible.py MACHINE SSHPORT CONSOLEPORT [containers]

MACHINE is the machine's address, SSHPORT the lab PC's port that reaches
its SSH and CONSOLEPORT the port that reaches the console (9090), as
{machine}, {machine-port:22} and {machine-port:9090} give them. It runs in
the test's own folder.

It makes an API token for every scope with `admin token add` (token.sh),
asks the console for the list of actions and, for each action, for the
Ansible task that POST /api/1/show gives for the action's first good
example. Each task is run by ansible-playbook, in a play of its own, with
the pinned ansible-core and the pinned collection dukovo.system that
tests/system/ansible.sh sets up and runs it with, over SSH as the lab
account, and with sudo for a task that becomes root. Each task is run
twice in a row; before a change is run the first time, its undo is
done by its route, so that it has something to do. It says what it found,
a line each:

    pass 1: every task succeeded
    pass 2: every task succeeded
    reads reported no change
    changes with a module reported no change the second time
    commands reported changed both times
    state after each change is what its route leaves
    check mode agreed with Ansible on each change

A change of the services is a task of the collection's module, which reads
what is there and does nothing when it is as asked, so the second run
reports no change; a restart is the one that always does something, and is
said to be left out of that. A task of ansible.builtin.command cannot tell
whether it changed anything, so a change by it reports "changed" the
second time too, as the first. Before a change's first run and after its
second, POST /api/1/check is asked whether the change would change
anything: it must say true before the first run, and after the second
what the module reported, true for a restart and false for the others; a
change that is a command must not be said to change anything again, since
check mode reads the state, and it may say it cannot tell, unless it
compares nothing, as lab.long, which check mode says changes each time. A change whose
undo is itself with the same arguments, as console.reach's, finds nothing
to do from the start, so check mode must say false before it too; and one
that has no undo and compares something, as console.export or
power.cancel, starts from what the machine has, so check mode may say
before it that it cannot tell, or that it would change nothing; a module
must then report what check mode said.

The console's own reads run here as the commands they show: console.about
as `admin about --json`, console.notices as `admin notices --json` and
metrics.now as `metrics now --json`.

certificate.renew is not run: it makes the certificate the console serves
anew, and the API calls that follow would have to be made again with
another certificate. The boot test admin-actions renews it. Nor are the
RAID controllers' actions (NO_CONTROLLER), but for the storage.raid read,
since a lab machine has no controller. checks.last,
checks.run, lab.missing, metrics.usage, metrics.around, service.usage and
storage.usage are not run either, for the reasons at LEFT_ALONE.

Nor are the changes of the network's settings, the firewall's rules,
SSH's settings and who may reach the console (ADRs 0518 and 0562): each
is tried, and Spark undoes it unless it is kept, so it
has no state to begin from and come back to as this round's changes do,
and its keep and undo need a trial running. Their tasks are the commands
the console shows, which the boot test admin-trials runs, and the browser
tests web-console/networking and web-console/firewall try, keep and undo.

Nor are the snapshots', backups' and move's actions whose examples need
what only their own tests set up (SET_UP): a snapshot, a backup place on a
second disk, or the folder of another machine's backups. Their tasks are
the commands the console shows, which the boot tests admin-backups and
admin-move run, and the browser tests web-console/snapshots and
web-console/move use. The four that read what any machine has are run:
snapshots.list, backups.list, backups.ssh-key and move.find.

The same goes for the Accounts' and Your account's actions but the reads
of what any machine has, such as accounts.list, accounts.list-all,
accounts.last and account.show: the others, the read accounts.rules among
them, name the account lab-made, which only their own tests make, take a password, which a task reads from a variable of the
playbook that this test does not give, or change the keys, the name and
the password of the account this test signs in with. Their tasks are the
commands the console shows, which the boot test admin-accounts runs, and
the browser test web-console/accounts uses. The groups' changes are left out
the same way (SET_UP): their examples make, rename, fill and remove the group
lab-group, which a task that runs twice cannot do (the second `group add` is
ACC-111), and name the account lab-made, which only the boot test makes.
accounts.groups reads what any machine has and is run. So is the password
policy's change (SET_UP): its example turns the policy on and its undo off,
and the round ends with the example, which would leave the policy on for the
tests after this one, which set passwords of their own.
accounts.password-policy reads what any machine has and is run.

Nor are ssh.on and ssh.off, since Ansible's tasks run over SSH: ssh.off,
and the undo of ssh.on, stop sshd under them. Nor are the Security page's
changes whose examples need what only their tests set up: security.unblock
lifts the block of an address that a run of wrong sign-ins made, and
private.add and private.remove name the device lab-phone, which the undo
of private.add, run first, finds missing. The boot test admin-security
runs them all, and the browser test web-console/security uses them.

Nor are the Updates' and Apps' actions whose examples need the update
server or the catalog that only a boot test makes: an update to apply,
unstage or undo, a hold of the system (which asks the server for the release
to hold at), and an app to show, update, roll back, hold, let go or remove,
the sheet of an app to read and an app to install (SET_UP). Their tasks are the
commands the console shows, which the boot test admin-updates runs, and the
browser tests web-console/updates, web-console/apps and web-console/add-app
use. apps.search is run: it answers with what the catalogs it can read list.
The reads and the settings' changes of the Updates page
are run: they need no server, and updates.check answers with what it could not
reach.

Nor are the Databases' changes (SET_UP): they need PostgreSQL installed and on,
and a database to work on, which a lab machine has not, and databases.allow
and databases.deny make it listen on the network and restart; databases.restore
needs a copy of a database that a backup made as well. Their tasks are
the commands the console shows, which the boot test admin-websites runs, and
the browser test web-console/databases uses. databases.list and
databases.copies are run: they answer with what a machine without PostgreSQL
says.

Nor are the Websites' changes (SET_UP): websites.add, websites.https and
websites.remove need nginx installed and on, and a site to work on, which a
lab machine has not, and each restarts or reloads nginx. Their tasks are the
commands the console shows, which the boot test admin-websites runs, and the
browser test web-console/websites uses. websites.list, websites.check and
websites.plan are run: they answer with what a machine without nginx says.

Nor are the Certificates page's changes but its reads: certificate.get asks
Let's Encrypt for a certificate of names that are not this machine's,
certificate.add reads its certificate and key from variables of the
playbook that this test does not give, certificate.revoke,
certificate.remove and certificate.forget name the certificate shop, which
only the boot test admin-certificates makes, and machine.rename would rename
the lab machine, whose name its inventory and its console's certificate go by
(SET_UP).
console.certificate is tried, as the console's reach is (TRIED). Their tasks
are the commands the console shows, which the boot test admin-certificates
runs, and the browser test web-console/certificates uses.

Nor are the Alerts' changes but alerts.test: the email account
and a webhook are set up with a password, an address and a token that a
task reads from variables of the playbook that this test does not give,
a browser's subscription is one that only a browser makes, and the other
four take away or change a channel that a lab machine has not set up.
Their tasks are the commands the console shows, which the boot test
admin-alerts runs, and the browser test web-console/alerts uses (SET_UP).
alerts.list, alerts.channels and alerts.push-key read what any machine
has and are run, and so is alerts.test, which a machine with no channel
answers with an empty list of deliveries.

Nor is console.client-remove (SET_UP): its example removes the AI client
lab-read of lab-reader, which no lab machine has, and nothing
puts a client back, since adding one takes its owner's password. Its task
is the command the console shows, which that boot test runs, and the
browser test web-console/clients uses it on a client it lets in itself.
console.clients is run: it lists what any machine has, which may be none.

Nor are the changes that restart the machine, which GET /api/1/actions marks
`restarts`: a restart, a shut down and the search for a bad change would end
the round with the machine, and a shut down would leave it off. Their tasks
are the commands the console shows, followed for a restart and the search by
a wait for the machine to answer again; the boot tests admin-hardware and
admin-updates run their routes.

Nor are the memory test's two changes, hardware.memtest and
hardware.memtest-cancel, which ask for the test at the next start and take
the ask back: a machine that restarts afterwards would run the test, and a
lab machine may have none to run. Nor are the Report page's reports.redact,
reports.send, reports.retry and reports.delete, which need a draft, a report
sent to a reports server, or send what waits there (SET_UP). The boot tests
memory-test-start and admin-reports run them, and the browser tests
web-console/hardware and web-console/report use them. Nor is power.sleep,
which would put the lab machine to sleep under the round: the boot test
admin-hardware and web-console/hardware sleep for a minute. Nor are
hardware.profile-change and hardware.profile-text, which need the draft or
the profile that another call made, and hardware.profile-send and
hardware.profile-delete, which send a profile of the machine to a reports
server or take one off it. The boot test hardware-profile runs their command,
and web-console/hardware uses them. The Hardware page's other reads,
hardware.profiles and hardware.profile-draft among them, and reports.crashes,
reports.draft, reports.list and reports.status are run: any machine answers
them.

Nor are the containers' actions, `containers.*`, `containers-machine.*` and
the six of the services that run a container (CONTAINER_SERVICES): they need
Podman, containers and a network of their own. ansible.toml makes those
once this round is over and runs `ansible.py ... containers`, which tries
them alone, for the lab account's containers and for the machine's. A
change's task is ansible.builtin.command whose changed_when reads `changed`
from the command's answer, so it reports a change the first time and none
the second, except a restart. POST /api/1/check is not asked, since it says
that it does not know for these. run, remove, rename, pull and the changes
that make or remove a network, a volume, a secret, an image or a checkpoint
cannot be run twice (the second run finds the name taken or gone), and the
boot test admin-containers and the browser test web-console/containers run
them. Neither round runs search, which needs a registry, image-check and
image-flaws, which need the advisories, the prunes, checkpoint and restore,
or any of the six of the services, though each of these names this test as
its Ansible test. It says:

    containers: reads reported no change
    containers: changes reported no change the second time

Nor is storage.grow (ON_A_SECOND_DISK): its example grows vdb, a boot
test's second disk with room after its last partition, which a lab machine
has not, and a grow of the machine's own disk cannot be undone. The boot
test admin-storage runs its command, and web-console/storage grows the
lab's USB stick. storage.health asks after the machine's own disk
(`on_this_machine`): its example names vda, the boot tests' disk, and a lab
machine's disks are named by their controller, sda or nvme0n1.
"""

import os
import subprocess
import sys
import tempfile

from console import (
    HERE,
    PASSWORD_FILE,
    Console,
    Failure,
    address,
    make_token,
    put_back,
    remove_token,
    route,
    service_of_the_examples,
    service_state,
    without_lab_account,
)

# The tasks this test leaves alone, each with its reason: certificate.renew
# makes the machine's certificate anew; checks.last runs dukovo-check, which
# a machine has only once an update brings the checks, and lab.missing runs
# a command that no image has, so both end with a status other than 0;
# metrics.usage, metrics.around, service.usage and storage.usage end with 1
# on a machine that has run for less than the 10 minutes in which metricsd
# writes the history they read; checks.run runs dukovo-check, as checks.last does; the
# changes that are tried (TRIED) need a trial; ssh.on and ssh.off (UNDER)
# stop the sshd that Ansible's tasks come through; the actions of the
# Snapshots, Backups, Move, Accounts, Your account, Security, Updates, Apps,
# Hardware, Report, Databases, Websites, Alerts and AI clients pages whose
# examples need what only their tests set up, or that no machine can take
# back (SET_UP);
# the grow of a second disk (ON_A_SECOND_DISK); the actions on a disk in a bay (NO_BAY);
# and the actions on a RAID controller, which a lab machine has none of (NO_CONTROLLER).
TRIED = {
    "network.set", "network.keep", "network.undo",
    "firewall.add", "firewall.replace", "firewall.remove", "firewall.keep", "firewall.undo",
    "ssh.set", "ssh.keep", "ssh.undo", "console.keep", "console.undo",
    "console.certificate",
}
# The Ports and Bonds panels' changes make bonds and VLANs of cards a machine may not have, change what its
# cards say and do, or blink their lights: an example must never change a real machine's network.
LINKS = {
    "network.bond-add", "network.bond-set", "network.bond-remove", "network.vlan-add", "network.vlan-remove",
    "network.mtu", "network.lldp", "network.blink",
}
UNDER = {"ssh.on", "ssh.off"}
# The examples of these name the snapshot lab-before of /users, which
# snapshots.take makes after the reads have run and which has no undo to
# bring a second pass back to; files of lab-reader that a lab machine has
# not; the backup place lab, which backups.add makes in /volumes/vdb, the
# folder of a second disk that a lab machine has not (its undo is
# backups.remove, which the place must be there for); and a move from
# /volumes/LAB/dukovo-backup/lab-machine, which no machine has. A round, a
# check and a restore of a place, and a staged move, are tasks of minutes
# that write backups and the next start's places. snapshots.list,
# backups.list, backups.ssh-key and move.find read what any machine has, and
# are run.
# The examples of the Accounts' actions name the account lab-made, which
# accounts.add makes, accounts.rules's too, though it only reads; those that
# take a password need the variable that holds it; and those of Your account
# would change the name, the password and the keys of the account that
# Ansible signs in with. accounts.list, accounts.list-all, accounts.last and
# account.show read what any machine has, and are run.
# security.unblock needs an address that is blocked; private.add and
# private.remove a device lab-phone, which private.add's undo removes first.
# updates.apply, updates.unstage and updates.undo need a release on an update
# server, to stage, to unstage and to come back from; updates.hold and
# updates.unhold of the system ask the server which release to hold at, and
# updates.later puts off a release that is on offer;
# apps.show, apps.update, apps.update-all, apps.rollback, apps.hold,
# apps.unhold, apps.remove, apps.tonight and apps.not-tonight name an app of
# the test catalog, which a lab machine has not installed, and apps.tonight-all
# asks for the update of each such app; apps.sheet and apps.install name an app
# of the test catalog too, which no catalog a lab machine reads lists (the sheet
# is refused with APP-101, and the install has nothing to fetch).
# databases.add, databases.password, databases.allow, databases.deny,
# databases.remove and databases.restore need PostgreSQL installed and on, and
# a database to work on, which a lab machine has not; databases.restore needs
# a copy that a backup made of it too, and databases.allow and databases.deny
# make PostgreSQL listen on the network and restart.
# websites.add, websites.https and websites.remove need nginx installed and on
# and a site to work on, which a lab machine has not, and each reloads or
# restarts nginx.
# certificate.get asks Let's Encrypt for names that are not this machine's;
# certificate.add reads a certificate and its key from variables this test
# does not give; certificate.revoke, certificate.remove and
# certificate.forget name the certificate shop, which only admin-certificates
# makes; machine.rename would rename the lab machine.
# alerts.email, alerts.webhook-add and alerts.push-add take a password, an
# address and a token or a subscription, which a task reads from variables of
# the playbook that this test does not give, and each makes a channel that
# would try to deliver to a machine that is not there; alerts.email-remove,
# alerts.webhook-remove, alerts.push-remove and alerts.channel-about need the
# channel to be there, which a lab machine has not set up. alerts.list,
# alerts.channels, alerts.push-key and alerts.test read, or send to no
# channel, and are run.
# hardware.memtest and hardware.memtest-cancel ask for the memory test of the
# next start and take that back, and a lab machine that restarts after the
# round would run it, or has none to run; reports.redact needs a draft that
# only reports.draft's answer holds, reports.send and reports.retry send a
# person's report to a reports server, and reports.delete takes one off it,
# which none can take back. hardware.profile-change needs a draft and
# hardware.profile-text a profile that a test has sent, and
# hardware.profile-send and hardware.profile-delete send one of the machine to
# a reports server or take one off it.
# power.sleep puts the machine to sleep under the round.
# console.client-remove names the AI client lab-read of lab-reader, which no
# lab machine has, and a client that is removed is not put back.
SET_UP = {
    "snapshots.browse", "snapshots.browse-all", "snapshots.take", "snapshots.restore", "snapshots.restore-all",
    "backups.show", "backups.key", "backups.run", "backups.verify", "backups.add", "backups.remove", "backups.restore",
    "move.plan", "move.stage", "move.cancel",
    "accounts.show", "accounts.add", "accounts.set", "accounts.password", "accounts.disable", "accounts.enable",
    "accounts.remove", "accounts.key-add", "accounts.key-remove", "accounts.token-revoke", "accounts.steps-reset",
    "accounts.security-key-remove",
    "accounts.end", "accounts.screen-end", "accounts.add-managed", "accounts.manage", "accounts.unmanage", "accounts.rules",
    "accounts.rules-set",
    "accounts.answer", "accounts.group-add", "accounts.group-remove", "accounts.group-rename", "accounts.group-members",
    "accounts.password-policy-set",
    "account.name", "account.password", "account.key-add", "account.key-remove", "account.security-key-remove",
    "security.unblock", "private.add", "private.remove",
    "updates.apply", "updates.unstage", "updates.undo", "updates.hold", "updates.unhold", "updates.later",
    "apps.show", "apps.update", "apps.update-all", "apps.rollback", "apps.hold", "apps.unhold", "apps.remove",
    "apps.revoke", "apps.revoke-machine",
    "certificate.get", "certificate.add", "certificate.revoke", "certificate.remove", "certificate.forget",
    "machine.rename",
    "apps.tonight", "apps.tonight-all", "apps.not-tonight",
    "databases.add", "databases.password", "databases.allow", "databases.deny", "databases.remove",
    "databases.restore",
    "apps.sheet", "apps.install",
    "websites.add", "websites.https", "websites.remove",
    "alerts.email", "alerts.email-remove", "alerts.webhook-add", "alerts.webhook-remove",
    "alerts.push-add", "alerts.push-remove", "alerts.channel-about",
    "hardware.memtest", "hardware.memtest-cancel", "power.sleep",
    "reports.redact", "reports.send", "reports.retry", "reports.delete",
    "hardware.profile-change", "hardware.profile-text", "hardware.profile-send", "hardware.profile-delete",
    "console.client-remove",
    # They would encrypt the lab's disk, or need one that is.
    "encryption.encrypt", "encryption.cancel", "encryption.tpm-on", "encryption.tpm-off",
    "encryption.key-server-add", "encryption.key-server-remove", "encryption.security-key-remove",
    "encryption.recovery-key", "encryption.passphrase",
    # It would change how the lab's secrets are kept, and needs a TPM.
    "encryption.secrets-on",
}
# storage.grow's example grows vdb, a boot test's second disk with room after its last
# partition; a lab machine has no such disk, and a grow of its own cannot be undone.
ON_A_SECOND_DISK = {"storage.grow"}
# The actions on a RAID controller's volumes and disks: with no controller their commands fail.
NO_CONTROLLER = {
    "storage.raid-levels", "storage.raid-tests", "storage.raid-blink", "storage.raid-create", "storage.raid-delete",
    "storage.raid-set", "storage.raid-spare", "storage.raid-unspare", "storage.raid-disk", "storage.raid-remove",
    "storage.raid-patrol", "storage.raid-import", "storage.raid-clear", "storage.raid-test",
}
# The light and the removal of a disk in a bay: their example names vdb, which a lab machine has not.
NO_BAY = {"storage.disk-blink", "storage.disk-remove"}
# What asks or changes a management controller, which only a server has, and there the changes would be made:
# its address, its accounts, its log. web-console/server reads them on such a machine.
NO_BMC = {
    "hardware.bmc", "hardware.bmc-users", "hardware.bmc-fru", "hardware.bmc-power", "hardware.bmc-boot",
    "hardware.bmc-events", "hardware.bmc-events-clear", "hardware.bmc-address", "hardware.bmc-clock",
    "hardware.bmc-reset", "hardware.bmc-user-add", "hardware.bmc-user-password", "hardware.bmc-user-on",
    "hardware.bmc-user-off", "hardware.identify", "hardware.boot-next", "hardware.power-cap", "hardware.asset-tag",
}
LEFT_ALONE = {
    "certificate.renew", "checks.last", "checks.run", "lab.missing", "metrics.usage", "metrics.around", "service.usage",
    "storage.usage",
} | TRIED | UNDER | SET_UP | ON_A_SECOND_DISK | NO_CONTROLLER | NO_BAY | NO_BMC | LINKS
# The reads whose example names a disk of the boot tests, vda, which ask after this machine's own disk instead.
ON_THIS_MACHINE = {"storage.health"}


def always_changes(action):
    """Whether a change compares nothing, as GET /api/1/actions says.

    The console counts each run of such a change as a change, and check mode
    says each would change something, whatever the machine is like: a restart,
    a scrub, a trim of the log, and a lab build's lab.long, which runs its
    steps each time.
    """
    return action["changes"] and not action["compares"]


TOKEN_NAME = "lab-ansible"

# The actions on containers, which the round of their own tries.
CONTAINER_OWNERS = ("containers.", "containers-machine.")
CONTAINER_SERVICES = {
    "service.container", "service.container-flaws", "service.plan-container", "service.container-check", "service.add-container",
    "service.remove",
}

# What ansible.toml made for that round, for each owner: the container
# wc-ansible, which runs with a health check, the network wc-net, and
# wcshop-db, which is stopped, of the Compose project wcshop.
ONE = {"name": "wc-ansible"}
NET = {"name": "wc-ansible", "network": "wc-net"}
SHOP = {"project": "wcshop"}
CONTAINER_READS = [
    ("list", {}), ("stats", {}), ("inspect", ONE), ("env", ONE), ("processes", ONE), ("logs", {**ONE, "lines": 20}),
    ("images", {}), ("networks", {}), ("volumes", {}), ("secrets", {}), ("checkpoints", {}), ("trust", {}), ("usage", {}),
]
# The changes in an order in which each has something to do, with what the
# two runs must report; None is either, for the first run of a health check,
# which may find the container healthy already.
CONTAINER_CHANGES = [
    ("stop", ONE, 1, 0), ("start", ONE, 1, 0), ("pause", ONE, 1, 0), ("resume", ONE, 1, 0), ("restart", ONE, 1, 1),
    ("health", ONE, None, 0), ("connect", NET, 1, 0), ("disconnect", NET, 1, 0),
    ("project-start", SHOP, 1, 0), ("project-restart", SHOP, 1, 1), ("project-stop", SHOP, 1, 0),
]


def of_containers(action):
    """Whether the action is one on containers, which the general round leaves to the containers' round."""
    return action["id"].startswith(CONTAINER_OWNERS) or action["id"] in CONTAINER_SERVICES
ANSIBLE_SH = os.path.join(HERE, "..", "system", "ansible.sh")
MODULE = "dukovo.system."


def indent(text, spaces):
    """`text` with every line that has anything on it indented by `spaces`."""
    pad = " " * spaces
    return "".join(pad + line if line.strip() else line for line in text.splitlines(keepends=True))


def playbook(task):
    """A play of its own for the machine, with the one task, which is the text `POST /api/1/show` gives."""
    return "- hosts: dukovo\n  gather_facts: false\n  tasks:\n" + indent(task, 4)


def count(name, output):
    """The number that ansible.sh printed for `name` (changed, unreachable or failed), or None.

    ansible.sh prints its counts after Ansible's own output, whose task lines
    also start `changed: [dukovo]` or `failed: [dukovo]`, so the last such
    line is the count.
    """
    for line in reversed(output.splitlines()):
        if line.startswith(name + ": "):
            value = line[len(name) + 2 :].strip()
            return int(value) if value.isdigit() else None
    return None


def on_this_machine(console, actions):
    """Gives the first good example of each action of ON_THIS_MACHINE this machine's own disk.

    The first disk that GET /api/1/storage lists and that is not removable,
    or the first disk when every one is (a machine started from a stick).
    """
    disks = console.ask("GET", "/api/1/storage")["disks"]
    fixed = [disk["name"] for disk in disks if not disk.get("removable")]
    names = fixed or [disk["name"] for disk in disks]
    if not names:
        raise Failure("GET /api/1/storage lists no disk")
    for action in actions:
        if action["id"] in ON_THIS_MACHINE:
            action["examples"]["good"][0] = {**action["examples"]["good"][0], "disk": names[0]}


def on_a_start_with_times(console, actions):
    """Gives the first good example of reliability.start the newest start with times.

    Its example names start 1, which has no times on a machine whose first
    start ended before the health check saw it through, as a lab machine's
    does when it is written and started again at once.
    """
    timed = [start["start"] for start in console.ask("GET", "/api/1/starts") if start["ready_ms"] is not None]
    if not timed:
        raise Failure("GET /api/1/starts lists no start with times")
    for action in actions:
        if action["id"] == "reliability.start":
            action["examples"]["good"][0] = {**action["examples"]["good"][0], "start": max(timed)}


class Round:
    """Runs the tasks of the actions with ansible.sh, in a folder of its own for each run."""

    def __init__(self, console, actions, machine, ssh_port, folder):
        self.console = console
        self.actions = actions
        self.machine = machine
        self.ssh_port = ssh_port
        self.folder = folder
        with open(PASSWORD_FILE) as file:
            self.password = file.readline().rstrip("\n")
        self.tasks = {}
        for action in actions:
            shown = console.ask("POST", "/api/1/show", {"action": action["id"], "args": action["examples"]["good"][0]})
            self.tasks[action["id"]] = shown["ansible"]
        self.runs = 0

    def by_id(self, action_id):
        for action in self.actions:
            if action["id"] == action_id:
                return action
        raise Failure(f"the list has no {action_id}")

    def is_module(self, action):
        """Whether the task the console shows for `action` is a task of the collection's module."""
        return MODULE in self.tasks[action["id"]]

    def would_change(self, action):
        """What POST /api/1/check says of the first good example of `action`: true, false or None."""
        answer = self.console.ask("POST", "/api/1/check", {"action": action["id"], "args": action["examples"]["good"][0]})
        if set(answer) != {"changed", "now"}:
            raise Failure(f"POST /api/1/check for {action['id']} answered {answer}")
        return answer["changed"]

    def run_task(self, action):
        """Runs the task of `action` and gives how many tasks it changed."""
        self.runs += 1
        folder = os.path.join(self.folder, f"{self.runs:03}-{action['id']}")
        os.mkdir(folder)
        name = os.path.join(folder, action["id"] + ".yml")
        with open(name, "w") as file:
            file.write(playbook(self.tasks[action["id"]]))
        command = ["sh", ANSIBLE_SH, self.machine, self.ssh_port, name]
        run = subprocess.run(command, input=self.password + "\n", capture_output=True, text=True, cwd=folder, timeout=900)
        if run.returncode == 77:
            print(run.stdout.strip())
            sys.exit(77)
        changed, unreachable, failed = (count(key, run.stdout) for key in ("changed", "unreachable", "failed"))
        if changed is None or unreachable is None or failed is None:
            raise Failure(f"ansible.sh for {action['id']} printed no recap (status {run.returncode}): {run.stdout[-900:]}{run.stderr[-600:]}")
        if run.returncode != 0 or failed or unreachable:
            raise Failure(f"{action['id']} by Ansible: changed {changed}, unreachable {unreachable}, failed {failed} (status {run.returncode}): {run.stdout[-1200:]}")
        return changed


def undo_first(console, undo, args):
    """Brings the machine to the state `undo` leaves, so that the change after it has something to
    do. An undo refused with 422 may find that state already, as a command that will not take away
    what is not there. The change's first task must then report a change, which the round checks,
    so a refusal for any other reason still fails the test."""
    path, rest = address(undo["path"], args)
    status, text = console.call("POST", path, rest)
    if status not in (200, 422):
        raise Failure(f"POST {path} was answered {status}: {text}")


def containers_round(console, machine, ssh_port):
    """Runs the reads and the changes of both owners' containers twice each."""
    listed = {action["id"]: action for action in console.ask("GET", "/api/1/actions")}
    with tempfile.TemporaryDirectory(prefix="lab-ansible-containers-") as folder:
        round_ = Round(console, [], machine, ssh_port, folder)

        def twice(action_id, args):
            if action_id not in listed:
                raise Failure(f"the list has no {action_id}")
            shown = console.ask("POST", "/api/1/show", {"action": action_id, "args": args})
            round_.tasks[action_id] = shown["ansible"]
            action = listed[action_id]
            return round_.run_task(action), round_.run_task(action)

        for owner in CONTAINER_OWNERS:
            for verb, args, first_wanted, second_wanted in CONTAINER_CHANGES:
                first, second = twice(owner + verb, args)
                if (first_wanted is not None and first != first_wanted) or second != second_wanted:
                    raise Failure(
                        f"{owner + verb} reported changed {first}, then {second}; it is {first_wanted}, then {second_wanted}"
                    )
            for verb, args in CONTAINER_READS:
                first, second = twice(owner + verb, args)
                if first or second:
                    raise Failure(f"{owner + verb} reported a change, and it only reads: {first}, then {second}")
    print("containers: reads reported no change")
    print("containers: changes reported no change the second time")


def main():
    machine, ssh_port, console_port = sys.argv[1:4]
    containers = sys.argv[4:] == ["containers"]
    without_lab_account()
    token = make_token(TOKEN_NAME, machine, ssh_port)
    try:
        console = Console(machine, console_port, token)
        if containers:
            containers_round(console, machine, ssh_port)
            return
        actions = [
            action
            for action in console.ask("GET", "/api/1/actions")
            if action["id"] not in LEFT_ALONE and not action.get("restarts") and not of_containers(action)
        ]
        if not actions:
            raise Failure("GET /api/1/actions gave no actions")
        on_this_machine(console, actions)
        on_a_start_with_times(console, actions)
        service = service_of_the_examples(actions)

        def state():
            return service_state(console, service) if service else None

        with tempfile.TemporaryDirectory(prefix="lab-ansible-") as folder:
            round_ = Round(console, actions, machine, ssh_port, folder)
            before = state()
            # What each task reported, for its first run and its second: (action, first, second).
            seen = []
            # What check mode said before a change's first run and after its second.
            checks = []
            for action in actions:
                if not action["changes"]:
                    seen.append((action, round_.run_task(action), round_.run_task(action)))
                    continue
                undo = action["examples"]["undo"]
                if undo is not None:
                    undo_first(console, round_.by_id(undo["action"]), undo["args"])
                checked_before = round_.would_change(action)
                first = round_.run_task(action)
                second = round_.run_task(action)
                checked_after = round_.would_change(action)
                checks.append((action, checked_before, checked_after))
                by_ansible = state()
                if undo is None:
                    # A restart: the service is as it was, as another process.
                    if by_ansible != before:
                        raise Failure(f"after {action['id']} the service is {by_ansible}, and it was {before}")
                else:
                    # What the route leaves from that same state.
                    route(console, round_.by_id(undo["action"]), undo["args"])
                    route(console, action, action["examples"]["good"][0])
                    by_route = state()
                    if by_ansible != by_route:
                        raise Failure(
                            f"after {action['id']} Ansible leaves the service {by_ansible}, and the route leaves it {by_route}"
                        )
                put_back(console, actions, action, service, before)
                seen.append((action, first, second))
        print("pass 1: every task succeeded")
        print("pass 2: every task succeeded")

        reads = [(action, first, second) for action, first, second in seen if not action["changes"]]
        if not reads:
            raise Failure("the list has no read to run")
        for action, first, second in reads:
            if first or second:
                raise Failure(f"{action['id']} reported a change, and it only reads: {first}, then {second}")
        print("reads reported no change")

        changes = [(action, first, second) for action, first, second in seen if action["changes"]]
        modules = [each for each in changes if round_.is_module(each[0])]
        commands = [each for each in changes if not round_.is_module(each[0])]
        if not modules:
            raise Failure("no change is a task of the collection's module")
        for action, first, second in modules:
            if first != 1:
                raise Failure(f"{action['id']} did nothing the first time, from the state its undo leaves: changed {first}")
            wanted = 1 if always_changes(action) else 0
            if second != wanted:
                raise Failure(f"{action['id']} reported changed {second} the second time, and it is {wanted}")
        left_out = sorted(action["id"] for action, _, _ in modules if always_changes(action))
        said = f" ({', '.join(left_out)} always does something, and is the exception)" if left_out else ""
        print(f"changes with a module reported no change the second time{said}")

        for action, first, second in commands:
            if (first, second) != (1, 1):
                raise Failure(f"{action['id']} is a command, and reported changed {first}, then {second}; it is 1 and 1")
        print("commands reported changed both times")
        print("state after each change is what its route leaves")

        # A module says itself whether it changed anything, so check mode must say the same; a
        # command always reports a change, and check mode, which reads the state, must not say a
        # change that is already made would make one again (it may say it cannot tell); a change
        # that compares nothing is said to change something each time.
        reported = {action["id"]: (first, second) for action, first, second in changes}
        # Every disagreement is named at once, so one run shows them all.
        disagreements = []
        for action, before_run, after_run in checks:
            first, second = reported[action["id"]]
            undo = action["examples"]["undo"]
            # console.reach is put back by itself: its example asks for the reach the machine
            # has, so the change has nothing to do even before it runs.
            undoes_itself = undo is not None and (undo["action"], undo["args"]) == (action["id"], action["examples"]["good"][0])
            # A change with no undo starts from what the machine has: console.export's folder may
            # be a repository from a run before, and check mode cannot tell whether the settings
            # moved since, so it may say so; power.cancel and updates.bisect-stop have nothing to
            # cancel or stop unless something left one, so check mode rightly says false. A command
            # reports a change either way, so any answer may be right; a module reports what it
            # did, and an answer check mode gives must be the same.
            unknown_start = undo is None and not always_changes(action)
            if unknown_start:
                wrong = round_.is_module(action) and before_run is not None and before_run is not bool(first)
            else:
                wrong = before_run is not (False if undoes_itself else True)
            if wrong:
                disagreements.append(f"check mode said {action['id']} would change {before_run} before it ran, and Ansible changed {first}")
            if always_changes(action):
                wrong = after_run is not True
            elif round_.is_module(action):
                wrong = after_run is not bool(second)
            else:
                wrong = after_run is True
            if wrong:
                disagreements.append(f"check mode said {action['id']} would change {after_run} after it ran twice, and Ansible's second run changed {second}")
        if disagreements:
            raise Failure("; ".join(disagreements))
        print("check mode agreed with Ansible on each change")
    finally:
        remove_token(TOKEN_NAME, machine, ssh_port)


if __name__ == "__main__":
    try:
        main()
    except Failure as failure:
        print(f"FAILED: {failure}")
        sys.exit(1)
