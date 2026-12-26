// Minimal, typed event bus.
export type Listener<T> = (payload: T) => void;

export class Bus<M extends object> {
  private map = new Map<keyof M, Set<Listener<never>>>();
  on<K extends keyof M>(type: K, fn: Listener<M[K]>): () => void {
    let set = this.map.get(type);
    if (set === undefined) { set = new Set(); this.map.set(type, set); }
    set.add(fn);
    return () => { set.delete(fn); };
  }
  emit<K extends keyof M>(type: K, payload: M[K]): void {
    const set = this.map.get(type);
    if (set === undefined) return;
    for (const fn of [...set]) (fn as Listener<M[K]>)(payload);
  }
}
