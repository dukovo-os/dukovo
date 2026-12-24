// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo completions SHELL`: what a shell offers when Tab is pressed
//! after `dukovo`.
//!
//! Every script is made from the table of [`crate::commands`] as the
//! command runs, so no list of commands or options is kept a second time.
//! What the table cannot say is which words an operand takes; [`operands`]
//! says that for the few that have a fixed set. A command with no few words
//! for the list is one nobody types, and no shell offers it.

use std::fmt::Write;

use app_build::{Error, Result};
use manifest::bundle::permissions;
use serde_json::json;

use crate::Env;
use crate::cli::{Command, EVERYWHERE, Flag, Given, VERSION, nearest};
use crate::commands::COMMANDS;

/// `dukovo completions`.
pub const COMPLETIONS: Command = Command {
    name: "completions",
    group: None,
    operands: "SHELL",
    brief: "complete dukovo's words in a shell",
    help: "Prints the script with which SHELL completes dukovo's commands and options:\n\
           bash, zsh, fish, powershell or nukesh. dukovo(1) says where each goes.",
    flags: &[],
    words: &[],
    run: Some(completions),
};

/// The shells there are scripts for.
const SHELLS: [&str; 5] = ["bash", "zsh", "fish", "powershell", "nukesh"];

/// The short forms the reader of the command line takes.
const SHORT: [(&str, &str); 4] =
    [("package", "-p"), ("yes", "-y"), ("help", "-h"), ("version", "-V")];

/// A command or a word that follows one, with all that may stand there.
struct Node {
    /// Its names from the first command on; empty for `dukovo` alone.
    path: Vec<&'static str>,
    /// The words that may follow, each with what it does.
    words: Vec<(&'static str, &'static str)>,
    /// Its options, those of the commands above it, and those of all.
    flags: Vec<&'static Flag>,
}

impl Node {
    /// The path as one string, ` machine add`, and empty for `dukovo`
    /// alone.
    fn key(&self) -> String {
        self.path.iter().fold(String::new(), |key, name| key + " " + name)
    }
}

/// The words an operand of the command at `path` takes, when they are a
/// fixed set.
fn operands(path: &[&str]) -> Vec<&'static str> {
    match path {
        ["completions"] => SHELLS.to_vec(),
        ["permissions", "add" | "remove"] => permissions::LIST
            .iter()
            .filter(|permission| permission.reserved_until.is_none())
            .map(|permission| permission.name)
            .collect(),
        _ => Vec::new(),
    }
}

/// The commands that are offered.
fn offered(commands: &'static [Command]) -> impl Iterator<Item = &'static Command> {
    commands.iter().filter(|command| !command.brief.is_empty())
}

/// Every place of the command line, `dukovo` alone first.
fn nodes(commands: &'static [Command]) -> Vec<Node> {
    fn add(
        nodes: &mut Vec<Node>,
        path: &[&'static str],
        above: &[&'static Flag],
        command: &'static Command,
    ) {
        let flags: Vec<&'static Flag> = above.iter().copied().chain(command.flags).collect();
        let words = offered(command.words).map(|word| (word.name, word.brief)).collect();
        nodes.push(Node {
            path: path.to_vec(),
            words,
            flags: flags.iter().copied().chain(EVERYWHERE).collect(),
        });
        for word in offered(command.words) {
            let mut below = path.to_vec();
            below.push(word.name);
            add(nodes, &below, &flags, word);
        }
    }
    let mut nodes = vec![Node {
        path: Vec::new(),
        words: offered(commands).map(|command| (command.name, command.brief)).collect(),
        flags: EVERYWHERE.iter().chain([&VERSION]).collect(),
    }];
    for command in offered(commands) {
        add(&mut nodes, &[command.name], &[], command);
    }
    nodes
}

/// The options that take a value, in every way they are written.
fn valued(nodes: &[Node]) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for flag in nodes.iter().flat_map(|node| &node.flags).filter(|flag| flag.value.is_some()) {
        all.push(format!("--{}", flag.name));
        all.extend(SHORT.iter().filter(|(long, _)| *long == flag.name).map(|(_, s)| (*s).into()));
    }
    all.sort();
    all.dedup();
    all
}

/// What may be offered at a node that is no option: the words that follow
/// it and the fixed operands.
fn plain_words(node: &Node) -> Vec<(&'static str, &'static str)> {
    let fixed = operands(&node.path).into_iter().map(|word| (word, ""));
    node.words.iter().copied().chain(fixed).collect()
}

fn options(node: &Node) -> String {
    node.flags.iter().map(|flag| format!("--{}", flag.name)).collect::<Vec<_>>().join(" ")
}

fn names(node: &Node) -> String {
    plain_words(node).iter().map(|(word, _)| *word).collect::<Vec<_>>().join(" ")
}

fn bash(nodes: &[Node]) -> String {
    let valued = valued(nodes).join("|");
    let mut paths = String::new();
    let mut offers = String::new();
    for node in nodes {
        let key = node.key();
        if !key.is_empty() {
            let _ = writeln!(paths, "            '{key}') path='{key}' ;;");
        }
        let _ = writeln!(
            offers,
            "        '{key}') words='{}'; options='{}' ;;",
            names(node),
            options(node)
        );
    }
    format!(
        "# bash completion for dukovo, made by `dukovo completions bash`.

_dukovo() {{
    local current=${{COMP_WORDS[COMP_CWORD]}} path= words= options= i
    for ((i = 1; i < COMP_CWORD; i++)); do
        case ${{COMP_WORDS[i]}} in
            --) return ;;
            {valued})
                # The value, with the `=` bash makes a word of its own.
                [[ ${{COMP_WORDS[i+1]}} == = ]] && ((i++))
                ((i++)) ;;
            *) case \"$path ${{COMP_WORDS[i]}}\" in
{paths}            esac ;;
        esac
    done
    # After an option that takes a value, the value: a file, if anything.
    case ${{COMP_WORDS[COMP_CWORD-1]}} in
        {valued}) return ;;
    esac
    case $path in
{offers}    esac
    if [[ $current == -* ]]; then
        COMPREPLY=($(compgen -W \"$options\" -- \"$current\"))
    else
        COMPREPLY=($(compgen -W \"$words\" -- \"$current\"))
    fi
}}
complete -o default -F _dukovo dukovo
"
    )
}

/// `text` inside single quotes of bash, zsh or fish.
fn quoted(text: &str) -> String {
    text.replace('\'', "'\\''")
}

fn zsh(nodes: &[Node]) -> String {
    let valued = valued(nodes).join("|");
    let mut paths = String::new();
    let mut offers = String::new();
    // `_describe` takes `word:what it does`, so a colon in the latter is
    // escaped.
    let item = |word: &str, help: &str| {
        if help.is_empty() {
            format!("'{word}'")
        } else {
            format!("'{word}:{}'", quoted(&help.replace(':', "\\:")))
        }
    };
    for node in nodes {
        let key = node.key();
        if !key.is_empty() {
            let _ = writeln!(paths, "            '{key}') at='{key}' ;;");
        }
        let commands: Vec<String> =
            plain_words(node).iter().map(|(word, help)| item(word, help)).collect();
        let flags: Vec<String> =
            node.flags.iter().map(|flag| item(&format!("--{}", flag.name), flag.help)).collect();
        let _ = writeln!(
            offers,
            "        '{key}') commands=({}); flags=({}) ;;",
            commands.join(" "),
            flags.join(" ")
        );
    }
    format!(
        "#compdef dukovo
# zsh completion for dukovo, made by `dukovo completions zsh`.

_dukovo() {{
    local -a commands flags
    local at= i
    for ((i = 2; i < CURRENT; i++)); do
        case $words[i] in
            --) _files; return ;;
            {valued}) ((i++)) ;;
            *) case \"$at $words[i]\" in
{paths}            esac ;;
        esac
    done
    case $words[CURRENT-1] in
        {valued}) _files; return ;;
    esac
    case $at in
{offers}    esac
    if [[ $words[CURRENT] == -* ]]; then
        _describe -t options option flags
    elif (( $#commands )); then
        _describe -t commands command commands
    else
        _files
    fi
}}

# Loaded from a folder of `fpath`, or read with `source`.
if [[ $funcstack[1] == _dukovo ]]; then
    _dukovo \"$@\"
else
    compdef _dukovo dukovo
fi
"
    )
}

fn fish(nodes: &[Node]) -> String {
    let valued = valued(nodes).join(" ");
    let mut paths = String::new();
    for node in nodes.iter().skip(1) {
        let key = node.key();
        let _ = writeln!(
            paths,
            "                    case '{key}'\n                        set at '{key}'"
        );
    }
    let mut lines = String::new();
    for node in nodes {
        let at = format!("-n '__dukovo_at \"{}\"'", node.key());
        for (word, help) in plain_words(node) {
            let help = if help.is_empty() {
                String::new()
            } else {
                format!(" -d '{}'", help.replace('\'', "\\'"))
            };
            let _ = writeln!(lines, "complete -c dukovo {at} -f -a '{word}'{help}");
        }
        for flag in &node.flags {
            let short = SHORT
                .iter()
                .find(|(long, _)| *long == flag.name)
                .map_or_default(|(_, short)| format!(" -s {}", &short[1..]));
            let value = match flag.value {
                None => "",
                Some("FILE" | "FOLDER") => " -r -F",
                Some(_) => " -x",
            };
            let help = flag.help.replace('\'', "\\'");
            let _ = writeln!(
                lines,
                "complete -c dukovo {at} -l {}{short}{value} -d '{help}'",
                flag.name
            );
        }
    }
    format!(
        "# fish completion for dukovo, made by `dukovo completions fish`.

# Whether the words before the cursor name the command at `argv[1]`.
function __dukovo_at
    set -l at
    set -l skip
    for token in (commandline -opc)[2..-1]
        if set -q skip[1]
            set -e skip
            continue
        end
        switch $token
            case {valued}
                set skip yes
            case '*'
                switch \"$at $token\"
{paths}                end
        end
    end
    test \"$at\" = \"$argv[1]\"
end

{lines}"
    )
}

/// `text` as a string of PowerShell.
fn power_string(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

fn powershell(nodes: &[Node]) -> String {
    // A list of one pair is written with a comma of its own, without which
    // PowerShell takes the pair for the list.
    let list = |pairs: Vec<String>| match pairs.as_slice() {
        [pair] => format!("@(,{pair})"),
        pairs => format!("@({})", pairs.join(", ")),
    };
    // A result needs words to show about it, so a word without any is
    // shown about itself.
    let pair = |word: &str, help: &str| {
        let help = if help.is_empty() { word } else { help };
        format!("@({}, {})", power_string(word), power_string(help))
    };
    let (mut words, mut options) = (String::new(), String::new());
    for node in nodes {
        let key = power_string(&node.key());
        let offered = plain_words(node).iter().map(|(word, help)| pair(word, help)).collect();
        let _ = writeln!(words, "        {key} = {}", list(offered));
        let flags =
            node.flags.iter().map(|flag| pair(&format!("--{}", flag.name), flag.help)).collect();
        let _ = writeln!(options, "        {key} = {}", list(flags));
    }
    let valued = valued(nodes).iter().map(|name| power_string(name)).collect::<Vec<_>>().join(", ");
    format!(
        "# PowerShell completion for dukovo, made by `dukovo completions powershell`.

Register-ArgumentCompleter -Native -CommandName dukovo -ScriptBlock {{
    param($wordToComplete, $commandAst, $cursorPosition)
    $words = @{{
{words}    }}
    $options = @{{
{options}    }}
    $valued = @({valued})
    $before = @($commandAst.CommandElements | Select-Object -Skip 1 |
        Where-Object {{ $_.Extent.EndOffset -lt $cursorPosition }} |
        ForEach-Object {{ $_.ToString() }})
    $at = ''
    $skip = $false
    foreach ($token in $before) {{
        if ($token -eq '--') {{ return }}
        if ($skip) {{ $skip = $false }}
        elseif ($valued -ccontains $token) {{ $skip = $true }}
        elseif ($words.ContainsKey(\"$at $token\")) {{ $at = \"$at $token\" }}
    }}
    # After an option that takes a value, PowerShell offers files.
    if ($skip) {{ return }}
    $table = if ($wordToComplete -like '-*') {{ $options }} else {{ $words }}
    $table[$at] | Where-Object {{ $_[0] -like \"$wordToComplete*\" }} | ForEach-Object {{
        [System.Management.Automation.CompletionResult]::new($_[0], $_[0], 'ParameterValue', $_[1])
    }}
}}
"
    )
}

/// The completion file of nukesh(1), which knows options and, by their
/// position, operands: the words at each depth of the table are offered at
/// that position, whatever stands before.
fn nukesh(nodes: &[Node]) -> String {
    let mut text =
        String::from("# nukesh completion file for dukovo, made by `dukovo completions nukesh`.\n");
    let mut seen: Vec<&str> = Vec::new();
    for flag in nodes.iter().flat_map(|node| &node.flags) {
        if seen.contains(&flag.name) {
            continue;
        }
        seen.push(flag.name);
        let mut forms: Vec<String> = SHORT
            .iter()
            .filter(|(long, _)| *long == flag.name)
            .map(|(_, short)| (*short).to_string())
            .collect();
        forms.push(format!("--{}", flag.name));
        let argument = match flag.value {
            None => "",
            Some("FILE") => "file",
            Some("FOLDER") => "directory",
            Some(_) => "value",
        };
        let _ = writeln!(text, "option\t{}\t{argument}\t{}", forms.join(" "), flag.help);
    }
    for position in 1.. {
        let mut words: Vec<&str> = Vec::new();
        for node in nodes.iter().filter(|node| node.path.len() + 1 == position) {
            for (word, _) in plain_words(node) {
                if !words.contains(&word) {
                    words.push(word);
                }
            }
        }
        if words.is_empty() {
            break;
        }
        let _ = writeln!(text, "operand\t{position}\twords {}", words.join(" "));
    }
    text
}

/// The script for `shell` that completes `commands`.
fn script(shell: &str, commands: &'static [Command]) -> Result<String> {
    let make: fn(&[Node]) -> String = match shell {
        "bash" => bash,
        "zsh" => zsh,
        "fish" => fish,
        "powershell" | "pwsh" => powershell,
        "nukesh" => nukesh,
        _ => {
            let near = nearest(shell, SHELLS);
            let hint = match near {
                Some(near) => format!("Is it `{near}`?"),
                None => format!("There are scripts for {}.", SHELLS.join(", ")),
            };
            return Err(Error::new(format!("there is no script for `{shell}`")).hint(hint));
        }
    };
    Ok(make(&nodes(commands)))
}

fn completions(env: &Env, given: &Given) -> Result<()> {
    let shell = given.only_operand("the shell's name")?;
    let script = script(shell, COMMANDS)?;
    env.say.lines(script.trim_end());
    env.say.object(&json!({ "kind": "completions", "shell": shell, "script": script }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::flag;
    use crate::outside::Scratch;

    /// A table with what the real one may hold: words below words, options
    /// with values, a command nobody types and words that need quoting.
    const TABLE: &[Command] = &[
        Command {
            name: "machine",
            group: None,
            operands: "",
            brief: "a test's machines: all of them",
            help: "",
            flags: &[],
            words: &[
                Command {
                    name: "start",
                    group: None,
                    operands: "",
                    brief: "start one",
                    help: "",
                    flags: &[
                        flag("memory", Some("MB"), "its memory"),
                        flag("headless", None, "no window"),
                    ],
                    words: &[],
                    run: None,
                },
                Command {
                    name: "keep",
                    group: None,
                    operands: "NAME",
                    brief: "",
                    help: "",
                    flags: &[],
                    words: &[],
                    run: None,
                },
            ],
            run: None,
        },
        COMPLETIONS,
    ];

    /// Every table the scripts are tried with: the real one, and one with
    /// words below words.
    const TABLES: [&[Command]; 2] = [COMMANDS, TABLE];

    fn all_names(commands: &'static [Command]) -> (Vec<&'static str>, Vec<&'static str>) {
        let mut words = Vec::new();
        let mut flags: Vec<&str> =
            EVERYWHERE.iter().chain([&VERSION]).map(|flag| flag.name).collect();
        let mut next: Vec<&Command> = commands.iter().collect();
        while let Some(command) = next.pop() {
            if command.brief.is_empty() {
                continue;
            }
            words.push(command.name);
            flags.extend(command.flags.iter().map(|flag| flag.name));
            next.extend(command.words);
        }
        (words, flags)
    }

    #[test]
    fn every_command_and_option_of_the_table_is_in_each_script() {
        for table in TABLES {
            let (words, flags) = all_names(table);
            for shell in SHELLS {
                let script = script(shell, table).unwrap();
                let tokens: Vec<&str> = script
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.'))
                    .collect();
                for word in &words {
                    assert!(tokens.contains(word), "{shell} lacks {word}");
                }
                for name in &flags {
                    // fish names an option without its hyphens.
                    let option =
                        if shell == "fish" { format!("-l {name}") } else { format!("--{name}") };
                    assert!(script.contains(&option), "{shell} lacks {option}");
                }
                assert!(!tokens.contains(&"keep"), "{shell} offers a command nobody types");
            }
        }
    }

    #[test]
    fn each_shell_reads_its_script_without_an_error() {
        let folder = Scratch::new("completions-syntax");
        for (shell, check) in [("bash", "-n"), ("zsh", "-n"), ("fish", "--no-execute")] {
            for table in TABLES {
                folder.write(shell, &script(shell, table).unwrap());
                let run =
                    std::process::Command::new(shell).arg(check).arg(folder.0.join(shell)).output();
                // A shell that is not installed checks nothing.
                let Ok(run) = run else { continue };
                assert!(run.status.success(), "{shell}: {}", String::from_utf8_lossy(&run.stderr));
            }
        }
    }

    /// What bash offers after `words`, the last being typed.
    fn bash_offers(folder: &Scratch, words: &[&str]) -> Option<String> {
        folder.write("bash", &script("bash", TABLE).unwrap());
        let quoted: Vec<String> = words.iter().map(|word| format!("'{word}'")).collect();
        let program = format!(
            "source \"$1\"; COMP_WORDS=({}); COMP_CWORD={}; _dukovo; echo \"${{COMPREPLY[*]}}\"",
            quoted.join(" "),
            words.len() - 1
        );
        let run = std::process::Command::new("bash")
            .args(["-c", &program, "bash"])
            .arg(folder.0.join("bash"))
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&run.stdout).trim().to_string())
    }

    #[test]
    fn bash_offers_what_may_stand_where_the_cursor_is() {
        let folder = Scratch::new("completions-bash");
        // Windows has no bash that reads the path of a script.
        if cfg!(windows) || bash_offers(&folder, &["dukovo", ""]).is_none() {
            return;
        }
        let offers = |words: &[&str]| bash_offers(&folder, words).unwrap();
        assert_eq!(offers(&["dukovo", ""]), "machine completions");
        assert_eq!(offers(&["dukovo", "--package", "machine", "mach"]), "machine");
        assert_eq!(offers(&["dukovo", "--v"]), "--version");
        assert_eq!(offers(&["dukovo", "machine", "--v"]), "");
        assert_eq!(offers(&["dukovo", "machine", ""]), "start");
        assert_eq!(offers(&["dukovo", "machine", "start", "--m"]), "--memory");
        assert_eq!(offers(&["dukovo", "machine", "start", "--memory", ""]), "");
        assert_eq!(offers(&["dukovo", "completions", "n"]), "nukesh");
    }

    /// What PowerShell offers after `line`, each with its words, or `None`
    /// where it is not installed.
    fn powershell_offers(folder: &Scratch, line: &str) -> Option<String> {
        folder.write("made.ps1", &script("powershell", TABLE).unwrap());
        folder.write(
            "try.ps1",
            "param($made, $line)\n. $made\n\
             $found = TabExpansion2 -inputScript $line -cursorColumn $line.Length\n\
             ($found.CompletionMatches | Where-Object ResultType -eq 'ParameterValue' |\n\
             ForEach-Object { $_.CompletionText + '=' + $_.ToolTip }) -join '; '\n",
        );
        // Windows' own is known by the first name, and the one for every
        // system by the second.
        let run = std::process::Command::new(if cfg!(windows) { "powershell" } else { "pwsh" })
            .args(["-NoProfile", "-NonInteractive", "-File"])
            .arg(folder.0.join("try.ps1"))
            .arg(folder.0.join("made.ps1"))
            .arg(line)
            .output()
            .ok()?;
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        Some(String::from_utf8_lossy(&run.stdout).trim().to_string())
    }

    #[test]
    fn powershell_offers_what_may_stand_where_the_cursor_is() {
        let folder = Scratch::new("completions-powershell");
        if powershell_offers(&folder, "dukovo ").is_none() {
            return;
        }
        let offers = |line: &str| powershell_offers(&folder, line).unwrap();
        assert_eq!(
            offers("dukovo "),
            "machine=a test's machines: all of them; completions=complete dukovo's words in a shell"
        );
        assert_eq!(offers("dukovo machine "), "start=start one");
        assert_eq!(offers("dukovo machine start --m"), "--memory=its memory");
        assert_eq!(offers("dukovo completions n"), "nukesh=nukesh");
        assert_eq!(
            offers("dukovo --package machine mach"),
            "machine=a test's machines: all of them"
        );
    }

    #[test]
    fn a_powershell_list_is_one_of_pairs_whatever_its_length() {
        let script = script("powershell", TABLE).unwrap();
        // Two pairs, one pair with a comma of its own, and none.
        assert!(script.contains(" = @(@('machine', 'a test''s machines: all of them'), @('comp"));
        assert!(script.contains("' machine' = @(,@('start', 'start one'))\n"));
        assert!(script.contains("' machine start' = @()\n"));
    }

    #[test]
    fn a_nukesh_file_has_a_line_of_tabs_for_each_option_and_position() {
        let file = script("nukesh", TABLE).unwrap();
        assert!(file.contains("\noption\t-p --package\tvalue\tthe app, in a workspace"));
        assert!(file.contains("\noption\t--memory\tvalue\tits memory\n"));
        assert!(file.contains("\noperand\t1\twords machine completions\n"));
        assert!(file.contains("\noperand\t2\twords start bash zsh fish powershell nukesh\n"));
        for line in file.lines().skip(1) {
            let fields = line.split('\t').count();
            assert!(line.starts_with("option") && fields == 4 || fields == 3, "{line}");
        }
    }

    #[test]
    fn an_unknown_shell_gives_the_nearest() {
        let why = script("bsh", COMMANDS).unwrap_err();
        assert_eq!(why.hint.unwrap(), "Is it `bash`?");
    }
}
