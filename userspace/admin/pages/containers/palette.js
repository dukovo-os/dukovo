// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the palette finds of containers: each one's page, "Run a container",
// and Start, or Stop and Restart, for each. The two owners have actions of
// their own for the same verb, which one phrase cannot choose between, so
// each of these is a row of its own with its action.

import {
  actionId, addressOf, isUp, stateOf,
} from './model.js';
import { containersOf } from './read.js';

const capital = (words) => words.charAt(0).toUpperCase() + words.slice(1);

/** The rows of the containers of `[{owner, containers}]`. */
export function itemsOf(read) {
  return read.flatMap(({ owner, containers }) => containers.flatMap((container) => {
    const { name } = container;
    const whose = owner.key === 'machine' ? ' (the machine\'s)' : '';
    const state = stateOf(container).word;
    const page = {
      key: `${owner.key}:${name}`,
      title: `${name}${whose}`,
      detail: container.image ?? '',
      state: container.state === 'running' && container.health === 'unhealthy' ? 'unhealthy' : container.state,
      href: addressOf(owner, name),
    };
    const verbs = isUp(container) ? ['stop', 'restart'] : ['start'];
    return [page, ...verbs.map((verb) => ({
      key: `${verb}:${owner.key}:${name}`,
      title: `${capital(verb)} ${name}${whose}`,
      detail: state,
      action: actionId(owner, verb),
      args: { name },
    }))];
  }));
}

export const providers = [{
  group: 'Containers',
  kind: 'container',
  filters: { state: ['running', 'unhealthy', 'exited', 'paused', 'created'] },
  items: async (cx) => itemsOf(await containersOf(cx)),
}, {
  group: 'Containers',
  kind: 'container',
  items: async () => [{
    key: 'run', title: 'Run a container', detail: 'From an image, with its ports and folders', href: '/containers?run',
  }],
}];
