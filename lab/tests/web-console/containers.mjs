// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What web-console/containers drives in each engine, with the lab's browser
// runner (lab repository, docs/test-files.md, "Browser tests"): the Containers
// list at /containers, one container at /containers/yours/{name} and
// /containers/machine/{name}, and /containers/images, /containers/networks,
// /containers/volumes and /containers/secrets, for the administrator's own
// containers and then for the machine's. Every change is pressed on its page
// and the machine is read for what it did; each action ID of the console's
// table (lab/actions.toml) stands beside its step. The secret of a container
// is in no answer that the browser gets.
//
// containers.toml made the two accounts, allowed Podman for the administrator
// and for root at the console, loaded alpine and nginx, made one container
// of a Compose project for each owner and loaded nginx into the store of the
// service wc-svc. The reader was never allowed to run Podman, so the list
// says so (CTR-102) and the machine's are refused (ADM-122).
//
// The lab network has no way out (ADR 0429), so a pull, a search and the
// fetching of the advisories may fail: the page is then held to saying so.

import {
  ensure,
  fetchAsPage,
  leaveWelcome,
  lookAll,
  mustBe,
  openConsole,
  signIn,
  signInDone,
  sidewaysScroll,
  sleep,
} from "./console.mjs";
import { PASSWORD, PHONE, answerUnlock, pressAndAnswer, smallControls, unlockDialog, unlockNow } from "./trial.mjs";

const ADMIN = "wc-containers";
const READER = "wc-containers-reader";

const ALPINE = "docker.io/library/alpine:3.24.4";
const NGINX = "docker.io/library/nginx:1.30.8-alpine";
// As the console's dialogs name them, without the registry.
const ALPINE_SHORT = ALPINE.split("/").at(-1);
const NGINX_SHORT = NGINX.split("/").at(-1);
const WEB = "wc-web";
const PROJECT = "wcshop";
const SERVICE = "wc-svc";
const SERVICE_PORT = 8089;
const SECRET = "lab-secret-5d1c";

const OWNERS = [
  { key: "mine", slug: "yours", prefix: "containers", base: "/api/1/containers/mine" },
  { key: "machine", slug: "machine", prefix: "containers-machine", base: "/api/1/containers/machine" },
];

// The routes that lab/coverage.toml says this test covers, after an owner's
// base; the browser must have called each, for each owner, by the end.
const OWNED = [
  "GET ", "GET /stats", "GET /container/{name}", "POST /container/{name}/env",
  "GET /container/{name}/processes", "GET /container/{name}/logs", "GET /images", "GET /image/{id}/flaws",
  "GET /search", "GET /networks", "GET /volumes", "GET /secrets", "GET /checkpoints", "GET /trust", "GET /usage",
  "POST /container/{name}/start", "POST /container/{name}/stop", "POST /container/{name}/restart",
  "POST /container/{name}/pause", "POST /container/{name}/resume", "POST /container/{name}/remove",
  "POST /container/{name}/health", "POST /container/{name}/rename", "POST /container/{name}/connect",
  "POST /container/{name}/disconnect", "POST /container/{name}/checkpoint", "POST /container/{name}/restore",
  "POST /checkpoints/restore", "POST /project/{project}/start", "POST /project/{project}/stop",
  "POST /project/{project}/restart", "POST /run", "POST /images/pull", "POST /image/{id}/check",
  "POST /image/{id}/remove", "POST /images/prune", "POST /networks/create", "POST /network/{network}/remove",
  "POST /volumes/create", "POST /volume/{volume}/remove", "POST /volumes/prune", "POST /secret/{secret}/remove",
];
const SERVICES = [
  "GET /api/1/services/{name}/container", "GET /api/1/services/{name}/container/flaws/{id}",
  "POST /api/1/services/{name}/container/check", "POST /api/1/services/plan-container",
  "POST /api/1/services/add-container", "POST /api/1/services/{name}/remove",
];
const FOLLOW = "GET /api/1/containers/follow";

const dialogOf = (page, name) => page.getByRole("dialog", { name, exact: true });
const buttonOf = (scope, name) => scope.getByRole("button", { name, exact: true });
const itemOf = (page, name) => page.getByRole("menuitem", { name, exact: true }).or(page.getByRole("button", { name, exact: true }));
const controls = (page) => page.locator(".ct-controls");
/** The button of a menu: its own name is "More", and the menu it opens says of what. */
const moreOf = (scope) => scope.getByRole("button", { name: /^More\b/ });

// --- Reading the machine ---

/** What `GET route` answers, which must be 200. */
async function read(page, route) {
  const answer = await fetchAsPage(page, "GET", route);
  ensure(answer.status === 200, `GET ${route} was answered ${answer.status}: ${answer.text}`);
  return answer.json;
}

/** Reads `route` until `test(answer)` holds, for up to `seconds`: a change is seen in a moment, a slow disk takes longer. */
async function becomes(page, route, test, what, seconds = 120) {
  const until = Date.now() + seconds * 1000;
  let last = null;
  for (;;) {
    const answer = await fetchAsPage(page, "GET", route);
    last = answer.text;
    if (answer.status === 200 && test(answer.json)) return answer.json;
    ensure(Date.now() < until, `the machine did not ${what} within ${seconds} seconds: GET ${route} says ${last.slice(0, 600)}`);
    await sleep(1500);
  }
}

const stateIs = (page, owner, name, state) =>
  becomes(page, `${owner.base}/container/${name}`, (one) => one.state === state, `make ${name} ${state}`);

const listHas = (page, owner, name, has) =>
  becomes(page, owner.base, (list) => list.some((one) => one.name === name) === has, `${has ? "list" : "lose"} ${name}`);

/** Waits up to ten minutes for the task of `answer`, a 202, to end, and gives it. */
async function taskEnds(page, answer) {
  const { task } = await answer.json();
  ensure(Number.isInteger(task), `a 202 with no task number`);
  return becomes(page, `/api/1/tasks/${task}`, (one) => !["waiting", "running"].includes(one.state), `end task ${task}`, 600);
}

/** Presses `control` for the change that POSTs to `route`, and waits until it is made: a task of it must be done. */
async function change(t, page, control, route) {
  const answer = await pressAndAnswer(t, page, control, route, "POST", [200, 202]);
  if (answer.status() !== 202) return;
  const task = await taskEnds(page, answer);
  ensure(task.state === "done", `POST ${route} ended as ${task.state}: ${task.note ?? ""} ${JSON.stringify(task.log ?? [])}`);
}

/** Presses `control` for a change that may fail here for want of a way out; gives how it ended, and its task if it has one. */
async function attempt(t, page, control, route) {
  const answer = await pressAndAnswer(t, page, control, route, "POST", [202, 422]);
  if (answer.status() !== 202) return { state: "refused", task: null };
  const task = await taskEnds(page, answer);
  return { state: task.state, task: task.id };
}

/** `scope` says why something in it did not work: an error's view, a field's message or a note. */
const saysWhy = (t, scope) => t.see(scope.locator(".err, .msg:not(:empty), .banner, p.note").first());

/** The Tasks drawer says that task `id` failed. */
async function drawerSaysFailed(t, page, id) {
  await page.getByRole("banner").getByRole("button", { name: /^Tasks/ }).click();
  const drawer = page.getByRole("complementary", { name: "Tasks" });
  const card = drawer.locator("section.task").filter({ has: page.getByText(new RegExp(`task ${id}$`)) });
  await t.see(card.getByText(/^Failed/).first());
  await page.keyboard.press("Escape");
  await t.gone(drawer);
}

/** Closes the dialog `name` if it is still open. */
async function closeDialog(t, page, name) {
  const dialog = dialogOf(page, name);
  if (await dialog.isVisible()) await buttonOf(dialog, "Cancel").or(buttonOf(dialog, "Close")).first().click();
  await t.gone(dialog);
}

/** Answers the unlock dialog if it comes within two seconds. */
async function answerIfAsked(t, page) {
  const asked = await unlockDialog(page).waitFor({ state: "visible", timeout: 2000 }).then(() => true, () => false);
  if (asked) await answerUnlock(t, page);
}

async function go(t, page, path, heading) {
  await page.goto(new URL(path, page.url()).href);
  await t.see(page.getByRole("heading", { level: 1, name: heading, exact: true }));
}

/** Opens Images, Networks, Volumes or Secrets for `owner`. */
const owned = (t, page, what, owner) =>
  go(t, page, `/containers/${what.toLowerCase()}${owner.key === "machine" ? "?owner=machine" : ""}`, what);

const detail = (t, page, owner, name) => go(t, page, `/containers/${owner.slug}/${name}`, name);

// --- A run of one owner ---

/** Removes what a run before this one may have left, by the routes: a refusal means there was nothing. */
async function cleared(page, owner) {
  await unlockNow(page);
  for (const name of [WEB, `${WEB}-2`, `${WEB}-copy`]) {
    await fetchAsPage(page, "POST", `${owner.base}/container/${name}/remove`, { name, force: true });
  }
  await fetchAsPage(page, "POST", `${owner.base}/network/wc-net/remove`, { network: "wc-net" });
  await fetchAsPage(page, "POST", `${owner.base}/volume/wc-vol/remove`, { volume: "wc-vol" });
  await listHas(page, owner, WEB, false);
}

/** Opens Run a container and chooses whose it is. */
async function openRun(t, page, owner) {
  await go(t, page, "/containers", "Containers");
  await buttonOf(page, "Run a container").first().click();
  const dialog = dialogOf(page, "Run a container");
  await t.see(dialog);
  if (owner.key === "machine") {
    await dialog.locator("#ct-owner-choice").selectOption("machine");
    await answerIfAsked(t, page);
  }
  return dialog;
}

/** containers.search, containers.run: the dialog, with a value, a secret, a limit and a health check. */
async function run(t, page, owner) {
  const dialog = await openRun(t, page, owner);

  // containers.search: it needs a registry, so the page shows hits or why there are none.
  await buttonOf(dialog, "Search a registry").click();
  await dialog.locator("#ct-search-term").fill("alpine");
  const searched = page.waitForResponse((answer) => new URL(answer.url()).pathname === `${owner.base}/search`, { timeout: 120_000 });
  await buttonOf(dialog, "Search").click();
  if ((await searched).status() === 200) await t.see(dialog.getByText(/^(\d+ found\.|No image was found\.)$/));
  else await saysWhy(t, dialog.locator("#ct-search"));

  await dialog.locator("#ct-image").fill(ALPINE);
  await dialog.locator("#ct-name").fill(WEB);
  await dialog.locator("#ct-command").fill(`sh -c "echo started-wc-web; trap exit TERM; while :; do sleep 1; done"`);
  await buttonOf(dialog, "Add a value").click();
  await dialog.getByLabel("Name of the value", { exact: true }).nth(0).fill("GREETING");
  await dialog.getByLabel("Value", { exact: true }).nth(0).fill("hi-there");
  await buttonOf(dialog, "Add a value").click();
  await dialog.getByLabel("Name of the value", { exact: true }).nth(1).fill("TOKEN");
  await dialog.getByLabel("Secret", { exact: true }).nth(1).check();
  await dialog.getByLabel("Value", { exact: true }).nth(1).fill(SECRET);
  await dialog.getByLabel("Memory at most, in MiB", { exact: true }).fill("64");
  await dialog.locator("#ct-health").fill("true");
  await dialog.locator("#ct-every").fill("30");
  await lookAll(t, page, `containers-run-${owner.key}`);
  await change(t, page, buttonOf(dialog, "Run it"), `${owner.base}/run`);
  await dialog.getByRole("link", { name: `Open ${WEB}`, exact: true }).waitFor({ state: "visible", timeout: 60_000 });
  await closeDialog(t, page, "Run a container");
  await stateIs(page, owner, WEB, "running");
}

/** containers.inspect, env, processes, stats, logs: the page of the container and what it reads. */
async function reads(t, page, owner) {
  await detail(t, page, owner, WEB);
  // containers.env: values are read only when asked for, and a secret's never.
  await buttonOf(page, "Show values").click();
  await answerIfAsked(t, page);
  const environment = page.locator("section#environment");
  await t.see(environment.getByText("hi-there", { exact: true }));
  await t.see(environment.getByText("(secret)", { exact: true }));
  // containers.processes.
  await buttonOf(page, "Show processes").click();
  await t.see(page.locator("section#processes").getByText("sleep 1", { exact: false }).first());
  // containers.logs: the card's lines come by the follow, the read by the route.
  await t.see(page.locator("section#logs").getByText("started-wc-web", { exact: false }).first());
  const lines = await read(page, `${owner.base}/container/${WEB}/logs?lines=20`);
  ensure(lines.some((line) => line.text === "started-wc-web"), `containers logs says ${JSON.stringify(lines)}`);
  // containers.stats.
  const stats = await read(page, `${owner.base}/stats`);
  const inspected = await read(page, `${owner.base}/container/${WEB}`);
  ensure(stats.some((row) => row.id === inspected.id && row.memory_limit === 64 * 1024 * 1024), `containers stats has no row of ${WEB} limited to 64 MiB: ${JSON.stringify(stats)}`);
  await lookAll(t, page, `containers-detail-${owner.key}`);
}

/** containers.stop, start, pause, resume, restart, health and rename, from the page's buttons. */
async function lifecycle(t, page, owner) {
  const at = `${owner.base}/container/${WEB}`;
  for (const [button, verb, state] of [
    ["Stop", "stop", "exited"],
    ["Start", "start", "running"],
    ["Pause", "pause", "paused"],
    ["Resume", "resume", "running"],
    ["Restart", "restart", "running"],
  ]) {
    await change(t, page, buttonOf(controls(page), button), `${at}/${verb}`);
    await becomes(page, at, (one) => (state === "exited" ? ["exited", "stopped"].includes(one.state) : one.state === state), `${verb} ${WEB}`);
  }
  // containers.health.
  await change(t, page, buttonOf(page.locator("section#health"), "Check now"), `${at}/health`);
  // containers.rename, and back.
  for (const [from, to] of [[WEB, `${WEB}-2`], [`${WEB}-2`, WEB]]) {
    await moreOf(controls(page)).click();
    await itemOf(page, "Rename…").click();
    const dialog = dialogOf(page, `Rename ${from}`);
    await dialog.getByLabel("New name", { exact: true }).fill(to);
    await change(t, page, buttonOf(dialog, "Rename"), `${owner.base}/container/${from}/rename`);
    await t.see(page.getByRole("heading", { level: 1, name: to, exact: true }));
  }
}

/** A shell in the container in the Terminal says the container's host name. */
async function shell(t, page, owner) {
  await detail(t, page, owner, WEB);
  const id = (await read(page, `${owner.base}/container/${WEB}`)).id.slice(0, 12);
  await page.getByRole("link", { name: "Open a shell", exact: true }).click();
  await answerIfAsked(t, page);
  await page.waitForFunction(() => /[$#]\s*$/m.test(document.querySelector(".tr-pane.tr-focused .tr-screen")?.innerText ?? ""), null, { timeout: 90_000 });
  await page.keyboard.type('echo "at $HOSTNAME"\n');
  await page.waitForFunction((wanted) => document.querySelector(".tr-pane.tr-focused .tr-screen")?.innerText.includes(wanted) === true, `at ${id}`, { timeout: 60_000 });
  await page.keyboard.type("exit\n");
}

/** containers.network-create, connect, disconnect, network-remove. */
async function networks(t, page, owner) {
  await owned(t, page, "Networks", owner);
  await answerIfAsked(t, page);
  await buttonOf(page, "Make a network").click();
  const made = dialogOf(page, "Make a network");
  await made.locator("#ct-net-name").fill("wc-net");
  await change(t, page, buttonOf(made, "Make the network"), `${owner.base}/networks/create`);
  await becomes(page, `${owner.base}/networks`, (all) => all.some((one) => one.name === "wc-net"), "make wc-net");

  await detail(t, page, owner, WEB);
  await buttonOf(page, "Connect…").click();
  const connect = dialogOf(page, `Connect ${WEB}`);
  await connect.getByLabel("Network", { exact: true }).selectOption("wc-net");
  await change(t, page, buttonOf(connect, "Connect"), `${owner.base}/container/${WEB}/connect`);
  await becomes(page, `${owner.base}/container/${WEB}`, (one) => one.networks.includes("wc-net"), "connect to wc-net");
  await buttonOf(page, "Disconnect from wc-net").click();
  const disconnect = dialogOf(page, `Disconnect ${WEB} from wc-net?`);
  await change(t, page, buttonOf(disconnect, "Disconnect"), `${owner.base}/container/${WEB}/disconnect`);
  await becomes(page, `${owner.base}/container/${WEB}`, (one) => !one.networks.includes("wc-net"), "disconnect from wc-net");

  await owned(t, page, "Networks", owner);
  await buttonOf(page, "Remove wc-net").click();
  await change(t, page, buttonOf(dialogOf(page, "Remove wc-net?"), "Remove"), `${owner.base}/network/wc-net/remove`);
  await becomes(page, `${owner.base}/networks`, (all) => !all.some((one) => one.name === "wc-net"), "remove wc-net");
}

/** containers.volume-create, volume-remove, volume-prune. */
async function volumes(t, page, owner) {
  await owned(t, page, "Volumes", owner);
  await answerIfAsked(t, page);
  const make = async () => {
    await buttonOf(page, "Make a volume").click();
    const dialog = dialogOf(page, "Make a volume");
    await dialog.locator("#ct-volume-name").fill("wc-vol");
    await change(t, page, buttonOf(dialog, "Make the volume"), `${owner.base}/volumes/create`);
    await becomes(page, `${owner.base}/volumes`, (all) => all.some((one) => one.name === "wc-vol"), "make wc-vol");
  };
  await make();
  await buttonOf(page, "Remove wc-vol").click();
  await change(t, page, buttonOf(dialogOf(page, "Remove wc-vol?"), "Remove"), `${owner.base}/volume/wc-vol/remove`);
  await becomes(page, `${owner.base}/volumes`, (all) => !all.some((one) => one.name === "wc-vol"), "remove wc-vol");
  // A volume that has a name and that no container uses goes with the others.
  await make();
  await buttonOf(page, "Remove unused volumes").click();
  await change(t, page, buttonOf(dialogOf(page, "Remove unused volumes?"), "Delete them"), `${owner.base}/volumes/prune`);
  await becomes(page, `${owner.base}/volumes`, (all) => !all.some((one) => one.name === "wc-vol"), "prune wc-vol");
}

/** containers.images, usage, trust, image-check, image-flaws, pull, image-remove, image-prune. */
async function images(t, page, owner) {
  await owned(t, page, "Images", owner);
  await answerIfAsked(t, page);
  await t.see(page.getByRole("heading", { level: 2, name: "Disk use", exact: true }));
  await t.see(page.getByRole("heading", { level: 2, name: "Signature rules", exact: true }));
  await read(page, `${owner.base}/usage`);
  await read(page, `${owner.base}/trust`);
  await lookAll(t, page, `containers-images-${owner.key}`);

  const all = await read(page, `${owner.base}/images`);
  const alpine = all.find((one) => one.names.includes(ALPINE));
  ensure(alpine !== undefined, `containers images has no ${ALPINE}: ${JSON.stringify(all)}`);
  const id = alpine.id.replace(/^sha256:/, "");

  // containers.image-check, then containers.image-flaws from what it fetched.
  await buttonOf(page, `Check now: ${ALPINE}`).click();
  const check = dialogOf(page, `Check ${ALPINE_SHORT} for known flaws`);
  const checked = await attempt(t, page, buttonOf(check, "Check now"), `${owner.base}/image/${id}/check`);
  const flaws = await fetchAsPage(page, "GET", `${owner.base}/image/${id}/flaws`);
  ensure(checked.state !== "done" || flaws.status === 200, `the check was done, and image flaws says ${flaws.status}: ${flaws.text}`);
  if (checked.state !== "done") await saysWhy(t, check);
  await closeDialog(t, page, `Check ${ALPINE_SHORT} for known flaws`);

  // containers.pull: nothing answers at this name, so the page says it failed.
  await buttonOf(page, "Pull an image").click();
  const pull = dialogOf(page, "Pull an image");
  await pull.locator("#ct-pull").fill("localhost/wc-absent:1");
  const pulled = await attempt(t, page, buttonOf(pull, "Pull"), `${owner.base}/images/pull`);
  ensure(pulled.state !== "done", "a pull of a name that nothing answers at was done");
  // A pull that was refused stays in its dialog; one that was started closes it, and its task says why it failed.
  if (pulled.task === null) await saysWhy(t, pull);
  await closeDialog(t, page, "Pull an image");
  if (pulled.task !== null) await drawerSaysFailed(t, page, pulled.task);

  // containers.image-remove: nginx, which no container of this owner uses.
  await buttonOf(page, `Remove ${NGINX}`).click();
  const remove = dialogOf(page, `Remove ${NGINX_SHORT}?`);
  const nginx = all.find((one) => one.names.includes(NGINX)).id.replace(/^sha256:/, "");
  await change(t, page, buttonOf(remove, "Remove the image"), `${owner.base}/image/${nginx}/remove`);
  await becomes(page, `${owner.base}/images`, (left) => !left.some((one) => one.names.includes(NGINX)), "remove nginx");

  // containers.image-prune.
  await buttonOf(page, "Remove unused images").click();
  await change(t, page, buttonOf(dialogOf(page, "Remove unused images?"), "Remove them"), `${owner.base}/images/prune`);
}

/** containers.checkpoint, restore, checkpoints, restore-file. */
async function checkpoints(t, page, owner) {
  const at = `${owner.base}/container/${WEB}`;
  const checkpoint = async (keep, toFile) => {
    await detail(t, page, owner, WEB);
    await buttonOf(controls(page), "Checkpoint…").click();
    const dialog = dialogOf(page, `Checkpoint ${WEB}`);
    await dialog.getByLabel("Keep it running", { exact: true }).setChecked(keep);
    await dialog.getByLabel("Save to a file", { exact: true }).setChecked(toFile);
    await change(t, page, buttonOf(dialog, "Checkpoint"), `${at}/checkpoint`);
    await t.gone(dialog);
  };

  // Kept by Podman, then restored from the last checkpoint.
  await checkpoint(false, false);
  await becomes(page, at, (one) => one.state !== "running" && one.checkpointed === true, "checkpoint it");
  await detail(t, page, owner, WEB);
  await buttonOf(controls(page), "Restore…").click();
  const last = dialogOf(page, "Restore a container");
  await last.getByLabel(`${WEB}'s last checkpoint`, { exact: true }).check();
  await change(t, page, buttonOf(last, "Restore"), `${at}/restore`);
  await stateIs(page, owner, WEB, "running");

  // To a file, then restored from it under another name.
  await checkpoint(true, true);
  const files = await read(page, `${owner.base}/checkpoints`);
  ensure(files[0]?.file?.startsWith(`${WEB}-`), `containers checkpoints does not list a file of ${WEB} first: ${JSON.stringify(files)}`);
  await detail(t, page, owner, WEB);
  await buttonOf(controls(page), "Restore…").click();
  const file = dialogOf(page, "Restore a container");
  await file.getByLabel("A file", { exact: true }).check();
  await file.getByLabel("File", { exact: true }).selectOption(files[0].file);
  await file.getByLabel("New name", { exact: true }).fill(`${WEB}-copy`);
  await change(t, page, buttonOf(file, "Restore"), `${owner.base}/checkpoints/restore`);
  await stateIs(page, owner, `${WEB}-copy`, "running");
}

/** containers.project-start, project-stop, project-restart, from the line of the Compose project. */
async function project(t, page, owner) {
  await go(t, page, "/containers", "Containers");
  for (const [words, verb, up] of [["Start all", "start", true], ["Restart all", "restart", true], ["Stop all", "stop", false]]) {
    const button = buttonOf(page, `${words} in ${PROJECT}`).nth(owner.key === "mine" ? 0 : -1);
    await change(t, page, button, `${owner.base}/project/${PROJECT}/${verb}`);
    await becomes(page, owner.base, (all) => all.some((one) => one.project === PROJECT && (one.state === "running") === up), `${verb} the project`);
  }
}

/** containers.secrets, secret-remove and remove: the secret that was made for wc-web goes, then both containers. */
async function removal(t, page, owner) {
  const made = (await read(page, `${owner.base}/secrets`)).find((one) => one.container === WEB);
  ensure(made !== undefined, `containers secrets lists none made for ${WEB}`);
  await owned(t, page, "Secrets", owner);
  await answerIfAsked(t, page);
  await buttonOf(page, `Remove ${made.name}`).click();
  await change(t, page, buttonOf(dialogOf(page, `Remove ${made.name}?`), "Remove"), `${owner.base}/secret/${made.name}/remove`);
  await becomes(page, `${owner.base}/secrets`, (all) => !all.some((one) => one.name === made.name), `remove the secret ${made.name}`);

  for (const name of [`${WEB}-copy`, WEB]) {
    await detail(t, page, owner, name);
    await moreOf(controls(page)).click();
    await itemOf(page, "Remove…").click();
    const dialog = dialogOf(page, `Remove ${name}?`);
    await dialog.getByLabel("Also remove its unnamed volumes", { exact: true }).check();
    await change(t, page, buttonOf(dialog, "Stop and remove").or(buttonOf(dialog, "Remove")), `${owner.base}/container/${name}/remove`);
    await listHas(page, owner, name, false);
  }
}

// --- The machine's alone ---

/** A locked console shows one line for the machine's containers, with Unlock, and reads none. */
async function lockedRow(t, page) {
  await go(t, page, "/containers", "Containers");
  await t.see(page.getByText("Unlock to see the machine's containers.", { exact: true }));
  await lookAll(t, page, "containers-locked");
  const refused = await fetchAsPage(page, "GET", OWNERS[1].base);
  mustBe(refused, 403, "ADM-106", "the machine's list, locked,");
}

/** service.plan-container, service.add-container, service.container, service.container-check, service.container-flaws, service.remove. */
async function service(t, page) {
  const dialog = await openRun(t, page, OWNERS[1]);
  await dialog.locator("#ct-image").fill(NGINX);
  await dialog.locator("#ct-name").fill(SERVICE);
  await buttonOf(dialog, "Add a port").click();
  await dialog.getByLabel("Port on the machine", { exact: true }).fill(String(SERVICE_PORT));
  await dialog.getByLabel("Port in the container", { exact: true }).fill("80");
  await dialog.getByLabel("Start it at boot as a service", { exact: false }).check();
  await answerIfAsked(t, page);
  // The plan says what the service may do before anything is made.
  await t.see(dialog.getByText(`listens on port ${SERVICE_PORT}`, { exact: true }));
  await lookAll(t, page, "containers-service");
  await change(t, page, buttonOf(dialog, "Make the service and start it"), "/api/1/services/add-container");
  await dialog.getByRole("link", { name: `Open ${SERVICE}`, exact: true }).waitFor({ state: "visible", timeout: 300_000 });
  await closeDialog(t, page, "Run a container");

  await go(t, page, "/containers", "Containers");
  await t.see(page.getByRole("link", { name: SERVICE, exact: true }));
  await go(t, page, `/services/${SERVICE}`, SERVICE);
  const card = page.locator("section.card").filter({ has: page.getByRole("heading", { level: 2, name: "Container", exact: true }) });
  await buttonOf(card, "Show more").click();
  await answerIfAsked(t, page);
  await t.see(card.getByText("Running", { exact: true }));
  const image = (await read(page, `/api/1/services/${SERVICE}/container`)).image_id.replace(/^sha256:/, "");
  const checked = await attempt(t, page, buttonOf(card, "Check for known flaws"), `/api/1/services/${SERVICE}/container/check`);
  const flaws = await fetchAsPage(page, "GET", `/api/1/services/${SERVICE}/container/flaws/${image}`);
  ensure(checked.state !== "done" || flaws.status === 200, `the check was done, and the service's image flaws say ${flaws.status}: ${flaws.text}`);
  if (checked.state !== "done") await saysWhy(t, card);

  await moreOf(page.locator(".svc-menu")).click();
  await itemOf(page, "Remove this service").click();
  const remove = dialogOf(page, `Remove ${SERVICE}?`);
  await remove.getByLabel("Also remove its images and volumes", { exact: true }).check();
  await change(t, page, buttonOf(remove, "Remove the service"), `/api/1/services/${SERVICE}/remove`);
  await becomes(page, "/api/1/services", (all) => !all.services.some((one) => one.name === SERVICE), "remove the service");
}

// --- The people and the phone ---

async function signedIn(t, name) {
  const { page, seen } = await openConsole(t, "/");
  await signInDone(t, page, name, PASSWORD);
  return { page, seen };
}

/** The reader was never allowed to run Podman and may not see the machine's. */
async function reader(t) {
  const { page } = await signedIn(t, READER);
  await go(t, page, "/containers", "Containers");
  await t.see(page.getByText("Podman needs your permission before it first runs with your access.", { exact: true }));
  // The question is read from the server and left unanswered, as the steps that follow expect.
  await buttonOf(page, "Allow Podman…").click();
  const question = dialogOf(page, "Let Podman run with your access?");
  await t.see(question.getByText("io.podman.podman", { exact: false }));
  await t.see(question.getByLabel("Your password, to show that it is you", { exact: true }));
  await lookAll(t, page, "containers-question");
  await buttonOf(question, "Cancel").click();
  await t.gone(question);
  ensure((await page.getByText("The machine's", { exact: true }).count()) === 0, "a reader sees the machine's group");
  mustBe(await fetchAsPage(page, "GET", OWNERS[1].base), 403, "ADM-122", "the machine's list to a reader");
  mustBe(await fetchAsPage(page, "POST", `${OWNERS[1].base}/run`, { spec: JSON.stringify({ image: NGINX }) }), 403, "ADM-122", "a run of the machine's by a reader");
  await owned(t, page, "Images", OWNERS[0]);
  ensure((await page.getByRole("group", { name: "Whose" }).count()) === 0, "a reader is offered the machine's images");
  await lookAll(t, page, "containers-reader");
}

/** At 390 by 844 the list and a container scroll only down, and every control is 44 px tall. */
async function phone(t) {
  const { page } = await openConsole(t, "/", { viewport: PHONE });
  const answer = await signIn(page, ADMIN, PASSWORD);
  ensure(answer.status() === 200, `${ADMIN} was not signed in on a phone: the console answered ${answer.status()}`);
  await t.see(page.getByRole("button", { name: "More", exact: true }));
  await leaveWelcome(t, page);
  for (const [path, heading, what] of [["/containers", "Containers", "list"], [`/containers/yours/wcshop-db`, "wcshop-db", "container"]]) {
    await go(t, page, path, heading);
    ensure((await sidewaysScroll(page)) === 0, `the phone's ${what} scrolls ${await sidewaysScroll(page)} px sideways`);
    const small = await smallControls(page, "main button, main input, main select, main .btn");
    ensure(small.length === 0, `these controls of the phone's ${what} are under 44 px tall: ${small.join(", ")}`);
    await lookAll(t, page, `containers-phone-${what}`);
  }
}

/** Every answer of the API to `page`, with whether it holds the secret. */
function watchForSecret(page) {
  const found = [];
  const reading = [];
  // Only what has arrived whole is read: an answer that a page left behind
  // has no end to wait for, and neither has a stream of events.
  const read = async (request) => {
    const answer = await request.response();
    if (answer === null || answer.headers()["content-type"]?.startsWith("text/event-stream")) return;
    if ((await answer.text()).includes(SECRET)) found.push(request.url());
  };
  page.context().on("requestfinished", (request) => {
    if (new URL(request.url()).pathname.startsWith("/api/1/")) reading.push(read(request).catch(() => {}));
  });
  return async () => {
    await Promise.all(reading);
    ensure(found.length === 0, `these answers hold the secret's value: ${found.join(", ")}`);
  };
}

/** Whether `seen` has the route `template`, its `{part}`s being any one part of a path. */
const called = (seen, template) => {
  const [method, path] = template.split(" ");
  const pattern = new RegExp(`^${method} ${path.replace(/[.]/g, "\\.").replace(/\{\w+\}/g, "[^/]+")}$`);
  return [...seen].some((one) => pattern.test(one));
};

async function administrator(t) {
  const { page, seen } = await signedIn(t, ADMIN);
  const noSecret = watchForSecret(page);
  await lockedRow(t, page);
  for (const owner of OWNERS) {
    await cleared(page, owner);
    await run(t, page, owner);
    await reads(t, page, owner);
    await lifecycle(t, page, owner);
    await shell(t, page, owner);
    await networks(t, page, owner);
    await volumes(t, page, owner);
    await checkpoints(t, page, owner);
    await project(t, page, owner);
    await images(t, page, owner);
    await removal(t, page, owner);
  }
  await service(t, page);
  await noSecret();

  const wanted = [
    ...OWNERS.flatMap((owner) => OWNED.map((route) => route.replace(" ", ` ${owner.base}`))),
    ...SERVICES,
    FOLLOW,
  ];
  const missing = wanted.filter((route) => !called(seen, route));
  ensure(missing.length === 0, `the test never called ${missing.join(", ")}`);
}

export default async function check(t) {
  // The reader and the phone come first: the administrator removes what the phone looks at.
  await reader(t);
  await phone(t);
  await administrator(t);
}
