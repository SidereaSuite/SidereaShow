// Dark is the default (docs/design.md); the window follows the appearance of the system, also while it runs, unless Red Light is on
// (everything red on near-black for the night at the telescope). The choice of Red Light lives in state.ts and the settings; this
// file only puts the result on <html>, where the tokens pick it up (`data-theme`).

import { dataTheme } from "./logic/theme";

let redLight = false;
let systemDark = true;

const apply = (): void => {
  // No document in the unit tests of the state.
  if (typeof document === "undefined") return;
  document.documentElement.dataset.theme = dataTheme(redLight, systemDark);
};

/** Red Light on or off; the appearance changes at once. */
export function showRedLight(on: boolean): void {
  redLight = on;
  apply();
}

export function followSystemTheme(): void {
  const query = window.matchMedia("(prefers-color-scheme: dark)");
  systemDark = query.matches || !window.matchMedia("(prefers-color-scheme: light)").matches;
  apply();
  query.addEventListener("change", (event) => {
    systemDark = event.matches;
    apply();
  });
}
