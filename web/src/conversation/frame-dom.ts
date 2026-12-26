// DOM helpers shared by the views that run inside the isolated frame. Frame side only: no page module is imported here.
import { cleanComment, MAX_COMMENT_CHARS } from './review-model.ts';

/** An element with a class and, optionally, text (always set through `textContent`). */
export function node<K extends keyof HTMLElementTagNameMap>(tag: K, cls: string, text?: string): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

export function button(cls: string, text: string, onClick: () => void): HTMLButtonElement {
  const b = node('button', cls, text);
  b.type = 'button';
  b.addEventListener('click', onClick);
  return b;
}

/** A date and time in the language of the app (the frame sets it on its document at init), not the language of the system. */
export function when(at: number): string {
  try { return new Date(at).toLocaleString(document.documentElement.lang || 'en', { dateStyle: 'medium', timeStyle: 'short' }); } catch { return new Date(at).toISOString().slice(0, 16); }
}

export interface ComposeOptions {
  placeholder: string;
  send: string;
  sending: string;
  /** Text of the box, kept by the caller across redraws. */
  value: string;
  rows: number;
  isSending: boolean;
  /** The person may send at all (the session accepts messages). */
  allowed: boolean;
  onInput(value: string): void;
  onSend(): void;
  /** A Cancel button next to Send, and what Escape does; without it Escape leaves the box. */
  cancel?: { label: string; run: () => void };
}

/**
 * The comment box of the review, the deliverables and the pull requests: a textarea, Cmd/Ctrl+Enter to send, Escape, a row with
 * Cancel and Send, focus when nothing else has it, and Send disabled while the comment says nothing (`cleanComment`).
 */
export function composeBox(o: ComposeOptions): HTMLElement {
  const box = node('div', 'rv-compose');
  const ta = node('textarea', 'rv-text');
  ta.placeholder = o.placeholder;
  ta.setAttribute('aria-label', o.placeholder);
  ta.maxLength = MAX_COMMENT_CHARS;
  ta.rows = o.rows;
  ta.value = o.value;
  ta.disabled = !o.allowed || o.isSending;
  const go = button('rv-send', o.isSending ? o.sending : o.send, () => { if (!go.disabled) o.onSend(); });
  const sync = (): void => { o.onInput(ta.value); go.disabled = !o.allowed || o.isSending || cleanComment(ta.value) === null; };
  ta.addEventListener('input', sync);
  ta.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) { e.preventDefault(); if (!go.disabled) o.onSend(); }
    else if (e.key === 'Escape') { e.stopPropagation(); if (o.cancel !== undefined) o.cancel.run(); else ta.blur(); }
  });
  sync();
  const row = node('div', 'rv-actions');
  if (o.cancel !== undefined) row.append(button('rv-cancel', o.cancel.label, o.cancel.run));
  row.append(go);
  box.append(ta, row);
  queueMicrotask(() => { if (o.allowed && !o.isSending && document.activeElement === document.body) ta.focus(); });
  return box;
}
