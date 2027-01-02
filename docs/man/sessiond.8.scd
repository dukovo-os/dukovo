sessiond(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

sessiond - the graphical sign-in, the lock screen and the people's sessions

# SYNOPSIS

*sessiond*

# DESCRIPTION

sessiond draws what a person sees before and between their desktops on
the screens: the sign-in, the lock screen and the secure screen. It
opens each person's graphical session through *authd*(8), lends the
screens to the window server of the session in front (*windowd*(1), *A
SCREEN SESSION*), and takes them back to lock it (ADR 1120). It runs as
the account *session*, a service account that *authd* makes when it
starts if it is missing, with the home _/system/state/sessiond_ and no
password. The account is the one member of the group *display* (number
13), which *authd* makes with it: the kernel lets that group open the
display's control file and read the input layer's, which are root's
otherwise, and _sessiond.toml_ names it. It is started by *spark*(8), and Desktop installs turn it on
(ADR 1063); on any other install _sessiond.toml_ ships off.

sessiond has console 7, the graphical console that *consoled*(8) lends
it when started with *--graphical 7* (*THE GRAPHICAL CONSOLE*). It
draws with the window frame library that *windowd* draws its own panels
with, so the words and controls are the desktop's to the pixel. No
wallpaper exists yet: the screens draw the theme's ground color,
shaded.

Up to 8 people have a session at once. A session not in front keeps
running, locked and behind.

# THE SIGN-IN SCREEN

The time and date are at the top left, the people in the middle, the
accessibility menu at the bottom left, the power button at the bottom
right. The screen takes the look of _/system/settings/windowd.json_
(*windowd.json*(5)): the theme's scheme, its color, intensity and size.
A theme that is *"by-time"* there is the light one or the dark one by the
file's hours, and changes within a minute of them.

There is a tile for each person's account, from the list *authd* gives
(*tiles*), the person who signed in at the screen last first. A person
who has a session has *Signed in* under the name. Choosing a tile shows
that person's panel: the password field, a line when Caps Lock is on,
and Back (*Esc*) to the tiles. With one person on the machine, the panel
shows at once. With *show-people = false* (*session.toml*(5)) the screen
asks for a name and a password and says nothing about whether the name
exists.

The password goes to *authd*, which checks it. A wrong one says *That
password is not right.* After the free tries the field waits, and the
screen counts down the seconds *authd* says. Nothing locks the account.
When the password is right and the account may not sign in, the panel
says why in these words:

- *This account is turned off. An administrator can turn it on.*
- *This account ended on* a date*. An administrator can give it a new end
  date.*
- *You can use this computer again at* a time*.*
- *This account cannot sign in here.*
- *Too many people are signed in. Someone needs to sign out first.*
  (SES-101)

A person who signs in with a security key or smart card too (*user*(8),
*SECURITY KEYS AND CARDS*) has *Use a security key* under the field. It turns
the field into *Security key PIN*, and *Use your password* leads back, also while
the key blinks, as *Esc* does. Enter in the empty field uses the key's own
fingerprint reader. Once the PIN is typed the screen says *Plug in your security
key if it is not, and touch it when it blinks.* *authd* has the key asked (*key-proof*), and sessiond gives
its ticket where the password would have gone. Where the name is typed, the link
shows for every name once anyone here signs in with a key. The lock screen has
it in the same way, and so do the prompts for a password of a program and of
work with files, for a person whose key is for *elevate*(8).

An account whose password is to be changed at its next sign-in shows
*Choose a new password*, with New password and Confirm fields and the
words of the password policy, and signs in once *authd* has accepted
the new one (ADR 1115).

A person's session opens as follows. sessiond makes a display holder
and a socket pair for the session, the link (*THE LINK*), and sends
*authd* *screen-session* with them. *authd* starts the session's keeper,
which starts the window server, and the window server says *up* on the
link. sessiond lends it the front and sends *screen-ready*. If the
window server has not said *up* in 15 seconds, sessiond ends the session
and the panel says *Your desktop did not start. Try again, or use a text
console with Ctrl+Alt+F2.* (SES-102).

# PICTURES

A person's picture (ADR 1127), which *user picture* (*user*(8)) sets and
*authd* keeps, shows in the circle on their tile, on their panel and
on their lock screen, in place of their initials. sessiond never
decodes it. It starts itself again as *sessiond --decode* _side_, as the
account *session*, with the file as standard input and a pipe for the
pixels: the child limits its own memory to 192 MiB and lets go of the
root of its view, so that it can open nothing, reads at most 512 KiB,
checks the picture's size again (4096 by 4096 pixels at most), decodes
the PNG or JPEG, crops its middle square, scales it to _side_ pixels
and writes it back. It has 2 seconds in all; one that crashes, fails or
takes longer is ended, and the tile shows the initials as for a
person with no picture. A part of a picture that is transparent shows the
circle's color.

sessiond keeps each decoded picture for each account and side, keyed by
the file's inode, size and time of change, so a picture that was
replaced or removed shows at the next draw. Tiles draw at 112 points
and the panel at 144. It decodes only the tiles that show (6 at most)
and the panel's person. A picture that does not decode is said once in
the log, *sessiond: the picture of* _NAME_ *does not decode*, and is not
tried again until the file changes.

# THE AUTOMATIC SIGN-IN

With *auto-sign-in* in _/system/settings/session.toml_
(*session.toml*(5)), sessiond opens that account's session by itself at
its first start after each boot, with no password, and says *sessiond:
signs* _NAME_ *in by itself*. It marks the first start with
_/system/live/sessiond/booted_; a start after sessiond ended opens
nothing. *authd* checks the account again (*screen-start*): an
administrator's is refused (SES-104), and so are the guest, a disabled
or ended account, one outside its managed hours and one that must choose
a new password. The log then says *sessiond: cannot sign* _NAME_ *in by
itself:* and the words, or *sessiond:* _NAME_*'s session did not start:*
and the words, and the sign-in screen shows as usual. The session's
keyring stays closed until its first unlock with the password.

# THE TIME-UP LOCK

When a managed person's hours end, *authd* tells sessiond that their
programs pause (*pausing* _N_ on *screen-events*), and sessiond tells the
programs what it tells them before the machine sleeps, so that they save
what they hold. Two seconds later *authd* freezes them and says so
(*frozen* _N_ _UNTIL_). sessiond locks
the session at once and says *sessiond: session* _N_ *of* _NAME_ *is
past its hours, locked*. The lock looks like any other until the
person's right password is typed. Then the panel says *Time is up. Your
programs are paused, not closed.*, when they can use the computer again,
and offers Ask for more time and Switch user. Ask for more time sends
*authd* *ask-time-for* with the password typed at that lock, which
sessiond keeps only while that page shows and wipes with it, and the
panel says the time was asked for. When a manager gives more time, or
the next window starts, *authd* thaws the programs (*thawed* _N_),
sessiond says *sessiond: session* _N_ *has time again*, the programs hear
that they woke, and the lock screen is the ordinary one.

# LOCKING

A session locks when:

- the person presses Super+L, or runs *session lock*;
- the person chooses Lock on the secure screen;
- the person has not touched the keyboard or the pointer for the time
  they set (*IDLE*);
- the person switches to another person's tile, or runs *session
  switch*.

sessiond draws the lock screen into its own state, tells the window
server *give-back*, and takes the front back 500 ms after it asked if the
window server has not given it. It then says *locked* on the link. The
window server stops drawing and its programs keep running. The lock
screen shows the time and date, the person's name and *Locked*, a
password field and Switch user. It takes the look of the person, which
the window server sends as *look*, and not that of the machine.

The password goes to *authd* (*screen-unlock*). sessiond keeps a lock
generation for each session: it counts each lock, switch and end. When
*authd* answers *ok*, sessiond opens the session only if the generation
is the one it had when it asked, so an answer that comes after the
screen locked again opens nothing. On *ok* it lends the front back and
says *unlocked*.

# SWITCHING

Switch user, on the lock screen, the secure screen or by *session
switch*, locks the session in front and shows the tiles. A person who
has a session unlocks it with their password. A person who has none
signs in. Sessions not in front are locked and behind. When 8 sessions
are open, the ninth sign-in is refused with SES-101.

The sound of the sessions behind is not muted: the audio of Radix has
one player for each output, and programs write to the OSS files
directly, so *audiod*(8) has no streams to mute. What a service needs
to do it when it can is the *follow* request (*THE SOCKET*, ADR 1130).

From a session, Ctrl+Alt+F1 to F6 shows a text console. The window
server sends *console* _N_ on the link, sessiond takes the front back,
tells *consoled* to show the console, and lends the front back to the
window server when the person returns to console 7. The session stays
as it was, and its lock clock goes on.

# THE SECURE SCREEN

Ctrl+Alt+Delete in a session makes *consoled* pass the key's hold to
sessiond (*radix-display*(2), *ATTENTION_PASS*), which shows the secure
screen. It says *Signed in as* _Full name_ (_name_), or *No one is
signed in here* at the sign-in screen. The choices are Lock, Switch
user, Sign out, Change a password and Cancel. *Enter* takes the one
that has the focus, and *Esc* is Cancel. Lock and Switch user recall the
front from the window server while the hold stands, so the window
server never reads a key in between. Cancel ends the hold and the
session is in front as it was.

Change a password asks for the current password, the new one and its
confirmation, and sends them to *authd* (*passwd*). A second
Ctrl+Alt+Delete while the screen shows, or while sessiond does not
answer, shows *consoled*'s own menu.

On the sign-in and lock screens sessiond is in front already, so the
key clears the password field and the screen says *This is the system's
own screen.* for 3 seconds. With *secure-key = "required"*
(*prompt.toml*(5)) these screens say *Press Ctrl+Alt+Delete to sign in*
or *to unlock* and take no character of a password until the key was
pressed while they showed.

A password is typed only on sessiond's screens. It is held in a buffer
that is wiped when the screen is done with it, goes to *authd* alone,
and is never spoken by the screen reader, written to braille or logged.
The field reads as *password, N characters*.

A password that a program asks for on the person's behalf is typed here
too (ADR 1123). The prompt names the program, the app it was started in
and the command. Before the prompt of a program that runs within an app
shows, sessiond asks the session's window server what the app is called
and which AI client may be behind the ask, and waits a second at the most.
The app's name stands where no program the session started is known, and
a client is named on a line of its own: *Terminal's client ran Repair
Disk in Disk Manager 2 hours ago. This may be its request.* Without an
answer in time the prompt shows without it, and a prompt that shows does
not change.

Work with files that needs an administrator is allowed here (ADR 1222). The
prompt has the words that *authd*(8) made from the plan of the work: what is
done, with which files, where, and what else it means.

What opens a drive that BitLocker locked is typed here too (ADR 1223): its
password, or its recovery key of 48 digits, which stands as groups of dots.
The prompt goes from one to the other when the drive takes both, says which
group of the recovery key is mistyped before it is sent, and has a box, *Keep
it in my keyring*, while the person's keyring is open.

# SIGNING OUT

Sign out on the secure screen, or *session sign-out*, sends the window
server *sign-out* on the link. The window server closes its windows and
answers *sign-out ready* when none holds unsaved work. It answers *sign-out
canceled* if the person cancels. sessiond then sends *authd*
*end-screen-session*. *authd* ends the processes of the session, and
sessiond shows the tiles. A window that holds unsaved work makes the window
server show its sign-out sheet, say *sign-out held*, and wait for the person
(ADR 1129).

*session end* _N_ sends *sign-out forced*, which nothing can hold: the
programs are told, windowd answers *sign-out ready* once each has said that
it kept what is unsaved, or after 5 seconds, and a session whose window
server does not answer is ended after 6. A session whose person is past
their hours ends at once, as its programs are paused.

The same happens to every session when the machine shuts down or restarts,
whoever asked for it: *spark*(8) says so before it stops the first service,
and goes on once the last session has ended, or after 10 seconds. An account
that *authd* ends is not waited for: its processes end at once.

While a job of the person's file service still copies, moves or deletes, and
the session is their last, whose end would stop it, sessiond asks first, over
the dimmed session and before the window server hears of the sign-out (ADR
1222). It says what is not finished, *Copying 214 files is not finished*, and
how long it takes yet, and offers three answers: to stop the work and sign out,
to stay, or to sign out when the work is done. With the last the person works
on, or locks the screens and leaves. Shutting down and restarting from a session
ask the same. *session end* and the end of an account do not ask. When *authd*
is started again meanwhile, nobody is signed out for work that ended unseen.

# THE POWER BUTTON

At the bottom right of the sign-in, lock and secure screens, the power
button offers Sleep, Shut down and Restart. Sleep ends nothing and asks
nothing (*SLEEP*). Before it does either of the others, sessiond looks at
who is signed in:

- With no one signed in, anyone may. With *power-at-sign-in =
  "administrators"* (*session.toml*(5)), the screen asks first for the
  name and password of an administrator, which *authd* checks (*check*).
  The same holds at a lock screen and at the tiles.
- From the secure screen of an unlocked session with no other session,
  that session signs out as above and the machine powers off or
  restarts: once the session has ended, or after 10 seconds if its
  window server does not answer. While its sign-out sheet asks the
  person the machine waits, and it stays on if they cancel.
- From a lock screen or the tiles, no list of windows is shown, since it
  would show a locked person's windows to whoever stands there. If one
  locked session is the only one, the screen says *Name is signed in.
  Open programs will close, and work that is not saved may be lost.* with
  Shut down and Cancel.
- With other people signed in, the screen says how many and that they
  may lose work, and asks for an administrator's password: the person's
  own if they are one. The machine then powers off or restarts, and
  their sessions end with it: shutting down stops their programs, and no
  sheet shows for them (ADR 1129).

The desktop's own power menu asks on sessiond's socket (*restart*,
*shut-down*, THE SOCKET) and goes by the rules of the secure screen. With
other people signed in it does nothing and says so: an administrator's
password is typed on the secure screen alone.

sessiond asks *consoled* to run the command, on the connection of its
loan (*power off*, *power restart*): *consoled* runs them as its own menu
does (*reboot*(8), *poweroff*(8)), and takes the line from the graphical
borrower only.

# ACCESSIBILITY BEFORE SIGN-IN

The button at the bottom left opens a menu of five switches: Screen
reader, Magnifier, High contrast, Larger text and Sticky keys. They are
kept for the sign-in screens in _/system/state/sessiond/access_. The
screen reader speaks sessiond's screens with the same library and speech
service as the desktop's (ADR 0881), and Super+Ctrl+S turns it on and off.
sessiond has *consoled* start and stop that service, *readerd*(8), with the
switch (*reader on*, *reader off* on the connection of its loan), so that a
person hears the screen on a computer whose *reader.toml*(5) has the reader
off. No password is asked. In a session the person turns it on or off by a
request to sessiond (*reader*, THE SOCKET) or by the same keys, which this
menu's switch then follows, and it stays as it is until someone at the
screen changes it. The switch is on as well while the reader runs for the
whole computer (*reader*(1)). The
magnifier shows the screen twice as large around the focus. What is on
at sign-in is told to the new session's window server (*access* _ID_
*on*|*off*) for its first start, and the person's own settings take
over after that. The screen reader is not told that way: it reads the
session as it read the sign-in (THE SCREEN READER).

# THE SCREEN READER

*consoled*(8) tells sessiond, on the connection of its loan, whether
something reads the screens to the person: the screen reader's voice, a
braille display, or both. sessiond's own screens it reads itself: the page
whole as it comes to the front, then what changes. A field for a password
says how many characters it holds, and never which.

What a session's windows hold is read by the session's own reader,
*desktop-reader*(8). While something reads, each window server has a
connection to sessiond for that alone, which *reader comes* on its link
brings (ADR 1188). Its lines are those of a borrower's reader in
*consoled*(8), *LENDING THE SCREENS*. A window server that writes any
other line there is hung up on, with this in the log, and is given no other
connection until it is started again:

	sessiond: the screen reader of session 41 is heard no more

sessiond passes on to consoled what the reader of the session in front
says, and its text screen for a braille display. What another session's
reader says is dropped, so that a person hears nothing of a session behind
theirs, and nobody at a locked screen hears what is behind the lock. What
was still being said ends as another session or screen comes to the
front. A session that is not locked is read on while idle has the screens
off. What a braille display types goes to the session in front, or into
sessiond's own screens, and counts as input: it turns the screens on, as a
key does.

# IDLE

The kernel keeps the time of the last key, button or touch that any
device reported (*INPUT_LAST*, *radix-input*(2), ADR 1124). sessiond
reads it from _/devices/input/control_ and sets one timer for the next
step. It does not poll. The steps are counted from that time:

- Lock after the person's *session.lock_after* (*windowd.json*(5),
  default 300 seconds, 0 never), and never later than the machine's
  *lock-after-most*.
- Screens off after *screen-off* (600 seconds) with a session in front,
  and after *sign-in-screen-off* (60 seconds) at the sign-in screen. The
  next key or click wakes the screens and reaches no program. If the
  lock time has passed, the lock screen shows.
- The machine sleeps after *sleep-on-battery* (900 seconds) on battery,
  and after *sleep* (never, as built) while it is plugged in (*SLEEP*).

A window server that asks for the screen to stay on sends *inhibit*. While
one is held, no step runs, except the lock that *lock-after-most*
sets. At a text console *consoled* is in front and sessiond keeps only
each session's lock clock: it runs from when console 7 left the front,
and only input while console 7 is in front renews it.

On battery the screens turn off after *screen-off-on-battery* (300
seconds) instead of *screen-off*. With a backlight, the panel dims to 30
percent of its level 15 seconds before the screens turn off, never
brighter than it was, and the next input brings the level back.

# THE LID

The lid of a laptop is an input device that *inputd*(8) hands sessiond
alone, untied, so that it is heard whoever is in front (ADR 1134). When
it closes, sessiond says *sessiond: the lid closed* in the log, locks
the session in front if its person's *session.lock_on_lid* is on
(*windowd.json*(5); *sessiond: the lid locks session* _N_), and turns
the screens off. Opening it, or a key or a click while it is closed,
turns them on again, and the lock screen shows if the session locked.
Every window server is told *lid closed* or *lid open*. The lid's state
is read when *inputd* hands it over and again when its reports resume
after a hold, so a change made meanwhile, or while *inputd* started
again, is acted on then. A machine
started with its lid closed keeps its screens on until the lid opens and
closes.

What closing the lid does is the machine's to set, with *lid-close* and
*lid-close-on-battery* (*session.toml*(5)). As built the machine sleeps
too, unless a screen other than the laptop's own shows. With *"lock"* it
does the above alone, and with *"nothing"* it says the line in the log and
nothing more.

# SLEEP

sessiond asks *spark*(8) to put the machine to sleep (*power*(8), ADR
1183) when the lid closes, when nobody has used it for a time, when
Sleep is chosen in the power menu, when the sleep key is pressed, here or
in a session, and when the power button is pressed if *power-button* is
*"sleep"*. The log says which: *sessiond:* _WHY_ *puts the machine to
sleep*. If it cannot, it says *sessiond: the machine stays awake:* _WHY_.

Whoever asks for a sleep, sessiond hears of it first and gets the screens
ready. It locks the session in front if its person's
*session.lock_on_lid* is on, tells every window server, which tells the
programs (*dukovo-power*(7)), and turns the screens off. The programs
have half a second. The machine sleeps once the front is back with
sessiond, so that it never wakes to an unlocked desktop that was to be
locked.

When the person woke the machine, with a key, the power button or the
lid, the screens turn on. After any other reason, such as the end of
*power sleep --for*, they stay off, and the machine sleeps again by
itself as *Idle* has it, or after a minute if its lid is closed.

sessiond hears the presses of the power button while *power-button* is
*"sleep"* or *"nothing"*. Otherwise they are Spark's, which shuts the
machine down, and so they are if sessiond does not answer.

# BRIGHTNESS

sessiond owns the brightness of the panel's one backlight (ADR 1135),
_/devices/backlight/_*name*, and says which it took in the log: *sessiond:
the brightness is* _NAME_*'s, a* _TYPE_ *backlight*. The level moves in
16 steps on a square curve, so that the steps look even, and never below
1 percent of the most for a *firmware* backlight or 5 percent for a
*raw* one, which may turn the panel off. The brightness keys step it up
and down, the cycle key steps it up and from the brightest goes back to
the dimmest, and the zero key goes to the dimmest: at sessiond's own screens it hears the keys
itself and shows the level near the bottom of the screen; in a session
the window server asks (*brightness* on the link) and shows the level it
is told. A session behind is not heard. The level is kept two seconds
after the last change in _/system/state/sessiond/backlight_ and set
again when sessiond first starts after a boot.

# SOUND, POWER MODE AND EJECT

The person in front changes the volume and the power mode and ejects a
volume through sessiond (ADR 1209). *audiod*(8) owns the sound: sessiond
asks each change on audiod's socket and waits for it in its loop, so
that a slow audiod holds nothing up. While a session is in front sessiond
holds the volume keys (*keys mine*): a window server says *volume* on the
link, and sessiond answers with the level to show. The power mode and the
eject are *authd*(8)'s work, which sessiond asks for.

# THE BATTERY

sessiond reads the batteries and adapters through the library
*hardware power* uses, when _/kernel/supply_changes_ moves and every
minute while a battery charges or discharges (ADR 1136). The charge
shows at the bottom right of the sign-in, lock and secure screens, and
each window server is told it for the first line of its list of windows.
Plugging the charger in or pulling it shows the level, *Charging* or *On
battery*, on the screen in front, and says the words in the log
(*sessiond: Charging, 75%*). At 10 percent the person is warned once,
and at 5 percent again, urgently; the warnings come again only after the
battery has charged.

At *battery-critical* percent (3 as built, *session.toml*(5)) the battery
is almost empty. The person is told, on the screen in front, that the
machine shuts down in 60 seconds, or sleeps with *battery-critical-does =
"sleep"*. Plugging it in calls that off. A machine that sleeps wakes
when its battery falls to that charge, so that it can shut down.

# THE LINK

The link is a socket pair, one line a message, between sessiond and a
session's window server. sessiond accepts only the lines below and
drops others with a line in the log.

From sessiond:

*front*
	The window server is lent the front.

*give-back* _WHY_
	Return the front within 500 ms.

*locked*, *unlocked*
	The state of the session.

*console-done*
	The text console was shown and left.

*sign-out*, *sign-out forced*
	Begin signing out.

*access* _AID_ *on*|*off*
	What was turned on at sign-in.

*reader comes*
	Something reads the screens to the person. The window server's end of
	the connection for its reader comes with the line, as a descriptor
	(THE SCREEN READER).

*lid closed*, *lid open*
	The lid moved.

*level brightness*|*volume*|*muted*|*charging*|*battery* _PERCENT_
	Show the on-screen level: the brightness after a step the window
	server asked for, or the charger plugged in or pulled.

*battery* [_WORDS_]
	The battery's words for the list of windows, as *On battery, 75%,
	about 2 h left*; none on a machine without one.

*battery-low* _PERCENT_ _SECONDS_|*-*
	Warn of a low battery, with the time left if it is known; at 5
	percent or less, urgently.

*battery-critical* _PERCENT_ *shut-down*|*sleep* _SECONDS_
	The battery is almost empty, and the machine shuts down or sleeps
	in so many seconds.

*power mains*|*battery normal*|*saving*
	What powers the machine, and how much it is to use: *saving* while
	the profile *power-saver* is in use, as somebody chose it or the
	battery is low (*tune*(8)). A window server takes *mains* and
	*normal* until it is told.

*sleep*, *wake* _SECONDS_
	The machine is about to sleep; it woke after so many seconds, 0 if
	it did not sleep.

*terminal* _PROCESS_
	*authd*(8) started a terminal in the session, as this process, for
	*up terminal* or *terminal*. A window server that starts again is
	told of each there was.

*launcher* _PROCESS_ _LAUNCHER_, *launchers-done*
	The answer to *launchers*: a line for each program of the session that
	was started for a launcher and still runs, with the process that
	*started* named and the launcher's ID (*launchers*(5)), and a last
	line once there are no more. A terminal is of the launcher *terminal*,
	unless one of the person's own runs in it. sessiond keeps them for the
	last 256 that it had started. After it was started again itself, it
	has the terminals, which *authd*(8) names, and what is started from
	then on.

*started* _SERIAL_ _PROCESS_, *not-started* _SERIAL_ _WORDS_
	The answer to *app*: the process of the app's runner, or why there
	is none.

*not-ended* _PROCESS_ _WORDS_
	The answer to *end-program* for a program that was not ended: why.

*ai-actions* _SERIAL_ *allowed*|*ask*|*never*|*unknown*
	The answer to *ai-actions*; *unknown* when authd could not say.

*who-asks* _SERIAL_ _ID_
	The app _ID_ asks for an administrator's rights, and the prompt is
	to say which AI client may be behind it. The window server answers
	*who-asked*.

*ai-service comes*|*none*
	The answer to *ai-service*. With *comes* the line carries two
	descriptors: the folder the service of AI clients keeps what it
	knows of the person in, and its connection to *bundled*(8).

*notifications comes*|*none*
	The answer to *notifications*. With *comes* the line carries one
	descriptor, a connection to *notifyd*(8) that speaks for the person
	in this session.

From the window server:

*up* [*terminal*]
	The server is up. With *terminal*, the person's settings name no
	command of their own to start with, and authd starts the terminal
	(*screen-ready* _N_ *terminal*).

*launchers*
	Said before *up* by a window server that was started again. The
	windows that come back to it are of programs that it did not start,
	and it asks what each was started for (*launcher*), to know that
	before *desktopd*(8) is told of a window.

*look* _SCHEME_ _COLOR_ _INTENSITY_ _SIZE_
	The person's look, for the lock screen.

*settings lock_after=*_S_ *lock_on_lid=*_yes_|_no_
	The person's settings of *windowd.json*(5).

*lock*, *switch*, *console* _N_
	The person asked (Super+L, Ctrl+Alt+F1 to F6).

*reader*
	The person pressed Super+Ctrl+S. While the session is in front, the
	screen reader is turned on, or off.

*sleep*
	The person pressed the sleep key.

*terminal*
	The person pressed Ctrl+Alt+T. While the session is in front and
	unlocked, sessiond has *authd*(8) start the terminal as the person
	(*screen-terminal*), and logs *sessiond: session* _N_ *has a new
	terminal: process* _P_, or why it did not start.

*actions-log* [_CLIENT_]
	The person chose *Open the actions log* in the status area, or on the
	card of what the AI client called _CLIENT_ did. As for *terminal*, with a
	terminal that shows the log, or what the clients of that name did
	(*screen-terminal* _N_ *log* [_CLIENT_]).

*app* _SERIAL_ *shown*|*quiet*|*windowless* _ID_
	Start the app _ID_ in the session: sessiond has *authd*(8) start
	it (*screen-app*) and answers *started* or *not-started*.

*launch* _SERIAL_ *shown*|*quiet*|*windowless*|*terminal*|*administrator* _LAUNCHER_ [_TASK_] [<tab>[_FOLDER_][<tab>_ACTIVATION_]]
	The person chose a launcher on the desktop, or one of its tasks
	(*launchers*(5), ADR 1203): _BUNDLE/ID_ for an app's, which *authd*(8)
	starts with *screen-app*, and one word for one of the system's own,
	which it starts with *screen-program*. _TASK_ is one word too, or two
	with a slash between them, for a page of Settings and the row on it
	that is meant: *added-by-you/backup-photos*. *terminal* runs an app's program
	in a terminal's window, and *administrator*, for the system's own
	alone, runs one through *elevate*(8). *windowless*, for the system's
	own alone too, starts one for an AI client's call: it opens no window
	until it is asked for one. One of the system's own starts
	in _FOLDER_, the rest of the line after a tab, if the person may enter
	it; an app's takes none. _ACTIVATION_, after a second tab, is the
	activation token by which its window comes in front (*windowd*(1), *THE
	DESKTOP'S SHELL*), 32 letters and digits, for a *shown* one
	alone: any other line with one is malformed. The answer is *started* or
	*not-started*: a session that is locked or not in front starts nothing.

*run* _SERIAL_ *window*|*terminal* *person*|*administrator* [_LAUNCHER_][<tab>_ACTIVATION_]
	The person started a command of their own on the desktop: one they
	typed, or a launcher they made (*launchers*(5)), whose ID is then the
	last word, *own/backup-photos*. The command comes with
	the line, as a descriptor of a memory file that is sealed against every
	change and holds the folder it starts in and its words. sessiond checks
	the seals and the bounds, and has *authd*(8) start it (*screen-run*).
	_ACTIVATION_ is as for *launch*, for one in a *window* as the *person*.
	The answer is *started* or *not-started*, as for *launch*. At most 16
	commands wait at once, and one whose descriptor is missing is refused.

*end-program* _PROCESS_
	The person chose to end the program of this process, whose window
	does not answer (*windowd*(1), *A WINDOW THAT DOES NOT ANSWER*).
	sessiond has *authd*(8) end it (*end-program*) in the session the
	line came from, if that is in front and not locked. A program that
	ended takes its windows with it, and *not-ended* answers for one that
	was not.

*ai-actions* _SERIAL_ [_NAME_]
	What do the account's managers allow AI clients, or, with _NAME_,
	the client of that name? sessiond asks *authd*(8) and answers with
	the same word.

*who-asked* _SERIAL_ _APP_[<tab>_NAME_<tab>_COMMAND_<tab>_SECONDS_]
	The answer to *who-asks*: what the app is called and, if an AI
	client may be behind what it asks, the client's name, the title of
	the command it called in the app, and how many seconds ago. The
	name of the app is at most 64 bytes, the other texts at most 200.
	sessiond takes no line whose texts hold a control character or a
	mark that turns the direction of the text around it.

*ai-service*
	An AI client connected, and the window server is to start their
	service: sessiond asks *authd*(8) for what that needs
	(*screen-ai-service*) and answers with the same word.

*notifications*
	The desktop's shell is to show the notifications: sessiond asks
	*authd*(8) for a connection to *notifyd*(8) (*screen-notifications*)
	and answers with the same word.

*ask-manager* _NAME_
	The person would have a manager allow the AI client _NAME_:
	sessiond files the ask with *authd*(8).

*inhibit* _ID_ _WORDS_, *uninhibit* _ID_
	Hold idle off, or stop holding it.

*brightness up*|*down*|*cycle*|*least*
	A brightness key was pressed. sessiond steps the level if the
	session is in front and answers *level brightness* _PERCENT_.

*volume up*|*down*|*mute*
	A volume key was pressed. sessiond asks *audiod*(8) if the session
	is in front and answers *level volume* _PERCENT_, or *level muted 0*.

*sign-out ready*, *sign-out held*, *sign-out canceled*
	The answer to *sign-out*. After *held*, while the sign-out sheet asks
	the person, one of the others follows.

# THE SOCKET

sessiond answers at _/system/live/sessiond/socket_. A connection makes
one request, a line, and gets one line: *ok* _text_ or *no* _words_.
Who asks is what the kernel says of the connection (*socket_peer*).

*state*
	Anyone. *screen* _N_ *front*|*locked*|*behind* for the login
	session of the asker, or *not a screen session*.

*lock*, *switch*, *sign-out*
	A program in that screen session.

*sleep*, *restart*, *shut-down*
	A program in the screen session in front, as the desktop's power menu.
	The machine sleeps, or restarts or shuts down once that session has
	signed out (THE POWER BUTTON).

*list*
	Root. The sessions, separated by tabs, each *N* *NAME*
	*front*|*locked*|*behind* *SINCE*, where *SINCE* is the Unix time
	the session opened, or *-*.

*end* _N_
	Root. Ends session _N_ as forced (*SIGNING OUT*).

*start* _NAME_
	Root. Opens _NAME_'s session with no password, as *session start*
	does (*session*(1)); the words of a command that replaces the
	account's first program follow, each after a tab. *authd* checks the
	account as for the automatic sign-in, except that an administrator's
	may start. The answer is the session's number, and comes when *authd*
	has opened it. Refused while another session is being opened.

*follow*
	Root. Keeps the connection. After *ok* sessiond says a line for each
	open session, *unlocked* _N_ or *locked* _N_, then *front* _N_ for the
	one in front, and then *front* _N_, *locked* _N_, *unlocked* _N_ and
	*ended* _N_ as they happen. At most 8 connections follow. One that
	does not take a line at once is let go, and may ask again.

*updated* _APP_ _VERSION_
	Root, as *bundled*(8) after an update. Tells each session's window
	server, which tells the running copies of the app, and says
	*sessiond:* _APP_ *is updated to* _VERSION_ in the log.

*show*
	A program in a login session of a console. Asks *consoled* to
	show the graphical console. *desktop*(1) sends it. sessiond checks
	only that the asker is in a console login session, not that its
	console is the one in front.

*brightness*, *brightness up*|*down*, *brightness* _PERCENT_
	Root, or a program in the session in front. Reads the brightness,
	steps it, or sets it to _PERCENT_, from 0 to 100, which the least
	level bounds. The answer is _PERCENT_ _NAME_ _TYPE_, or *no this
	machine has no backlight Dukovo can set*.

*reader*, *reader on*|*off*
	Root, or a program in the session in front. Says whether the screen
	reader is on, or turns it on or off as the switch of the sign-in
	screen does. The answer is *on* or *off*.

*volume*, *volume* _N_*%*, *volume up*|*down*, *volume mute*|*unmute*, *volume output* _NAME_
	Root, or the person in front. Reads the volume, or changes it as
	*audiod*(8)'s socket does. The answer is _N_*%*, or _N_*% muted*.

*power-mode*, *power-mode saver*|*balanced*|*full* [*by* _KEY_ _NAME_]
	Anyone in a screen session reads it: the answer is a line of JSON,
	with the profile and *may_change*. Root or the person in front sets
	it, where *power-mode* of *session.toml*(5) lets them. A profile an
	administrator chose that is no mode's stays, and the request is
	refused in words that name it. *by* says that an AI client asked for
	it, with the key that *actionsd*(8) knows it by and its name. It is
	the word of the program that asks, which any program of the person's
	may say, so nothing is allowed by it, and Settings shows the name as
	what a program said. Who
	set it last hears that again as *changed* while the mode is still
	the one they chose: *at* in seconds since 1970, *from*, *to* and
	*client*. sessiond keeps it in memory alone.

*eject* _NAME_
	A program in the screen session in front. Unmounts the volume
	_NAME_ of *volumed*(8)'s list, with the others of a USB disk
	(*eject*(1)). The answer is _NAME_ *can be pulled out.*, or
	which programs still use it. For a disk that still writes after
	25 seconds it is _NAME_ *is still being written.*, and a
	notification says when it is done.

*settings*
	Root. sessiond reads _session.toml_ again: *show-people* and
	*auto-sign-in* wait for its next start, and the rest counts at once.

*session*(1) is the command for these, *brightness*(1) for
*brightness*, and *bundled*(8) sends *updated*.

# AFTER SESSIOND STARTS AGAIN

*consoled* recalls the graphical console when sessiond ends, and lends
it to the next one: at once if the person was at it, otherwise when they
choose it. The sessions keep running, since their domains are
not under sessiond's. The new sessiond locks every session and takes
each back when its window server connects to
_/system/live/sessiond/screens_, says *up* with its display holder, and
passes these checks:

- the kernel's *socket_peer* says the process is in that screen login
  session;
- its _/processes_ status says its parent is the session's keeper and
  its domain is the session's screen domain;
- *authd*'s *screen-sessions* keeps the session.

With its answer *authd* names the terminals it started in each session, and
sessiond tells the session's window server of them, so that a line typed in
one is still the person's to AI clients (*windowd*(1), *AI CLIENTS*).
A session that fails the checks is not taken back. If *authd* ended, sessiond
connects again and sends *screen-sessions*. If *consoled* ended, sessiond
asks for console 7 again with *stands 7* (ADR 0849).

If a session's window server ends, the kernel gives the front back to
sessiond, which shows *The desktop is starting again.* and lends the
front to the new window server when it says *up*. If the keeper ends,
the session ends and the sign-in says SES-102.

# FILES

_/system/live/sessiond/booted_
	Made by the first start of sessiond after a boot, to tell a later
	start from it (*THE AUTOMATIC SIGN-IN*).

_/system/live/sessiond/front_
	Who is at the screen, for the services that act for that person, as
	*volumed*(8) gives them the drives they plug in (ADR 1223): the number
	of the account of the session the person works in, on a line, or
	nothing while there is none or it is locked. A dark screen, the secure
	screen, a prompt and a text console leave it as it is. sessiond makes
	the file beside itself, _front.new_, and renames it into place, only
	when who is there changes; it is empty when sessiond starts and when it
	is asked to end. Everyone may read it. A service watches the folder
	(*inotify*(7)) and waits for nothing else.

_/system/settings/session.toml_
	The machine's settings (*session.toml*(5)).

_/system/settings/spark/services/sessiond.toml_
	The service.

_/system/settings/windowd.json_
	The look of the sign-in screen, and the system's lock time.

_/system/live/sessiond/socket_
	The socket of *THE SOCKET*.

_/system/live/spark/power_
	Spark's power socket, through which the machine sleeps
	(*spark*(8), *POWER SOCKET*).

_/system/live/sessiond/screens_
	The socket that the window servers of the sessions connect to when
	sessiond starts again.

_/system/state/sessiond/access_
	The accessibility switches of the sign-in screens.

_/system/state/sessiond/backlight_
	The backlight's name and its level, as *acpi_video0 4*.

_/system/state/sessiond/fonts-tried_
	There while sessiond draws words with the fonts of installed bundles.
	When it was not removed twice in a row, as sessiond ended or the
	computer was switched off, sessiond draws with the image's fonts alone
	and says so in the log, so that a bad font locks nobody out. Installing
	or removing a bundle of fonts, or removing the file, has them
	tried again.

_/devices/backlight/_*name*, _/kernel/class/backlight/_*name*
	The backlight that sessiond sets, and its levels (*radix-sysfs*(5)).

_/kernel/supply_changes_, _/kernel/class/power_supply_
	The count of the supplies' changes, and the batteries and adapters.

_/system/live/tune/state/now.toml_
	Whether the machine saves power (*tune*(8)).

_/system/live/consoled/display_
	Where sessiond asks *consoled* for console 7.

_/system/live/audio/state.json_, _/system/live/audio/socket_
	What the sound is, and where sessiond asks *audiod*(8) to change it.

_/system/live/disk/drives.json_
	The volumes that may be ejected (*volumed*(8)).

_/system/live/authd/socket_
	Where sessiond asks *authd* to check, open and end sessions.

_/system/resources/fonts_, _/applications/.fonts_
	The image's fonts, and links to the folders of fonts of installed
	bundles, for names and prompts in a script that the image's lack
	(*dukovo-font-index*(5), FOLDERS). sessiond reads the lists as it
	starts, so a bundle of fonts that is installed later shows here after
	the computer's next start.

_/system/state/pictures/_number
	The people's pictures (PICTURES), which *authd* keeps and anyone
	reads.

# SEE ALSO

*session*(1), *power*(8), *audiod*(8), *volumed*(8), *eject*(1), *tune*(8), *brightness*(1), *battery*(1), *bundled*(8), *session.toml*(5), *prompt.toml*(5), *windowd.json*(5), *dukovo-font-index*(5),
*windowd*(1), *desktop*(1), *consoled*(8), *authd*(8), *login*(1),
*radix-display*(2), *radix-input*(2), SES-101, SES-102, SES-104
