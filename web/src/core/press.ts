// A press outside something laid over the office (a menu, a popup, a sheet) closes it, and that is all it does: the office under the
// pointer does not also act on it. Whatever closes on an outside press marks the event; the world reads the mark.
const consumed = new WeakSet<Event>();

/** This press closed something laid over the office: nothing under it acts on it. */
export function consumePress(e: Event): void { consumed.add(e); }

/** Whether this press closed something laid over the office. */
export const pressConsumed = (e: Event): boolean => consumed.has(e);
