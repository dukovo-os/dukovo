// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Containers (ADR 1150): /containers is the list, /containers/images,
// /networks, /volumes and /secrets are its children, and /containers/yours/NAME
// and /containers/machine/NAME one container. Each is read when it is asked
// for, so that nothing of the others loads with it.

import { ApiError } from '../../api.js';
import { h } from '../../dom.js';
import { isContainerName, ownerOfSlug } from './model.js';

const CHILDREN = Object.freeze({
  images: () => import('./images.js'),
  networks: () => import('./networks.js'),
  volumes: () => import('./volumes.js'),
  secrets: () => import('./secrets.js'),
});

/** The owner and name an address after `/containers/` stands for, or null when it names no container. */
export function containerOf(rest) {
  const [slug, name, ...more] = rest.split('/');
  const owner = ownerOfSlug(slug);
  if (owner === null || name === undefined || more.length > 0) return null;
  try {
    const plain = decodeURIComponent(name);
    return isContainerName(plain) ? { owner, name: plain } : null;
  } catch {
    return null;
  }
}

export async function show(view) {
  // A last slash is no part of the name.
  view.rest = view.rest.replace(/\/$/, '');
  if (view.rest === '') return (await import('./list.js')).show(view);
  if (Object.hasOwn(CHILDREN, view.rest)) return (await CHILDREN[view.rest]()).show(view);
  const found = containerOf(view.rest);
  if (found !== null) return (await import('./detail.js')).show(view, found);
  view.head({ title: 'Containers' });
  view.problem(new ApiError({ title: 'No page has this address', detail: 'It names no container.', fix: 'Choose one from the list.' }), {
    buttons: [h('a', { class: 'btn small', href: '/containers' }, 'Open the list')],
  });
  return undefined;
}
