// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Optics panel of the Networking page: each optical module's light and
// temperature, its receive light over 30 days, and in full for one of them
// (the first with trouble, or the one a person picks). The judgments and the
// drawings' numbers are optics-model.js's.

import { h } from '../../dom.js';
import { stable } from '../../lib/redraw.js';
import { sparkWords } from '../../lib/spark-model.js';
import { makeSpark } from '../../lib/spark.js';
import {
  adviceOf, celsius, chartOf, dbm, detailOf, gaugeOf, lightOf, limitWords, opticsPill, receiveState, troubleOf, worstLane,
} from './optics-model.js';
import { labelOf, pluggedWords, portsOf } from './links-model.js';

const SVG = 'http://www.w3.org/2000/svg';
const COLUMNS = ['Port', 'Module', 'Temperature', 'Transmit', 'Receive', 'Receive, 30 days'];
const MONTH = 30 * 86_400;
const CHART = { width: 300, height: 72 };

/** An SVG element with `attributes` and SVG children. */
export function svg(tag, attributes = {}, ...children) {
  const element = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value);
  element.append(...children);
  return element;
}

/** The module's words and its maker: "1000BASE-SX, 850 nm, 550 m", "Finisar FTLF8519P3BNL". */
const makerOf = (module) => [module.maker, module.part].filter(Boolean).join(' ');

function sparkOf(module, light) {
  const points = light.filter((one) => Number.isFinite(one.receive)).map((one) => ({ at: one.at, value: one.receive }));
  if (points.length < 2) return null;
  const spark = makeSpark();
  const to = points.at(-1).at;
  spark.update({ points, from: to - MONTH, to, words: sparkWords(`${module.label || module.port} receive light`, points, dbm, '30 days') });
  return spark.element;
}

/** One gauge: the zones of the module's limits and the reading's mark, with its words. */
function gauge(key, title, reading, write) {
  if (!reading) return null;
  const { zones, mark } = gaugeOf(key, reading);
  const words = `${title} ${write(reading.now)}. ${limitWords(key, reading.limits)}`;
  const picture = svg('svg', { class: 'net-gauge', viewBox: '0 0 100 16', preserveAspectRatio: 'none', role: 'img', 'aria-label': words },
    ...zones.map((zone) => svg('rect', { class: `zone-${zone.kind}`, x: zone.from, y: 2, width: Math.round((zone.to - zone.from) * 10) / 10, height: 12 })),
    ...(mark === null ? [] : [svg('rect', { class: 'mark', x: Math.max(0, mark - 0.4), y: 0, width: 0.8, height: 16 })]));
  return h('div', { class: 'net-reading' },
    h('div', { class: 'net-reading-head' }, h('b', {}, title), h('span', {}, write(reading.now))),
    picture,
    h('span', { class: 'small muted' }, limitWords(key, reading.limits)));
}

function chartFigure(module, light, port, time) {
  const reading = worstLane(module, 'receive');
  const limits = reading?.limits;
  const drawn = chartOf(light, limits, CHART.width, CHART.height);
  if (!drawn) {
    return h('div', { class: 'net-chart-box' }, h('span', { class: 'small muted' }, 'Receive light, 30 days'),
      h('p', { class: 'muted' }, 'The machine has not kept enough history of this module yet.'));
  }
  const line = (kind, y) => svg('line', { class: `limit ${kind}`, x1: 0, y1: y, x2: CHART.width, y2: y });
  const words = `Receive light of ${port} over 30 days, from ${dbm(drawn.first.receive)} to ${dbm(drawn.last.receive)}`
    + (limits ? `. The warning limit is ${dbm(limits.low_warning)} and the alarm limit ${dbm(limits.low_alarm)}` : '');
  const picture = svg('svg', { class: 'net-light', viewBox: `0 0 ${CHART.width} ${CHART.height}`, preserveAspectRatio: 'none', role: 'img', 'aria-label': words },
    ...(limits ? [line('warn', drawn.warning), line('alarm', drawn.alarm)] : []),
    svg('polyline', { class: 'line', points: drawn.line }));
  const day = (at) => time.when(at);
  return h('div', { class: 'net-chart-box' },
    h('span', { class: 'small muted' }, 'Receive light, 30 days'),
    picture,
    h('div', { class: 'net-axis' }, h('span', {}, `${day(drawn.first.at)}, ${dbm(drawn.first.receive)}`), h('span', {}, `Today, ${dbm(drawn.last.receive)}`)),
    h('ul', { class: 'net-legend' },
      h('li', {}, h('span', { class: 'key', 'aria-hidden': 'true' }), 'Receive'),
      limits && h('li', {}, h('span', { class: 'key warn', 'aria-hidden': 'true' }), `Warning, ${dbm(limits.low_warning)}`),
      limits && h('li', {}, h('span', { class: 'key alarm', 'aria-hidden': 'true' }), `Alarm, ${dbm(limits.low_alarm)}`)),
    h('p', { class: 'hint' }, 'An alert is sent when it reaches the module\'s warning limit.'));
}

/** The module in full. */
function detail(module, history, ports, time) {
  const light = lightOf(history, module.port);
  const port = portsOf(ports).find((one) => one.name === module.port);
  const name = module.label || labelOf(port) || module.port;
  const plugged = pluggedWords(port?.neighbor && { ...port.neighbor, vlan: null });
  const advice = adviceOf(module, light, plugged);
  const bands = [['ok', 'Within limits'], ['warning', 'Warning'], ['alarm', 'Alarm']];
  return h('div', { class: 'panel', 'data-detail': module.port },
    h('div', { class: 'net-panel-head' }, h('h3', {}, name), h('span', { class: 'muted' }, `${module.what} · ${makerOf(module)}`)),
    advice && h('p', {}, h('span', { class: 'st warn' }, advice.lead), ' ', advice.rest),
    h('div', { class: 'net-detail' },
      h('div', { class: 'net-gauges' },
        gauge('receive', 'Receive', worstLane(module, 'receive'), dbm),
        gauge('transmit', 'Transmit', worstLane(module, 'transmit'), dbm),
        gauge('temperature', 'Temperature', module.temperature, celsius),
        h('ul', { class: 'net-legend', 'aria-label': 'The bands' },
          bands.map(([kind, words]) => h('li', {}, h('span', { class: `band ${kind}`, 'aria-hidden': 'true' }), words)))),
      chartFigure(module, light, name.toLowerCase(), time)));
}

/** The panel. `set({modules, history, ports})` draws it; `locked(unlock)` says the modules can be read only when unlocked. */
export function makeOptics(view) {
  const pill = h('span', { class: 'pill warn', hidden: true });
  const content = h('div', { class: 'net-optics' });
  const errors = h('div', { class: 'net-errors' });
  const element = h('section', { class: 'card', 'aria-labelledby': 'optics-h', hidden: true },
    h('h2', { id: 'optics-h' }, 'Optics', pill), errors, content);
  let data = null;
  let picked = null;
  const set = stable(content);

  function rowOf(module, shown) {
    const light = lightOf(data.history, module.port);
    const receive = worstLane(module, 'receive');
    const state = receiveState(module, light);
    const name = module.label || module.port;
    const pick = h('button', { class: 'btn link net-pick', type: 'button', 'data-pick': module.port, 'data-focus': `pick:${module.port}`, 'aria-pressed': String(module === shown) }, name);
    pick.addEventListener('click', () => {
      picked = module.port;
      draw();
      content.querySelector(`[data-pick="${module.port}"]`)?.focus();
    });
    const cell = (at, attributes, ...children) => h('td', { 'data-label': COLUMNS[at], ...attributes }, ...children);
    return h('tr', { class: troubleOf(module, light) ? 'sel' : '' },
      cell(0, {}, module.lanes.length > 0 ? pick : h('b', {}, name)),
      cell(1, {}, module.what, h('small', {}, makerOf(module))),
      cell(2, { class: 'num' }, celsius(module.temperature?.now)),
      cell(3, { class: 'num' }, dbm(worstLane(module, 'transmit')?.now)),
      cell(4, { class: 'num' }, state ? [h('span', { class: `st ${state.kind}` }, dbm(receive?.now)), h('small', {}, state.word)] : dbm(receive?.now)),
      cell(5, {}, sparkOf(module, light)));
  }

  function draw() {
    const { modules, history, ports } = data;
    element.hidden = modules.length === 0;
    const words = opticsPill(modules, history);
    pill.hidden = words === null;
    pill.textContent = words ?? '';
    const shown = detailOf(modules, history, picked);
    set([picked, data], () => [
      h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack net-modules' },
        h('caption', { class: 'sr-only' }, 'Optical modules, with their light levels'),
        h('thead', {}, h('tr', {}, COLUMNS.map((name, at) => h('th', { scope: 'col', class: at >= 2 && at <= 4 ? 'num' : '' }, name)))),
        h('tbody', {}, modules.map((module) => rowOf(module, shown))))),
      shown && shown.lanes.length > 0 && detail(shown, history, ports, view.time)]);
  }

  return {
    element,
    errors,
    set(next) {
      data = next;
      draw();
    },
    /** Shows that the modules are read with the administrator's rights, with `button` to read them. */
    locked(button) {
      element.hidden = false;
      pill.hidden = true;
      button.setAttribute('data-focus', 'unlock');
      set(['locked'], () => [h('p', {}, 'The modules are read with an administrator\'s rights.'), h('div', { class: 'btns' }, button)]);
    },
  };
}
