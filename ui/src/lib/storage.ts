/** `localStorage`'s value for `key`, or `null` when storage is blocked. */
export function stored(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

/** Keeps `value` under `key` for the next launch, if storage allows. */
export function save(key: string, value: string) {
  try {
    window.localStorage.setItem(key, value);
  } catch (error) {
    console.error(`Could not save ${key}`, error);
  }
}
