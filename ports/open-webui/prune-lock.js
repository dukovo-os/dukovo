// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Makes the lock npm writes the lock the page builds from (update-lock.sh):
// npm leaves in it the packages that tools name as optional peers, such as
// Sass for Vite, and writes the packages another package carries inside its
// own tarball without an address, which ob cannot fetch (ADR 0904). Both
// are taken out: what is left is each package that package.json, directly
// or through the packages it needs, asks for, as `npm ci` installs them.
import { readFileSync, writeFileSync } from 'node:fs';
const file = process.argv[2];
const lock = JSON.parse(readFileSync(file, 'utf8'));
const packages = lock.packages;
const find = (from, name) => {
	for (let base = from; ; ) {
		const key = `${base ? base + '/' : ''}node_modules/${name}`;
		if (key in packages) return key;
		if (!base) return null;
		const at = base.lastIndexOf('/node_modules/');
		base = at < 0 ? '' : base.slice(0, at);
	}
};
const needed = new Set();
const todo = [];
const want = (from, name) => {
	const key = find(from, name);
	if (key && !needed.has(key)) {
		needed.add(key);
		todo.push(key);
	}
};
const root = packages[''];
for (const section of ['dependencies', 'devDependencies', 'optionalDependencies'])
	for (const name of Object.keys(root[section] ?? {})) want('', name);
while (todo.length) {
	const key = todo.pop();
	const entry = packages[key];
	for (const name of Object.keys(entry.dependencies ?? {})) want(key, name);
	for (const name of Object.keys(entry.optionalDependencies ?? {})) want(key, name);
	for (const name of Object.keys(entry.peerDependencies ?? {}))
		if (!entry.peerDependenciesMeta?.[name]?.optional) want(key, name);
}
for (const key of Object.keys(packages))
	if (key && (!needed.has(key) || packages[key].inBundle)) delete packages[key];
writeFileSync(file, JSON.stringify(lock, null, '\t') + '\n');
