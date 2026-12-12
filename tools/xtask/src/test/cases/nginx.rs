// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! nginx, the catalog's web server, serves (ADR 0491). Dukovo's root is on
//! a disk, so that the bundle has room, and a second disk holds the `.dkv`
//! files `ob ports` packed, nginx's among them. Through elevate, Alice
//! installs it for everyone: authd makes the account nginx, bundled makes
//! /shared/www, which its service reads, and the service waits until she
//! enables it. Enabled, it starts as nginx, with its log in the system's,
//! and serves its welcome page, then the page she puts in /shared/www, and
//! a 404 for a page that is not there; a PHP page's URL is a 404 as well,
//! its code never sent as text, until PHP is set up (ADR 0520). `elevate
//! nginx -t` asks, in her pane, whether nginx may run with root's access,
//! then checks the settings. Settings that do not read fail it, and leave
//! nginx as it was on a reload, serving, with the wrong line in its log,
//! and it serves again after a restart, over the settings it copied. With
//! the machine's own certificate from certd(8) named in its service file
//! and the HTTPS server of its settings turned on, a restart has it serve
//! HTTPS too, to a client that trusts that certificate and no other; three
//! reloads while 300 requests come over HTTP and HTTPS lose none of them.
//! Three restarts and an install of its file over itself, which is an
//! update, while connectloop (userspace/posix/connectloop.c) makes 300
//! requests one after another, lose none either: Spark holds its sockets
//! (ADR 0477). Its log, `log nginx`, holds a line for each request, and its
//! process number's file is the account's; set to log requests to a file of
//! its data folder's logs folder, it does, and `logturn --now nginx` turns
//! that file over (ADR 0478): the request logged before is in access.log.1,
//! and nginx writes on into a new access.log. The power button ends it.

use super::super::*;

/// The disk of bundles' label.
const LABEL: &str = "BUNDLES";

/// Where Spark mounts it: the second virtio disk's name.
const VOLUME: &str = "/volumes/vdb";

/// nginx's bundle file.
const FILE: &str = "org.nginx.nginx-1.30.6.dkv";

/// Its settings' folder, in its account's data folder.
const CONF: &str = "/shared/services/org.nginx.nginx/nginx/conf";

/// Its service file, which bundled wrote.
const SERVICE_FILE: &str = "/system/settings/spark/services/nginx.toml";

/// The folder of the log files of its own its settings may name.
const LOGS: &str = "/shared/services/org.nginx.nginx/nginx/logs";

/// Dukovo's root on a copy of the test image, and the bundles.
const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    bundle_files_disk(128 * 1024, LABEL),
];

/// The test.
pub const CASE: Case = Case {
    name: "nginx",
    about: "nginx, the catalog's web server, serves (ADR 0491): installed for everyone from its .dkv file and enabled, it runs as its own account and serves its welcome page, then a page in /shared/www, and a 404 for a PHP page, never its code; elevate nginx -t asks in her pane and checks its settings; settings that do not read fail it and leave it serving, with the wrong line in its log; it serves after a restart; with the machine's own certificate from certd named in its service file it serves HTTPS too, to a client that trusts that certificate, and reloads while 300 requests come over HTTP and HTTPS lose none; log nginx holds the requests, and a file of its own does when its settings say",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, bundled among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: nginx,
    disks: DISKS,
    second: None,
};

fn nginx(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    // For everyone, through elevate: its service waits to be enabled.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd {VOLUME}; elevate bundle install --for-everyone --yes {FILE} | grep -e \
             'as the account' -e installed; cd"
        ),
    )?;
    answer_prompt(vm, &format!("{FILE}:"), "queen of hearts")?;
    vm.expect_screen(&[
        "nginx, as the account nginx, starting once an administrator enables it",
        // The line goes on past the screen's edge.
        "installed org.nginx.nginx 1.30.6, for everyone; its service nginx starts once",
    ])?;
    // The first service number, 100, is the account `session` of sessiond,
    // which authd makes at its first start.
    vm.expect_anywhere("authd: made the account nginx (101) of a service of org.nginx.nginx")?;
    // bundled made the folder it reads; enabled, it starts.
    answer_prompt(
        vm,
        "$",
        "clear; ls -ld /shared/www | cut -c1-10; elevate service nginx enable; echo \"enable $?\"",
    )?;
    vm.expect_screen(&["drwxr-xr-x", "enable 0"])?;
    vm.expect_anywhere("start worker processes")?;
    // Its welcome page, until /shared/www has a page of its own.
    // It answers 200 as for any front page, though the folder has no index
    // file (its settings hand the index module's 403 to the welcome page).
    answer_prompt(
        vm,
        "$",
        "clear; curl -s -w 'front %{http_code}\\n' http://localhost/ | grep -o -e 'Welcome to \
         nginx!' -e 'front [0-9]*'",
    )?;
    vm.expect_screen(&["Welcome to nginx!", "front 200"])?;
    answer_prompt(
        vm,
        "$",
        "clear; elevate sh -c 'echo \"<p>Hello from Dukovo</p>\" > /shared/www/index.html'; \
         curl -s http://localhost/; curl -s -o /dev/null -w 'missing %{http_code}\\n' \
         http://localhost/missing.html",
    )?;
    vm.expect_screen(&["<p>Hello from Dukovo</p>", "missing 404"])?;
    // Its settings pass no PHP page to anything until the administrator
    // turns that on: a page's URL is 404 and its code never comes as text
    // (ADR 0520).
    answer_prompt(
        vm,
        "$",
        "clear; elevate sh -c 'echo \"<?php echo 1; ?>php-code\" > /shared/www/x.php'; curl -s \
         -o /dev/null -w 'php %{http_code}\\n' http://localhost/x.php; echo \"php-code shown \
         $(curl -s http://localhost/x.php | grep -c php-code)\"; elevate rm /shared/www/x.php",
    )?;
    vm.expect_screen(&["php 404", "php-code shown 0"])?;
    // nginx -t checks the settings as root: run through elevate, it is
    // asked about in her pane, with a warning, and she allows it always
    // (ADR 0493).
    answer_prompt(vm, "$", "clear; elevate nginx -t")?;
    vm.expect_screen(&["As root, through elevate: nginx (org.nginx.nginx) asks to", "A: always"])?;
    vm.type_text("a")?;
    vm.expect_screen(&["syntax is ok", "test is successful"])?;
    // Settings that do not read: nginx -t says so, and the reload leaves
    // nginx as it was, still serving, its log saying which line is wrong.
    // The line goes again.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; elevate sh -c 'echo oops >> {CONF}/nginx.conf; nginx -t 2>&1 | grep -o \
             \"test failed\"; service nginx reload; for i in 1 2 3 4 5; do sleep 1; log nginx | \
             grep -q \"emerg.*nginx.conf:\" && echo refused && break; done; sed -i \"\\$d\" \
             {CONF}/nginx.conf'; curl -s http://localhost/"
        ),
    )?;
    vm.expect_screen(&["test failed", "refused", "<p>Hello from Dukovo</p>"])?;
    // A restart starts its launcher again, which takes up the settings
    // it copied, and it serves.
    answer_prompt(
        vm,
        "$",
        "clear; elevate service nginx restart; echo \"restart $?\"; for i in 1 2 3 4 5; do curl \
         -s http://localhost/ && break; sleep 1; done",
    )?;
    vm.expect_screen(&["restart 0", "<p>Hello from Dukovo</p>"])?;
    // HTTPS: the machine's own certificate, which certd keeps, named in
    // its service file, and the HTTPS server of its settings turned on,
    // as their comments say. A restart has Spark copy the certificate.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; elevate sh -c 'sed -i \"/^secrets = /a certificates = [\\\"this-machine\\\"]\" \
             {SERVICE_FILE} && cd {CONF} && sed -i \"/^    #server {{/,/^    #}}/s/^    #/    /\" \
             nginx.conf && service nginx restart' && echo restarted"
        ),
    )?;
    vm.expect_screen(&["restarted"])?;
    // The client trusts that certificate, which names this machine and
    // localhost, and no other: no -k.
    answer_prompt(
        vm,
        "$",
        "clear; cert show this-machine --pem > /tmp/machine.pem; for i in 1 2 3 4 5; do curl -s \
         --cacert /tmp/machine.pem -o /dev/null -w 'https %{http_code}\\n' https://localhost/ && \
         break; sleep 1; done",
    )?;
    vm.expect_screen(&["https 200"])?;
    // Reloads under load: 300 requests at 50 a second, over HTTP and
    // HTTPS, while it reloads three times; none is lost.
    answer_prompt(
        vm,
        "$",
        "clear; curl -s --cacert /tmp/machine.pem --rate 50/s --out-null -w '%{http_code}\\n' \
         '{http,https}://localhost/?n=[1-150]' > /tmp/codes & sleep 1; elevate sh -c 'for i in 1 \
         2 3; do service nginx reload; sleep 1; done'; wait; echo \"served $(grep -c '^200$' \
         /tmp/codes) of $(grep -c . /tmp/codes)\" > /tmp/served",
    )?;
    answer_prompt_within(vm, "$", "clear; cat /tmp/served", 120)?;
    vm.expect_screen(&["served 300 of 300"])?;
    // Its sockets are Spark's (ADR 0477): three restarts and an update of
    // the bundle, its file installed over itself, while connectloop makes
    // 300 requests one after another, refuse none and fail none.
    answer_prompt(
        vm,
        "$",
        "clear; /system/tests/posix/connectloop 127.0.0.1 80 300 40 'GET / HTTP/1.0\\r\\n\\r\\n' \
         > /tmp/loop &",
    )?;
    answer_prompt(
        vm,
        "$",
        "clear; elevate sh -c 'for i in 1 2 3; do service nginx restart; sleep 1; done'; echo \
         \"restarts $?\"",
    )?;
    vm.expect_screen(&["restarts 0"])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd {VOLUME}; elevate bundle install --for-everyone --yes {FILE} > \
             /dev/null 2>&1; echo \"update $?\"; cd"
        ),
    )?;
    vm.expect_screen(&["update 0"])?;
    answer_prompt_within(vm, "$", "clear; wait; cat /tmp/loop", 180)?;
    vm.expect_screen(&["connections 300 refused 0 failed 0"])?;
    answer_prompt(vm, "$", "clear; curl -s http://localhost/ | head -c 40")?;
    vm.expect_screen(&["<p>Hello from Dukovo</p>"])?;
    // Its log is the system's; its process number's file is its
    // account's.
    answer_prompt(
        vm,
        "$",
        "clear; elevate log nginx | grep -q '\"GET /?n=' && echo 'requests \
         logged'; elevate stat -c 'pid file: %U %G' /system/live/services/nginx/nginx.pid",
    )?;
    vm.expect_screen(&["requests logged", "pid file: nginx nginx"])?;
    // Requests logged to a file of its own instead, in its data folder's
    // logs folder, as the handbook says.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; elevate sh -c 'sed -i \"s|^    access_log stderr;|    access_log \
             {LOGS}/access.log;|\" {CONF}/nginx.conf && service nginx reload'; for i in 1 2 3 4 \
             5; do sleep 1; curl -s -o /dev/null http://localhost/?to-file; elevate grep -q \
             'GET /?to-file' {LOGS}/access.log 2>/dev/null && echo 'logged to its file' && break; \
             done"
        ),
    )?;
    vm.expect_screen(&["logged to its file"])?;
    // logturn renames the file and has nginx open it again (USR1, as the
    // bundle's manifest says): the old request is in the turned file, and
    // a new one in the new file.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; elevate logturn --now nginx; echo \"turned $?\"; for i in 1 2 3 4 5; do \
             curl -s -o /dev/null http://localhost/?after-turn; sleep 1; elevate grep -q \
             'GET /?after-turn' {LOGS}/access.log 2>/dev/null && echo 'writing on' && break; \
             done; elevate grep -q 'GET /?to-file' {LOGS}/access.log.1 && echo 'kept in .1'"
        ),
    )?;
    vm.expect_screen(&["turned 0", "writing on", "kept in .1"])?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
