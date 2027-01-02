// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What web-console/encryption drives in each engine, with the lab's browser
// runner (lab repository, docs/test-files.md, "Browser tests"): the
// Encryption page at /storage/encryption (ADR 0978). An administrator finds
// it locked, unlocks, and sees the state that `GET /api/1/encryption` gives:
// the lab's disk is plain. The Encrypt dialog, which is the action
// encryption.encrypt, is opened and cancelled, and sends nothing. A reader
// is told the page is for administrators and is refused each route. A phone
// at 390 by 844 shows the page without scrolling sideways. The accounts are
// those encryption.toml made.

import {
  ensure,
  fetchAsPage,
  leaveWelcome,
  lookAll,
  mustBe,
  mustHaveCalled,
  openConsole,
  postAsPage,
  sidewaysScroll,
  signIn,
  signInDone,
  signOut,
} from "./console.mjs";

const PASSWORD = "lab-console-password";
const ADMIN = "wc-encryption";
const READER = "wc-encryption-reader";
const PHONE = { width: 390, height: 844 };
const PAGE = "/storage/encryption";

// The routes lab/coverage.toml says this test covers.
const SHOW = "GET /api/1/encryption";
const SECRETS = "GET /api/1/encryption/secrets";
const CHANGES = [
  "POST /api/1/encryption/secrets/on",
  "POST /api/1/encryption/secrets/off",
  "POST /api/1/encryption/encrypt",
  "POST /api/1/encryption/cancel",
  "POST /api/1/encryption/tpm/on",
  "POST /api/1/encryption/tpm/off",
  "POST /api/1/encryption/recovery-key",
  "POST /api/1/encryption/passphrase",
];
const pathOf = (route) => route.slice(route.indexOf(" ") + 1);

const LOCKED_LINE = "Unlock to see how the disk is encrypted.";
const READER_LINE = "Administrators see how the disk is encrypted.";

/** Opens the page and waits for its heading. */
async function openPage(t, page) {
  await page.goto(new URL(PAGE, page.url()).href);
  await t.see(page.getByRole("heading", { name: "Encryption", level: 1, exact: true }));
}

/** Unlocks from the card, and waits for the state. */
async function unlock(t, page) {
  await t.see(page.locator("#disk").getByText(LOCKED_LINE, { exact: true }));
  await page.locator("#disk").getByRole("button", { name: "Unlock", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: /^Unlock/ });
  await dialog.getByLabel("Password", { exact: true }).fill(PASSWORD);
  await dialog.getByRole("button", { name: "Unlock", exact: true }).click();
  await t.gone(dialog);
}

/** encryption.show: the card says what the route answers of a plain disk. */
async function asAnswered(t, page) {
  const answer = await fetchAsPage(page, "GET", pathOf(SHOW));
  ensure(answer.status === 200 && answer.json?.state === "plain", `${SHOW} was answered ${answer.status}: ${answer.text}`);
  const card = page.locator("#disk");
  await t.see(card.getByText("Not encrypted", { exact: true }));
  return answer.json;
}

/**
 * encryption.secrets: the second card says what the route answers. The buttons,
 * encryption.secrets-on and encryption.secrets-off, are not pressed: they would
 * change how this machine's secrets are kept.
 */
async function secretsAsAnswered(t, page) {
  const answer = await fetchAsPage(page, "GET", pathOf(SECRETS));
  ensure(answer.status === 200 && answer.json?.sealed === false, `${SECRETS} was answered ${answer.status}: ${answer.text}`);
  const card = page.locator("#secrets");
  const why = answer.json.why_not;
  if (why) {
    await t.see(card.getByText(`The TPM does not seal them: ${why}`, { exact: true }));
    return;
  }
  await t.see(card.getByRole("button", { name: "Seal them with the TPM…", exact: true }));
}

/** encryption.encrypt: its dialog opens and is cancelled; a machine that cannot says why. */
async function dialogCancelled(t, page, report) {
  const card = page.locator("#disk");
  if (report.refusal) {
    await t.see(card.getByText(`It stays so: ${report.refusal}`, { exact: true }));
    return;
  }
  let sent = 0;
  const count = (request) => {
    if (request.method() === "POST" && new URL(request.url()).pathname.startsWith("/api/1/encryption")) sent += 1;
  };
  page.on("request", count);
  await card.getByRole("button", { name: "Encrypt this computer…", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Encrypt this computer" });
  await t.see(dialog.getByLabel("Passphrase", { exact: true }));
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  await t.gone(dialog);
  ensure(sent === 0, `the cancelled dialog sent ${sent} requests`);
  page.off("request", count);
}

async function administrator(t) {
  const { page, seen } = await openConsole(t, "/");
  await signInDone(t, page, ADMIN, PASSWORD);
  await openPage(t, page);
  await unlock(t, page);
  const report = await asAnswered(t, page);
  await dialogCancelled(t, page, report);
  await secretsAsAnswered(t, page);
  await lookAll(t, page, "encryption");
  mustHaveCalled(seen, [SHOW, SECRETS]);
  await signOut(t, page);
  await page.context().close();
}

async function reader(t) {
  const { page } = await openConsole(t, "/");
  await signInDone(t, page, READER, PASSWORD);
  await openPage(t, page);
  await t.see(page.locator("#disk").getByText(READER_LINE, { exact: true }));
  mustBe(await fetchAsPage(page, "GET", pathOf(SHOW)), 403, "ADM-122", `a reader's ${SHOW}`);
  mustBe(await fetchAsPage(page, "GET", pathOf(SECRETS)), 403, "ADM-122", `a reader's ${SECRETS}`);
  for (const route of CHANGES) {
    mustBe(await postAsPage(page, pathOf(route), {}), 403, "ADM-122", `a reader's ${route}`);
  }
  await signOut(t, page);
  await page.context().close();
}

async function phone(t) {
  const { page } = await openConsole(t, "/", { viewport: PHONE });
  const answer = await signIn(page, ADMIN, PASSWORD);
  ensure(answer.status() === 200, `${ADMIN} was not signed in on a phone: the console answered ${answer.status()}`);
  await t.see(page.getByRole("button", { name: "More", exact: true }));
  await leaveWelcome(t, page);
  await openPage(t, page);
  await unlock(t, page);
  await asAnswered(t, page);
  ensure((await sidewaysScroll(page)) === 0, `the phone's page scrolls ${await sidewaysScroll(page)} px sideways`);
  await lookAll(t, page, "encryption-phone");
  await signOut(t, page);
  await page.context().close();
}

export default async function check(t) {
  await administrator(t);
  await reader(t);
  await phone(t);
}
