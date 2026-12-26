// Pacing: how often a redraw asked for many times in a row really runs. No import, so the isolated frame can load this file too.

/** A function that runs `fn` once at the next animation frame, however often it is called before that frame. */
export function oncePerFrame(fn: () => void): () => void {
  let queued = false;
  return () => {
    if (queued) return;
    queued = true;
    requestAnimationFrame(() => { queued = false; fn(); });
  };
}

/** A function that runs `fn` at once, then at most once every `ms` while it keeps being called: the calls made during the wait are
 *  answered by one run at its end (leading and trailing). `cancel` forgets the run that waits. */
export function throttle(fn: () => void, ms: number): (() => void) & { cancel(): void } {
  let timer: ReturnType<typeof setTimeout> | undefined, again = false;
  const run = (): void => {
    if (timer !== undefined) { again = true; return; }
    timer = setTimeout(() => { timer = undefined; if (again) { again = false; run(); } }, ms);
    fn();
  };
  return Object.assign(run, { cancel: (): void => { clearTimeout(timer); timer = undefined; again = false; } });
}
