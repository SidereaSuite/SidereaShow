// Dark is the default (docs/design.md); the window follows the appearance of the system, also while it runs.

const show = (dark: boolean): void => {
  document.documentElement.dataset.theme = dark ? "dark" : "light";
};

export function followSystemTheme(): void {
  const query = window.matchMedia("(prefers-color-scheme: dark)");
  show(query.matches || !window.matchMedia("(prefers-color-scheme: light)").matches);
  query.addEventListener("change", (event) => show(event.matches));
}
