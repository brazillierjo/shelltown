// The windows over the office (the tools' panel, the tools' dock, the conversation) stack as a desktop's windows do: the one the person
// last pressed, focused or opened lies over the others, which keep their order behind it. Each gets its level from `--z-window` up
// (tokens.css: 11 to 13 for the three of today), over the terminals' wall and the sheets, under the sidebar and the top bar; the top
// one also carries `.front`, a class change the native views of the tools' dock watch (tools/native-pane.ts) to know when something
// comes over them.
/** `--z-window` of tokens.css (styles/layers.test.ts checks that they agree). */
const BASE = 11;
/** Back to front. */
const order: HTMLElement[] = [];

function paint(): void {
  order.forEach((l, i) => {
    l.style.zIndex = String(BASE + i);
    l.classList.toggle('front', i === order.length - 1);
  });
}

/** Joins `el` to the windows that stack, over those already there (the page's order until now); returns what brings it to the front,
 *  which says whether it was behind another. */
export function stacked(el: HTMLElement): () => boolean {
  order.push(el);
  paint();
  const front = (): boolean => {
    if (order.at(-1) === el) return false;
    order.splice(order.indexOf(el), 1);
    order.push(el);
    paint();
    return true;
  };
  // Captured: a press inside it raises it before anything inside handles the press (a drag by its head, a click in its terminal).
  el.addEventListener('pointerdown', front, true);
  el.addEventListener('focusin', front);
  return front;
}
