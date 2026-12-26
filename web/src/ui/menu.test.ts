// Logic only: the browser's own focus move on a press cannot run here, so the test checks that the menu prevents it.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { bindMenu } from './menu.ts';

/** What `bindMenu` touches of an element. */
class Fake extends EventTarget {
  hidden = false;
  offsetWidth = 0;
  readonly classList = { add: (): void => undefined, remove: (): void => undefined };
  setAttribute(): void { /* aria state: not read here */ }
  contains(n: unknown): boolean { return n === this; }
  focus(): void { /* nothing to move in a test */ }
}

beforeEach(() => { vi.stubGlobal('window', new EventTarget()); });
afterEach(() => { vi.unstubAllGlobals(); });

describe('menu', () => {
  it('a press inside it keeps the focus where it is: WebKit would move it to the panel around, and the menu closed before the click', () => {
    const button = new Fake(), menu = new Fake();
    const m = bindMenu({ button: button as unknown as HTMLButtonElement, menu: menu as unknown as HTMLElement, rows: () => [] });
    m.open();
    const press = new Event('mousedown', { bubbles: true, cancelable: true });
    menu.dispatchEvent(press);
    expect(press.defaultPrevented).toBe(true);
    expect(m.isOpen()).toBe(true);
  });
  it('closes when the focus really leaves it', () => {
    const button = new Fake(), menu = new Fake(), elsewhere = new Fake();
    const m = bindMenu({ button: button as unknown as HTMLButtonElement, menu: menu as unknown as HTMLElement, rows: () => [] });
    m.open();
    const out = Object.assign(new Event('focusout'), { relatedTarget: elsewhere });
    menu.dispatchEvent(out);
    expect(m.isOpen()).toBe(false);
  });
});
