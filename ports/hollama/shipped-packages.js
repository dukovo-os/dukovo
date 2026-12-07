// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A Vite plugin that lists the npm packages whose files the browser's
// build holds, for the bundle's licenses (ob(1), PORTS; ADR 0904): each
// package of node_modules that a module or asset of the client's build
// comes from, by its folder in the lock, its name and version, written to
// the file `out` names as JSON. build.sh puts it beside vite.config.ts,
// whose patch adds it to the plugins.
//
// Every module of the graph counts, also one the bundler then leaves out,
// so that the list may name a package more, never one less.
//
// Two ports use it: Hollama's, on Vite 8, whose builds each have an
// environment, and Open WebUI's, on Vite 5, whose server build is told
// apart by `build.ssr`.
import { readFileSync, writeFileSync } from 'node:fs';
import { join, relative, sep } from 'node:path';

const NODE_MODULES = `${sep}node_modules${sep}`;

export function shippedPackages(out) {
	let root = process.cwd();
	let server = false;
	return {
		name: 'dukovo-shipped-packages',
		apply: 'build',
		configResolved(config) {
			root = config.root;
			server = Boolean(config.build.ssr);
		},
		generateBundle() {
			if (!out || (this.environment ? this.environment.name !== 'client' : server)) return;
			const packages = new Map();
			for (const id of this.getModuleIds()) {
				// Virtual modules start with \0; a query follows a file's path.
				const file = id.replace(/^\0+/, '').split('?')[0];
				const at = file.lastIndexOf(NODE_MODULES);
				if (at < 0) continue;
				const [first, second] = file.slice(at + NODE_MODULES.length).split(sep);
				// A folder such as .vite is a tool's cache, not a package.
				if (first.startsWith('.')) continue;
				const name = first.startsWith('@') ? `${first}/${second}` : first;
				const folder = file.slice(0, at + NODE_MODULES.length) + name.split('/').join(sep);
				if (packages.has(folder)) continue;
				const manifest = JSON.parse(readFileSync(join(folder, 'package.json'), 'utf8'));
				packages.set(folder, {
					path: relative(root, folder).split(sep).join('/'),
					name: manifest.name,
					version: manifest.version
				});
			}
			const list = [...packages.values()].sort((a, b) =>
				a.path < b.path ? -1 : a.path > b.path ? 1 : 0
			);
			writeFileSync(out, JSON.stringify(list, null, '\t') + '\n');
		}
	};
}
