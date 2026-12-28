// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Search, the switch between dark and light, Copy, and the list of SDKs.
// Everything else on the site works without a script. Nothing is asked of
// another server, and nothing is kept but the look the reader chose.
"use strict";

// The way from this page to the top of its SDK's pages.
const home = document.body.dataset.top;

// Search. It finds and orders pages as `Index::find` of the crate dev-pages
// does for `dukovo docs`, which says what the weights are for; `ob docs
// developer --check` asks both the same questions.
const MOST = 12;
const OFFERED = 3;
// The parts of a page in the index, with what a whole word in it counts
// for and what one that only begins with the word does.
const PLACES = [[0, 60, 40], [4, 36, 24], [5, 16, 10], [3, 8, 5], [6, 4, 2]];
const IS_THE_TITLE = 1000;
const IS_A_NAME = 500;

// Words that say nothing of what is looked for, in "how to save a file". A
// name of code such as `layout_of` keeps its own.
const COMMON = new Set(
  ("a an and are as at be by can do does for from how i in is it its my of on or that the this to " +
    "what when with you your").split(" "),
);

const wordsOf = (text) => text.toLowerCase().split(/[^\p{L}\p{N}\p{M}]+/u).filter(Boolean);
const tellingWords = (text) => {
  const telling = text.split(/\s+/).flatMap((part) => {
    const words = wordsOf(part);
    return part.includes("_") ? words : words.filter((word) => !COMMON.has(word));
  });
  return telling.length ? telling : wordsOf(text);
};

function weightIn(place, word, whole, begun) {
  let best = -1;
  for (const candidate of place) {
    if (candidate === word) return whole;
    if (candidate.startsWith(word)) best = begun;
  }
  return best;
}

function score(page, asked) {
  let sum = 0;
  for (const word of asked) {
    const best = Math.max(...PLACES.map(([at, whole, begun]) => weightIn(page.words[at], word, whole, begun)));
    if (best < 0) return -1;
    sum += best;
  }
  const same = (name) => tellingWords(name).join(" ") === asked.join(" ");
  if (same(page.row[0])) return sum + IS_THE_TITLE;
  return page.row[4].some(same) ? sum + IS_A_NAME : sum;
}

// How many letters must be added, taken away or changed to make one word
// of the other.
function distance(one, other) {
  const row = Array.from({ length: other.length + 1 }, (_, at) => at);
  for (let i = 0; i < one.length; i++) {
    let aboveLeft = row[0];
    row[0] = i + 1;
    for (let j = 0; j < other.length; j++) {
      const changed = aboveLeft + (one[i] === other[j] ? 0 : 1);
      aboveLeft = row[j + 1];
      row[j + 1] = Math.min(changed, aboveLeft + 1, row[j] + 1);
    }
  }
  return row[other.length];
}

function find(pages, typed) {
  const asked = tellingWords(typed);
  if (!asked.length) return { pages: [], nothing: false };
  const found = pages
    .map((page) => [score(page, asked), page.row])
    .filter(([points]) => points >= 0)
    .sort(([a, one], [b, other]) => b - a || one[0].length - other[0].length);
  if (found.length) return { pages: found.slice(0, MOST).map(([, row]) => row), nothing: false };
  const far = (row) => Math.min(...[...row[4], row[0]].map((name) => distance(asked.join(" "), name.toLowerCase())));
  const near = pages.map((page) => [far(page.row), page.row]).sort(([a], [b]) => a - b);
  return { pages: near.slice(0, OFFERED).map(([, row]) => row), nothing: true };
}

// The rows of the index, each with the words of its parts.
function readyToSearch(rows) {
  const words = (part) => wordsOf([part].flat().join(" "));
  return rows.map((row) => ({ row, words: row.map(words) }));
}

// The index is asked for when the reader first turns to the search box.
let index;
function pagesOfTheIndex() {
  index ??= new Promise((done, failed) => {
    const script = document.createElement("script");
    script.src = `${home}search-index.js`;
    script.onload = () => done(readyToSearch(PAGES));
    script.onerror = failed;
    document.head.append(script);
  });
  return index;
}

function element(name, text, attributes = {}) {
  const made = document.createElement(name);
  made.textContent = text;
  for (const [key, value] of Object.entries(attributes)) made.setAttribute(key, value);
  return made;
}

const box = document.querySelector(".find");
if (box) {
  const input = box.querySelector("input");
  const list = box.querySelector(".found");
  let chosen = -1;

  const links = () => [...list.querySelectorAll("a")];
  const choose = (at) => {
    const all = links();
    chosen = all.length ? (at + all.length) % all.length : -1;
    all.forEach((link, place) => link.setAttribute("aria-selected", place === chosen));
    if (chosen >= 0) {
      input.setAttribute("aria-activedescendant", all[chosen].id);
      all[chosen].scrollIntoView({ block: "nearest" });
    } else {
      input.removeAttribute("aria-activedescendant");
    }
  };
  const close = () => {
    list.hidden = true;
    input.setAttribute("aria-expanded", "false");
    input.removeAttribute("aria-activedescendant");
  };
  const show = async () => {
    const typed = input.value;
    const { pages, nothing } = find(await pagesOfTheIndex(), typed);
    // Something else was typed while the index was on its way.
    if (typed !== input.value) return;
    if (!pages.length) return close();
    list.replaceChildren();
    if (nothing) list.append(element("p", "Nothing by that name. Did you mean one of these?"));
    const asked = tellingWords(typed).join(" ");
    pages.forEach(([title, kind, path, summary, names], at) => {
      // A page found by the name of a member opens at it.
      const member = names.find((name) => tellingWords(name).join(" ") === asked);
      const place = member && tellingWords(title).join(" ") !== asked ? `#member.${member}` : "";
      const link = element("a", "", { href: `${home}${path}.html${place}`, role: "option", id: `found-${at}` });
      link.append(element("b", title), element("i", kind), element("span", summary));
      list.append(link);
    });
    list.hidden = false;
    input.setAttribute("aria-expanded", "true");
    choose(nothing ? -1 : 0);
  };

  input.addEventListener("focus", () => (input.value ? show() : pagesOfTheIndex()));
  input.addEventListener("input", show);
  input.addEventListener("keydown", (event) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      choose(event.key === "ArrowDown" ? chosen + 1 : Math.max(chosen, 0) - 1);
    } else if (event.key === "Enter" && chosen >= 0 && !list.hidden) {
      links()[chosen].click();
    } else if (event.key === "Escape") {
      input.value = "";
      close();
    }
  });
  box.addEventListener("focusout", (event) => {
    if (!box.contains(event.relatedTarget)) close();
  });
  document.addEventListener("keydown", (event) => {
    const typing = event.target.closest?.("input, textarea, select");
    if (event.key === "/" && !typing && !event.ctrlKey && !event.metaKey && !event.altKey) {
      event.preventDefault();
      input.focus();
    }
  });
}

// The switch: the other look than the one shown, kept in this browser.
document.querySelector(".look")?.addEventListener("click", () => {
  const root = document.documentElement;
  const dark = root.dataset.look
    ? root.dataset.look === "dark"
    : !matchMedia("(prefers-color-scheme: light)").matches;
  root.dataset.look = dark ? "light" : "dark";
  try {
    localStorage.setItem("look", root.dataset.look);
  } catch {
    // The look then lasts until the page is left.
  }
});

for (const code of document.querySelectorAll(".code")) {
  const button = element("button", "Copy", { class: "copy", type: "button" });
  button.addEventListener("click", async () => {
    const shown = [...code.querySelectorAll("pre")].find((pre) => pre.offsetParent);
    // A `$` is where a person types, and is not part of the command.
    await navigator.clipboard.writeText(shown.textContent.replace(/^\$ /gm, ""));
    button.textContent = "Copied";
    setTimeout(() => (button.textContent = "Copy"), 1500);
  });
  code.append(button);
}

// The SDKs that have pages, from versions.js at the top of the site.
const sdks = document.querySelector(".sdk div");
if (sdks && typeof SDKS !== "undefined") {
  const site = document.body.dataset.site;
  const newest = SDKS[0];
  sdks.replaceChildren(
    ...SDKS.map((sdk) => element("a", `SDK ${sdk}`, { href: `${site}${sdk === newest ? "" : `${sdk}/`}index.html` })),
  );
}
