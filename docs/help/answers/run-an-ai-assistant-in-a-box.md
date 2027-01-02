<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

topic: privacy
do-it: settings://ai-assistants
icon: starred
says: Give an assistant in a terminal the folders you pick, and nothing else of yours.
asks: box sandbox ai agent assistant terminal files keep out folder protect

# Run an AI assistant in a box

An assistant that you start in a terminal can reach all your files without asking. In a box it has the folders that you pick, and asks you for everything more.

1. End the assistant if it runs. One that runs cannot be put into a box.
2. In a terminal, type `actions box --folder ~/Code agent`, with your folder in place of `~/Code` and the program's own name in place of `agent`. Add `--internet` before its name if it needs the internet.
3. Next time, `actions box Code` starts the same box, with what you allowed it.

What it writes in these folders is run by you, if you build or start it later. Look at the changes before you do.
