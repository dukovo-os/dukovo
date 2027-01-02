// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What web-console/apps drives in each engine, with the lab's browser runner
// (lab repository, docs/test-files.md, "Browser tests"): the Apps page at /apps
// and one app's page at /apps/{id}, with an app's ID for {id} and each dot of
// it written %2E. The list shows what `bundle list --json` says, which
// `GET /api/1/apps` runs: the apps installed for everyone in a table of their
// own, the apps a person installed for themselves apart. An app's page is the
// panel beside the list, from what `bundle info ID --json` says, which
// `GET /api/1/apps/{id}` runs: where the app came from and its licence, its
// services, what it may use, what it provides, uses and what uses it, its data,
// its size, its flaws and its versions, with Hold (`bundle hold`,
// `POST /api/1/apps/{id}/hold`, which asks "Why (optional)" first and keeps
// the reason with the hold), Release the hold (`bundle unhold`,
// `POST /api/1/apps/{id}/unhold`), Tonight and Not tonight for an app that has
// an update (`bundle update --tonight`, `POST /api/1/apps/{id}/tonight` and
// `POST /api/1/apps/{id}/not-tonight`; every update at once is
// `POST /api/1/apps/tonight`, which the Updates page's Install tonight asks)
// and Remove… (`bundle remove`, `POST /api/1/apps/{id}/remove`, a task).
//
// The apps are nginx, which has a service and a data folder, and Python, which
// has neither, both installed for everyone by apps.toml before each engine and
// with nginx running. The page's rows are held to what the route answers, and
// its panel's facts to what the route says of the app. A locked administrator
// who presses Remove… is asked to unlock first, and the dialog says what the
// app is removed for, keeps its data as the answer that is chosen, and asks for
// the app's name to be typed before it removes the data too: for Python a name
// that is not typed, and one that is typed wrong, send nothing. Hold and its
// release change the row and the panel, and the machine says so. Remove… with
// Keep its data takes nginx away as a task, the page leaves its panel for the
// list when the task is done, and apps.toml finds the data folder where it was.
// An app that is not installed says so and leads back to the list. A reader
// sees every fact and no button but the one that allows nginx's command for
// themself, is told who may change an app, and is refused
// when the route is asked. A phone at 390 by 844 shows the list, and an app
// alone, with no sideways scroll and every control 44 px tall. Each look is the
// console's own: dark, light, high contrast, forced colours and less motion,
// each checked by axe (console.mjs's lookAll). Going back and updating are
// tested with the Updates page, which has the apps that update.
//
// The script runs once for each engine, apps.toml having put the apps back
// before it, so that the removal of nginx is the same in each. The accounts
// are the two that apps.toml made, so no script needs the lab's password.

import {
  ensure,
  fetchAsPage,
  leaveWelcome,
  lookAll,
  mustBe,
  mustHaveCalled,
  openConsole,
  signIn,
  signInDone,
  signOut,
  sidewaysScroll,
  sleep,
} from "./console.mjs";
import { PASSWORD, PHONE, answerUnlock, pressAndAnswer, smallControls, unlockDialog, unlockNow } from "./trial.mjs";

const ADMIN = "wc-apps";
const READER = "wc-apps-reader";

// The apps that apps.toml installs, and an ID that no machine has.
const NGINX = "org.nginx.nginx";
// A bundle of lines is told by its full ID, which is what the console lists.
const PYTHON = "org.python.python@3.15";
const NOBODY = "org.example.nothing";

// The routes that lab/coverage.toml says this test covers, as the console's
// table names them: the browser must have called each by the end, with an
// app's ID for {id}.
const ROUTES = {
  list: "GET /api/1/apps", // apps.list
  show: "GET /api/1/apps/{id}",
  hold: "POST /api/1/apps/{id}/hold",
  unhold: "POST /api/1/apps/{id}/unhold",
  tonight: "POST /api/1/apps/{id}/tonight",
  tonightAll: "POST /api/1/apps/tonight",
  notTonight: "POST /api/1/apps/{id}/not-tonight",
  remove: "POST /api/1/apps/{id}/remove",
  revoke: "POST /api/1/apps/{id}/revoke", // apps.revoke
  revokeMachine: "POST /api/1/apps/{id}/revoke-machine", // apps.revoke-machine
};

// The question whether an app may have a permission, and its answer: routes
// of a session alone, and no actions.
const QUESTION = "POST /api/1/permissions/question";
const ANSWER = "POST /api/1/permissions/answer";

// What the hold is asked with, and what the page says of it.
const REASON = "lab: the client needs this version";

/** The path of a route as the table names it, for the app `id`: `GET /api/1/apps/{id}` is `/api/1/apps/org.nginx.nginx`. */
const pathOf = (route, id = "") => route.slice(route.indexOf(" ") + 1).replace("{id}", encodeURIComponent(id));

/** The route as `track` writes it, for `id`. */
const routeFor = (route, id = "") => `${route.slice(0, route.indexOf(" "))} ${pathOf(route, id)}`;

/** The address of an app's page, and of a service's: a dot is written %2E. */
const hrefOf = (id) => `/apps/${encodeURIComponent(id).replaceAll(".", "%2E")}`;
const serviceHrefOf = (name) => `/services/${encodeURIComponent(name).replaceAll(".", "%2E")}`;

// The words the page says where this test looks for them.
const ADD_LEAD = "Apps come from a catalog: bundle search WORD, then elevate bundle install ID --for-everyone.";
const NO_PREVIOUS = "No earlier version is kept yet: an update keeps the one it replaces.";
const NOTHING_USES = "Nothing installed uses it.";
const NO_FLAWS = "None known.";
const CATALOG_SILENT = "The catalog says nothing of this version's flaws.";
const READER_LINE = "An administrator can update, hold, go back and remove apps.";
const RULES = { auto: "Update by themselves", notify: "Tell me" };

/** Whether `value` is text with something in it, as the page counts it. */
const isText = (value) => typeof value === "string" && value.trim() !== "";

// --- Reading the machine ---

/** What `GET /api/1/apps` answers: `bundle list --json`, `{format, bundles}`; gives the bundles. */
async function readApps(page) {
  const answer = await fetchAsPage(page, "GET", pathOf(ROUTES.list));
  ensure(answer.status === 200 && Array.isArray(answer.json?.bundles), `${ROUTES.list} was answered ${answer.status}: ${answer.text}`);
  return answer.json.bundles;
}

/** What `GET /api/1/apps/{id}` answers: `bundle info ID --json`, with the members the page needs. */
async function readApp(page, id) {
  const answer = await fetchAsPage(page, "GET", pathOf(ROUTES.show, id));
  ensure(answer.status === 200 && answer.json?.id === id, `${ROUTES.show} for ${id} was answered ${answer.status}: ${answer.text}`);
  const info = answer.json;
  for (const member of ["service_list", "provides", "uses", "used_by"]) {
    ensure(Array.isArray(info[member]), `${ROUTES.show} for ${id} gives no list ${member}: ${answer.text}`);
  }
  return info;
}

/** Reads the apps until `test(bundles)` holds, for up to `seconds`, and gives them. */
async function appsBecome(page, test, what, seconds = 90) {
  const until = Date.now() + seconds * 1000;
  for (;;) {
    const bundles = await readApps(page).catch(() => null);
    if (bundles !== null && test(bundles)) return bundles;
    ensure(Date.now() < until, `the machine did not ${what} within ${seconds} seconds`);
    await sleep(1000);
  }
}

// --- Signing in ---

/** Opens the console in a context of its own and signs in as `name`. */
async function signedIn(t, name, options = {}) {
  const { page, seen } = await openConsole(t, "/", options);
  await signInDone(t, page, name, PASSWORD);
  return { page, seen };
}

// --- The page ---

const panel = (page) => page.locator("section.apps-panel");
const button = (page, name) => panel(page).getByRole("button", { name, exact: true });
const rowLink = (page, id) => page.locator(`.apps-list a.apps-who[href="${hrefOf(id)}"]`);
const rowOf = (page, id) => page.locator(".apps-list tbody tr").filter({ has: page.locator(`a.apps-who[href="${hrefOf(id)}"]`) });

/** What the key in hand does, by its `data-action`: the panel's buttons say what they do. */
const focusedAction = (page) => page.evaluate(() => document.activeElement?.getAttribute("data-action") ?? "");

/** Waits until the keyboard is on the button that does `action`: the page puts it there a moment after the dialog is gone or the panel is drawn again. */
async function keyboardOn(page, action, after) {
  const there = await page
    .waitForFunction((wanted) => document.activeElement?.getAttribute("data-action") === wanted, action, { timeout: 5_000 })
    .then(() => true, () => false);
  ensure(there, `the keyboard is on ${JSON.stringify(await focusedAction(page))} after ${after}`);
}

/** The panel's rows of facts, by their names: `{Service: "nginx · Running, starts at boot", ...}`; a fact that is not there is not a member. */
const factsOf = (page) =>
  panel(page).locator("dl.rows").evaluate((dl) => {
    const facts = {};
    for (const term of dl.querySelectorAll("dt")) facts[term.textContent.trim()] = term.nextElementSibling.innerText.trim();
    return facts;
  });

/** Opens the list and waits for its rows to be drawn. Gives the bundles that the machine says are installed. */
async function openList(t, page) {
  await page.goto(new URL("/apps", page.url()).href);
  await t.see(page.getByRole("heading", { level: 1, name: "Apps", exact: true }));
  await page.waitForFunction(() => document.querySelectorAll(".apps-list a.apps-who, .apps-list .apps-empty").length > 0, null, { timeout: 30_000 });
  return readApps(page);
}

/** Opens the page of the app `id` and waits for its panel. On a phone the panel is alone. Gives what `bundle info` says of it. */
async function openApp(t, page, id, { phone = false } = {}) {
  const info = await readApp(page, id);
  await page.goto(new URL(hrefOf(id), page.url()).href);
  await t.see(page.getByRole("heading", { level: 1, name: info.name, exact: true }));
  await t.see(panel(page).getByRole("heading", { level: 2, name: `${info.name} ${info.version}`, exact: true }));
  if (phone) {
    ensure(await page.locator(".apps-list").isHidden(), "the phone shows the list beside an app's page");
  } else {
    await t.see(page.locator(`.apps-list a.apps-who[href="${hrefOf(id)}"][aria-current="page"]`));
  }
  return info;
}

/** The page's rows are the machine's: each app of the list a link to its own page with its name, its ID, its version and what is known of it. */
async function listAsAnswered(t, page, bundles) {
  const everyone = bundles.filter((bundle) => bundle.for_everyone === true);
  const yours = bundles.filter((bundle) => bundle.for_everyone !== true);
  const shown = await page.locator(".apps-list a.apps-who").evaluateAll((links) => links.map((link) => link.getAttribute("href")));
  const wanted = everyone.map((bundle) => hrefOf(bundle.id));
  ensure(JSON.stringify([...shown].sort()) === JSON.stringify([...wanted].sort()), `the page links ${JSON.stringify(shown)} and ${ROUTES.list} gives ${JSON.stringify(wanted)} for everyone`);
  for (const bundle of everyone) {
    const row = rowOf(page, bundle.id);
    const name = isText(bundle.name) ? bundle.name : bundle.id;
    ensure((await row.locator("b").innerText()) === name, `the row of ${bundle.id} does not say ${name}`);
    ensure((await row.locator("small.mono").innerText()) === bundle.id, `the row of ${bundle.id} does not say its ID`);
    ensure((await row.locator('td[data-label="Version"]').innerText()) === String(bundle.version), `the row of ${bundle.id} does not say ${bundle.version}`);
    const update = await row.locator('td[data-label="Update"]').innerText();
    const flawed = bundle.flaws?.state === "known" && bundle.flaws.count > 0;
    ensure(flawed === /known flaws?/.test(update), `the row of ${bundle.id} says ${JSON.stringify(update)} of flaws and the machine knows ${bundle.flaws?.count ?? 0}`);
    if (bundle.held === true) ensure(update.includes(`Held at ${bundle.version}`), `the row of ${bundle.id} is held and says ${JSON.stringify(update)}`);
  }
  ensure((await page.locator(".apps-yours tbody tr").count()) === yours.length, `the page's Yours has ${await page.locator(".apps-yours tbody tr").count()} rows and ${ROUTES.list} gives ${yours.length} apps that are not for everyone`);
  const line = await page.locator(".apps-tools p").first().innerText();
  ensure(/^(Checked .+\.|Not checked yet\.|The last check could not be read\.)/.test(line), `the line over the table says ${JSON.stringify(line)}`);
  // Update all is there for an administrator when more than one app has an update.
  const waiting = await page.locator('td[data-updates="true"]').count();
  const updateAll = await page.getByRole("button", { name: /^Update all/ }).count();
  return { waiting, updateAll };
}

/** Where apps come from: a page that adds one, or, while there is none, the words that say how it is done at a terminal. */
async function leadShown(page) {
  const add = await page.getByRole("link", { name: "Add an app", exact: true }).count();
  const lead = await page.getByText(ADD_LEAD, { exact: true }).count();
  ensure(add + lead > 0, "the list neither has Add an app nor says where apps come from");
}

/** The Size row says what `bundle info` says of the files and of the data: measured, cut short, not measured yet, or no data to measure. */
function sizeAsAnswered(facts, info, where) {
  if (!Number.isFinite(info.bytes)) {
    ensure(facts.Size === undefined, `${where} has a size and ${ROUTES.show} gives none`);
    return;
  }
  const size = facts.Size ?? "";
  ensure(/^\d[\d.,]* (?:B|KB|MB|GB|TB|PB) installed/.test(size), `${where} says ${JSON.stringify(size)} of its size`);
  const walk = info.data_size;
  if (walk !== null && typeof walk === "object") {
    ensure(size.includes(walk.complete === false ? "counting stopped at its limits" : `of data in ${walk.files.toLocaleString("en-US")} file`), `${where} says ${JSON.stringify(size)} of its data and ${ROUTES.show} says ${JSON.stringify(walk)}`);
    if (walk.complete === false) ensure(size.includes(" · at least "), `${where} does not say "at least" of a walk that its limits ended: ${size}`);
  } else if (info.for_everyone !== false && info.service_list.length > 0) {
    ensure(size.endsWith("its data is measured once a day; not yet"), `${where} says ${JSON.stringify(size)} of data that was not measured`);
  } else {
    ensure(!size.includes("data"), `${where} says ${JSON.stringify(size)} of data that it has no folder for`);
  }
}

/** The page's facts of an app are what `bundle info` says of it. */
async function factsAsAnswered(t, page, info) {
  const facts = await factsOf(page);
  const where = `the page of ${info.id}`;

  // The line under the name has the licence.
  if (info.id === NGINX) ensure(isText(info.license), `${ROUTES.show} gives no licence for ${info.id}`);
  if (isText(info.license)) {
    const line = await panel(page).locator(".apps-title .muted").innerText();
    ensure(line.includes(info.license), `${where} does not say the licence ${info.license}: ${line}`);
  }

  // Services: a link to each one's page, the account it runs as, how it starts, and its data folder.
  const services = info.service_list;
  if (services.length === 0) {
    ensure(facts.Service === undefined && facts["Runs as"] === undefined, `${where} has a Service row for an app that has none: ${JSON.stringify(facts)}`);
    const data = isText(info.data) ? info.data : undefined;
    ensure(facts.Data === data, `${where} says ${JSON.stringify(facts.Data)} of its data, and ${ROUTES.show} says ${JSON.stringify(data)}`);
  } else {
    for (const service of services) {
      const link = panel(page).locator(`dl.rows a[href="${serviceHrefOf(service.name)}"]`);
      await t.see(link);
      ensure((await link.innerText()) === service.name, `${where} links ${service.name} by another name`);
      ensure(facts.Data.includes(`/shared/services/${info.id}/${isText(service.account) ? service.account : service.name}`), `${where} does not say the data folder of ${service.name}: ${facts.Data}`);
    }
    ensure(/ · .*(starts at boot|off at boot|on connection|by its timer)$/im.test(facts.Service), `${where} does not say how its service starts: ${facts.Service}`);
    const accounts = [...new Set(services.map((service) => (isText(service.account) ? service.account : service.name)))];
    const runsAs = `${accounts.length === 1 ? "its own account" : "its own accounts"}, ${accounts.join(", ")}`;
    ensure(facts["Runs as"] === runsAs, `${where} says ${JSON.stringify(facts["Runs as"])} of the account, not ${runsAs}`);
  }

  // May use: a line for each permission, then what is left out. Commands that
  // run with a person's access reach everything, so nothing is left out then.
  const wordsOf = (permission) => (isText(permission?.lets) ? permission.lets : isText(permission?.name) ? permission.name : null);
  const may = (info.permissions ?? []).filter((permission) => wordsOf(permission) !== null);
  const lines = (facts["May use"] ?? "").split("\n").map((line) => line.trim()).filter(Boolean);
  if ((info.commands_with_your_access ?? []).length > 0) {
    ensure(lines[0]?.startsWith("run with your access:") || lines.some((line) => /without a sandbox/i.test(line)), `${where} does not say that it runs with your access: ${JSON.stringify(lines)}`);
    ensure(!lines.some((line) => line.startsWith("nothing")), `${where} says of an app that reaches everything ${JSON.stringify(lines)}`);
  } else {
    ensure(lines.length === may.length + 1 && lines.at(-1) === (may.length > 0 ? "nothing else" : "nothing"), `${where} lists what it may use as ${JSON.stringify(lines)}`);
    may.forEach((permission, at) => ensure(lines[at].startsWith(wordsOf(permission)), `${where} does not say ${wordsOf(permission)} first`));
  }

  // Provides and uses: a row when there is something, and none when there is not.
  for (const [name, key] of [["Provides", "provides"], ["Uses", "uses"]]) {
    const links = info[key].map((link) => [isText(link?.interface) ? link.interface : null, isText(link?.socket) ? `at ${link.socket}` : null].filter(Boolean).join(" ")).filter(Boolean);
    if (links.length === 0) ensure(facts[name] === undefined, `${where} has a ${name} row and ${ROUTES.show} gives none`);
    else for (const link of links) ensure(facts[name]?.includes(link), `${where} does not say ${name.toLowerCase()} ${link}`);
  }

  // Used by: the apps that use it, each a link, or that none does.
  if (info.used_by.length === 0) {
    ensure(facts["Used by"] === NOTHING_USES, `${where} says ${JSON.stringify(facts["Used by"])} of what uses it`);
  } else {
    for (const user of info.used_by) {
      const link = panel(page).locator(`dl.rows a[href="${hrefOf(user.id)}"]`);
      await t.see(link);
      ensure((await link.innerText()) === (isText(user.name) ? user.name : user.id), `${where} links ${user.id} by another name`);
    }
  }

  // Size: what the files take, and what the data took at the last walk.
  sizeAsAnswered(facts, info, where);

  // Flaws and the rule the apps update by.
  const known = info.flaws?.known ?? [];
  if (known.length > 0) {
    for (const flaw of known) await t.see(panel(page).locator(".banner").getByText(flaw.id).first());
  } else if (info.flaws) {
    const flaws = info.flaws.state === "unknown" ? CATALOG_SILENT : NO_FLAWS;
    ensure(facts.Flaws === flaws, `${where} says ${JSON.stringify(facts.Flaws)} of its flaws and ${ROUTES.show} says ${JSON.stringify(info.flaws)}`);
  }
  const settings = await fetchAsPage(page, "GET", "/api/1/updates/settings");
  if (settings.status === 200 && RULES[settings.json?.apps]) ensure(facts.Updates?.startsWith(RULES[settings.json.apps]), `${where} says ${JSON.stringify(facts.Updates)} of how the apps update`);

  // Versions: the installed one, the one kept for going back or the words that say none is.
  const versions = await panel(page).locator(".apps-versions tbody tr").evaluateAll((rows) => rows.map((row) => row.innerText));
  ensure(versions.some((row) => row.includes(info.version) && /installed|held/.test(row)), `${where} has no row for the installed ${info.version}: ${JSON.stringify(versions)}`);
  if (isText(info.previous)) ensure(versions.some((row) => row.includes(info.previous) && row.includes("Kept for going back")), `${where} has no row for the kept ${info.previous}`);
  else await t.see(panel(page).getByText(NO_PREVIOUS));
}

// --- Pressing the buttons ---

/** Presses Remove… and answers the unlock if the console asks for it. Gives the dialog and whether it asked. */
async function openRemove(t, page, info) {
  await button(page, "Remove…").click();
  const asked = await unlockDialog(page).waitFor({ state: "visible", timeout: 2000 }).then(() => true, () => false);
  if (asked) await answerUnlock(t, page);
  const dialog = page.getByRole("dialog", { name: `Remove ${info.name}?`, exact: true });
  await t.see(dialog);
  return { dialog, asked };
}

const cancelOf = (dialog) => dialog.getByRole("button", { name: "Cancel", exact: true });
const removeOf = (dialog) => dialog.getByRole("button", { name: "Remove the app", exact: true });
const choiceOf = (dialog, words) => dialog.locator("label.radio-card", { hasText: words });

/** What the dialog says of the app it removes: for whom, what becomes of its data, and what uses it. */
async function removeAsked(t, page, dialog, info) {
  await t.see(dialog.getByText(`${info.name} ${info.version} is removed for everyone, and its services stop and go.`));
  ensure(await choiceOf(dialog, "Keep its data").locator("input").isChecked(), "Keep its data is not the answer that is chosen at first");
  const typed = dialog.getByLabel(`Type ${info.name} to go on`);
  ensure(!(await typed.isVisible()), "the dialog asks for the app's name before the data is to go");
  await choiceOf(dialog, "Remove its data too").click();
  await t.see(typed);
  await choiceOf(dialog, "Keep its data").click();
  await t.gone(typed);
  for (const user of info.used_by) {
    const name = isText(user.name) ? user.name : user.id;
    await t.see(dialog.getByText(isText(user.what) ? `${name} uses it: removing it stops ${name}'s ${user.what}.` : `${name} uses it, and may stop working without it.`));
  }
  if (info.used_by.length === 0) ensure((await dialog.locator(".apps-users").count()) === 0, "the dialog says that apps use an app that nothing uses");
}

/** Remove… of a locked console asks to unlock first; what the dialog says is read, and Cancel closes it with the keyboard where it was. */
async function removeIsAsked(t, page, info) {
  const { dialog, asked } = await openRemove(t, page, info);
  ensure(asked, "a locked console did not ask to unlock before Remove… opened its dialog");
  await removeAsked(t, page, dialog, info);
  await lookAll(t, page, "apps-remove");
  await cancelOf(dialog).click();
  await t.gone(dialog);
  await keyboardOn(page, "remove", "Cancel, not on Remove…");
}

/** The data goes only when the app's name is typed: with none and with a wrong one, nothing is sent. */
async function purgeNeedsTheName(t, page, info) {
  const sent = [];
  const watch = (request) => {
    if (request.method() === "POST" && new URL(request.url()).pathname === pathOf(ROUTES.remove, info.id)) sent.push(request.url());
  };
  page.on("request", watch);
  const { dialog } = await openRemove(t, page, info);
  await removeAsked(t, page, dialog, info);
  await choiceOf(dialog, "Remove its data too").click();
  const typed = dialog.getByLabel(`Type ${info.name} to go on`);
  await t.see(typed);
  const words = dialog.getByText(`Type ${info.name} exactly as it is written`);
  await removeOf(dialog).click();
  await t.see(words);
  await typed.fill(info.name.slice(0, -1));
  await t.gone(words);
  await removeOf(dialog).click();
  await t.see(words);
  await sleep(1000);
  page.off("request", watch);
  ensure(sent.length === 0, `Remove the app sent ${sent.join(", ")} without the app's name`);
  await cancelOf(dialog).click();
  await t.gone(dialog);
}

/** Presses `control`, which asks a question of its own: answers the unlock if it comes first, and gives the dialog called `name`. */
async function opensDialog(t, page, control, name) {
  await control.click();
  const asked = await unlockDialog(page).waitFor({ state: "visible", timeout: 2000 }).then(() => true, () => false);
  if (asked) await answerUnlock(t, page);
  const dialog = page.getByRole("dialog", { name, exact: true });
  await t.see(dialog);
  return dialog;
}

/** Hold at VERSION asks why first, holds the app with the reason, and Release the hold lets it go: the panel, the row and the machine say so each time. */
async function holdAndRelease(t, page, info) {
  const held = `Held at ${info.version}: no update is taken, security fixes included. Release the hold to take updates again.`;
  const title = `Hold ${info.name} at ${info.version}`;
  const path = pathOf(ROUTES.hold, info.id);

  // Cancel in the question holds nothing, and the keyboard is where it was.
  let dialog = await opensDialog(t, page, button(page, `Hold at ${info.version}`), title);
  await t.see(dialog.getByText(`Holding keeps ${info.name} at ${info.version}: no update is taken, security fixes included, until you release the hold.`, { exact: true }));
  await t.see(dialog.getByText("Everyone who can sign in sees the reason, here and with bundle list.", { exact: true }));
  ensure((await dialog.getByLabel("Why (optional)", { exact: true }).getAttribute("maxlength")) === "200", "the reason may have more than 200 characters");
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  await t.gone(dialog);
  ensure((await readApp(page, info.id)).held !== true, `${info.id} was held by Cancel`);
  await keyboardOn(page, "hold", "Cancel, not on Hold");

  // The reason goes with the hold.
  dialog = await opensDialog(t, page, button(page, `Hold at ${info.version}`), title);
  await lookAll(t, page, "apps-hold-why");
  await dialog.getByLabel("Why (optional)", { exact: true }).fill(REASON);
  const sent = page.waitForRequest((request) => request.method() === "POST" && new URL(request.url()).pathname === path);
  await pressAndAnswer(t, page, dialog.getByRole("button", { name: "Hold it", exact: true }), path);
  const body = (await sent).postData() ?? "";
  ensure(body.includes(`"why":${JSON.stringify(REASON)}`) || body.includes(`"why": ${JSON.stringify(REASON)}`), `${ROUTES.hold} was sent ${JSON.stringify(body)}, without the reason`);
  await t.gone(dialog);
  await t.see(button(page, "Release the hold"));
  await t.see(panel(page).getByText(held, { exact: true }));
  await t.see(rowOf(page, info.id).locator('td[data-label="Update"]').getByText(`Held at ${info.version}`));
  ensure((await readApp(page, info.id)).held === true, `${info.id} is not held on the machine`);
  const listed = (await readApps(page)).find((bundle) => bundle.id === info.id);
  ensure(listed?.held_reason === REASON, `${ROUTES.list} says ${JSON.stringify(listed?.held_reason)} of why ${info.id} is held`);
  await keyboardOn(page, "hold", "Hold, not on the button that now releases");
  // The Hold row says since when, by whom and why.
  const facts = await factsOf(page);
  ensure(new RegExp(`^Held at ${info.version.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")} since .+ by \\S+: "${REASON}"$`).test(facts.Hold ?? ""), `the Hold row says ${JSON.stringify(facts.Hold)}`);
  await lookAll(t, page, "apps-held");

  await pressAndAnswer(t, page, button(page, "Release the hold"), pathOf(ROUTES.unhold, info.id));
  await t.see(button(page, `Hold at ${info.version}`));
  await t.gone(panel(page).getByText(held, { exact: true }));
  ensure((await readApp(page, info.id)).held !== true, `${info.id} is still held on the machine`);
  ensure(!(await rowOf(page, info.id).locator('td[data-label="Update"]').innerText()).includes("Held at"), "the row still says held");
  ensure((await factsOf(page)).Hold === undefined, "the panel still has a Hold row after Release");
  const after = (await readApps(page)).find((bundle) => bundle.id === info.id);
  ensure(after?.held_reason == null, `${ROUTES.list} still says ${JSON.stringify(after?.held_reason)} of a hold that was released`);
}

/**
 * Tonight asks for an app's update in tonight's window, with the window in
 * words, and Not tonight takes the request away; an app with no update has
 * neither. The lab's catalog may offer no app an update: then the script says
 * so, and checks that the apps it has show neither button. Gives the routes it
 * called.
 */
async function tonightAndNot(t, page, bundles) {
  const waiting = bundles.find((bundle) => bundle.for_everyone === true && bundle.held !== true && isText(bundle.update) && bundle.update !== bundle.version);
  if (waiting === undefined) {
    console.log("no app of this machine has an update to ask for tonight, so Tonight was not pressed");
    for (const id of [NGINX, PYTHON]) {
      await openApp(t, page, id);
      for (const name of ["Tonight", "Not tonight"]) ensure((await button(page, name).count()) === 0, `the page of ${id} has ${name} and no update waits`);
    }
    return [];
  }
  const info = await openApp(t, page, waiting.id);
  await t.see(button(page, `Update to ${waiting.update}`));
  const words = await panel(page).locator(".apps-buttons").innerText();
  ensure(words.includes("Installs tonight, between "), `the page of ${waiting.id} does not say the window: ${words}`);
  await pressAndAnswer(t, page, button(page, "Tonight"), pathOf(ROUTES.tonight, info.id), "POST", [202]);
  const asked = await appsBecome(page, (all) => all.some((one) => one.id === info.id && (one.tonight != null || one.version === waiting.update)), `be asked for tonight or be updated: ${info.id}`, 120);
  const now = asked.find((one) => one.id === info.id);
  if (now.tonight == null) {
    // A request made inside the window runs at once.
    console.log(`${info.id} was updated at once, so the window is open now; Not tonight was not pressed`);
    return [`POST ${pathOf(ROUTES.tonight, info.id)}`];
  }
  await t.see(button(page, "Not tonight"));
  await t.gone(button(page, "Tonight"));
  await t.see(panel(page).getByText(/^Installs tonight, between /));
  await pressAndAnswer(t, page, button(page, "Not tonight"), pathOf(ROUTES.notTonight, info.id));
  await t.see(button(page, "Tonight"));
  await keyboardOn(page, "tonight", "Not tonight, not on Tonight");
  const taken = (await readApps(page)).find((one) => one.id === info.id);
  ensure(taken.tonight == null, `${info.id} still installs tonight after Not tonight`);
  // Every update at once is the route of the Updates page's Install tonight.
  const all = await fetchAsPage(page, "POST", pathOf(ROUTES.tonightAll), {});
  ensure(all.status === 200, `${ROUTES.tonightAll} was answered ${all.status}: ${all.text}`);
  await appsBecome(page, (found) => found.some((one) => one.id === info.id && one.tonight != null), `be asked for tonight by ${ROUTES.tonightAll}`, 120);
  await pressAndAnswer(t, page, button(page, "Not tonight"), pathOf(ROUTES.notTonight, info.id));
  return [`POST ${pathOf(ROUTES.tonight, info.id)}`, `POST ${pathOf(ROUTES.notTonight, info.id)}`, `POST ${pathOf(ROUTES.tonightAll)}`];
}

/** Remove… with Keep its data takes the app away as a task, and the page leaves its panel for the list. */
async function removeKeepingData(t, page, info) {
  const { dialog } = await openRemove(t, page, info);
  const path = pathOf(ROUTES.remove, info.id);
  const sent = page.waitForRequest((request) => request.method() === "POST" && new URL(request.url()).pathname === path);
  const answered = page.waitForResponse((reply) => reply.request().method() === "POST" && new URL(reply.url()).pathname === path);
  await removeOf(dialog).click();
  const body = (await sent).postData() ?? "";
  ensure(/"data"\s*:\s*"keep"/.test(body), `${ROUTES.remove} was sent ${JSON.stringify(body)}, not the data kept`);
  const status = (await answered).status();
  ensure(status === 200 || status === 202, `${ROUTES.remove} was answered ${status}`);
  await page.waitForURL((url) => url.pathname === "/apps", { timeout: 180_000 });
  await t.see(page.getByRole("heading", { level: 1, name: "Apps", exact: true }));
  await appsBecome(page, (bundles) => !bundles.some((bundle) => bundle.id === info.id), `take ${info.id} away`);
  await t.gone(rowLink(page, info.id));
}

/** An app that is not installed says so, and leads back to the list. */
async function notInstalled(t, page) {
  await page.goto(new URL(hrefOf(NOBODY), page.url()).href);
  await t.see(page.getByText(`No app called ${NOBODY} is installed here.`, { exact: true }));
  const link = page.getByRole("link", { name: "All the apps", exact: true });
  await t.see(link);
  ensure((await link.getAttribute("href")) === "/apps", "All the apps does not lead to /apps");
  await t.gone(panel(page));
  mustBe(await fetchAsPage(page, "GET", pathOf(ROUTES.show, NOBODY)), 422, "ADM-123", `${ROUTES.show} for ${NOBODY}`);
}

// --- The people and the phone ---

/**
 * A command-line tool's runs-with-your-access is allowed with the password,
 * for the person and for the machine, and taken away again: the person's by
 * apps.revoke and the machine's by apps.revoke-machine.
 */
async function permissions(t, page, info) {
  ensure(info.commands_with_your_access.length > 0, `${info.id} has no command that runs with your access`);
  const row = panel(page).locator('dt:text-is("Permissions") + dd');
  for (const [whose, who, access, route] of [
    ["mine", `You (${ADMIN})`, "your", ROUTES.revoke],
    ["machine", "The machine (root)", "the machine's", ROUTES.revokeMachine],
  ]) {
    const allow = row.locator(`[data-action="allow-${whose}-runs-with-your-access"]`);
    await allow.click();
    const question = page.getByRole("dialog", { name: `Let ${info.name} run with ${access} access?`, exact: true });
    await t.see(question.getByText(`(${info.id}) asks to:`, { exact: false }));
    await lookAll(t, page, `apps-question-${whose}`);
    await question.getByLabel("Your password, to show that it is you", { exact: true }).fill(PASSWORD);
    await pressAndAnswer(t, page, question.getByRole("button", { name: "Allow", exact: true }), pathOf(ANSWER));
    await t.gone(question);
    await t.see(row.getByText(`${who}: allowed today`, { exact: false }));
    await lookAll(t, page, `apps-allowed-${whose}`);
    await pressAndAnswer(t, page, row.locator(`[data-action="take-${whose}-runs-with-your-access"]`), pathOf(route, info.id));
    await t.see(row.getByText(`${who}: not allowed since`, { exact: false }));
    await t.see(allow);
  }
}

/** An administrator: the list, the facts of two apps, Remove… asked of a locked console, Hold and Release, the name typed for the data, and nginx removed with its data kept. */
async function administrator(t) {
  const a = await signedIn(t, ADMIN);
  const { page } = a;
  const bundles = await openList(t, page);
  const { waiting, updateAll } = await listAsAnswered(t, page, bundles);
  ensure(updateAll === (waiting > 1 ? 1 : 0), `${waiting} apps have an update and the list has ${updateAll} Update all`);
  await leadShown(page);
  ensure(bundles.some((bundle) => bundle.id === NGINX) && bundles.some((bundle) => bundle.id === PYTHON), `${ROUTES.list} does not list ${NGINX} and ${PYTHON}, which apps.toml installed`);
  await lookAll(t, page, "apps-list");

  // The row is a link: pressing it opens the app's page beside the list.
  await rowLink(page, NGINX).click();
  await page.waitForURL((url) => url.pathname === hrefOf(NGINX));
  const nginx = await openApp(t, page, NGINX);
  await factsAsAnswered(t, page, nginx);
  const settings = panel(page).getByRole("link", { name: "Settings…", exact: true });
  await t.see(settings);
  ensure((await settings.getAttribute("href")) === serviceHrefOf(nginx.service_list[0].name), "Settings… does not lead to the service's page");
  await lookAll(t, page, "apps-app");

  await removeIsAsked(t, page, nginx);
  await holdAndRelease(t, page, nginx);
  const asked = await tonightAndNot(t, page, await readApps(page));
  await openApp(t, page, NGINX);

  const python = await openApp(t, page, PYTHON);
  await factsAsAnswered(t, page, python);
  const settingsOfPython = await panel(page).getByRole("link", { name: "Settings…", exact: true }).count();
  ensure(settingsOfPython === (python.service_list.length > 0 ? 1 : 0), `${PYTHON} has ${python.service_list.length} services and ${settingsOfPython} Settings…`);
  await lookAll(t, page, "apps-plain");
  await permissions(t, page, python);
  await openApp(t, page, PYTHON);
  await purgeNeedsTheName(t, page, python);

  await openApp(t, page, NGINX);
  await removeKeepingData(t, page, nginx);
  await lookAll(t, page, "apps-list-after");

  await notInstalled(t, page);
  await lookAll(t, page, "apps-missing");

  mustHaveCalled(a.seen, [
    routeFor(ROUTES.list),
    routeFor(ROUTES.show, NGINX),
    routeFor(ROUTES.show, PYTHON),
    routeFor(ROUTES.hold, NGINX),
    routeFor(ROUTES.unhold, NGINX),
    routeFor(ROUTES.remove, NGINX),
    QUESTION,
    ANSWER,
    routeFor(ROUTES.revoke, PYTHON),
    routeFor(ROUTES.revokeMachine, PYTHON),
    ...asked,
  ]);
  await signOut(t, page);
  await page.context().close();
}

/** A reader sees the list and every fact of an app and no button but the one for their own permission, is told who may change it, and is refused when the route is asked. */
async function reader(t) {
  const { page } = await signedIn(t, READER);
  const bundles = await openList(t, page);
  const { updateAll } = await listAsAnswered(t, page, bundles);
  ensure(updateAll === 0, "a reader's list has Update all");
  const info = await openApp(t, page, NGINX);
  await factsAsAnswered(t, page, info);
  await t.see(panel(page).getByText(READER_LINE, { exact: true }));
  // Their own answer to nginx's command is theirs to give, and the folders
  // that only its service reads are no question of theirs.
  const controls = await panel(page).locator("button, a.btn").evaluateAll((all) => all.map((one) => one.dataset.action ?? one.textContent));
  ensure(String(controls) === "allow-mine-runs-with-your-access", `a reader's page of ${NGINX} has the buttons ${JSON.stringify(controls)}`);
  mustBe(await fetchAsPage(page, "POST", pathOf(ROUTES.hold, NGINX), {}), 403, "ADM-122", "a reader's hold of nginx");
  mustBe(await fetchAsPage(page, "POST", pathOf(ROUTES.remove, NGINX), { data: "keep" }), 403, "ADM-122", "a reader's removal of nginx");
  await lookAll(t, page, "apps-reader");
  await signOut(t, page);
  await page.context().close();
}

/** At 390 wide: the list, and an app alone with a way back to the list, with controls a thumb reaches and no sideways scroll. */
async function phone(t) {
  const { page } = await openConsole(t, "/", { viewport: PHONE });
  const answer = await signIn(page, ADMIN, PASSWORD);
  ensure(answer.status() === 200, `${ADMIN} was not signed in on a phone: the console answered ${answer.status()}`);
  await t.see(page.getByRole("button", { name: "More", exact: true }));
  await leaveWelcome(t, page);
  await unlockNow(page);

  const bundles = await openList(t, page);
  ensure((await sidewaysScroll(page)) === 0, `the phone's list scrolls ${await sidewaysScroll(page)} px sideways`);
  const small = await smallControls(page, "main .apps button, main .apps a.btn, main .apps a.apps-who");
  ensure(small.length === 0, `these controls of the phone's list are under 44 px tall: ${small.join(", ")}`);
  await lookAll(t, page, "apps-phone-list");

  const first = bundles.find((bundle) => bundle.for_everyone === true);
  ensure(first !== undefined, `${ROUTES.list} lists no app for everyone`);
  await openApp(t, page, first.id, { phone: true });
  await t.see(page.getByRole("navigation", { name: "Breadcrumb" }).getByRole("link", { name: "Apps", exact: true }));
  ensure((await sidewaysScroll(page)) === 0, `the phone's app scrolls ${await sidewaysScroll(page)} px sideways`);
  const smallApp = await smallControls(page, "main .apps button, main .apps a.btn, main .apps a.apps-who");
  ensure(smallApp.length === 0, `these controls of the phone's app are under 44 px tall: ${smallApp.join(", ")}`);
  await lookAll(t, page, "apps-phone-app");
  await signOut(t, page);
  await page.context().close();
}

export default async function check(t) {
  // The reader and the list come first: the administrator takes nginx away.
  await reader(t);
  await administrator(t);
  await phone(t);
}
