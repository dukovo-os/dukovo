// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Optics panel says of each module, as plain values: `network
// optics --json` and the light metricsd keeps (`metrics network --json`,
// `light: [[at, receive, transmit, temperature]]`, at most 30 days). The
// judgments are the ones metricsd's alerts make (net-optics).

/** A receive level this far under the oldest kept one is falling, in dB. */
export const FALL_DB = 2;

/** How much history a fall is judged by, in seconds. */
export const FALL_AFTER = 7 * 86_400;

/** The value a module gives for no light. */
export const DARK = -40;

const list = (value) => (Array.isArray(value) ? value : []);
const known = (value) => Number.isFinite(value);

/** A number with a minus sign that is a minus: "−6.0". */
const signed = (value, digits) => value.toFixed(digits).replace(/^-/, '−');

/** "−6.0 dBm". */
export const dbm = (value) => (known(value) ? `${signed(value, 1)} dBm` : '—');

/** "38 °C". */
export const celsius = (value) => (known(value) ? `${signed(Math.round(value), 0)} °C` : '—');

/** The modules of `network optics --json`. */
export const modulesOf = (answer) => list(answer?.modules);

/** The lane with the least of `key`'s light, which speaks for a module of several. */
export function worstLane(module, key) {
  return list(module.lanes).map((lane) => lane[key]).filter((one) => known(one?.now))
    .sort((a, b) => a.now - b.now)[0] ?? null;
}

/** Where a reading stands to its limits: 'alarm', 'warning' or null. */
export function past(reading) {
  const limits = reading?.limits;
  if (!limits || !known(reading.now)) return null;
  if (reading.now <= limits.low_alarm || reading.now >= limits.high_alarm) return 'alarm';
  if (reading.now <= limits.low_warning || reading.now >= limits.high_warning) return 'warning';
  return null;
}

/** The light kept of a port, oldest first, as `{at, receive, transmit, temperature}`. */
export function lightOf(history, port) {
  const kept = list(history?.ports).find((one) => one.port === port);
  return list(kept?.light).map(([at, receive, transmit, temperature]) => ({ at, receive, transmit, temperature }));
}

/**
 * How far the receive light fell since the oldest reading kept, in dB, when
 * there are `FALL_AFTER` seconds of them and it fell by `FALL_DB` or more;
 * else null.
 */
export function fallOf(module, light) {
  const now = worstLane(module, 'receive')?.now;
  const first = light.find((one) => known(one.receive) && one.receive > DARK);
  if (!known(now) || !first || light.at(-1).at - first.at < FALL_AFTER) return null;
  const fall = first.receive - now;
  return fall >= FALL_DB ? fall : null;
}

/** The judgment of a module: `{kind: 'bad' | 'warn', word}` for its receive light, or null. */
export function receiveState(module, light) {
  const reading = worstLane(module, 'receive');
  const at = past(reading);
  if (at === 'alarm') return { kind: 'bad', word: 'Past the alarm limit' };
  if (at === 'warning') return { kind: 'warn', word: 'Past the warning limit' };
  return fallOf(module, light) === null ? null : { kind: 'warn', word: 'Falling' };
}

/** Whether anything of a module is past a limit or falling. */
export function troubleOf(module, light) {
  const lanes = list(module.lanes).flatMap((lane) => [lane.receive, lane.transmit, lane.bias]);
  return receiveState(module, light) !== null || [module.temperature, module.voltage, ...lanes].some((one) => past(one) !== null);
}

/** The pill at the head of the Optics card, or null. */
export function opticsPill(modules, history) {
  const troubled = modules.filter((one) => troubleOf(one, lightOf(history, one.port)));
  if (troubled.length === 0) return null;
  const falling = troubled.filter((one) => fallOf(one, lightOf(history, one.port)) !== null).length;
  return falling === troubled.length ? `${falling} falling` : `${troubled.length} to look at`;
}

/** The module the detail is drawn for when none was picked: the first with trouble, else the first. */
export function detailOf(modules, history, picked) {
  return modules.find((one) => one.port === picked)
    ?? modules.find((one) => troubleOf(one, lightOf(history, one.port)))
    ?? modules.find((one) => list(one.lanes).length > 0)
    ?? null;
}

/** What the panel says of a module that needs looking at, as `{lead, rest}`, or null. */
export function adviceOf(module, light, plugged) {
  const reading = worstLane(module, 'receive');
  const limit = reading?.limits?.low_warning;
  const fall = fallOf(module, light);
  if (past(reading) === null && fall === null) return null;
  const parts = [];
  if (fall !== null) parts.push(`fell ${fall.toFixed(1)} dB in ${Math.round((light.at(-1).at - light[0].at) / 86_400)} days`);
  if (known(limit)) {
    const margin = reading.now - limit;
    parts.push(margin >= 0 ? `is ${margin.toFixed(1)} dB above the warning limit` : `is ${(-margin).toFixed(1)} dB below the warning limit`);
  }
  const where = plugged ? ` to ${plugged}` : '';
  return {
    lead: `Its receive light ${parts.join(', and ')}.`,
    rest: `A dirty or bent fiber does this, long before the link drops. Clean the connectors at both ends, or change the patch cable${where}.`,
  };
}

/** The scales a gauge is drawn on, widened to hold the module's limits. */
const SCALES = Object.freeze({ receive: [-16, 2], transmit: [-10, 4], temperature: [0, 90] });

/**
 * A gauge of the reading `key` as `{low, high, zones, mark}`: the zones
 * `[{from, to, kind}]` and the reading's place, all as shares 0 to 100 of the
 * scale.
 */
export function gaugeOf(key, reading) {
  const limits = reading.limits;
  let [low, high] = SCALES[key];
  if (limits) {
    low = Math.min(low, limits.low_alarm - (key === 'temperature' ? 0 : 2));
    high = Math.max(high, limits.high_alarm + (key === 'temperature' ? 0 : 0.5));
  }
  const at = (value) => Math.round(Math.min(100, Math.max(0, ((value - low) / (high - low)) * 100)) * 10) / 10;
  // A limit under the scale, as a temperature's cold alarm, has no zone to draw.
  const edges = limits ? [low, limits.low_alarm, limits.low_warning, limits.high_warning, limits.high_alarm, high] : [low, high];
  const kinds = limits ? ['alarm', 'warning', 'ok', 'warning', 'alarm'] : ['ok'];
  const zones = kinds.map((kind, n) => ({ kind, from: at(edges[n]), to: at(edges[n + 1]) })).filter((zone) => zone.to > zone.from);
  return { zones, mark: known(reading.now) ? at(reading.now) : null };
}

/** The limits of a reading in words, under its gauge. */
export function limitWords(key, limits) {
  if (!limits) return 'The module gives no limits';
  if (key === 'temperature') return `Warning above ${celsius(limits.high_warning)} · alarm above ${celsius(limits.high_alarm)}`;
  const number = (value) => signed(value, 1);
  if (key === 'receive') return `Warning below ${number(limits.low_warning)} · alarm below ${number(limits.low_alarm)}`;
  return `Warning below ${number(limits.low_warning)} or above ${number(limits.high_warning)} · alarm below ${number(limits.low_alarm)} or above ${number(limits.high_alarm)}`;
}

/**
 * The receive light's chart in a box of `width` by `height`: the line's
 * points, the y of the warning and alarm limits, and the first and last
 * readings. Null with fewer than two readings.
 */
export function chartOf(light, limits, width, height) {
  const points = light.filter((one) => known(one.receive));
  if (points.length < 2) return null;
  const values = points.map((one) => one.receive);
  if (limits) values.push(limits.low_warning, limits.low_alarm);
  const high = Math.max(...values) + 1;
  const low = Math.min(...values) - 1;
  const span = points.at(-1).at - points[0].at || 1;
  const round = (number) => Math.round(number * 10) / 10;
  const y = (value) => round(((high - value) / (high - low)) * height);
  return {
    line: points.map((one) => `${round(((one.at - points[0].at) / span) * width)},${y(one.receive)}`).join(' '),
    warning: limits ? y(limits.low_warning) : null,
    alarm: limits ? y(limits.low_alarm) : null,
    first: points[0],
    last: points.at(-1),
  };
}
