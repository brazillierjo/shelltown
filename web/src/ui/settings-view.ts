// Web rendering of the settings rows: the modal of a browser tab and the chat "Customise" panel draw
// the same rows from `describe()` (settings-native.ts), never a list of their own. The native window draws them in AppKit.
import { h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import type { Row, SettingsApi } from './settings-native.ts';

let uidN = 0;

export interface RowsOptions {
  /** After an action (button): the modal closes on "Replay the introduction", for example. */
  onAction?(key: string): void;
}

/** An on/off switch: `toggle` applies the new value and says whether it held (a refusal puts the switch back). */
export function switchButton(on: boolean, aria: Record<string, string>, toggle: (on: boolean) => Promise<boolean>): HTMLButtonElement {
  const b = h('button', { class: 'btn small sv-sw', type: 'button', role: 'switch', aria });
  const paint = (v: boolean): void => { on = v; b.textContent = v ? t('set.on') : t('set.off'); b.classList.toggle('on', v); b.setAttribute('aria-checked', String(v)); };
  paint(on);
  b.addEventListener('click', () => { const v = !on; paint(v); void toggle(v).then((ok) => { if (!ok) paint(!v); }); });
  return b;
}

/** The rows of a panel, each with its key (`data-key`), its label and its help. A change applies immediately. */
export function renderRows(rows: Row[], api: SettingsApi, opts: RowsOptions = {}): HTMLElement[] {
  return rows.map((row) => {
    if (row.kind === 'section') {
      // Not an h3: a dialog's own headings (`.mdl-body h3`) would restyle it.
      const heading = h('div', { class: 'sv-sec', role: 'heading', text: row.label, aria: { level: '3' } });
      heading.dataset.key = row.key;
      return heading;
    }
    const id = `sv-${++uidN}`;
    const label = h('span', { class: 'fl', text: row.label, attrs: { id: `${id}-l` } });
    const help = row.help === undefined ? null : h('p', { class: 'fh', text: row.help, attrs: { id: `${id}-h` } });
    let control: HTMLElement;
    switch (row.kind) {
      case 'switch':
        control = switchButton(row.value, { labelledby: `${id}-l` }, async (on) => (await api.set(row.key, on)).ok);
        break;
      case 'popup': {
        const segmented = row.options.length <= 3 && row.options.every((o) => o.label.length <= 14);
        if (segmented) {
          const group = h('div', { class: 'sv-seg', role: 'radiogroup', aria: { labelledby: `${id}-l` } });
          const buttons = row.options.map((o) => {
            const b = h('button', { class: 'sv-opt', type: 'button', role: 'radio', text: o.label, aria: { checked: String(o.value === row.value) } });
            b.dataset.value = o.value;
            return b;
          });
          const mark = (v: string): void => { for (const b of buttons) { const on = b.dataset.value === v; b.setAttribute('aria-checked', String(on)); b.tabIndex = on ? 0 : -1; } };
          mark(row.value);
          for (const b of buttons) b.addEventListener('click', () => { const prev = buttons.find((x) => x.getAttribute('aria-checked') === 'true')?.dataset.value ?? row.value; mark(b.dataset.value ?? row.value); void api.set(row.key, b.dataset.value).then((r) => { if (!r.ok) mark(prev); }); });
          group.addEventListener('keydown', (e) => {
            const i = buttons.findIndex((b) => b === document.activeElement);
            const d = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0;
            if (i < 0 || d === 0) return;
            e.preventDefault();
            const next = buttons[(i + d + buttons.length) % buttons.length];
            next.focus(); next.click();
          });
          group.append(...buttons);
          control = group;
        } else {
          const sel = h('select', { aria: { labelledby: `${id}-l` } });
          for (const o of row.options) { const opt = h('option', { text: o.label }); opt.value = o.value; sel.append(opt); }
          sel.value = row.value;
          sel.addEventListener('change', () => void api.set(row.key, sel.value));
          control = sel;
        }
        break;
      }
      case 'slider': {
        const input = h('input', { type: 'range', aria: { labelledby: `${id}-l` } });
        input.min = String(row.min); input.max = String(row.max); input.step = String(row.step); input.value = String(row.value);
        input.addEventListener('change', () => void api.set(row.key, Number(input.value)));
        control = input;
        break;
      }
      case 'info':
        control = h('span', { class: 'sv-info', text: row.value });
        break;
      case 'field': {
        const input = h('input', { type: row.secure === true ? 'password' : 'text', aria: { labelledby: `${id}-l` }, attrs: { placeholder: row.placeholder, maxlength: '1024', autocomplete: 'off', spellcheck: 'false' } });
        input.value = row.value;
        input.addEventListener('change', () => { void api.set(row.key, input.value).then(() => { if (row.key.endsWith('.path') || row.key === 'setup.dir.add') input.value = ''; }); });
        control = input;
        break;
      }
      case 'button': {
        const b = h('button', { class: 'btn small', type: 'button', text: row.title });
        b.addEventListener('click', () => { void api.action(row.key).then(() => opts.onAction?.(row.key)); });
        control = b;
        break;
      }
    }
    if (help !== null) control.setAttribute('aria-describedby', `${id}-h`);
    const el = h('div', { class: 'sv-row' }, h('div', { class: 'sv-line' }, label, control), help);
    el.dataset.key = row.key;
    return el;
  });
}
