// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What web-console/server drives in each engine, with the lab's browser runner
// (lab repository, docs/test-files.md, "Browser tests"): the Server page at
// /server, on a machine with a BMC. The lab reaches such a machine through its
// BMC (power, console, Redfish), so this script never does what could cut it
// off or lose its data: a dialog that would change the BMC's address, switch it
// to DHCP, reset it or clear its event log is opened, its words are held, and
// it is cancelled, with no POST sent for it; the password of an account the
// script did not make is asked for and cancelled, and such an account is never
// turned off. What is changed is changed back before the machine is left.
//
// The page is held to what the machine says, each card to the route that
// feeds it: the facts, Chassis, Power and Cooling to `hardware server`
// (`GET /api/1/hardware/server`), Event log to the same answer's entries,
// Management controller to `bmc` (`GET /api/1/hardware/bmc`), BMC accounts to
// `bmc users` (`GET /api/1/hardware/bmc/users`), Inventory and firmware to
// `bmc fru` (`GET /api/1/hardware/bmc/fru`) and `hardware firmware`
// (`GET /api/1/hardware/firmware`), and the power cap's dialog to `bmc power`
// (`GET /api/1/hardware/bmc/power`). The page asks the BMC itself only of an
// administrator whose console is unlocked: a locked console shows the notes
// that say so, and is asked to unlock when a change is pressed.
//
// The changes this script makes, and how each is put back:
//   - the identify light blinks for a minute and is turned off
//     (hardware.identify);
//   - Restart into… sets the next start to the first disk, the restart that
//     follows is cancelled, and the notice's Undo sets the next start to none
//     (hardware.boot-next); the machine is never restarted;
//   - the BMC's clock is set to this machine's (hardware.bmc-clock);
//   - the rack location and the electricity rate are set and then removed or
//     set back (hardware.server-rack, hardware.server-rate); the toml file
//     keeps /system/settings/server.toml and restores it;
//   - the asset tag is set to a test tag (hardware.asset-tag), which the toml
//     file puts back from the tag it noted before;
//   - the power cap is set to 65,535 W, the most the dialog takes, and turned
//     off again (hardware.power-cap), and only when `bmc power` shows none in
//     force; a cap that is in force is looked at and left alone;
//   - the account wcsrv, which may operate, is added when it is not there
//     (hardware.bmc-user-add), has its password changed
//     (hardware.bmc-user-password), is turned on (hardware.bmc-user-on) and
//     turned off (hardware.bmc-user-off), and is left off: IPMI has no way
//     to remove an account.
//
// The console's actions (lab/actions.toml) that this test uses through its
// page, by id: hardware.server, hardware.firmware, hardware.bmc,
// hardware.bmc-users, hardware.bmc-fru, hardware.bmc-power, hardware.bmc-boot,
// hardware.boot-next, hardware.bmc-address, hardware.bmc-clock,
// hardware.bmc-reset, hardware.bmc-user-add, hardware.bmc-user-password,
// hardware.bmc-user-on, hardware.bmc-user-off, hardware.power-cap,
// hardware.asset-tag, hardware.bmc-events-clear, hardware.server-rack,
// hardware.server-rate, hardware.identify. Three of them are only cancelled:
// hardware.bmc-address, hardware.bmc-reset and hardware.bmc-events-clear.
// hardware.bmc-boot is not read by the page; the script reads it with the
// page's own session to hold the next start.
//
// A reader sees the facts and every card the page draws for them, no button
// that changes anything and no accounts card, and every change is refused with
// ADM-122. A phone at 390 by 844 shows the page with no sideways scroll and
// controls 44 px tall. Each look is dark, light, high contrast, forced colors
// and less motion, each checked by axe (console.mjs's lookAll).
//
// server.toml runs one engine after the other and checks the BMC from the
// machine after each: the account is off, the next start is none, the light is
// off, the power cap and the clock are as they were. The console accounts are
// two that it makes and removes, so no script needs the lab's password.

import { readFile } from "node:fs/promises";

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
import { PASSWORD, PHONE, answerUnlock, smallControls, unlockDialog, unlockNow } from "./trial.mjs";

const ADMIN = "wc-srv";
const READER = "wc-srv-reader";

/** The account of the BMC that this test makes and keeps, turned off, between runs. */
const ACCOUNT = "wcsrv";
const ACCOUNT_PASSWORD = "lab-wcsrv-pw1";
const TEST_RACK = "Lab test rack";
const TEST_RATE = { per_kwh: 0.33, currency: "USD" };
const TEST_TAG = "lab-wc-server";
const MOST_WATTS = 65535;

// The routes as the console's table names them, each with the action behind it.
const ROUTES = {
  server: "GET /api/1/hardware/server", // hardware.server
  firmware: "GET /api/1/hardware/firmware", // hardware.firmware
  bmc: "GET /api/1/hardware/bmc", // hardware.bmc
  users: "GET /api/1/hardware/bmc/users", // hardware.bmc-users
  fru: "GET /api/1/hardware/bmc/fru", // hardware.bmc-fru
  bmcPower: "GET /api/1/hardware/bmc/power", // hardware.bmc-power
  bmcBoot: "GET /api/1/hardware/bmc/boot", // hardware.bmc-boot
  boot: "POST /api/1/hardware/bmc/boot", // hardware.boot-next
  address: "POST /api/1/hardware/bmc/address", // hardware.bmc-address, cancelled
  clock: "POST /api/1/hardware/bmc/clock", // hardware.bmc-clock
  reset: "POST /api/1/hardware/bmc/reset", // hardware.bmc-reset, cancelled
  userAdd: "POST /api/1/hardware/bmc/users", // hardware.bmc-user-add
  cap: "POST /api/1/hardware/bmc/power-cap", // hardware.power-cap
  tag: "POST /api/1/hardware/bmc/asset-tag", // hardware.asset-tag
  clear: "POST /api/1/hardware/bmc/events/clear", // hardware.bmc-events-clear, cancelled
  identify: "POST /api/1/hardware/bmc/identify", // hardware.identify
  rack: "POST /api/1/hardware/server/rack", // hardware.server-rack
  rate: "POST /api/1/hardware/server/rate", // hardware.server-rate
  restart: "POST /api/1/power/restart", // power.restart, only cancelled
};

/** The routes of an account of the BMC: hardware.bmc-user-password, hardware.bmc-user-on and hardware.bmc-user-off. */
const userRoute = (name, what) => `/api/1/hardware/bmc/users/${encodeURIComponent(name)}/${what}`;

/** The path of a route as the table names it: `GET /api/1/hardware/server` is `/api/1/hardware/server`. */
const pathOf = (route) => route.slice(route.indexOf(" ") + 1);

/** The method of a route as the table names it. */
const methodOf = (route) => route.slice(0, route.indexOf(" "));

/** A body that every change refuses as invalid, so that a refusal that failed would still change nothing. */
const REFUSED = { lab: "refused" };

// The words the page says where this test looks for them.
const CHASSIS_HINT = "Choose a bay, port, slot or supply to open its card.";
const LOCKED_CONTROLLER = "Unlock the console to read the BMC's address, clock and watchdog.";
const LOCKED_ACCOUNTS = "Unlock the console to read and change the BMC's accounts.";
const LOCKED_INVENTORY = "Unlock the console to read the serial numbers and the asset tag.";
const READER_INVENTORY = "An administrator who has unlocked the console sees the serial numbers.";
const NO_RATE = "No electricity rate is set, so the cost is not told.";
const NO_ENERGY = "The cost comes once there are numbers of the energy.";
const CAP_LEAD = "The BMC can hold the draw under a cap you set.";
const CAP_LIMITS = "A cap is 1 to 65,535 watts.";
const NO_CAP_TYPED = "Type the cap in watts.";
const RATE_RANGE = "The price of a kilowatt hour is a number from 0.001 to 100.";
const RACK_RULE = "A location is 1 to 64 characters, such as Rack B4, U12.";
const NO_TAG_TYPED = "Type the tag, or use Remove the tag.";
const NAME_RULE = "A name is 1 to 16 letters, digits, dots, dashes or underscores, starting with a letter or digit.";
const ACCOUNTS_NOTE = "A password goes to the BMC and is never kept by the console.";
const SHOWN_UNLOCKED = "Shown while unlocked";
const FACTS_HEAD = "What the parts say of themselves";

// Each starts the sentence of its card and is long, so only the start is held.
const CHECK_NOTE = "Changing the address is checked: this machine pings the new address";
const NO_CHECK_WARNING = "Without the check, a wrong address cuts this machine off from the BMC";
const RESET_LEAD = "The BMC restarts and answers again in about a minute.";
const FULL_NOTE = "A full log stops recording, so the console warns at 80%.";
const DIFFERENCE_NOTE = "A difference that rises over days means the airflow is blocked";

const isText = (value) => typeof value === "string" && value.trim() !== "";

/** `text` as a regular expression's own letters. */
const escaped = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** A regular expression for a name that starts with `text` and a colon, as the labels of the drawing do. */
const labelled = (text) => new RegExp(`^${escaped(text)}: `);

// --- Reading the machine ---

/** What `route` answers to the page's own request, whole: `{status, text, json}`. */
const askFor = (page, route, body = null) => fetchAsPage(page, methodOf(route), pathOf(route), body);

/** What a read route answers, which must be 200; gives its JSON. */
async function readOf(page, route) {
  const answer = await askFor(page, route);
  ensure(answer.status === 200, `${route} was answered ${answer.status}: ${answer.text}`);
  return answer.json;
}

/** The firmware rows, whichever of the shapes `hardware firmware --json` is held in. */
const firmwareRowsOf = (answer) => (Array.isArray(answer) ? answer : (answer?.rows ?? answer?.firmware ?? []));

/** The machine's name, which the restart's question says. */
async function hostOf(page) {
  const about = await readOf(page, "GET /api/1/console/about");
  ensure(isText(about?.host), `GET /api/1/console/about gives no name for the machine: ${JSON.stringify(about)}`);
  return about.host;
}

/** Tries `test` until it stops throwing, for up to `seconds`: what the page draws follows what the machine says by a moment. */
async function eventually(test, seconds = 30) {
  const until = Date.now() + seconds * 1000;
  for (;;) {
    try {
      return await test();
    } catch (error) {
      if (Date.now() >= until) throw error;
      await sleep(1000);
    }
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

const card = (page, id) => page.locator(`main section.card#${id}`);
const buttonIn = (scope, name) => scope.getByRole("button", { name, exact: true });
const headButton = (page, name) => page.getByRole("button", { name, exact: true });
const noticeOf = (page, words) => page.locator(".notice-words", { hasText: words }).first();
const dialogOf = (page, title) => page.getByRole("dialog", { name: title, exact: true });

/** Opens /server, with `hash` and `query` after it, and waits for the cards, which come when the page has read what it shows. */
async function openServer(t, page, { hash = "", query = "" } = {}) {
  await page.goto(new URL(`/server${query}${hash}`, page.url()).href);
  await t.see(page.getByRole("heading", { level: 1, name: "Server", exact: true }));
  ensure((await page.getByRole("heading", { name: "No BMC", exact: true }).count()) === 0, "the page says No BMC on a machine that has /devices/ipmi0");
  await t.see(card(page, "inventory"));
  await t.see(page.locator(".sv-factrow"));
}

/** What the keyboard is on, by the id of the element. */
const focusedId = (page) => page.evaluate(() => document.activeElement?.id ?? "");

const isPost = (route) => (request) => request.method() === "POST" && new URL(request.url()).pathname === route;

/**
 * Runs `act`, which makes the page send a POST to `route`, and gives what it
 * sent and how it was answered: `{body, status}`. A change is answered 200,
 * and 202 for a task.
 */
async function changeOf(page, route, act) {
  const sent = page.waitForRequest(isPost(route), { timeout: 120_000 });
  const answered = page.waitForResponse((answer) => isPost(route)(answer.request()), { timeout: 120_000 });
  sent.catch(() => {});
  answered.catch(() => {});
  await act();
  const request = await sent;
  const answer = await answered;
  ensure(answer.status() === 200 || answer.status() === 202, `POST ${route} was answered ${answer.status()}: ${await answer.text()}`);
  const text = request.postData();
  return { body: text ? JSON.parse(text) : null, status: answer.status() };
}

/** Counts the POSTs to `route` that `page` sends from now on. */
function watchPosts(page, route) {
  let sent = 0;
  const count = (request) => {
    if (isPost(route)(request)) sent += 1;
  };
  page.on("request", count);
  return {
    stop() {
      page.off("request", count);
      return sent;
    },
  };
}

/** Presses `control`, which asks a question before it changes anything, and waits for `dialog`; a locked console asks to unlock first. */
async function opensDialog(t, page, control, dialog) {
  await control.click();
  const first = await Promise.race([
    dialog.waitFor({ state: "visible", timeout: 30_000 }).then(() => "dialog", () => "never"),
    unlockDialog(page).waitFor({ state: "visible", timeout: 30_000 }).then(() => "unlock", () => "never"),
  ]);
  if (first === "unlock") await answerUnlock(t, page);
  await t.see(dialog);
}

/**
 * Opens the dialog `title` with `control`, holds `words` in it and whatever
 * `inside(dialog)` holds, and cancels it. `route` is the POST that the
 * dialog's button would send: none may go, since a question like this one
 * changes what the lab reaches the machine by.
 */
async function askAndCancel(t, page, { control, title, words = [], route, inside = null }) {
  const posts = watchPosts(page, pathOf(route));
  const dialog = dialogOf(page, title);
  await opensDialog(t, page, control, dialog);
  for (const text of words) await t.see(dialog.getByText(text).first());
  if (inside !== null) await inside(dialog);
  await buttonIn(dialog, "Cancel").click();
  await t.gone(dialog);
  await sleep(800);
  ensure(posts.stop() === 0, `${title} was cancelled and the page sent ${route}`);
}

/** The rows of a `dl`, `{Model: "...", ...}`: each value without its buttons and folded open. */
const rowsOf = (list) =>
  list.evaluate((dl) => {
    const rows = {};
    for (const term of dl.querySelectorAll("dt")) {
      const value = term.nextElementSibling.cloneNode(true);
      for (const part of value.querySelectorAll("button, summary")) part.remove();
      rows[term.textContent.trim()] = value.textContent.replace(/\s+/g, " ").trim();
    }
    return rows;
  });

/** The first number in `words`, as a number: "5,520 RPM" is 5520. */
const numberIn = (words) => Number(/-?[\d,]+(\.\d+)?/.exec(words)?.[0].replaceAll(",", ""));

/** Whether the number in `words` is within `share` of `value`, or 20 of it: the snapshot is read every minute and the numbers move. */
const near = (words, value, share = 0.15) => Math.abs(numberIn(words) - value) <= Math.max(20, Math.abs(value) * share);

// --- The facts ---

/** The model, the service tag, the controller, how long the machine has run and the rack location, as `hardware server` and `bmc fru` say them. */
async function factsAsAnswered(t, page, who, server, fru) {
  const rows = await rowsOf(page.locator(".sv-factrow"));
  const where = "the facts under the head";
  const model = [server.machine?.maker, server.machine?.model].filter(isText).join(" ");
  ensure(rows.Model === (model || "Not told"), `${where} say ${JSON.stringify(rows.Model)} for the model, not ${JSON.stringify(model || "Not told")}`);

  if (who === "reader") ensure(rows["Service tag"] === undefined, `${where} have a Service tag row for a reader`);
  else if (who === "locked") ensure(rows["Service tag"] === "Shown once unlocked", `${where} say ${JSON.stringify(rows["Service tag"])} for the service tag of a locked console`);
  else if (isText(fru?.product?.serial_number)) ensure(rows["Service tag"] === fru.product.serial_number.trim(), `${where} say ${JSON.stringify(rows["Service tag"])} for the service tag, not ${fru.product.serial_number}`);

  const controller = [server.bmc.maker, server.bmc.firmware].filter(Boolean).join(" ");
  if (controller !== "") ensure(rows["Management controller"] === controller, `${where} say ${JSON.stringify(rows["Management controller"])} for the controller, not ${controller}`);
  if (Number.isFinite(server.machine?.up_seconds)) ensure(/^(less than a minute|\d+ (day|hour|minute)s?)/.test(rows["On for"] ?? ""), `${where} say ${JSON.stringify(rows["On for"])} of how long the machine has run`);

  const rack = server.machine?.rack ?? "Not set";
  ensure(rows["Rack location"] === rack, `${where} say ${JSON.stringify(rows["Rack location"])} for the rack location, not ${JSON.stringify(rack)}`);
  const change = page.locator(".sv-factrow").getByRole("button", { name: "Change", exact: true });
  ensure((await change.count()) === (who === "reader" ? 0 : 1), `the rack location's Change button is ${who === "reader" ? "there for a reader" : "not there"}`);

  const address = server.bmc.lan_address;
  const link = page.getByRole("link", { name: "Open the BMC's page", exact: true });
  if (isText(address)) {
    await t.see(link);
    ensure((await link.getAttribute("href")) === `https://${address}/`, `Open the BMC's page does not lead to https://${address}/`);
  } else {
    ensure((await link.count()) === 0, "Open the BMC's page is there and the BMC has no address");
  }
}

// --- Chassis ---

/** Chassis draws a button for each bay, supply and the BMC's port, with the words of its state, and each supply and the BMC's port lead to their cards. */
async function chassisAsAnswered(t, page, server) {
  const chassis = card(page, "chassis");
  await t.see(chassis.getByText(CHASSIS_HINT));
  for (const bay of server.bays) {
    ensure((await chassis.getByRole("button", { name: labelled(bay.bay) }).count()) === 1, `Chassis has no button for ${bay.bay}`);
  }
  for (const supply of server.supplies) {
    ensure((await chassis.getByRole("button", { name: labelled(supply.name) }).count()) >= 1, `Chassis has no button for ${supply.name}`);
  }
  const light = await chassis.locator(".sv-ear span").last().innerText();
  ensure(["Health: well", "Health: needs a look", "Health: needs attention"].includes(light), `the health light says ${JSON.stringify(light)}`);
  const identify = { off: "Identify light off", on: "Identify light on", timed: "Identify light on" }[server.identify];
  if (identify !== undefined) await t.see(chassis.locator("h2", { hasText: identify }));

  if (server.supplies.length > 0) {
    await chassis.getByRole("button", { name: labelled(server.supplies[0].name) }).first().click();
    await page.waitForFunction(() => document.activeElement?.id === "power-h", null, { timeout: 15_000 });
  }
  const port = chassis.getByRole("button", { name: `BMC port, address ${server.bmc.lan_address}`, exact: true });
  if (isText(server.bmc.lan_address)) {
    await port.click();
    await page.waitForFunction(() => document.activeElement?.id === "bmc-h", null, { timeout: 15_000 });
  }
}

// --- Power ---

const SUPPLY_WORDS = { on: "On", failed: "Failed", "no-power": "No power", warning: "Warning", absent: "Not there" };
const REDUNDANT_LEAD = { redundant: "Redundant: one supply can fail.", "not-redundant": "Not redundant", degraded: "Degraded" };

/** The cost lines the Power card has for the rate that `hardware server` gives: the words that say none is set, or the rate's own line when there is a cost. */
async function costAsAnswered(t, page, server, who) {
  const power = card(page, "power");
  const rate = server.machine?.rate ?? null;
  if (rate === null) await t.see(power.getByText(NO_RATE));
  else await t.see(power.locator(".sv-cost").getByText(new RegExp(`${escaped(NO_ENERGY)}|^At .* per kWh$`)).first());
  const change = power.getByRole("button", { name: rate === null ? "Set the rate" : "Change the rate", exact: true });
  ensure((await change.count()) === (who === "reader" ? 0 : 1), `the rate's ${rate === null ? "Set the rate" : "Change the rate"} button is ${who === "reader" ? "there for a reader" : "not there"}`);
}

/** Power says the watts now, a table row for each supply with the state `hardware server` gives, the redundancy, the cap and the voltages. */
async function powerAsAnswered(t, page, server, who) {
  const power = card(page, "power");
  if (!server.power && server.supplies.length === 0) {
    await t.see(power.getByText("This BMC tells nothing of the power"));
    return;
  }
  if (server.power) {
    const watts = await power.locator(".sv-trend .stat b").first().innerText();
    if (Number.isFinite(server.power.watts)) ensure(near(watts, server.power.watts), `Power says ${watts} now and hardware server says ${server.power.watts} W`);
    await t.see(power.getByText(server.power.from === "sensor" ? "Now, from a power sensor of the BMC" : "Now, from the BMC's power reading").first());
    await costAsAnswered(t, page, server, who);
  }
  if (server.supplies.length > 0) {
    const rows = power.locator("table tbody tr");
    await t.see(power.locator("table caption", { hasText: "Power supplies" }));
    ensure((await rows.count()) === server.supplies.length, `Power lists ${await rows.count()} supplies and the machine has ${server.supplies.length}`);
    for (const [at, supply] of server.supplies.entries()) {
      const cells = await rows.nth(at).locator("td").allInnerTexts();
      ensure(cells[0].trim() === supply.name, `supply ${at + 1} is ${JSON.stringify(cells[0])}, not ${supply.name}`);
      const word = SUPPLY_WORDS[supply.state] ?? "Not known";
      ensure(cells[1].startsWith(word), `${supply.name} says ${JSON.stringify(cells[1])}, not ${word}`);
      ensure(Number.isFinite(supply.watts_out) ? /\d W$/.test(cells[3].trim()) : cells[3].trim() === "No reading", `${supply.name}'s output now is ${JSON.stringify(cells[3])}`);
    }
  }
  const lead = REDUNDANT_LEAD[server.supplies_redundant];
  if (lead !== undefined) await t.see(power.getByText(lead).first());
  const cap = server.power?.cap;
  if (server.power) {
    const line = Number.isFinite(cap?.watts) ? new RegExp(`^Power cap: ${escaped(cap.watts.toLocaleString("en-US"))} W, (on|set but off)\\.$`) : /^Power cap: none\.$/;
    await t.see(power.locator(".sv-capline span").first().filter({ hasText: line }));
    await t.see(power.getByText(CAP_LEAD));
  }
  const rails = server.voltages ?? [];
  const voltages = power.locator("details.sv-details summary");
  if (rails.length > 0) await t.see(voltages.filter({ hasText: `Show the voltages (${rails.length})` }));
  else ensure((await voltages.filter({ hasText: /^Show the voltages/ }).isVisible()) === false, "Power lists voltages and the machine reports none");
}

/** The range control of a card: 30 days is chosen, which reads the series again, and 24 h is chosen back. */
async function rangeAsChosen(t, card) {
  const group = card.getByRole("group", { name: "Range", exact: true }).first();
  ensure((await buttonIn(group, "24 h").getAttribute("aria-pressed")) === "true", "24 h is not the range that is on when the card opens");
  await buttonIn(group, "30 days").click();
  await eventually(async () => ensure((await buttonIn(group, "30 days").getAttribute("aria-pressed")) === "true", "30 days is not on after it was pressed"));
  await buttonIn(group, "24 h").click();
  await eventually(async () => ensure((await buttonIn(group, "24 h").getAttribute("aria-pressed")) === "true", "24 h is not on after it was pressed"));
}

// --- Cooling ---

const FAN_WORDS = { ok: "Turning", warning: "Slow", critical: "Failed", failed: "Failed", absent: "Not there" };
const FAN_LEAD = {
  redundant: "Redundant: one fan can fail",
  "not-redundant": "Not redundant: another fan failing stops the cooling",
  degraded: "Degraded: a fan is not well",
};

/** Cooling says the inlet, the exhaust and their difference as `hardware server` gives them, the fans in a table, and whether the fans are redundant. */
async function coolingAsAnswered(t, page, server) {
  const cooling = card(page, "cooling");
  const { inlet, exhaust, fans } = server.cooling;
  const known = [inlet, exhaust].filter(Number.isFinite);
  if (known.length === 0 && fans.length === 0) {
    await t.see(cooling.getByText("This BMC tells nothing of the air or the fans."));
    return;
  }
  if (known.length > 0) {
    const stats = await cooling.locator(".sv-stats .stat").allInnerTexts();
    ensure(stats.length === (known.length === 2 ? 3 : 1), `Cooling gives ${stats.length} numbers above its chart`);
    if (known.length === 2) {
      ensure(Math.abs(numberIn(stats[0]) - inlet) <= 3 && Math.abs(numberIn(stats[1]) - exhaust) <= 3, `Cooling says ${stats.join(" / ")} and hardware server says inlet ${inlet}, exhaust ${exhaust}`);
    }
    await t.see(cooling.getByText(DIFFERENCE_NOTE));
    await rangeAsChosen(t, cooling);
  }
  if (fans.length === 0) {
    await t.see(cooling.getByText("The BMC lists no fans."));
    return;
  }
  const details = cooling.locator("details.sv-fans");
  await t.see(details.locator("summary", { hasText: `Show the ${fans.length} fans` }));
  // The list is open on a wide window and closed on a phone.
  if (!(await details.evaluate((one) => one.open))) await details.locator("summary").click();
  const rows = details.locator("table tbody tr");
  ensure((await rows.count()) === fans.length, `Cooling lists ${await rows.count()} fans and the machine has ${fans.length}`);
  for (const [at, fan] of fans.entries()) {
    const cells = await rows.nth(at).locator("td").allInnerTexts();
    ensure(cells[0].trim() === fan.name, `fan ${at + 1} is ${JSON.stringify(cells[0])}, not ${fan.name}`);
    if (Number.isFinite(fan.rpm)) ensure(near(cells[1], fan.rpm), `${fan.name} turns at ${cells[1]} and hardware server says ${fan.rpm} RPM`);
    else ensure(cells[1].trim() === "No reading", `${fan.name} says ${JSON.stringify(cells[1])} of a speed the machine does not give`);
    const word = FAN_WORDS[fan.state] ?? "Not known";
    ensure(cells[3].trim() === word, `${fan.name} says ${JSON.stringify(cells[3])}, not ${word}`);
  }
  const lead = FAN_LEAD[fans.length > 0 ? server.cooling.fans_redundant : null];
  if (lead !== undefined) await t.see(cooling.getByText(lead).first());
}

// --- Event log ---

const FILTERS = [
  ["All", null],
  ["Critical", ["critical", "non-recoverable"]],
  ["Warning", ["warning"]],
  ["Information", ["info"]],
];
const SHOWN = 6;
const MORE = 50;

/** The entries a filter holds, newest first, as the card lists them. */
const keptBy = (events, severities) => events.filter((entry) => severities === null || severities.includes(entry.severity ?? "info")).reverse();

/** What the card says an entry is: the BMC's own sentence, or the sensor and its event. */
const wordsOfEntry = (entry) => (isText(entry.said) ? entry.said : entry.sensor ? `${entry.sensor}: ${entry.event}` : (entry.event ?? ""));

/** The save of Save as a file: the name it is saved as, and the JSON in it. */
async function savedBy(page, press) {
  const [download] = await Promise.all([page.waitForEvent("download", { timeout: 30_000 }), press()]);
  return { name: download.suggestedFilename(), json: JSON.parse(await readFile(await download.path(), "utf8")) };
}

/** Event log lists the entries of `hardware server` newest first, six at first, with a filter by severity, Show more, how full it is, and Save as a file that keeps the filter. */
async function eventsAsAnswered(t, page, server) {
  const events = card(page, "events");
  const all = server.events;
  await t.see(events.getByText(FULL_NOTE));
  const log = server.log;
  if (log && log.capacity > 0 && Number.isFinite(log.entries)) {
    const share = Math.min(100, Math.round((log.entries / log.capacity) * 100));
    await t.see(events.getByText(log.overflow === true ? "Log full" : `Log ${share}% full`).first());
    await t.see(events.getByText(`${log.entries.toLocaleString("en-US")} of ${log.capacity.toLocaleString("en-US")} entries`).first());
  }
  const group = events.getByRole("group", { name: "Show", exact: true });
  for (const [name, severities] of FILTERS) {
    await buttonIn(group, name).click();
    await eventually(async () => ensure((await buttonIn(group, name).getAttribute("aria-pressed")) === "true", `${name} is not on after it was pressed`));
    const kept = keptBy(all, severities);
    const rows = events.locator("table tbody tr");
    if (kept.length === 0) {
      await t.see(events.getByText(all.length === 0 ? "The BMC's event log is empty." : "No entry has this severity."));
      continue;
    }
    ensure((await rows.count()) === Math.min(SHOWN, kept.length), `${name} lists ${await rows.count()} entries, not ${Math.min(SHOWN, kept.length)} of ${kept.length}`);
    const first = await rows.first().innerText();
    ensure(first.includes(wordsOfEntry(kept[0])), `${name}'s first entry says ${JSON.stringify(first)}, not ${wordsOfEntry(kept[0])}`);
    const severity = await rows.first().locator("td").nth(1).innerText();
    ensure(["Critical", "Warning", "Information"].includes(severity.trim()), `${name}'s first entry has the severity ${JSON.stringify(severity)}`);
  }

  // Critical entries, if there are any, are what the file holds while that filter is on.
  const critical = keptBy(all, FILTERS[1][1]);
  await buttonIn(group, critical.length > 0 ? "Critical" : "All").click();
  const file = await savedBy(page, () => buttonIn(events, "Save as a file").click());
  ensure(file.name === "bmc-event-log.json", `Save as a file saved ${file.name}`);
  const wanted = critical.length > 0 ? critical : keptBy(all, null);
  ensure(file.json.format === 1 && file.json.events.length === wanted.length, `the saved log has ${file.json.events?.length} entries, not ${wanted.length}`);
  ensure(wanted.every((entry, at) => file.json.events[at].id === entry.id), "the saved log is not in the order the card lists it");
  await buttonIn(group, "All").click();

  const left = all.length - SHOWN;
  if (left > 0) {
    await buttonIn(events, `Show ${Math.min(left, MORE)} more`).click();
    await eventually(async () => ensure((await events.locator("table tbody tr").count()) === Math.min(all.length, SHOWN + MORE), "Show more did not list the next entries"));
  }
}

// --- Management controller ---

/** Management controller says who the BMC is for everyone and, once unlocked, where it answers, its clock and its watchdog, as `bmc` gives them. */
async function controllerAsAnswered(t, page, server, who, bmc) {
  const controller = card(page, "bmc");
  const rows = await rowsOf(controller.locator("dl.rows").first());
  const said = [server.bmc.maker, server.bmc.firmware, server.bmc.ipmi_version ? `(IPMI ${server.bmc.ipmi_version})` : null].filter(Boolean).join(" ");
  ensure(rows.Controller === said, `Management controller says ${JSON.stringify(rows.Controller)}, not ${JSON.stringify(said)}`);
  const buttons = ["Change the address…", "Reset the BMC…"];
  for (const name of buttons) ensure((await buttonIn(controller, name).count()) === (who === "reader" ? 0 : 1), `${name} is ${who === "reader" ? "there for a reader" : "not there"}`);
  if (who !== "reader") await t.see(controller.getByText(CHECK_NOTE));
  if (who !== "ok") {
    ensure(rows.Address === (server.bmc.lan_address ?? "none set"), `Management controller says ${JSON.stringify(rows.Address)} for the address, not ${server.bmc.lan_address}`);
    ensure((await controller.getByText(LOCKED_CONTROLLER).count()) === (who === "locked" ? 1 : 0), `the locked note is ${who === "locked" ? "not there" : "there"}`);
    return;
  }
  if (bmc.lan) {
    ensure(rows.Address.startsWith(bmc.lan.address ?? "no address set"), `Management controller says ${JSON.stringify(rows.Address)} for the address, not ${bmc.lan.address}`);
    if (isText(bmc.lan.mac)) ensure(rows.MAC === bmc.lan.mac, `Management controller says ${JSON.stringify(rows.MAC)} for the MAC, not ${bmc.lan.mac}`);
  }
  if (bmc.clock) ensure(/^(Right with this machine|\d+ (s|min|h) (behind|ahead of) this machine)$/.test(rows.Clock ?? ""), `Management controller says ${JSON.stringify(rows.Clock)} of the clock`);
  if (bmc.watchdog) ensure(/^(Running, \d+ s timeout|Not running)\. /.test(rows.Watchdog ?? ""), `Management controller says ${JSON.stringify(rows.Watchdog)} of the watchdog`);
  await t.see(buttonIn(controller, "Set the BMC's clock from this machine"));
}

// --- BMC accounts ---

const MAY_WORDS = { administer: "Administer", operate: "Operate", look: "Look only", none: "No access" };

/** What an account's row says of its state. */
function stateOfAccount(user) {
  if (user.enabled === false) return "Off";
  if (user.enabled !== true) return "Not told";
  return user.factory_password === true ? "Factory password" : "On";
}

/** The row of the account `name` in the table. */
const accountRow = (page, name) => card(page, "accounts").locator("tbody tr").filter({ has: page.locator("td b", { hasText: new RegExp(`^${escaped(name)}$`) }) });

/** BMC accounts lists each account of `bmc users` with what it may do and its state. */
async function accountsAsAnswered(t, page, users) {
  const accounts = card(page, "accounts");
  await t.see(accounts.getByText(SHOWN_UNLOCKED));
  await t.see(accounts.getByText(ACCOUNTS_NOTE));
  if (users.users.length === 0) {
    await t.see(accounts.getByText("The BMC has no accounts on its network channel."));
    return;
  }
  const rows = accounts.locator("tbody tr");
  ensure((await rows.count()) === users.users.length, `BMC accounts lists ${await rows.count()} accounts and the BMC has ${users.users.length}`);
  for (const [at, user] of users.users.entries()) {
    const cells = await rows.nth(at).locator("td").allInnerTexts();
    const may = MAY_WORDS[user.privilege] ?? (/^other (\d+)$/.exec(user.privilege) ? `Other (${/^other (\d+)$/.exec(user.privilege)[1]})` : user.privilege);
    ensure(cells[0].trim() === user.name && cells[1].trim() === may && cells[2].trim() === stateOfAccount(user), `account ${at + 1} says ${JSON.stringify(cells.slice(0, 3))}, and the BMC has ${user.name}, ${may}, ${stateOfAccount(user)}`);
  }
  const factory = users.users.some((user) => user.enabled === true && user.factory_password === true);
  const warned = (await accounts.getByText("the factory password.").count()) > 0;
  ensure(warned === factory, `the factory password warning is ${factory ? "missing" : "there"}`);
}

/** `bmc users`, read through the page. */
const usersOf = (page) => readOf(page, ROUTES.users);

/** The account `name` in `bmc users`, or undefined. */
const accountIn = (users, name) => users.users.find((user) => user.name === name);

/** The dialog that adds an account, opened from its button, with the fields filled in as `fields` says. */
async function openAdd(t, page) {
  const dialog = dialogOf(page, "Add a BMC account");
  await opensDialog(t, page, buttonIn(card(page, "accounts"), "Add an account…"), dialog);
  await t.see(dialog.getByText(NAME_RULE));
  return dialog;
}

/** Types an account's name, what it may do and its password into the add dialog. */
async function fillAdd(dialog, name, may, password) {
  await dialog.getByLabel("Name", { exact: true }).fill(name);
  await dialog.getByRole("radio", { name: new RegExp(`^${may}`) }).check();
  await dialog.getByLabel("Password", { exact: true }).fill(password);
  await dialog.getByLabel("Password, again", { exact: true }).fill(password);
}

/**
 * The test's own account: added when the BMC has none (IPMI cannot remove one,
 * so it stays, turned off, between runs), and refused as a name that is taken
 * when it is there; then its password is changed, and it is turned on and off.
 */
async function ownAccount(t, page) {
  let users = await usersOf(page);
  if (accountIn(users, ACCOUNT) === undefined) {
    const dialog = await openAdd(t, page);
    await fillAdd(dialog, ACCOUNT, "Operate", ACCOUNT_PASSWORD);
    const added = await changeOf(page, pathOf(ROUTES.userAdd), () => buttonIn(dialog, "Add the account").click());
    ensure(added.body.name === ACCOUNT && added.body.may === "operate" && added.body.password === ACCOUNT_PASSWORD, `the page added the account with ${JSON.stringify({ ...added.body, password: "…" })}`);
    await t.gone(dialog);
    users = await usersOf(page);
    ensure(accountIn(users, ACCOUNT)?.privilege === "operate", `${ACCOUNT} was added and the BMC says ${JSON.stringify(accountIn(users, ACCOUNT))}`);
  }
  await eventually(async () => accountsAsAnswered(t, page, await usersOf(page)));

  // A name that is taken is refused by the page, and nothing is sent.
  const posts = watchPosts(page, pathOf(ROUTES.userAdd));
  const taken = await openAdd(t, page);
  await fillAdd(taken, ACCOUNT, "Look only", ACCOUNT_PASSWORD);
  await buttonIn(taken, "Add the account").click();
  await t.see(taken.getByText(`The BMC has an account called ${ACCOUNT}.`));
  await buttonIn(taken, "Cancel").click();
  await t.gone(taken);
  ensure(posts.stop() === 0, `the page sent hardware.bmc-user-add for ${ACCOUNT}, which the BMC has`);

  await changeAccountPassword(t, page);
  if (accountIn(await usersOf(page), ACCOUNT).enabled === true) await turnAccount(t, page, "off");
  await turnAccount(t, page, "on");
  await turnAccount(t, page, "off");
}

/** Change password for the test's account: asked, the two passwords that differ refused, and the new one sent. */
async function changeAccountPassword(t, page) {
  const dialog = dialogOf(page, `Change the password of ${ACCOUNT}`);
  await opensDialog(t, page, buttonIn(accountRow(page, ACCOUNT), "Change password"), dialog);
  await t.see(dialog.getByText(`${ACCOUNT} signs in to the BMC with it. The console sends it to the BMC and keeps nothing.`));
  const posts = watchPosts(page, userRoute(ACCOUNT, "password"));
  await dialog.getByLabel("New password", { exact: true }).fill(ACCOUNT_PASSWORD);
  await dialog.getByLabel("New password, again", { exact: true }).fill(`${ACCOUNT_PASSWORD}x`);
  await buttonIn(dialog, "Change the password").click();
  await t.see(dialog.getByText("The two are not the same"));
  ensure(posts.stop() === 0, "the page sent a password that was typed twice and differs");
  await dialog.getByLabel("New password, again", { exact: true }).fill(ACCOUNT_PASSWORD);
  const sent = await changeOf(page, userRoute(ACCOUNT, "password"), () => buttonIn(dialog, "Change the password").click());
  ensure(sent.body.password === ACCOUNT_PASSWORD, "the page changed the password to something else than what was typed");
  await t.gone(dialog);
}

/** Turn on or Turn off for the test's account, held to `bmc users`. */
async function turnAccount(t, page, how) {
  const button = buttonIn(accountRow(page, ACCOUNT), how === "on" ? "Turn on" : "Turn off");
  await changeOf(page, userRoute(ACCOUNT, how), () => button.click());
  await t.see(noticeOf(page, `${ACCOUNT} is turned ${how}.`));
  const user = accountIn(await usersOf(page), ACCOUNT);
  ensure(user.enabled === (how === "on"), `${ACCOUNT} was turned ${how} and the BMC says enabled is ${user.enabled}`);
  await eventually(async () => ensure((await accountRow(page, ACCOUNT).locator("td").nth(2).innerText()).trim() === (how === "on" ? "On" : "Off"), `the row of ${ACCOUNT} does not say it is ${how}`));
}

/**
 * An account that is not this test's has its password dialog opened and
 * cancelled, and its Turn off button looked at and left alone: pressing it
 * turns the account off at once, with no question to cancel.
 */
async function otherAccount(t, page, users) {
  const other = users.users.find((user) => user.name !== ACCOUNT);
  if (other === undefined) return;
  await askAndCancel(t, page, {
    control: buttonIn(accountRow(page, other.name), "Change password"),
    title: `Change the password of ${other.name}`,
    words: [`${other.name} signs in to the BMC with it. The console sends it to the BMC and keeps nothing.`],
    route: userRoute(other.name, "password"),
    inside: async (dialog) => {
      await t.see(dialog.getByLabel("New password", { exact: true }));
      await t.see(dialog.getByText("The BMC takes 1 to 20 letters, digits and signs."));
    },
  });
  await t.see(buttonIn(accountRow(page, other.name), other.enabled === true ? "Turn off" : "Turn on"));
}

// --- Inventory and firmware ---

const FROM_WORDS = { "firmware-tables": "The firmware's tables", bmc: "The BMC", controller: "The controller", card: "The card", kernel: "The kernel" };

/** Where a firmware row says it was read from. */
function fromOf(row) {
  if (row.from === "disk") return /^Bays? /.test(row.part ?? "") ? "The disks, through the controller" : "The disk";
  return FROM_WORDS[row.from] ?? (row.from ? String(row.from) : "Not told");
}

/** The firmware table lists ten rows of `hardware firmware`, Show more lists the rest, and each says where it was read from. */
async function firmwareAsAnswered(t, page, rows) {
  const inventory = card(page, "inventory");
  const table = inventory.locator("table tbody tr");
  if (rows.length === 0) {
    await t.see(inventory.getByText("The machine tells no firmware versions."));
    return;
  }
  ensure((await table.count()) === Math.min(10, rows.length), `the firmware table lists ${await table.count()} rows, not ${Math.min(10, rows.length)} of ${rows.length}`);
  for (const [at, row] of rows.slice(0, 10).entries()) {
    const cells = await table.nth(at).locator("td").allInnerTexts();
    ensure(cells[0].trim() === row.part && cells[1].includes(row.version ?? "Not told") && cells[2].trim() === fromOf(row), `firmware row ${at + 1} says ${JSON.stringify(cells)}, and the machine says ${JSON.stringify(row)}`);
  }
  if (rows.length > 10) {
    await buttonIn(inventory, `Show ${rows.length - 10} more`).click();
    await eventually(async () => ensure((await table.count()) === rows.length, "Show more did not list every firmware row"));
  }
}

/** The facts of `bmc fru`: the product, the service tag, the chassis serial and the asset tag; a locked console and a reader are told why there are none. */
async function inventoryAsAnswered(t, page, who, fru, firmware) {
  const inventory = card(page, "inventory");
  await t.see(inventory.getByRole("heading", { name: FACTS_HEAD, exact: true }));
  if (who !== "ok") {
    await t.see(inventory.getByText(who === "reader" ? READER_INVENTORY : LOCKED_INVENTORY));
    ensure((await inventory.getByRole("button", { name: "Set…", exact: true }).count()) === 0, "Inventory has Set… and the BMC's inventory is not read");
  } else {
    const rows = await rowsOf(inventory.locator("dl.rows").first());
    if (isText(fru.product?.serial_number)) ensure(rows["Service tag"] === fru.product.serial_number.trim(), `Inventory says ${JSON.stringify(rows["Service tag"])} for the service tag, not ${fru.product.serial_number}`);
    if (isText(fru.chassis?.serial_number)) ensure(rows["Chassis serial"] === fru.chassis.serial_number.trim(), `Inventory says ${JSON.stringify(rows["Chassis serial"])} for the chassis serial, not ${fru.chassis.serial_number}`);
    const tag = fru.product?.asset_tag?.trim() ?? "";
    ensure(rows["Asset tag"] === (tag === "" ? "None" : tag), `Inventory says ${JSON.stringify(rows["Asset tag"])} for the asset tag, not ${JSON.stringify(tag)}`);
  }
  await firmwareAsAnswered(t, page, firmwareRowsOf(firmware));
  const file = await savedBy(page, () => buttonIn(inventory, "Save as a file").click());
  ensure(file.name === "server-inventory.json" && file.json.format === 1, `Save as a file saved ${file.name}, ${JSON.stringify(file.json.format)}`);
  ensure(file.json.firmware.length === firmwareRowsOf(firmware).length, `the saved inventory has ${file.json.firmware.length} firmware rows, not ${firmwareRowsOf(firmware).length}`);
}

// --- The changes that are put back ---

/** Blink lists its lengths, lights the light for a minute and Turn off puts it out. */
async function blinkAndStop(t, page) {
  const blink = headButton(page, "Blink");
  await blink.click();
  await t.see(page.getByRole("menu", { name: "Blink the identify light", exact: true }));
  for (const name of ["1 minute", "5 minutes", "15 minutes", "Until turned off", "Turn off"]) {
    await t.see(page.getByRole("menuitem", { name, exact: true }));
  }
  const lit = await changeOf(page, pathOf(ROUTES.identify), () => page.getByRole("menuitem", { name: "1 minute", exact: true }).click());
  ensure(lit.body.length === "1m", `Blink asked for ${JSON.stringify(lit.body)}`);
  await t.see(noticeOf(page, "The identify light blinks for 1 minute."));
  await blink.click();
  const off = await changeOf(page, pathOf(ROUTES.identify), () => page.getByRole("menuitem", { name: "Turn off", exact: true }).click());
  ensure(off.body.length === "off", `Turn off asked for ${JSON.stringify(off.body)}`);
  await t.see(noticeOf(page, "The identify light is off."));
}

/**
 * Restart into… sets the next start to the first disk and asks to restart,
 * which is cancelled; the notice's Undo sets the next start to none. The
 * machine is never restarted, and `bmc boot` says each state.
 */
async function restartIntoAndUndo(t, page, host) {
  const restarts = watchPosts(page, pathOf(ROUTES.restart));
  await headButton(page, "Restart into…").click();
  for (const name of ["BIOS setup", "The network, once", "The first disk"]) await t.see(page.getByRole("menuitem", { name, exact: true }));
  const dialog = dialogOf(page, `Restart ${host}?`);
  const set = await changeOf(page, pathOf(ROUTES.boot), () => page.getByRole("menuitem", { name: "The first disk", exact: true }).click());
  ensure(set.body.device === "disk", `Restart into asked for ${JSON.stringify(set.body)}`);
  await t.see(dialog);
  await t.see(dialog.getByText("To start from the first disk, once.").first());
  ensure((await readOf(page, ROUTES.bmcBoot)).next === "disk", "bmc boot does not say the next start is the first disk");
  await buttonIn(dialog, "Cancel").click();
  await t.gone(dialog);

  const notice = page.locator(".notice").filter({ hasText: "The next start still goes to the first disk." });
  await t.see(notice);
  const undone = await changeOf(page, pathOf(ROUTES.boot), () => buttonIn(notice, "Undo").click());
  ensure(undone.body.device === "none", `Undo asked for ${JSON.stringify(undone.body)}`);
  await t.see(noticeOf(page, "The next start is the usual one."));
  ensure((await readOf(page, ROUTES.bmcBoot)).next === "none", "bmc boot does not say the next start is none after Undo");
  ensure(restarts.stop() === 0, "Restart into sent a restart, which was cancelled");
}

/** The command palette's way in, /server?do=restart-into, asks before it sets anything, and Cancel sends nothing. */
async function restartIntoFromPalette(t, page) {
  const boot = watchPosts(page, pathOf(ROUTES.boot));
  await openServer(t, page, { query: "?do=restart-into" });
  const dialog = dialogOf(page, "Restart into BIOS setup");
  await t.see(dialog);
  await t.see(dialog.getByText("This sets the next start and then restarts the server."));
  await buttonIn(dialog, "Cancel").click();
  await t.gone(dialog);
  await sleep(800);
  ensure(boot.stop() === 0, "the question from /server?do=restart-into was cancelled and the page set the next start");
}

/** Set the BMC's clock from this machine, and the clock is right with this machine. */
async function setClock(t, page, bmc) {
  if (!bmc.clock) {
    console.log("the BMC has no clock to set, so Set the BMC's clock is not pressed");
    return;
  }
  const set = buttonIn(card(page, "bmc"), "Set the BMC's clock from this machine");
  await changeOf(page, pathOf(ROUTES.clock), () => set.click());
  await t.see(noticeOf(page, "The BMC's clock is set."));
  const after = await readOf(page, ROUTES.bmc);
  ensure(Math.abs(after.clock.behind_seconds) < 2, `the BMC's clock is ${after.clock.behind_seconds} s behind after it was set`);
  await eventually(async () => ensure((await rowsOf(card(page, "bmc").locator("dl.rows").first())).Clock === "Right with this machine", "Management controller does not say the clock is right"));
}

/** Change, beside the rack location, opens its dialog. */
async function openRack(t, page) {
  const dialog = dialogOf(page, "Set the rack location");
  await page.locator(".sv-factrow").getByRole("button", { name: "Change", exact: true }).click();
  await t.see(dialog);
  await t.see(dialog.getByText("The console keeps the location on this machine, in its settings."));
  return dialog;
}

/**
 * The rack location from a locked console: the page asks to unlock, Cancel
 * sends nothing, and the second press unlocks with the password and sets it.
 */
async function setRackLocked(t, page) {
  const dialog = await openRack(t, page);
  const field = dialog.getByLabel("Rack location", { exact: true });
  await field.fill("");
  const posts = watchPosts(page, pathOf(ROUTES.rack));
  await buttonIn(dialog, "Set the location").click();
  await t.see(dialog.getByText(RACK_RULE));
  await field.fill(TEST_RACK);
  await buttonIn(dialog, "Set the location").click();
  const asking = unlockDialog(page);
  await t.see(asking);
  await t.see(asking.getByText("set the rack location"));
  await buttonIn(asking, "Cancel").click();
  await t.gone(asking);
  await sleep(800);
  ensure(posts.stop() === 0, "the page sent the rack location before the console was unlocked");
  const sent = await changeOf(page, pathOf(ROUTES.rack), async () => {
    await buttonIn(dialog, "Set the location").click();
    await answerUnlock(t, page);
  });
  ensure(sent.body.rack === TEST_RACK, `the page set the rack location with ${JSON.stringify(sent.body)}`);
  await t.gone(dialog);
}

/** `value` as JSON with its members in order, so that two answers with the same members are the same text. */
const canon = (value) => JSON.stringify(value, Object.keys(value ?? {}).sort());

/** What `hardware server` says of the rack location and the rate, once the page has changed them. */
async function machineSays(page, what, wanted) {
  await eventually(async () => {
    const machine = (await readOf(page, ROUTES.server)).machine;
    ensure(canon(machine[what] ?? null) === canon(wanted), `hardware server says ${what} is ${JSON.stringify(machine[what] ?? null)}, not ${JSON.stringify(wanted)}`);
  });
}

/** The rack location is put back as it was: the original text, or Remove the location when there was none. */
async function putRackBack(t, page, original) {
  await machineSays(page, "rack", TEST_RACK);
  const dialog = await openRack(t, page);
  if (original === null) {
    const removed = await changeOf(page, pathOf(ROUTES.rack), () => buttonIn(dialog, "Remove the location").click());
    ensure(Object.keys(removed.body ?? {}).length === 0, `Remove the location sent ${JSON.stringify(removed.body)}`);
  } else {
    await dialog.getByLabel("Rack location", { exact: true }).fill(original);
    await changeOf(page, pathOf(ROUTES.rack), () => buttonIn(dialog, "Set the location").click());
  }
  await t.gone(dialog);
  await machineSays(page, "rack", original);
}

/** Set the rate refuses a price outside 0.001 to 100 and a currency of other than three letters, then sets 0.33 USD, which `hardware server` says; it is put back as it was. */
async function rateAndBack(t, page, original) {
  const dialog = dialogOf(page, "Set the electricity rate");
  const power = card(page, "power");
  const open = async () => {
    await opensDialog(t, page, power.getByRole("button", { name: original === null ? "Set the rate" : "Change the rate", exact: true }), dialog);
    return [dialog.getByLabel("Price of a kilowatt hour", { exact: true }), dialog.getByLabel("Currency", { exact: true })];
  };
  const posts = watchPosts(page, pathOf(ROUTES.rate));
  const [price, currency] = await open();
  await price.fill("0");
  await currency.fill("USD");
  await buttonIn(dialog, "Set the rate").click();
  await t.see(dialog.getByText(RATE_RANGE));
  await price.fill(String(TEST_RATE.per_kwh));
  await currency.fill("US");
  await buttonIn(dialog, "Set the rate").click();
  await t.see(dialog.getByText("The currency is three letters, such as EUR or USD."));
  ensure(posts.stop() === 0, "the page sent a rate that its own check refuses");
  await currency.fill(TEST_RATE.currency);
  const sent = await changeOf(page, pathOf(ROUTES.rate), () => buttonIn(dialog, "Set the rate").click());
  // The page sends the price as admind takes it, as the text of the number.
  ensure(sent.body.per_kwh === String(TEST_RATE.per_kwh) && sent.body.currency === TEST_RATE.currency, `the page set the rate with ${JSON.stringify(sent.body)}`);
  await t.gone(dialog);
  await machineSays(page, "rate", TEST_RATE);
  await t.see(power.getByRole("button", { name: "Change the rate", exact: true }));

  await open();
  if (original === null) {
    await changeOf(page, pathOf(ROUTES.rate), () => buttonIn(dialog, "Remove the rate").click());
  } else {
    await dialog.getByLabel("Price of a kilowatt hour", { exact: true }).fill(String(original.per_kwh));
    await dialog.getByLabel("Currency", { exact: true }).fill(original.currency);
    await changeOf(page, pathOf(ROUTES.rate), () => buttonIn(dialog, "Set the rate").click());
  }
  await t.gone(dialog);
  await machineSays(page, "rate", original);
}

/**
 * The asset tag is set to the test tag. The tag the BMC had is noted by
 * server.toml before the engine and put back by it after, since the page shows
 * the FRU's tag and sets the DCMI one.
 */
async function setAssetTag(t, page) {
  const inventory = card(page, "inventory");
  const dialog = dialogOf(page, "Set the asset tag");
  await opensDialog(t, page, inventory.getByRole("button", { name: "Set…", exact: true }), dialog);
  await t.see(dialog.getByText("The tag your organization gave this server. The BMC keeps it."));
  const posts = watchPosts(page, pathOf(ROUTES.tag));
  await dialog.getByLabel("Asset tag", { exact: true }).fill("");
  await buttonIn(dialog, "Set the tag").click();
  await t.see(dialog.getByText(NO_TAG_TYPED));
  ensure(posts.stop() === 0, "the page sent an asset tag that was left empty");
  await dialog.getByLabel("Asset tag", { exact: true }).fill(TEST_TAG);
  const sent = await changeOf(page, pathOf(ROUTES.tag), () => buttonIn(dialog, "Set the tag").click());
  ensure(sent.body.tag === TEST_TAG, `the page set the asset tag with ${JSON.stringify(sent.body)}`);
  await t.gone(dialog);
}

/** The power cap's dialog, opened from its button. */
async function openCap(t, page) {
  const dialog = dialogOf(page, "Set a power cap");
  await opensDialog(t, page, buttonIn(card(page, "power"), "Set a power cap…"), dialog);
  await t.see(dialog.getByText(CAP_LEAD).first());
  await t.see(dialog.getByText(CAP_LIMITS));
  return dialog;
}

/** The cap that `bmc power` says is in force, as watts, or null. */
async function capInForce(page) {
  const cap = (await readOf(page, ROUTES.bmcPower)).cap;
  return cap && (cap.active === true || Number.isFinite(cap.watts)) ? cap.watts : null;
}

/**
 * With no cap in force the page refuses what the dialog does not take, sets
 * 65,535 W, the most it takes, and turns the cap off again. With a cap in
 * force the dialog is opened and cancelled: it is the machine's.
 */
async function powerCap(t, page) {
  const power = card(page, "power");
  if ((await buttonIn(power, "Set a power cap…").count()) === 0) {
    console.log("the machine reports no power, so there is no power cap to set");
    return;
  }
  if ((await capInForce(page)) !== null) {
    await askAndCancel(t, page, { control: buttonIn(power, "Set a power cap…"), title: "Set a power cap", words: [CAP_LEAD, CAP_LIMITS], route: ROUTES.cap });
    return;
  }
  const posts = watchPosts(page, pathOf(ROUTES.cap));
  const dialog = await openCap(t, page);
  const field = dialog.getByLabel("Cap, in watts", { exact: true });
  for (const [typed, words] of [["", NO_CAP_TYPED], ["0", CAP_LIMITS], ["65536", CAP_LIMITS], ["a", CAP_LIMITS]]) {
    await field.fill(typed);
    await buttonIn(dialog, "Set the cap").click();
    // The limits are also the field's hint, which is always there; the refusal is the second.
    const wanted = words === CAP_LIMITS ? 2 : 1;
    await eventually(async () => ensure((await dialog.getByText(words, { exact: true }).count()) >= wanted, `the cap dialog does not say ${JSON.stringify(words)} for ${JSON.stringify(typed)}`), 15);
  }
  ensure(posts.stop() === 0, "the page sent a cap that its own check refuses");
  await field.fill(String(MOST_WATTS));
  try {
    // A BMC may take only the caps its supplies allow, and refuse 65,535 W:
    // the command then fails (422, ADM-123), the dialog says what the BMC
    // said and stays open, and no cap is in force.
    const answered = page.waitForResponse((answer) => isPost(pathOf(ROUTES.cap))(answer.request()), { timeout: 120_000 });
    await buttonIn(dialog, "Set the cap").click();
    const answer = await answered;
    ensure(JSON.parse(answer.request().postData() ?? "null")?.watts === MOST_WATTS, `the page set the cap with ${answer.request().postData()}`);
    if (answer.status() === 422) {
      const refusal = await answer.json();
      ensure(refusal?.error?.id === "ADM-123", `Set the cap was refused with ${JSON.stringify(refusal)}`);
      console.log(`the BMC does not take a cap of 65,535 W: ${refusal.error.detail ?? refusal.error.title}`);
      await eventually(async () => ensure((await dialog.locator(".err").count()) > 0, "the cap dialog does not say the BMC refused the cap"), 15);
      await buttonIn(dialog, "Cancel").click();
      await t.gone(dialog);
      ensure((await capInForce(page)) === null, "a refused cap is in force");
      return;
    }
    ensure(answer.status() === 200 || answer.status() === 202, `Set the cap was answered ${answer.status()}: ${await answer.text()}`);
    await t.gone(dialog);
    ensure((await capInForce(page)) === MOST_WATTS, "bmc power does not say the cap is 65,535 W");
    // The snapshot that says the cap is in force is read every minute.
    await eventually(async () => ensure((await power.locator(".sv-capline span").first().innerText()).startsWith("Power cap: 65,535 W, on."), "Power does not say the cap is on"), 180);
    const again = await openCap(t, page);
    await changeOf(page, pathOf(ROUTES.cap), () => buttonIn(again, "Turn the cap off").click());
    await t.gone(again);
    ensure((await capInForce(page)) === null, "bmc power still says a cap is in force after Turn the cap off");
  } finally {
    // A cap of this test's that is still in force is taken off, whatever went wrong.
    if ((await capInForce(page)) === MOST_WATTS) await fetchAsPage(page, "POST", pathOf(ROUTES.cap), {});
  }
}

// --- The questions that are only cancelled ---

/** Change the address…, Reset the BMC… and Clear… are opened, their words held, and cancelled; no POST is sent for any of them. */
async function risksCancelled(t, page, server) {
  const controller = card(page, "bmc");
  await askAndCancel(t, page, {
    control: buttonIn(controller, "Change the address…"),
    title: "Change the BMC's address",
    words: [CHECK_NOTE, "It takes up to two minutes; the Tasks drawer shows how it goes.", "Prefix length", "Gateway"],
    route: ROUTES.address,
    inside: async (dialog) => {
      await t.see(dialog.getByRole("radio", { name: "A fixed address" }));
      await t.see(dialog.getByRole("radio", { name: "From a DHCP server" }));
      await t.see(buttonIn(dialog, "Change the address"));
      const check = dialog.getByRole("checkbox", { name: "Check the new address from this machine" });
      ensure(await check.isChecked(), "the check of the new address is off when the dialog opens");
      await check.uncheck();
      await t.see(dialog.getByText(NO_CHECK_WARNING));
      await check.check();
      await t.gone(dialog.getByText(NO_CHECK_WARNING));
      await dialog.getByRole("radio", { name: "From a DHCP server" }).check();
      await t.gone(dialog.getByLabel("Address", { exact: true }));
      await dialog.getByRole("radio", { name: "A fixed address" }).check();
      await lookAll(t, page, "server-address-dialog");
    },
  });
  await askAndCancel(t, page, {
    control: buttonIn(controller, "Reset the BMC…"),
    title: "Reset the BMC",
    words: [RESET_LEAD],
    route: ROUTES.reset,
    inside: (dialog) => t.see(buttonIn(dialog, "Reset the BMC")),
  });
  const entries = Number.isFinite(server.log?.entries) ? `${server.log.entries.toLocaleString("en-US")} entries` : "its entries";
  await askAndCancel(t, page, {
    control: buttonIn(card(page, "events"), "Clear…"),
    title: "Clear the event log",
    words: [`This erases the BMC's event log, ${entries}.`, "A copy is kept on this machine first, and the lines metricsd wrote of them stay in Logs."],
    route: ROUTES.clear,
    inside: (dialog) => t.see(buttonIn(dialog, "Clear the log")),
  });
}

// --- The people and the phone ---

/** Each card's heading has the keyboard when its address is opened: #chassis to #inventory. */
async function hashesLeadToCards(t, page, ids) {
  for (const id of ids) {
    // From another page, so that the page is drawn again with the hash in its address.
    await page.goto(new URL("/", page.url()).href);
    await t.see(page.getByRole("heading", { level: 1, name: "Overview", exact: true }));
    await openServer(t, page, { hash: `#${id}` });
    await page.waitForFunction((wanted) => document.activeElement?.id === wanted, `${id}-h`, { timeout: 15_000 });
    ensure((await focusedId(page)) === `${id}-h`, `/server#${id} leaves the keyboard on ${JSON.stringify(await focusedId(page))}`);
  }
}

/** Every card of the page, each held to what `server` and the others say; `who` is `locked`, `ok` or `reader`. */
async function cardsAsAnswered(t, page, who, reads) {
  const { server, firmware, bmc = null, users = null, fru = null } = reads;
  await factsAsAnswered(t, page, who, server, fru);
  await chassisAsAnswered(t, page, server);
  await powerAsAnswered(t, page, server, who);
  if (server.power) await rangeAsChosen(t, card(page, "power"));
  await coolingAsAnswered(t, page, server);
  await eventsAsAnswered(t, page, server);
  await controllerAsAnswered(t, page, server, who, bmc);
  if (who === "ok") await accountsAsAnswered(t, page, users);
  await inventoryAsAnswered(t, page, who, fru, firmware);
}

/** The reads that the cards hold, through the page's own session. */
async function readsOf(page, admin) {
  const reads = { server: await readOf(page, ROUTES.server), firmware: await readOf(page, ROUTES.firmware) };
  ensure(reads.server.bmc !== null && typeof reads.server.bmc === "object", `hardware server says the machine has no BMC: ${JSON.stringify(reads.server.bmc)}`);
  if (admin) {
    reads.bmc = await readOf(page, ROUTES.bmc);
    reads.users = await usersOf(page);
    reads.fru = await readOf(page, ROUTES.fru);
  }
  return reads;
}

/** An administrator: the locked console, the unlock a change asks for, each card, and every change that is put back. */
async function administrator(t) {
  const a = await signedIn(t, ADMIN);
  const { page } = a;
  const host = await hostOf(page);
  const first = await readOf(page, ROUTES.server);
  ensure(first.bmc !== null && typeof first.bmc === "object", "hardware server says the machine has no BMC; metricsd has not read it yet");
  const rack = first.machine?.rack ?? null;
  const rate = first.machine?.rate ?? null;
  await openServer(t, page);

  // The console is locked: the BMC is not read, the notes say so, and a change asks to unlock.
  for (const route of [ROUTES.bmc, ROUTES.users, ROUTES.fru, ROUTES.bmcPower, ROUTES.bmcBoot]) {
    ensure(!a.seen.has(route), `the page asked for ${route} before the console was unlocked`);
    mustBe(await askFor(page, route), 403, "ADM-106", `a locked administrator's ${route}`);
  }
  await cardsAsAnswered(t, page, "locked", await readsOf(page, false));
  await t.see(card(page, "accounts").getByText(LOCKED_ACCOUNTS));
  await lookAll(t, page, "server-locked");
  await setRackLocked(t, page);

  // Unlocked, the page reads the BMC itself.
  await eventually(async () => ensure((await card(page, "accounts").getByText(LOCKED_ACCOUNTS).count()) === 0, "BMC accounts still says the console is locked"));
  const reads = await readsOf(page, true);
  await cardsAsAnswered(t, page, "ok", reads);
  await lookAll(t, page, "server-unlocked");

  await putRackBack(t, page, rack);
  await rateAndBack(t, page, rate);
  await blinkAndStop(t, page);
  await setClock(t, page, reads.bmc);
  await restartIntoAndUndo(t, page, host);
  await restartIntoFromPalette(t, page);

  const dcmi = (await readOf(page, ROUTES.bmcPower)).dcmi === true;
  if (dcmi) {
    await setAssetTag(t, page);
    await powerCap(t, page);
  } else {
    console.log("the BMC has no DCMI, so the asset tag and the power cap are not changed");
  }
  await ownAccount(t, page);
  await otherAccount(t, page, await usersOf(page));
  await risksCancelled(t, page, await readOf(page, ROUTES.server));

  await hashesLeadToCards(t, page, ["chassis", "power", "cooling", "events", "bmc", "accounts", "inventory"]);
  const called = [ROUTES.server, ROUTES.firmware, ROUTES.bmc, ROUTES.users, ROUTES.fru, ROUTES.bmcPower, ROUTES.bmcBoot, ROUTES.boot, ROUTES.identify, ROUTES.rack, ROUTES.rate];
  mustHaveCalled(a.seen, reads.bmc.clock ? [...called, ROUTES.clock] : called);
  for (const route of [ROUTES.address, ROUTES.reset, ROUTES.clear, ROUTES.restart]) ensure(!a.seen.has(route), `the test sent ${route}, which it only cancels`);
  await signOut(t, page);
  await page.context().close();
}

/** A reader sees the facts and the cards, no button that changes anything, and no accounts card; every change is refused. */
async function reader(t) {
  const { page } = await signedIn(t, READER);
  await openServer(t, page);
  await cardsAsAnswered(t, page, "reader", await readsOf(page, false));
  ensure((await card(page, "accounts").count()) === 0, "a reader has the BMC accounts card");
  for (const name of ["Blink", "Restart into…"]) ensure((await headButton(page, name).count()) === 0, `a reader has ${name}`);
  // The range, the filter, Show more and Save as a file change only what the page shows or saves: a reader has those buttons and no other. The drawing's parts only lead to other cards.
  const buttons = await page.locator("main .sv section.card:not(#chassis) button").evaluateAll((all) => all.map((one) => one.textContent.trim()));
  const allowed = new Set(["24 h", "30 days", "All", "Critical", "Warning", "Information", "Save as a file"]);
  const others = buttons.filter((name) => !allowed.has(name) && !/^Show \d+ more$/.test(name));
  ensure(others.length === 0, `a reader's page has these buttons: ${others.join(", ")}`);

  for (const route of [ROUTES.bmc, ROUTES.users, ROUTES.fru, ROUTES.bmcPower, ROUTES.bmcBoot]) {
    mustBe(await askFor(page, route), 403, "ADM-122", `a reader's ${route}`);
  }
  // Each of these is refused for who asks, and the body is one that no action takes, so that a refusal that failed would still change nothing.
  const changes = [ROUTES.boot, ROUTES.address, ROUTES.clock, ROUTES.reset, ROUTES.userAdd, ROUTES.cap, ROUTES.tag, ROUTES.clear, ROUTES.identify, ROUTES.rack, ROUTES.rate];
  for (const route of changes) mustBe(await askFor(page, route, REFUSED), 403, "ADM-122", `a reader's ${route}`);
  for (const what of ["password", "on", "off"]) {
    mustBe(await fetchAsPage(page, "POST", userRoute(ACCOUNT, what), REFUSED), 403, "ADM-122", `a reader's change of an account (${what})`);
  }
  await lookAll(t, page, "server-reader");
  await signOut(t, page);
  await page.context().close();
}

/** At 390 wide: the page in one column, with controls a thumb reaches and no sideways scroll, and a dialog that does the same. */
async function phone(t) {
  const { page } = await openConsole(t, "/", { viewport: PHONE });
  const answer = await signIn(page, ADMIN, PASSWORD);
  ensure(answer.status() === 200, `${ADMIN} was not signed in on a phone: the console answered ${answer.status()}`);
  await t.see(page.getByRole("button", { name: "More", exact: true }));
  await leaveWelcome(t, page);
  await unlockNow(page);

  await openServer(t, page);
  const sideways = async (what) => ensure((await sidewaysScroll(page)) === 0, `the phone's ${what} scrolls ${await sidewaysScroll(page)} px sideways`);
  await sideways("page");
  const small = await smallControls(page, "main button, main summary, main a.btn");
  ensure(small.length === 0, `these controls of the phone's page are under 44 px tall: ${small.join(", ")}`);
  await lookAll(t, page, "server-phone");

  // The question that changes the BMC's address is read on a phone too, and cancelled.
  await askAndCancel(t, page, {
    control: buttonIn(card(page, "bmc"), "Change the address…"),
    title: "Change the BMC's address",
    route: ROUTES.address,
    inside: async (dialog) => {
      await sideways("address question");
      const tiny = await smallControls(page, "dialog button, dialog input[type=checkbox], dialog input[type=radio]");
      ensure(tiny.length === 0, `these controls of the phone's address question are under 44 px tall: ${tiny.join(", ")}`);
    },
  });
  await signOut(t, page);
  await page.context().close();
}

export default async function check(t) {
  // The administrator comes first: the reader and the phone read what is left.
  await administrator(t);
  await reader(t);
  await phone(t);
}
