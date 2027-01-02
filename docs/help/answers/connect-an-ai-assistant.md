<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

topic: privacy
do-it: settings://ai-assistants
icon: starred
says: Let an AI assistant of your choice use your apps, with your yes.
asks: ai agent chatbot llm assistant connect mcp model context protocol server set up use apps

# Connect an AI assistant

None is built in. Any assistant that can use tools over the Model Context Protocol can use this computer's apps.

1. Install the assistant, or start it in a terminal. **In a box** it has only the folders that you pick: see [Run an AI assistant in a box](<page:run-an-ai-assistant-in-a-box>).
2. In its settings, add a tool server that is started with the command `actions mcp`.
3. Ask it for something, such as to turn the dark theme on. A card asks whether it may use your apps, and then for each app and each change.

**Settings**, **AI assistants** shows what each may do and what it did, and takes it back. **Super+Shift+Escape** stops all of them at once.
