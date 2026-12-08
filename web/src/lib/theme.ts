export type ThemeMode = "system" | "light" | "dark";

const STORAGE_KEY = "harness-sweep-theme";

export function loadThemeMode(): ThemeMode {
  try {
    const val = localStorage.getItem(STORAGE_KEY);
    if (val === "system" || val === "light" || val === "dark") {
      return val;
    }
  } catch {
    // ignore storage errors
  }
  return "system";
}

export function saveThemeMode(mode: ThemeMode): void {
  try {
    localStorage.setItem(STORAGE_KEY, mode);
  } catch {
    // ignore
  }
}

export function resolveIsDark(mode: ThemeMode): boolean {
  if (mode === "dark") return true;
  if (mode === "light") return false;
  return (
    typeof window !== "undefined" &&
    window.matchMedia &&
    window.matchMedia("(prefers-color-scheme: dark)").matches
  );
}

export function applyThemeMode(mode: ThemeMode): boolean {
  const isDark = resolveIsDark(mode);
  if (isDark) {
    document.documentElement.classList.add("dark");
  } else {
    document.documentElement.classList.remove("dark");
  }
  return isDark;
}
