// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Runs before the page is drawn, so that a look the reader chose does not
// come after a flash of the other.
document.documentElement.classList.add("script");
try {
  const look = localStorage.getItem("look");
  if (look === "dark" || look === "light") document.documentElement.dataset.look = look;
} catch {
  // A browser may refuse to keep anything; the system's look stays.
}
