// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A server of the linux-node boot test, started with the person's access:
// it listens on port 3000 and asks itself for a page, and then tries port
// 80, which only an administrator's commands may listen on.

import { createServer } from 'node:http';

const server = createServer((_, answer) => answer.end('served'));
server.listen(3000, '127.0.0.1', async () => {
  const page = await fetch('http://127.0.0.1:3000');
  console.log('port 3000:', await page.text());
  server.close();
  server.closeAllConnections();
  createServer().on('error', (why) => console.log('port 80:', why.code)).listen(80);
});
