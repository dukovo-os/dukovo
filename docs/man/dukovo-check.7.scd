dukovo-check(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-check - what *dukovo check* looks for in an app, and how to put it right

# SYNOPSIS

*dukovo check* [*--fix*] [*--sarif* _file_]

*#[dukui::allow(*_rule_*, reason = "*_why_*")]*

# DESCRIPTION

*dukovo check* looks for what a compiler cannot see. It reads the project,
builds the app for Dukovo and reads the program, and then shows each of the
app's previews on this computer, without a window, and looks at what is
drawn as a person with other eyes, hands and words than yours would.

What it finds is an error or advice. An error is something that a person
cannot use, or that keeps the app from being packed: *check* ends with 1,
and *dukovo pack*, which looks for the same, packs nothing. Advice is for
you to weigh, and changes nothing. *--fix* makes the changes that have one
right answer, and says each before it makes it.

Each finding begins with the name of its rule, as in *error[contrast]*. The
rules are below, first those a preview is held to, then those of the
project.

# PREVIEWS

A preview is a function that gives the app, or one component of it, in a
state worth seeing:

```
#[dukui::preview]
fn a_thousand_notes() -> App {
    notes(sample::many())
}
```

*dukovo preview* shows it as you write it, and *dukovo check* looks at it in
each of these variants:

- in dark, in light and in high contrast;
- with text at 200 percent;
- in "Long words", which makes every message of the app two letters in five
  longer, as German would;
- in each language of the app's _i18n_ folder;
- from right to left, as Arabic and Hebrew are written;
- 400 points wide, as beside another window or on a phone;
- with every permission and the network refused.

What scrolls is looked at too: its first pages, down and to the side, and
its end. The clock of a preview stands at a day of September, so that the
same app has the same findings tomorrow. An animation that the app draws is
shown at its end.

The same line of code often makes the same mistake in many variants and in
several previews. It is one finding, which says where it was seen: its words
and colors are those of the first preview and variant it names. A finding
about something that no line of yours made is at the preview that shows it.

A state that no preview shows is not looked at. Write one for each state a
person comes to: with nothing in it yet, with one thing, with a thousand,
with a title that never ends, and with what went wrong.

# RULES OF A PREVIEW

*nameless*
	A control, a list, a grid or a table has no name, or a picture or an
	icon that the screen reader reads has no description. Who cannot see it
	hears "button" or "list, 12 items" and has to guess, and a voice cannot
	press it.

	Give the control its label, with *.icon_only()* where only its icon is
	to show, or a name with *.accessible_name(t!("*_id_*"))*. A picture or an
	icon that says nothing more than the words beside it is made with
	*image::decorative* or *icon::decorative*, and is not read.

*contrast*
	Words stand out too little from what is behind them: less than 4.5 to 1,
	or 3 to 1 for words of 24 points, or of 19 in bold, the numbers of WCAG 2.2.
	In sunlight, on a poor screen or with older eyes they are gone.

	The finding names both colors and the nearest color of the words that is
	enough. Better than that color is a token of the theme, which is right in
	every scheme. The words of a control that cannot be used now may be
	faint. The colors are read from the picture, so what fades a layer or
	lies behind it counts.

*cut-words*
	Words do not show whole. It is an error with text at 200 percent and in
	"Long words", which every app meets, and advice elsewhere.

	Let the words wrap, give them a width that grows, or put what stands
	beside them below. Where a list or a path has to cut them, show the
	whole in the tooltip or in a hover card: that is enough for this rule.
	The label of a button is not where a list has to cut: its tooltip
	repeats the label by itself, and who touches the button does not see it.

	Words are also cut where their element gets less room than it asks for,
	and they are drawn past its edge, over what is beside it. That happens
	when what is beside it asks for all the room there is: give that a
	height or a width of *Length::Fill*, so that it takes what is left.

*out-of-reach*
	The keyboard does not reach a control: it takes no focus and has no
	shortcut. Who uses no mouse, which includes a switch and a braille
	display, cannot use it.

	Build it of a control that takes the focus, or give its command a
	shortcut. What a canvas draws is reached when the canvas takes the keys
	with *.on_key(..)*.

*small-target*
	A control leaves a finger less than 24 by 24 points between its
	neighbors. It may be drawn smaller, as long as the room around it is
	its own.

	Give it padding, or its row more space.

*overlap*
	A control covers another, or words that are not its own. A press lands
	on the one above, and the other cannot be read.

	Lay them out beside each other. In a *stack!*, where covering is what
	you asked for, nothing is said, nor of the bar that *cx.show_note(..)*
	shows at the foot of the window for a while.

*names*
	Two controls have the same name and description, such as a "Delete" for
	each thing in a page. Who hears them cannot tell which is which.

	Say what each is of, "Delete Shopping", or put each in a group with a
	name. Rows of a list are told apart by their places, and two controls
	that send the same command to the same component need no telling apart.

*labels*
	A control shows one label and has another name. Who sees "Send" and
	says "click Send" is not understood.

	Begin the name with the label, or leave the name out. Signs such as the
	dots of "Share…" may be missing. A button of which only the icon shows,
	or a field with no label beside it, has any name.

*drags*
	Something can be dragged, and nothing the keyboard reaches does the
	same.

	Offer Cut, Copy or Move To on it, with the same effect.

*gestures*
	The pointer or a finger does something with an element, by a pan or a long
	press, that nothing the keyboard reaches does.

	Make the element a button, give the canvas that draws it *.on_key*, or
	have a menu or a shortcut send what a long press does.

*refused*
	With every permission and the network refused the window shows nothing,
	not a word, a control or a picture, or the app ends. A person may refuse
	any of them, at any time, and comes back to the app as it is then.

	Show what is there without it, and say what is missing and what the
	person can do.

*restless*
	The window does not come to rest within five seconds: commands keep
	coming, or something in it asks for the next picture forever, which
	empties a battery and moves what a person tries to read. The finding
	says what still went on. Work that only waits, as for a server that does
	not answer, leaves the window at rest.

	A clock changes once a second with *every*, and an animation has an end.

# ALLOWING ONE PLACE

A rule may be wrong about one place. The function that makes the elements
says so, with the reason:

```
#[dukui::allow(contrast, reason = "the name is in the title too")]
fn logo() -> Element<NotesCommand> {
    text(Text::data("notes")).opacity(0.6)
}
```

It counts for the elements that the lines of this function make, in every
preview, and changes nothing in the app. There is no list elsewhere and no
way to turn a rule off for the whole app, so that whoever reads the code
sees what was decided and why. Several rules take a line each. On a
function with *#[dukui::preview]* it also counts for what is wrong with the
whole window: *refused* and *restless*. An unknown rule, or none, or no
reason does not compile.

*unused-allow*
	Nothing breaks a rule any more where it is allowed. Take the line away,
	or write the preview that shows what it is for. (Advice.)

One rule of the project is allowed in the same way: *unrecorded*, for what
the function calls.

# RULES OF THE PROJECT

*bundle*, *project*, *manifest*, *files*, *icon*
	_bundle.toml_ or _Cargo.toml_ says something that no app can have, names
	a file that is not there, gives a command the name of one of the
	system's own or holds a line that nothing reads. The finding is at the
	line. *--fix* corrects a key that is one letter off, and takes away a
	*version* that _Cargo.toml_ has already. *bundle.toml*(5) has every key.

*fonts*
	A font that the bundle brings for every program is damaged, too big or
	of a kind that Dukovo does not read, or there is something in the bundle
	that is no font: an install would refuse it. The finding names the file
	and says what to do. *bundle.toml*(5) has the bounds under FONTS.

*permissions*
	The code uses what _bundle.toml_ does not ask for, so the app would be
	refused it. *dukovo permissions add* writes it with the reason people
	will read.

*web-pages*
	The code opens web pages, and _bundle.toml_ does not say so in *uses*, so
	the system would start no web engine for the app and no page would show
	(*bundle*(1), WEB PAGES). The finding has the line to add.

*commands*
	A command that the last packed version had is gone or takes less, while
	the major version is the same: scripts, shortcuts and AI clients that
	use it would stop. Keep it, or give the app a new major version. What
	else is wrong with a command is told by the rules of
	*dukui-commands*(5), by their own names.

*commands-folder*
	The _commands_ folder, from which the bundle says what scripts and AI
	clients can do, is not what the code declares. A file whose commands the
	program does not have would offer what does not work: delete it. A
	command that the folder lacks is advice, since *dukovo run*, *dukovo
	test* and *dukovo pack* write it. It is an error for the program that
	*dukovo pack* packs, as is a command in the folder that the program
	lacks. Commands of another crate of the app's workspace are offered to no
	script or AI client, which is advice too.

*unanswered*
	A command, a service or a bundle of files has a _commands_ folder.
	Scripts and AI clients would be offered what it names, and only an app
	with a window answers them, so every call would fail. Delete the folder.

*unrecorded*
	A function asks the clock or chance by itself, as with *Instant::now()*
	or *rand::random()*. *dukovo run --watch* and *dukovo replay* bring the
	app to where it stood by running its commands again. What *cx* gave it
	then is in the recording; what it asks elsewhere has another answer now,
	and the app may go another way. (Advice.)

	Use *cx.now()*, *cx.random()* and *cx.new_id()*, and in a view
	*dukui::system::now()*. A test can set those, too. Looked at are the
	methods of a component or a model, every function that takes a *Cx* or a
	*ModelCx*, and what these call in the same file. What a task or a thread
	asks is right: its result comes in as a command, which is recorded.

	Where the answer changes nothing in the app, as in a line of its log,
	allow it on the function.

*chart-words*
	A chart is made with no *.describe(*_words_*)*. A screen reader reads its
	numbers, and nothing says what they are of. Advice.

*destructive*
	A command of the commands folder is marked *destructive*, it neither asks
	first nor names an undo step, and no code of the app records one with
	*cx.undo*. Give it *confirm* and a *.confirm* question, or record how to
	take it back. Advice.

*words*
	The app shows words that are in no Fluent file, a message is
	translated to no language, or a translation asks for something that the
	English message is not given.

*previews*
	A preview cannot be shown, or the previews do not build. An app made
	with DukUI that has no preview is told so. (That one is advice.)

*terminal*
	An app that works in a terminal, which _bundle.toml_ says with
	*terminal* = _true_ in *[app]*, is built for this computer and started
	with no display and *--help*, as somebody at a terminal starts it
	first. It has to print an answer and end with 0 within 20 seconds, without
	waiting for its input, and open no window. So *main* reads its words
	before anything else, answers *--help* and returns, and launches a
	window only where *dukui::can_show_windows* says one can open:

```
if std::env::args().any(|word| word == "--help") {
	print_help();
} else if text || !dukui::can_show_windows() {
	play_in_text();
} else {
	app().launch()?;
}
```

*licenses*
	A crate of the app is under a license that asks for something. (Advice,
	and no legal advice.) *dukovo pack* writes the licenses of all crates
	into the bundle by itself. What it cannot do for you:

	- The GPL and those like it want whoever gets the app to get its source.
	  Give the app a license that goes with it, or take another crate.
	- The LGPL wants whoever has the app to be able to link it again with
	  their own version of the crate.
	- A crate came without the text that its license wants carried along.
	- *dukovo* does not know the license: somebody has to read it.

*page*
	The folder _page/_, from which the Store shows the app (*dukovo*(1),
	*preview --page*): what is missing, too large or not shown there. Pictures
	in a text, HTML and links that are not _https_ are errors; a page without
	pictures, words to find it by or notes on what is new is advice.

*own-settings*
	The _config.toml_ in Cargo's home, _~/.cargo_, changes the release
	profile or has flags for every system. Cargo puts it over what the
	project says, so the same code gives another package on a computer that
	does not have that file, and flags such as *-Ctarget-cpu=native* make a
	program that other computers cannot run. (Advice.)

	Take the setting out there. If the app needs it, a profile belongs in
	the project's _Cargo.toml_, and flags in its _.cargo/config.toml_.

*size*
	The bundle is more than a tenth and a megabyte larger than that of the
	version last packed. The finding says which part grew. *dukovo check*
	compares the project's own files, and *dukovo pack* the whole bundle.
	(Advice.)

*start*
	A preview takes longer to open than it did in the version last packed,
	by more than a tenth and 100 milliseconds. Times are compared only on
	the computer that took both. (Advice.)

# FILES

_target/dukovo/packed/_
	What *dukovo pack* keeps of the version last packed of each app: its
	manifest, and in a file beside it the size of each part and the time
	each preview takes to open.

# FOR A PROGRAM

With *--json* each finding is an object with *kind* "finding", its *level*,
*rule* and *text*, and where they are known its *file*, *line* and *column*,
the *fix* in words, and the names of the *previews* and *variants* that show
it. The variants are called *dark*, *light*, *high-contrast*, *text-200*,
*long-words*, *right-to-left*, *narrow*, *refused* and, for a language, by
its tag.

*--sarif* writes a file in SARIF 2.1.0, which code hosts show at the line:

```
dukovo check --sarif check.sarif
```

# SEE ALSO

*bundle.toml*(5), *dukovo*(1), *dukui*(7), *dukui-commands*(5),
*dukui-inspector*(7)
