// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What opens a file at a console, and who chooses it (ADRs 0760 and 1228).
//! Alice signs in, as the owner, with a console and no desktop. bundle check
//! refuses a bundle that takes PNG pictures' type for its own. She installs
//! two: Jot, which changes Markdown, and then Sketch, which shows it and
//! brings a type of its own with a file that goes along.
//!
//! open(1) opens a Markdown file in Jot, which was installed first of those
//! that name the type. Jot finds that file alone, under /documents, and what
//! it saves is in the file. A drawing opens in Sketch with the file beside it,
//! which Sketch cannot change. A person's choice comes first, and is taken
//! only after a Y on the bottom line. Removing the app takes its place away.
//! A script that may be run is not run, and a link that no program of a
//! terminal opens needs a desktop. The power button ends it.

use super::super::*;

/// The test.
pub const CASE: Case = Case {
    name: "open-files",
    about: "what opens a file at a console (ADRs 0760 and 1228): open(1) hands a file to the confined app that was installed first for its type, which finds that file alone and saves it; an app's own type opens with the file that goes along; a person's choice comes first, after a Y on the console's bottom line; bundle check refuses a type of the system's; a program is never run by opening it",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, bundled, authd and
    // consoled among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: open_files,
    disks: &[],
    second: None,
};

/// An app of a test's own: a program of the terminal that opens files.
pub struct App {
    /// The last part of its ID.
    pub word: &'static str,
    /// What people call it.
    pub name: &'static str,
    /// What its manifest says beside its launcher: `opens` and `types`.
    pub opens: &'static str,
    /// The script it is, as printf(1) writes it: a `%%` in it is one `%`.
    pub script: &'static str,
}

/// Changes Markdown: says what it finds, and adds a line to the file as
/// programs save, with a new file renamed over the old one.
pub const JOT: App = App {
    word: "jot",
    name: "Jot",
    opens: r#""opens": [{"types": ["text/markdown"], "role": "edit"}]"#,
    script: "#!/bin/sh\\necho \"jot has $1\"; ls /documents/*; ls /users/alice/notes.md\\n\
             { cat \"$1\"; echo and more; } > \"$1.new\" && mv \"$1.new\" \"$1\"\\necho \"jot saved \
             $?\"\\n",
};

/// Shows a drawing of a type that it brings, with the file that goes along,
/// and Markdown.
pub const SKETCH: App = App {
    word: "sketch",
    name: "Sketch",
    opens: r#""opens": [{"types": ["application/x-sketch"], "role": "view", "related": ["NAME.ink"]}, {"types": ["text/markdown"], "role": "view"}], "types": [{"type": "application/x-sketch", "words": "Drawing of Sketch", "endings": ["skt"]}]"#,
    script: "#!/bin/sh\\ncat \"$1\" \"${1%%.skt}.ink\"; echo x 2> /dev/null >> \"$1\"\\necho \
             \"sketch wrote $?\"\\n",
};

/// The lines that make `app` in a folder of its name.
pub fn made(app: &App) -> String {
    let App { word, name, opens, script } = app;
    format!(
        "bundle new org.example.{word} --name {name} > /dev/null; printf '{script}' > \
         {word}/bin/{word}; chmod 755 {word}/bin/{word}; sed -i 's|\"permissions\": {{}}|&, \
         \"entries\": {{\"launchers\": [{{\"id\": \"main\", \"program\": \"{word}\", \"terminal\": \
         true}}], {opens}}}|' {word}/manifest.json; "
    )
}

/// Makes and installs `app` for who is at the prompt.
pub fn install(vm: &mut Vm, app: &App) -> Result<(), String> {
    let App { word, .. } = app;
    let made = made(app);
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd; {made}bundle pack {word} -o {word}.dkv > /dev/null; bundle install --yes \
             {word}.dkv | grep installed; rm -r {word} {word}.dkv"
        ),
    )?;
    vm.expect_screen(&[&format!("installed org.example.{word} 0.1.0, for you")])
}

/// Takes the type of PNG pictures for its own.
const GRABS: App = App {
    word: "grabs",
    name: "Grabs",
    opens: r#""opens": [{"types": ["application/x-executable"], "role": "view"}], "types": [{"type": "image/png", "words": "Mine", "endings": ["png"]}]"#,
    script: "#!/bin/sh\\n",
};

fn open_files(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere("asks for passwords on the consoles")?;

    let grabs = made(&GRABS);
    answer_prompt(vm, "$", &format!("clear; cd; {grabs}bundle check grabs; echo \"check $?\""))?;
    vm.expect_screen(&[
        "the system has image/png (PNG picture)",
        "cannot have the ending .png",
        "no app opens application/x-executable",
        "check 1",
    ])?;

    // Before any app is there, the system's own program opens text.
    answer_prompt(vm, "$", "clear; printf 'one line\\n' > notes.md; open --explain notes.md")?;
    vm.expect_screen(&[
        "/users/alice/notes.md: Markdown document (text/markdown)",
        "Opens in nano: it is a program of Dukovo's.",
    ])?;
    install(vm, &JOT)?;
    install(vm, &SKETCH)?;
    answer_prompt(vm, "$", "clear; open --explain .md")?;
    vm.expect_screen(&[
        "Opens in Jot (org.example.jot/main): of the apps that open it, it was installed first.",
        "Open with: Sketch (org.example.sketch/main), in a terminal, to look at",
        "Open with: nano, in a terminal",
    ])?;

    // The app has that file and no other, and what it saves is saved.
    answer_prompt(vm, "$", "clear; open notes.md; echo \"open $?\"; cat notes.md")?;
    vm.expect_screen(&[
        "jot has /documents/",
        "'/users/alice/notes.md': No such file or directory",
        "jot saved 0",
        "open 0",
        "one line",
        "and more",
    ])?;
    // A type that an app brings, with the file beside it, to look at.
    answer_prompt(
        vm,
        "$",
        "clear; echo lines > a.skt; echo colors > a.ink; open a.skt; cat a.skt; open \
         --explain a.skt",
    )?;
    vm.expect_screen(&[
        "lines",
        "colors",
        "sketch wrote 1",
        "/users/alice/a.skt: Drawing of Sketch (application/x-sketch)",
    ])?;

    // She chooses, and only she: the question is on the bottom line.
    answer_prompt(vm, "$", "clear; open --default .md nano; echo \"chose $?\"")?;
    vm.expect_screen(&["[opening files] Markdown document: always open with nano?", "Y: yes"])?;
    vm.type_text("n")?;
    vm.expect_screen(&["not chosen: you said no", "chose 1"])?;
    answer_prompt(vm, "$", "clear; open --default .md nano; echo \"chose $?\"")?;
    vm.expect_screen(&["[opening files] Markdown document: always open with nano?"])?;
    vm.type_text("y")?;
    vm.expect_screen(&["nano opens Markdown document", "chose 0"])?;
    vm.expect_anywhere("nano is chosen for alice to open text/markdown")?;
    answer_prompt(vm, "$", "clear; open --explain .md; open --default .md --clear")?;
    vm.expect_screen(&["Opens in nano: you chose it.", "no app is chosen for Markdown document"])?;
    answer_prompt(
        vm,
        "$",
        "clear; bundle remove --keep-data org.example.jot > /dev/null; open --explain .md",
    )?;
    vm.expect_screen(&["Opens in Sketch (org.example.sketch/main): of the apps that open it"])?;

    // Nothing runs because it is opened, and what needs a window says so.
    answer_prompt(
        vm,
        "$",
        "clear; printf '#!/bin/sh\\necho it ran\\n' > run.sh; chmod 755 run.sh; open run.sh; echo \
         \"script $?\"; open https://example.org; echo \"link $?\"; open .; echo \"folder $?\"",
    )?;
    vm.expect_screen(&[
        "Shell script: open runs none.",
        "script 1",
        "there is no desktop here",
        "link 3",
        "folder 3",
    ])?;
    vm.expect_screen_without("it ran")?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
