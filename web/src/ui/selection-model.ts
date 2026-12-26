// The sidebar's selection of several conversations, without DOM so it can be tested: ⌘-click toggles a row, ⇧-click extends from the
// last row clicked, Escape clears. It is kept by id, so it survives the list being drawn again; what leaves the list leaves it too.

/** What a click on a row does: ⌘ toggles it, ⇧ extends to it, a plain click opens it; in select mode (issue 150) a plain click
 *  checks it or not. */
export function rowClick(e: { metaKey: boolean; shiftKey: boolean }, picking: boolean): 'toggle' | 'extend' | 'open' {
  if (e.metaKey) return 'toggle';
  if (e.shiftKey) return 'extend';
  return picking ? 'toggle' : 'open';
}

export class Selection {
  private readonly set = new Set<string>();
  private anchor: string | null = null;

  get size(): number { return this.set.size; }
  has(id: string): boolean { return this.set.has(id); }
  /** The selected ids, in the order of `order` (the list as drawn). */
  ids(order: readonly string[]): string[] { return order.filter((id) => this.set.has(id)); }
  /** A stable text for the redraw key. */
  key(): string { return [...this.set].sort().join(','); }

  /** ⌘-click: the row joins the selection or leaves it, and becomes the anchor of the next ⇧-click. */
  toggle(id: string): void {
    if (!this.set.delete(id)) this.set.add(id);
    this.anchor = id;
  }

  /** ⇧-click: every row between the anchor and `id` (both included) joins the selection. Without an anchor it starts at `id`. */
  extend(id: string, order: readonly string[]): void {
    const to = order.indexOf(id);
    const from = this.anchor === null ? -1 : order.indexOf(this.anchor);
    if (to < 0) return;
    if (from < 0) { this.set.add(id); this.anchor = id; return; }
    for (let i = Math.min(from, to); i <= Math.max(from, to); i++) this.set.add(order[i]);
  }

  /** A right-click on a row outside the selection: the selection becomes that row alone. */
  only(id: string): void {
    this.set.clear();
    this.set.add(id);
    this.anchor = id;
  }

  clear(): boolean {
    const had = this.set.size > 0;
    this.set.clear();
    this.anchor = null;
    return had;
  }

  /** Drops what is no longer in the list (archived, gone). True when something was dropped. */
  prune(order: readonly string[]): boolean {
    const alive = new Set(order);
    let dropped = false;
    for (const id of [...this.set]) if (!alive.has(id)) { this.set.delete(id); dropped = true; }
    if (this.anchor !== null && !alive.has(this.anchor)) this.anchor = null;
    return dropped;
  }
}
