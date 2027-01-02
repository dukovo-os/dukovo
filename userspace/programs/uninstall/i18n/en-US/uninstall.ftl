# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

### What the desktop and Atlas say as an app is uninstalled.

uninstall = Uninstall
uninstall-asks = Uninstall { $app }?
uninstall-others = This also removes { $apps }.
uninstall-takes = It takes { $size } with your settings and data.
uninstall-data = Your settings and data of it
data-keep = Keep its settings and data
data-delete = Delete them too. This cannot be undone.
uninstall-everyones = Everyone on this computer has it, and it goes for all of them. Each person's settings and data stay.
uninstall-again = To have it again, run: bundle install { $bundle }
uninstall-open = { $app } is still open. It is removed once you have closed it.
uninstall-removing = Removing it…
uninstall-password = An administrator's password is asked for first.
uninstall-done = { $app } was removed

## The same for an app that runs from its developer's folder

# Without the size of its data, or the folder, the words leave it out.
uninstall-developed = Remove
uninstall-developed-asks = Remove { $app }?
uninstall-developed-go = Remove it
uninstall-developed-goes = Its own data ({ $size }) and your answers to its questions go.
uninstall-developed-goes-unmeasured = Its own data and your answers to its questions go.
uninstall-developed-stays = The folder { $folder } stays as it is, and `dukovo run` brings the app back.
uninstall-developed-stays-somewhere = Its folder stays as it is, and `dukovo run` brings the app back.

## The same for what an app added, such as a web app of a browser

uninstall-added-goes = { $by } added it. It goes out of the Super menu, and { $by } lets go of it too.
uninstall-added-stays = What it saved in { $by } stays until you clear it there.

## Why it was not done

uninstall-silent = The app service did not answer: { $why }.
uninstall-unread = The app service gave no answer that can be read.
uninstall-not-asked = The administrator could not be asked: { $why }.
uninstall-refused = The administrator did not allow it.
