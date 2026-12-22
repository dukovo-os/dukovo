// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Processors card says, from `hardware processors --json`, as plain
// values: each processor's facts and the charts of its series. Processors are
// numbered from 1, as the case is labeled, and NUMA nodes from 0, as the
// kernel numbers them.

import { seriesPath, lengthWords } from '../../lib/series-model.js';
import { amountWords } from './model.js';

/** The ranges of the card, in the shape of lib/chart-model.js's. */
export const RANGES = Object.freeze([
  { id: '1h', label: '1 h', words: 'the last hour', span: 3600, every: 60 },
  { id: '24h', label: '24 h', words: 'the last 24 hours', span: 86400, every: 900 },
  { id: '30d', label: '30 days', words: 'the last 30 days', span: 30 * 86400, every: 7200 },
]);
export const DEFAULT_RANGE = '24h';
export const rangeOf = (id) => RANGES.find((range) => range.id === id) ?? RANGES[1];

export const NOT_READ = 'The processors could not be read.';

const counted = (count, noun) => `${count} ${noun}${count === 1 ? '' : 's'}`;
const gigahertz = (mhz) => `${Number((mhz / 1000).toFixed(1))} GHz`;

export const listOf = (answer) => (Array.isArray(answer?.processors) ? answer.processors : []);

/** The address that reads the series of every processor over `range`. */
export function chartsPath(answer, range) {
  const names = listOf(answer).flatMap((one) => Object.values(one.series ?? {}).filter((name) => typeof name === 'string'));
  return names.length === 0 ? null : seriesPath([...new Set(names)], lengthWords(range.span), lengthWords(range.every));
}

/**
 * The charts of one processor: `[{key, title, chart, limit}]`, or
 * `{key, title, absent}` for one the processor tells nothing of. `chart` is
 * what lib/chart-model.js's `modelOf` takes.
 */
export function chartsOf(processor) {
  const n = processor.processor;
  const series = processor.series ?? {};
  const one = (key, title, name, kind, scale, label) => ({
    key,
    title,
    chart: {
      id: `processor-${n}-${key}`, name: `Processor ${n} ${name}`, short: title, now: title, kind, scale, lines: [{ series: series[key], label }],
    },
    limit: null,
  });
  return [
    one('use', 'Threads in use', 'use', 'percent', 'percent', 'Use'),
    series.power ? one('power', 'Power', 'power', 'watts', 'peak', 'Power')
      : { key: 'power', title: 'Power', absent: 'This processor does not tell how much power it uses.' },
    series.temperature
      ? { ...one('temperature', 'Temperature', 'temperature', 'celsius', 'peak', 'Temperature'), limit: Number.isFinite(processor.limit_celsius) ? { value: processor.limit_celsius, label: 'Limit' } : null }
      : { key: 'temperature', title: 'Temperature', absent: 'No temperature is read for this processor.' },
  ];
}

/** "Intel Xeon Gold 6152 · 22 cores · 2.1 GHz, up to 3.7 GHz". */
export function headWords(processor) {
  const { model, cores, base_mhz: base, max_mhz: max } = processor;
  return [
    model,
    cores > 0 && counted(cores, 'core'),
    base > 0 && (max > base ? `${gigahertz(base)}, up to ${gigahertz(max)}` : gigahertz(base)),
  ].filter(Boolean).join(' · ');
}

/** The figures now, `[{value, label}]`: the temperature, the rated power and the clock. The use and the power now are the charts' own numbers. */
export function figuresOf(processor) {
  const { celsius, limit_celsius: limit, rated_watts: rated, mhz } = processor;
  return [
    Number.isFinite(celsius) && { value: `${Math.round(celsius)} °C`, label: Number.isFinite(limit) ? `Package, limit ${Math.round(limit)} °C` : 'Package' },
    Number.isFinite(mhz) && mhz > 0 && { value: gigahertz(mhz), label: 'Clock now' },
    Number.isFinite(rated) && rated > 0 && { value: `${Math.round(rated)} W`, label: 'Rated power' },
  ].filter(Boolean);
}

function errorWords(errors) {
  if (!errors) return 'Not counted yet';
  const span = `in ${errors.days} days`;
  const corrected = errors.corrected > 0 ? `${errors.corrected} ${span}` : `None ${span}`;
  return errors.uncorrected > 0 ? `${corrected}, and ${errors.uncorrected} not corrected` : corrected;
}

/** The facts under the charts, `[[label, value]]`. */
export function factsOf(processor) {
  const nodes = Array.isArray(processor.nodes) ? processor.nodes : [];
  const memory = [
    nodes.length > 0 && `NUMA ${nodes.length === 1 ? 'node' : 'nodes'} ${nodes.join(', ')}`,
    processor.memory_bytes === 0 ? 'no memory' : amountWords(processor.memory_bytes),
  ].filter(Boolean).join(' · ');
  return [
    ['Cores', processor.cores > 0 ? String(processor.cores) : 'Not told'],
    ['Threads', processor.threads > 0 ? String(processor.threads) : 'Not told'],
    ['Corrected errors', errorWords(processor.errors)],
    ['Microcode', processor.microcode ?? 'Not told'],
    ['Its memory', memory || 'Not told'],
  ];
}
