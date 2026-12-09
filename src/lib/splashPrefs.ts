const KEY = "splashEffects";

export function getSplashEffects(): boolean {
  try {
    return window.localStorage.getItem(KEY) !== "false";
  } catch {
    return true;
  }
}

export function setSplashEffects(enabled: boolean): void {
  try {
    window.localStorage.setItem(KEY, String(enabled));
  } catch {
    // Storage unavailable; keep the default.
  }
}
