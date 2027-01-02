dukovo(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo - write, run, test, pack and publish an app for Dukovo

# SYNOPSIS

*dukovo* _command_ [_word_] [_options_] [_operands_]++
*dukovo* _command_ *--help*++
*dukovo* *--version*++
*dukovo*

# DESCRIPTION

*dukovo* is Dukovo's SDK in one command. It writes an app's project, builds
it for Dukovo, runs it on a Dukovo, tests, checks, packs and publishes it, on
Linux, macOS, Windows and Dukovo. It is not part of the image: a developer installs
it. Besides Rust it needs an SDK, which it fetches when a command first
needs one, after saying how large it is and where it goes, and asking once.
Dukovo has no Rust compiler of its own yet, so on a Dukovo an app is built
in a devbox (*devbox*(1)), with the *dukovo* for Linux.

An app is a Cargo package with a _bundle.toml_ beside its _Cargo.toml_
(*bundle.toml*(5)). A command that works on an app takes the one of the
folder it is typed in, or of the nearest folder above. Elsewhere in a Cargo
workspace it takes the workspace's only app, and with several asks for
*--package*, which names one from any folder of the workspace.

*dukovo* alone lists the commands by step, and in an app's folder says the
app's name, version and SDK.

# COMMANDS

*new* _name_ [*--kind* _kind_] [*--from* _sample_] [*--editor* _editor_] [*--github*] [*--id* _id_] [*--sdk* _number_]
	Writes a project that builds, runs and passes its test, in the new folder
	_name_, and makes a Git repository of it, unless there is no Git or the
	folder is in a repository already. _kind_ is *app* (a window, the
	default), *tool* (a window with pages beside a list: a chart, a table,
	settings, help and commands for AI clients, on made-up rows), *game* (a
	small game in a window, with its rules and tests),
	*command* (a program for the terminal), *service* (a network service) or
	*files* (fonts, pictures and other files, with no program).
	*--from* copies a sample instead: *counter*, *notes*, *tasks*,
	*preferences*, *clock*, *pictures*, *markdown*, *wordcount*, *comet*,
	*greenhouse* or *hello-http*. *new --list* says what each kind and each sample is, and
	writes nothing.
	*--editor* adds tasks to run and test the app for *code* or *zed*,
	*--github* the files with which GitHub tests, packs and publishes it,
	for an app at the top of its repository. The app's ID is
	_org.example.name_ unless *--id* gives one. The last part of the ID names
	the app's command, so one of the system's own, such as *search*, is
	refused. *--sdk* picks another SDK
	than the one *sdk use* chose, or than the one of this release of
	*dukovo*.

*init* [*--kind* _kind_] [*--editor* _editor_] [*--github*] [*--id* _id_] [*--sdk* _number_]
	Makes an app of the project in this folder: writes _bundle.toml_ and
	_rust-toolchain.toml_, shows what it would add to _Cargo.toml_, and
	changes no file without a yes. The options are those of *new*, but
	there is no _kind_ *tool* or *game*, which are whole programs.

*preview* [_name_] [*--png* _folder_]
	Opens a window with the app's previews: the functions marked
	*#[dukui::preview]*, each of which gives the app in a state worth
	seeing. The one that shows is the app itself, on this computer, and
	can be pressed and typed in. As a file is saved it is built again and
	goes on where it was. The window shows it in other themes, languages
	and sizes too, as a screen reader says it, and which golden pictures
	differ. _name_ is the preview it begins with. Ctrl+C closes the window.

	With *--png* no window opens: each preview, or the one named _name_, is
	written into _folder_ as a picture for each theme, language and size,
	such as _editor-long_titles-dark.png_.

	With *--page* no window opens: the app's page as the Store shows it is
	written to _target/dukovo/store.html_ and opened in the browser, each
	language in light and in dark. It comes from the folder _page/_ beside
	_bundle.toml_: _page.toml_, with _categories_ (one or two of internet,
	office, media, games, developer and tools) and _words_ to find the app
	by; _en/about.md_ and _en/new.md_, what the app is and what is new, with
	the same in the folder of each other language, such as _de/_; and
	_pictures/NAME-light.png_ with _NAME-dark.png_, at most 8 pairs, each
	side from 400 to 4096 pixels and each file 2 MiB at most. The texts are
	Markdown without pictures, HTML or characters that nobody sees, and
	their links are _https_ addresses. A language without a _new.md_ shows
	the English one. *check* says what is missing or too large.

*run* [*--watch*] [*--text*] [*--on* _machine_] [*--here*] [*--fresh*] [*--open* _file_]... [*--release-id*] [*--headless*] [*--name* _name_] [*--memory* _mb_] [*--cpus* _n_] [_file_.dkv] [*--* _words_]
	Builds the app and runs it from its folder on the test machine, which
	starts while Cargo builds, or on the one *--on* names: a computer
	*machine add* kept, or a test machine of another name. *--here* runs it
	on this computer, which is what a Dukovo does by itself. The app has
	its ID with _.dev_ behind it and data of its own, never those of an
	installed copy.

	Its log comes with the time of each line, and a refused permission is
	said once, when it happens. Ctrl+C stops the app, and then *run* says
	what it was refused and did not ask for, and what it asks for and has
	not used in its last five runs. While the app runs, the _commands_ folder is brought up to
	date with the code. An app that ends badly leaves its message, the
	lines of its code and the end of the log in
	_target/dukovo/report-\*.txt_, of which the last five are kept. A second
	*run* of an app takes its place on the machine.

	*--watch* follows the app's code and the files it reads: at each change
	the app is built and sent while the last one runs, and starts again.
	An app with a window goes on where the last one stood, by the recording
	that one leaves, and what could not be kept is said with its reason.
	One of which only words and pictures changed reads them and runs on.
	Code that does not build says what is wrong and leaves the app as it
	is. Ctrl+C ends it, with what the app was refused in all its starts.
	*Make a Test of This* in the app's inspector writes a test that begins
	at the chosen step, with its recording in _tests/recordings/_.

	*--text* is for an app that also works in a terminal, which
	_bundle.toml_ says with *terminal* = _true_ in *[app]*
	(*bundle.toml*(5)): the app is built and sent in the same way, and
	then its standard input, output and error are those of this terminal,
	on the test machine and wherever else *run* runs it. It is given
	*--text* before the words after *--*, and *run* ends with its exit
	status. No news of the run comes between: there is no log with times,
	no advice and no report. *NO_COLOR* is passed to it. Without the key,
	*run* says which lines to add.

	*--fresh* begins with no data, and *--open* hands the app _file_, up to
	32 of them, as the desktop does. The words after *--* go to the program.
	*--release-id* runs it under its own ID, *--headless* shows no window,
	and *--name*, *--memory* and *--cpus* say which test machine and how
	large: those work on the test machine only. From inside the machine,
	this computer is 10.0.2.2. A command ends *run* with its own exit
	status.

	With _file_.dkv it runs a package somebody made: it says what it is and
	who signed it, asks, signs it with your key and runs it in the same way.
	One that your key did not sign runs apart from your own build: its ID
	has _.dev-package_ behind it, it starts with nothing that another package
	left, and *--release-id* is refused. A bundle of files has nothing to
	run.

*test* [_name_] [*--on* _machine_] [*--junit* _file_] [*--explore* _time_] [*--* _words_]
	Runs the app's tests on this computer, with no machine and no screen,
	then those marked *#[dukui::test(machine)]* on the test machine, which
	starts clean from its snapshot. _name_ runs the tests whose names
	contain it, and the words after *--* go to the test programs. A
	person's computer named with *--on* lets no program type for it, so
	those tests still run on the test machine. A _name_ that no test has in
	its name is an error, and an app without tests is told that it has none
	yet. The end says what ran, how
	long it took, which was slowest and which golden pictures differ, and
	*--junit* writes the results as JUnit XML. What differs is in
	_target/dukovo/pictures/_ and _target/dukovo/golden/_, as it is now and
	with each place framed.

	The tests write the _commands_ folder, which says what the app offers
	scripts and AI clients, as the code declares it (*dukui-commands*(5)).
	Where the *CI* variable is set they compare it, and one that differs
	fails.

	*--explore* goes on for _time_, such as *60s*, *5m* or *1h* and a day at
	most, with the tests that use the app at random: each again and again
	with another seed, all with as much of the time. A failure is said when
	it happens, with its seed and the recording that *replay* plays. One that
	is still running when the time is up, long after the others of its test
	ended, is a failure too. The first seed is chosen by chance, or is that
	of _DUKUI_EXPLORE_SEED_.

*test* *--accept* [_name_] [*--* _words_]
	Runs the tests on this computer and takes the golden pictures that
	differ for those that should be: the ones whose names begin with
	_name_, or, after listing them and asking, all. It takes none where the
	*CI* variable is set.

*check* [*--fix*] [*--sarif* _file_]
	Looks for what a compiler cannot see, such as a permission the code
	uses and _bundle.toml_ does not ask for, or a word the app shows that
	no Fluent file holds, and for what would keep the app from being packed
	or installed. Then it shows every preview in each theme, size and
	language, and says what a person could not read, reach or make out.
	*dukovo-check*(7) has every rule. An app that says it works in a
	terminal is also started with no display and given *--help*, which it
	must answer without a window. *--fix* corrects what has one right
	answer, and says each change before it makes it. *--sarif* writes the
	findings as SARIF, with the paths that the files have in the Git
	repository, and code hosts show them beside the code. A check that ends
	early, as where the app does not build, writes those it had by then.

	What the _commands_ folder says may be of older code. Where every error
	is of that, *check*, *run* and *pack* build the app first, write the
	folder as the code declares it, and stop only for what is still wrong.
	With *CI* set they stop at once and write nothing: *test* on your
	computer writes the folder.

*trace* [*--on* _machine_] [*--here*] [*--fresh*] [*--open* _file_]... [*--profile trace*] [*--data*] [*--summary*] [*--save* _file_] [*--export chrome*] [*--headless*] [*--name* _name_] [*--memory* _mb_] [*--cpus* _n_]
	Runs the app as *run* does, taking the place of one that runs, and
	writes down each call it makes of the system: when, on which thread,
	how long it took and waited, and the line of the app's code it came
	from. Beside them are the app's commands, its views, layouts and
	frames, and the spans it marks itself with *dukui::span!*. When the app
	has ended, by itself, by its window or by Ctrl+C, a window shows all of
	that along the time, with the frames that came late and why. *Trace
	again* in it runs the app once more.

	The names of files and services and the addresses the app reached are
	in a trace. What it read and wrote is not: it is left out where the
	calls are written down, and *--data* asks for the first bytes of each.
	A trace with them is a file that only you may read.
	The app is slower for being watched, and the trace says by how much.

	An app is built as *run* builds it. *--profile trace* builds it as
	*pack* does, with the marks and the lines of its code: that shows how
	long things take in what others get. The other options are those of
	*run*. Only an app that runs from its folder is traced, never one that is
	installed.

	*--summary* prints the ten calls that took longest and each late frame
	with what held it up, *--save* writes the trace to _file_, and *--export
	chrome* writes it as JSON that _https://ui.perfetto.dev_ opens, to the
	file of *--save* or to _name_-trace.json in this folder. With any of them
	no window opens. The exit status is about the trace, and not about how
	the app ended.

*trace* _file_ [*--summary*] [*--save* _file_] [*--export chrome*]
	Shows the trace in _file_, which *--save* wrote, here or on another
	computer.

*replay* _file_ [*--to* _step_] [*--on* _machine_] [*--machine*]
	Builds the app and starts it as it stood at the end of the recording
	_file_, or once _step_ of it was played, and says how far it came and
	why no further. The app goes on from there. It opens in a window of
	this computer, on a Dukovo as *run* starts it, with *--machine* on the
	test machine, and with *--on* on a computer *machine add* kept or a test
	machine of another name. A failed test that explores leaves such a file
	in _target/dukovo/recordings/_, and _file_ may be a path from here or
	from the app's folder.

*words*
	Says for each language of the app how many of the messages of
	_i18n/en-US_ it has, which are missing, and which have an argument too
	many or too few.

*words add* _language_
	Writes the Fluent files of _language_, a BCP 47 tag such as *de* or
	*pt-BR*, one for each English file. Each message stands as a comment
	with its English above a place for the translation:

	```
	#     Delete { $name }?
	# delete-question =
	```

	The translator writes it after the *=* and removes the *#* and one
	space from each line. A message without a translation is shown in
	English. What a file holds already stays, and only what is missing is
	added.

*permissions*
	Lists what _bundle.toml_ asks for, each with what people read for it
	and the app's reason. After runs, it also lists what the app was
	refused and did not ask for, with the line of the code that tried, and
	what it asks for and has not used in its last five runs.

*permissions add* _name_ [*--why* _words_]
	Writes the permission _name_ into _bundle.toml_ with the reason people
	will read, and keeps the file's comments and order. Without *--why* it
	asks for the reason, and fails when no terminal is there to type it in.
	A permission that takes more than a reason, such as
	*network.listen*'s ports, is written as a table, and *dukovo* says
	how:

	```
	"network.listen" = { why = "Lets your phone send a note.", ports = [8080] }
	```

*permissions remove* _name_
	Takes the permission _name_ out of _bundle.toml_.

*pack* [*--out* _file_] [*--reproducible*]
	Looks for what *check* does, builds the app for release and writes the
	signed _.dkv_. If the code offers scripts and AI clients something else
	than the _commands_ folder says, it writes the folder first, or refuses
	where the *CI* variable is set. A command that the folder has and the
	program to be packed lacks, or the other way around, is an error.

	Beside the _.dkv_ it writes two files of the same name. _NAME.label_ is
	the package without its files: the manifest, the list of files with
	their hashes, your signature, and where each file lies in the _.dkv_. A
	store reads it to show what the app asks for before it fetches the rest.
	_NAME.symbols_ holds the names of the program's functions and the lines
	of its code, by which an address in a crash report is read. The program
	in the package has no lines and no symbol table, and only the names of
	its functions, packed; with *strip = true* in the project's
	*[profile.release]* it has none of them either. Keep the symbols of each
	version you hand out. Neither file is part of the _.dkv_. For an app that is
	published with a page, the pictures of its previews marked
	*#[dukui::preview(page)]* are beside it, in _target/dukovo/page/_.

	The same project gives the same bytes on Linux and Windows. With
	*--reproducible* it gives the same on macOS too, where the compiler
	otherwise chooses other instructions for some functions. The app then
	costs the processor a little more, most of all where it reads pictures.

	It says which files of the package Git does not know: they are in no
	commit, and may be some that were never meant to leave the computer.
	Where the *CI* variable is set, the app is built from the crates that
	the _Cargo.lock_ of the commit names and no others. A job whose build
	has to change that file fails, and one at the version's tag also where
	there is none; it says what to type.

	A job without the app's key signs the package with one it makes, for
	people who try it and for *publish --built*.

*publish* [*--notes* _file_] [*--test*] [*--first*] [*--built* _folder_] [*--reproducible*] [*--key* _file_]
	Puts out the version _Cargo.toml_ names, where *[publish]* in
	_bundle.toml_ says (*bundle.toml*(5)): in a folder that a web server
	serves, or on the pages of the repository on GitHub, with a release for
	each version. The first time it asks where to. There the app has its
	newest version as one file to install, its page, and its update feed,
	where computers that have it look once a day.

	It wants everything committed, the files that Git ignores too when the
	bundle holds them or the program is built from them, and a version
	higher than the last one. Then it checks, tests and packs the app, with
	*--reproducible* as *pack* does. The project has to be at the same
	commit after that as before, and no file that the program is built from
	may have been written meanwhile, by a test for example, also when it is
	as it was. It says what the version asks people for that the last one
	did not, and asks before anything is
	public: a version can be withdrawn, and never replaced. One whose
	release on GitHub has another file already is refused. GitHub is
	reached with *git*(1) and GitHub's own command *gh*, as the account that
	is signed in there.

	What is new comes from _file_ of *--notes*, or else from the version's
	section of _CHANGELOG.md_, the words of its tag, such as _v1.3.0_, or
	your editor. It is on the page and beside the update.

	*--test* puts out a version for a few people to try, at _test/_ below
	the address: _1.3.0-test.1_, then _1.3.0-test.2_. Who installs it from
	there gets the next test versions, and goes back by installing from the
	app's own page. The data stays, since it is the same app.

	Where _DUKOVO_KEY_ holds the key, as in a job of CI, *publish* builds
	nothing, since the code of each crate could read it. *--built* takes the
	package that *pack* left in _folder_ in a job without the key, checks
	that it is of the commit that is checked out, signs it and puts it out.
	In a project of *new --github*, *--reproducible* belongs on the line of
	_.github/workflows/dukovo.yml_ that has *dukovo pack*.
	In such a job the version's tag has to be at that commit, and the app
	has to have a version that was published before, from a computer.

	A feed that begins anew says nothing of the versions and withdrawals
	before it. *publish* therefore asks where the folder has none and the
	address cannot be reached to see whether it serves one, and where the
	pages of the repository have none and its releases have versions of the
	app. *--yes* does not answer that. *--first* says that the version is
	the app's first one there.

*publish* *--withdraw* _version_ *--because* _words_ [*--harmful*] [*--key* _file_]
	Takes a version back. People who have it are told why, in _words_, and
	get the next higher one, or the last one before it. With *--harmful*,
	for a version that does harm, computers also stop it at once.

*publish* *--renew* [*--key* _file_]
	Signs the app's feed again. A feed is good for 30 days, so that nobody
	can serve an old one as new, and each *publish* and *--renew* begins them
	anew. After them computers keep the version they have and take no other.
	*doctor* warns a week before.

*report* [*--package-at* _url_] [*--pictures-at* _url_] [*--than* _words_] [*--mark* _word_]
	Prints what the last *check*, *test* and *pack* found, as Markdown for the
	page of a job's run: how each ended, what is to fix, the tests that
	failed with what they wrote, the golden pictures that differ, what the
	app asks for that it did not before, and its size. The commands leave it
	in the folder _DUKOVO_REPORT_ names, and the GitHub Action does all of
	this by itself. The two addresses are where people get the package and
	see the pictures, and _words_ say what the size is compared with, such as
	*"on main"*.

*report* *--gather* _folder_ [*--mark* _word_]
	Copies the package into _folder_, and the pictures that differ as one
	page for a browser, each beside the one before it, and prints where each
	is, as *package=*_file_ and *pictures=*_file_. _word_ goes into both
	names, as in _notes-1.3.0-pr12.dkv_.

*key*
	Shows the developer key, which signs what you pack: its public half,
	when it was made and whether there is a copy.

*key copy* _file_
	Writes a copy of the key to _file_, protected by a password. Without
	the key nobody who has your app gets its updates.

*key use* [*--replace*] _file_
	Takes over the key of _file_, such as a copy from another computer.
	With *--replace* it takes the place of the key there is.

*key password* [*--remove*]
	Locks the key with a password, in place of the one it has, or with
	*--remove* has it without one. Each command that signs then asks for
	it once. On Dukovo it is not asked for while your keyring has it, which
	*bundle key password --keyring* does. Without the password the key is
	lost; copies keep the password they were written with.

*key move*
	Moves the app at hand from the key it is published with to your
	developer key, or to a new one if that is it. The old key signs a link
	to the new one, in the file _rollover_ beside _bundle.toml_, which each
	later version holds, and computers that have the app follow it. Commit
	both files. Nothing helps once the old key is lost: then the app needs a
	new ID.

*key github*
	Gives the key the app is published with to its repository on GitHub, as
	the secret _DUKOVO_KEY_ of the environment _release_, which only the jobs
	of tags such as _v1.3.0_ and of the main branch get. Whoever may push
	those can publish then. An environment of that name that is open to
	other branches, or has rules of its own, is for its owner to change
	first.

*machine list*
	Lists the test machines and the Dukovo computers kept by name.

*machine add* _user_*@*_host_ [_name_]
	Keeps a Dukovo computer by a name, over SSH as you use it, and lets it
	run your apps from their folders. That computer calls yours by the name
	that it has here, the first part of what *uname -n* says.

*machine start* [*--headless*] [*--memory* _mb_] [*--cpus* _n_] [*--name* _name_] [*--sdk* _number_]
	Starts a test machine: that of the app's SDK, or, outside an app, of
	the newest SDK here, unless *--sdk* gives another. *--name* names a
	second one of the same SDK, which is made when it first starts. A
	machine has 4096 MiB of memory and 2 processors unless *--memory* and
	*--cpus* say otherwise. *--headless* shows no window, and such a machine
	ends once nothing has used it for ten minutes.

*machine stop* [*--name* _name_] [*--sdk* _number_]
	Stops a test machine. Each start takes it up as it was made, so what
	was written on it is lost, as it is when its window is closed.

*machine reset* [*--name* _name_] [*--sdk* _number_]
	Stops a test machine and throws away its disk and its snapshot. The
	next start makes both again, which takes as long as the first.

*machine screen* [*--png* _file_] [*--name* _name_] [*--sdk* _number_]
	Takes a picture of a test machine's screen, in _screen.png_ unless
	*--png* names another file.

*machine shell* [*--name* _name_] [*--sdk* _number_]
	Opens a shell on a test machine, or on the computer *machine add* kept
	by _name_.

*machine remove* _name_ [*--sdk* _number_]
	Forgets a computer, or removes a test machine and what it holds.

*sdk list*
	Lists the SDKs here and those there are to fetch.

*sdk install* [_number_] [*--machine*]
	Fetches an SDK. Its test machine comes with the first command that
	needs one, or now with *--machine*.

*sdk use* _number_|*beta*
	Sets the SDK of the app at hand, or of the apps *new* writes.

*sdk remove* _number_|*--all*
	Removes an SDK, or everything *dukovo* made, and says how much room that
	gives. An SDK's test machines go with it, after saying their size and
	asking. Projects and the developer key stay.

*sdk update*
	Brings a newer *dukovo* where this one is a file that was downloaded.

*doctor* [*--fix*]
	Lists what this computer needs: Rust, the SDK, QEMU 8 or later with
	its UEFI firmware, the processor's virtualization, room on the disk, a
	C compiler for C code inside an app (Clang 20 or later), the developer
	key and the app at hand. Of the SDK it says whether it is the newest,
	when the network is there. Each line that is not good ends with what to
	type on this system. *--fix* runs those commands one by one, asking
	before each; what takes a person, such as turning on Windows' hypervisor
	as an administrator, it says. With nothing to do the report is a line
	each for the computer, the key and the app. An app published from here
	is named in the last week before its feed ends. With *--json* each row is
	an object.

*gallery* [_page_]
	Opens the window of *preview* with DukUI's gallery: every control on a
	page, each with the code that makes it, and a field that finds one by
	its caption or by its name in code. _page_ is the page it begins with,
	such as *sliders*. The gallery is built the first time, which takes some
	minutes, in a folder of the SDK's data for each release; that of another
	release goes. On a Dukovo, *dukui-gallery*(1) opens it without the SDK.

*docs* [_words_]... [*--open*]
	Shows the developer pages, those of developer.dukovo.org, which come
	with the SDK, so it needs no network. _words_ is what a page is
	called, such as *button*, or any words in it: one page is shown,
	several are listed, each with where it is, and a page is shown by that
	too, as in *dukovo docs reference/button*. Without words it says what
	there is. In an app's folder the pages are those of the app's SDK, and
	elsewhere those of the newest SDK here. *--open* opens the page in the
	browser, with its pictures, from the disk, and says its address.

*mcp*
	Gives AI clients the developer pages, and in an app's folder its
	check, its tests and pictures of its previews. The client starts it,
	as *AI CLIENTS* below says.

*completions* _shell_
	Prints the script with which _shell_ completes the commands and
	options: *bash*, *zsh*, *fish*, *powershell* or *nukesh*.

*build* [*--release*]
	Builds the app for Dukovo and prints where its program is. *run* and
	*pack* do this by themselves. *--release* builds what *pack* packs.

# AI CLIENTS

*dukovo mcp* speaks the Model Context Protocol on standard input and
output, and ends when its input does. It opens no socket and uses no
network. A client is told once how to start it, in its settings or in a
file of the project's. Most clients read this JSON:

```
{
  "mcpServers": {
    "dukovo": {
      "command": "dukovo",
      "args": ["mcp"]
    }
  }
}
```

Two tools are always there: *search_docs* finds developer pages by a name
or by words, and *read_doc* gives one as Markdown. It reads no other file
for a client.

Four more are there when the client starts it in an app's folder, which is
the only one they work on: *check* and *test* say what the commands of these
names say, *list_previews* names the app's previews, and
*picture_of_preview* gives the picture of one in the theme, text size and
language that are asked for. Many clients start it in the folder they have
open, and others have a setting for the folder.

*Those four build the app, which runs its build scripts, its macros and its
tests with your own access, on this computer and without a sandbox*, as
*cargo test* does. Connect a client in the folder of an app only if you
would build that app yourself, and remember that a client which can write
the app's code can have that code run this way.

Of its own, *dukovo mcp* writes only in the project's _target/_ folder,
besides what Cargo notes in its own folder at each build. It fetches nothing: what an app needs and is not here yet is an error that
says which command brings it. It starts no test machine, so *test* leaves
out the tests that need one, and it corrects, signs, packs and publishes
nothing. One call builds at a time, and the others wait. A call that the
client cancels ends with what it started. An answer has 64 KiB of text at
most: of a longer one the middle is left out, and the answer says so.

# OPTIONS

Every command takes these, before or after its words. *--* ends them.

*-p*, *--package* _name_
	The app, by the name of its Cargo package, in a workspace that has
	several.

*-y*, *--yes*
	Ask nothing, and take what would have been asked as agreed.

*--json*
	Write each line of news as an object of JSON on standard output, with
	what happened as *kind*.

*--quiet*
	Write errors only, those that *check* finds with them.

*-h*, *--help*
	Say what the command does and takes. *dukovo help* _command_ is the
	same.

*-V*, *--version*
	Say which *dukovo* this is. It stands alone, after no command.

# ENVIRONMENT

*DUKOVO_HOME*
	One folder for everything *dukovo* keeps, on every system.

*DUKOVO_SDK_MIRROR*
	Where SDKs are fetched from instead of the releases of
	_dukovo-os/sdk_, for a company or a school (*dukovo-sdk*(7)).

*DUKOVO_SDK_ROOT*
	The root to trust the packages of *DUKOVO_SDK_MIRROR* by, for one that
	signs its own.

*DUKOVO_KEY*, *DUKOVO_KEY_PASSWORD*
	The text of the key's file that *publish* signs with, and its password
	if it has one, for a job of CI.

*DUKOVO_REPORT*
	The folder in which *check*, *test* and *pack* leave what they find, for
	*report*.

*DUKOVO_CLANG*
	The Clang that compiles C code inside an app.

*NO_COLOR*
	When set, nothing is shown in color.

*CI*
	When set and no terminal is there to answer, what would be asked is
	taken as agreed, as with *--yes*. *publish* then wants the version's
	tag, and succeeds for a version that is out already.

*CARGO_TARGET_DIR*
	Cargo's target folder, where a run leaves what *permissions* reads.

*CFLAGS*, *CXXFLAGS*, *RUSTFLAGS*
	Left out of a build for Dukovo, since they are for the computer at
	hand. *CFLAGS_x86_64_unknown_radix* gives flags to the C code in an
	app.

*XDG_DATA_HOME*, *XDG_CONFIG_HOME*
	Move *dukovo*'s folders on Linux and Dukovo.

# FILES

_bundle.toml_
	What the developer says about the app (*bundle.toml*(5)).

_target/dukovo/_
	What a build and the runs leave: _advice.json_, which says what the
	app was refused and which permissions its last runs used, the reports
	of runs that ended badly, the pictures that differed in the last tests,
	the recordings of tests that failed as they explored, the last trace
	(_latest.dktrace_), and in _packed/_ the manifest of the version last
	packed and what it weighs. _mcp/_ is there while an AI client's call
	builds the app.

_~/.local/share/dukovo_
	SDKs, toolchains and test machines on Linux and Dukovo;
	_~/Library/Application Support/dukovo_ on macOS,
	_%LOCALAPPDATA%\\dukovo_ on Windows.
	The file _computer_ in it holds a number made up for this computer, which
	tells whether times were taken on it. It is in no bundle.

_~/.config/dukovo_
	The developer key and the choices, what was chosen in the preview
	window, and in _published/_ how new the feed of each app you published
	was; _%APPDATA%\\dukovo_ on Windows.

The completion scripts go where each shell reads them, for example:

```
dukovo completions bash > ~/.local/share/bash-completion/completions/dukovo
dukovo completions zsh > ~/.zfunc/_dukovo
dukovo completions fish > ~/.config/fish/completions/dukovo.fish
dukovo completions nukesh > ~/.local/share/nukesh/completions/dukovo
```

For zsh, _~/.zfunc_ is named in *fpath* before *compinit* runs. PowerShell
reads them by this line in the file *$PROFILE* names:

```
dukovo completions powershell | Out-String | Invoke-Expression
```

# EXIT STATUS

0
	The work was done, or the help was shown.

1
	The work failed. The message says why, and on the line below it what
	to do.

2
	The command line is wrong: an unknown command or option, or a missing
	or extra word.

# EXAMPLES

A first app:

```
dukovo new notes
cd notes
dukovo run
```

How a button is made, and every page about saving files:

```
dukovo docs button
dukovo docs save files
```

A permission and a second language:

```
dukovo permissions add network.outbound --why "Syncs your notes."
dukovo words add de
```

What held the app up, and the same for a report of a fault:

```
dukovo trace --summary
dukovo trace --save slow.dktrace
```

A first version for everybody, and the next one:

```
dukovo publish
dukovo key copy /media/stick/dukovo-key
git commit -am "Version 0.2.0" && dukovo publish
```

# SEE ALSO

*bundle*(1), *bundle.toml*(5), *devbox*(1), *dukui*(7), *dukovo-check*(7),
*dukovo-sdk*(7), *manifest.json*(5), *nukesh*(1)
