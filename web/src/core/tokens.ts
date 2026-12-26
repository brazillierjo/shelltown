// The colour tokens of web/src/styles/tokens.css, read at run time for what CSS cannot carry (a 2D canvas).
// The stylesheet remains the only source: never copy a value here.
const cache = new Map<string, string>();

/** Value of a token ("--work"), to use as `fillStyle`. Empty if the stylesheet is not loaded: nothing is cached. */
export function token(name: string): string {
  const known = cache.get(name);
  if (known !== undefined) return known;
  const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  if (value !== '') cache.set(name, value);
  return value;
}
