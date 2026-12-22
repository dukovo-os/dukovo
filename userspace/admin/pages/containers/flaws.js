// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The known flaws of an image as `image flaws` reports them (hull(1)): how
// many packages have one of each severity, and the list of them. The Images
// page and the Container card of a service draw them with these.

import { h } from '../../dom.js';
import { head, openModal } from '../../shell/dialogs.js';
import { secondsOf } from './model.js';

// The severities from the worst, with the colour of each one's pill.
const SEVERITIES = [['critical', 'bad'], ['high', 'bad'], ['medium', 'warn'], ['low', ''], ['unknown', '']];

/** How many packages of `report` have flaws of each severity, the worst of a package counting: `{high: 2, medium: 5}`. */
export function countsOf(report) {
  const counts = {};
  for (const row of report?.flaws ?? []) counts[row.severity] = (counts[row.severity] ?? 0) + 1;
  return counts;
}

/** `counts` in words: "2 high, 5 medium", or "None found". */
export function countWords(counts) {
  const words = SEVERITIES.filter(([severity]) => counts[severity]).map(([severity]) => `${counts[severity]} ${severity}`);
  return words.length === 0 ? 'None found' : words.join(', ');
}

/** The pills that show `counts`. */
export function countPills(counts) {
  const found = SEVERITIES.filter(([severity]) => counts[severity]);
  if (found.length === 0) return [h('span', { class: 'pill ok' }, 'None found')];
  return found.flatMap(([severity, kind]) => [h('span', { class: `pill ${kind}`.trim() }, `${counts[severity]} ${severity}`), ' ']);
}

/**
 * How old the list of advisories behind an answer is, from its `osv`, for
 * beside "None found": a list a year old finds nothing of a year's flaws.
 */
export function listAge(view, osv) {
  const made = secondsOf(osv?.made);
  return [
    made === null ? null : `by the list of ${view.time.when(made)}`,
    osv?.not_fetched ? 'a newer one could not be fetched' : null,
  ].filter(Boolean).join('; ');
}

/** The table of the flaws of `report`, or the words that there are none. */
export function flawTable(report) {
  const rows = report.flaws ?? [];
  const age = report.osv?.not_fetched
    ? h('p', { class: 'small muted' }, `A newer list of advisories was not fetched: ${report.osv.not_fetched}`)
    : null;
  if (rows.length === 0) return [h('p', {}, `No known flaw in ${report.packages} packages.`), age];
  return [
    h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
      h('thead', {}, h('tr', {}, ['Package', 'Installed', 'Severity', 'Fixed in', 'Advisories'].map((title) => h('th', { scope: 'col' }, title)))),
      h('tbody', {}, rows.map((row) => h('tr', {},
        h('td', { 'data-label': 'Package', class: 'mono' }, row.package),
        h('td', { 'data-label': 'Installed', class: 'mono' }, row.version),
        h('td', { 'data-label': 'Severity' }, row.severity),
        h('td', { 'data-label': 'Fixed in', class: 'mono' }, row.fixed ?? 'No fix yet'),
        h('td', { 'data-label': 'Advisories', class: 'mono small' }, row.advisories.map((one) => one.id).join(', '))))))),
    age,
  ];
}

/** Opens a dialog that lists the flaws of `report`, of the image called `name`. */
export function showFlaws(name, report) {
  return openModal(h('dialog', { class: 'dialog', 'aria-labelledby': 'flaws-h' },
    h('form', { method: 'dialog' },
      head('flaws-h', 'security', `Known flaws of ${name}`),
      h('div', { class: 'dialog-body' }, flawTable(report)),
      h('div', { class: 'dialog-foot' }, h('button', { class: 'btn default', type: 'submit', autofocus: true }, 'Close')))));
}
