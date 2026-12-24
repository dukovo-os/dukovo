// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What web-console/hardware drives once, in Chromium, after it has named the
// staging reports server of the lab PC in report.toml: sharing a hardware
// profile from the Hardware page (ADR 0750). The card that asks and the head
// button open the dialog, which reportd fills from a draft
// (`POST /api/1/hardware/profiles/drafts`). A part is unticked, and the exact
// text is asked for again
// (`POST /api/1/hardware/profiles/drafts/{draft}/choice`). Send
// (`POST /api/1/hardware/profiles/drafts/{draft}/send`) sends that text, and
// the Sent profiles card (`GET /api/1/hardware/profiles`) lists it, gives the
// same text back (`POST /api/1/hardware/profiles/{profile}/text`) and takes it
// off the server again (`POST /api/1/hardware/profiles/{profile}/delete`).
//
// The account is the administrator that hardware.toml made, so no script needs
// the lab's password.

import {
  ensure, lookAll, mustHaveCalled, openConsole, signInDone,
} from "./console.mjs";
import { PASSWORD, unlockNow } from "./trial.mjs";

const ADMIN = "wc-hw";
const LIST = "/api/1/hardware/profiles";
const DRAFTS = `${LIST}/drafts`;
const CHOICE = /^\/api\/1\/hardware\/profiles\/drafts\/[0-9a-f]{32}\/choice$/;
const SEND = /^\/api\/1\/hardware\/profiles\/drafts\/[0-9a-f]{32}\/send$/;
const TEXT = /^\/api\/1\/hardware\/profiles\/[0-9a-f]{32}\/text$/;
const DELETE = /^\/api\/1\/hardware\/profiles\/[0-9a-f]{32}\/delete$/;

/** The answer to the next POST whose path `route` matches. */
const answered = (page, route) => page.waitForResponse((answer) => {
  const { pathname } = new URL(answer.url());
  return answer.request().method() === "POST" && (typeof route === "string" ? pathname === route : route.test(pathname));
}, { timeout: 120_000 });

export default async function check(t) {
  const { page, seen } = await openConsole(t, "/");
  await signInDone(t, page, ADMIN, PASSWORD);
  await unlockNow(page);
  await page.goto(new URL("/hardware", page.url()).href);

  // The machine has sent no profile, so the card asks.
  const offer = page.locator("main section.card#share");
  await t.see(offer.getByRole("heading", { name: "Help Dukovo work on more hardware" }));
  const dialog = page.getByRole("dialog", { name: "Share hardware profile", exact: true });
  const drafted = answered(page, DRAFTS);
  await offer.getByRole("button", { name: "See what would be sent", exact: true }).click();
  const first = await (await drafted).json();
  await t.see(dialog);
  await lookAll(t, page, "hardware-share");

  // Untick a part: the text is made again, without it.
  const tick = dialog.locator("input[data-part]").first();
  const chosen = answered(page, CHOICE);
  await tick.uncheck();
  const second = await (await chosen).json();
  ensure(second.sha256 !== first.sha256, "the text is the same without a part that was unticked");
  ensure(second.parts.some((part) => !part.included), "no part of the new text is left out");

  await dialog.getByRole("tab", { name: "Exact text", exact: true }).click();
  await t.see(dialog.locator("pre.hw-share-text"));
  const exact = await dialog.locator("pre.hw-share-text").textContent();
  ensure(exact === second.text, "the Exact text tab does not show the text of the choice");

  const sending = answered(page, SEND);
  await dialog.getByRole("button", { name: "Send", exact: true }).click();
  const sent = await sending;
  ensure(sent.status() === 200, `the send was answered ${sent.status()}: ${await sent.text()}`);
  await t.see(dialog.getByText("Thank you. Your profile was sent", { exact: false }).first());
  await dialog.getByRole("button", { name: "Close", exact: true }).click();
  await t.gone(dialog);

  // It is listed, its text is the text that was read, and Delete takes it away.
  const card = page.locator("main section.card#profiles");
  await t.see(card.getByRole("heading", { name: "Sent profiles" }));
  const texted = answered(page, TEXT);
  await card.getByRole("button", { name: /^Show the text/ }).first().click();
  await texted;
  await t.see(card.locator("pre.hw-share-text").first());
  const kept = await card.locator("pre.hw-share-text").first().textContent();
  ensure(kept === exact, "the text of the profile sent is not the text that was read");
  await lookAll(t, page, "hardware-share-sent");

  await card.getByRole("button", { name: /^Delete the profile/ }).first().click();
  const question = page.getByRole("dialog", { name: "Delete this profile?", exact: true });
  await t.see(question);
  const deleting = answered(page, DELETE);
  await question.getByRole("button", { name: "Delete", exact: true }).click();
  const deleted = await deleting;
  ensure(deleted.status() === 200, `the delete was answered ${deleted.status()}: ${await deleted.text()}`);
  await t.gone(card.getByRole("button", { name: /^Delete the profile/ }));

  mustHaveCalled(seen, [`GET ${LIST}`, `POST ${DRAFTS}`]);
  await page.context().close();
}
