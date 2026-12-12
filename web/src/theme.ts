// Light/dark theme: a `data-theme` attribute on <html> that app.css keys off.
// The choice is remembered per browser in localStorage, a display preference
// only. With nothing stored, the operating system's preference decides.
// Storage access is wrapped because it throws in some contexts (private
// windows, blocked site data); the theme then just does not persist.
const KEY = "split-brain-theme";

export type Theme = "light" | "dark";

export function getTheme(): Theme {
  try {
    const stored = window.localStorage.getItem(KEY);
    if (stored === "light" || stored === "dark") return stored;
  } catch {
    // See above.
  }
  return window.matchMedia?.("(prefers-color-scheme: light)").matches ? "light" : "dark";
}

export function applyTheme(theme: Theme, remember = true): void {
  document.documentElement.dataset.theme = theme;
  if (!remember) return;
  try {
    window.localStorage.setItem(KEY, theme);
  } catch {
    // See above.
  }
}
