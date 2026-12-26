// Deliverables of a session, isolated-frame side: the list of the files the session produced and the Claude artifacts it
// published, then one at a time with its versions, a preview, "Open" / "Show in Finder" (an artifact: "Open in browser"), and
// the box that asks the agent for a change.
// Everything from the transcript is text: set through `textContent`, or rendered by the inert Markdown tree (no HTML, no active
// link). JSON, HTML and SVG are shown as source, never run; an artifact's link is plain text, its page is never shown here. The
// frame decides nothing: it shows what the page gives it and says which deliverable, which version and which words to send.
import type { Deliverable, DeliverableVersion } from '../../../shared/protocol/protocol.d.ts';
import { baseName, comparable, dirName, displayName, isArtifactUrl, latest, lineDiff, openRights, parseCsv, previewOf } from './deliverables-model.ts';
import { cleanComment } from './review-model.ts';
import { button, composeBox, node, when } from './frame-dom.ts';
import type { FromFrame, ToFrame } from './frame-protocol.ts';
import { markdownToVNodes } from './markdown.ts';
import { neutralize, safeImageUrl } from './safe.ts';
import type { Strings } from './strings.ts';
import { patch } from './vdom.ts';
import { el } from './vnode.ts';

export interface DeliverablesView {
  /** The list or the open file, to put under the top bar. */
  render(): HTMLElement;
  reset(m: Extract<ToFrame, { type: 'dv-reset' }>): void;
  sent(m: Extract<ToFrame, { type: 'dv-sent' }>): void;
  opened(m: Extract<ToFrame, { type: 'dv-opened' }>): void;
  /** The bytes of an image deliverable, read from the disk by the engine (or why not). */
  image(m: Extract<ToFrame, { type: 'dv-image' }>): void;
  count(): number;
  /** Escape: one level up (the file, then the list). True when it was used. */
  back(): boolean;
}

export function mountDeliverables(S: Strings, send: (m: FromFrame) => void, redraw: () => void): DeliverablesView {
  let items: Deliverable[] = [], omitted = 0, partial = false, loading = true, error: string | null = null;
  let canSend = { allowed: false, reason: null as string | null };
  let open: string | null = null; // id of the deliverable shown, null = the list
  let version: number | null = null; // `n` of the version shown
  let compare = false; // the changes since the version before, instead of the text
  let draft = '', sending = false, sendNote: { ok: boolean; text: string } | null = null;
  let openNote: { ok: boolean; text: string } | null = null;
  /** Images asked for, by deliverable, for its latest version `n`: a `blob:` address created here, or why there is none. */
  type ImageState = { n: number } & ({ state: 'loading' } | { state: 'ok'; url: string } | { state: 'failed'; note: string });
  const images = new Map<string, ImageState>();
  const forget = (id: string): void => { const e = images.get(id); if (e?.state === 'ok') URL.revokeObjectURL(e.url); images.delete(id); };

  const current = (): Deliverable | undefined => (open === null ? undefined : items.find((d) => d.id === open));
  const shownVersion = (d: Deliverable): DeliverableVersion => d.versions.find((v) => v.n === version) ?? latest(d);

  const KIND = { document: 'dvKindDocument', web: 'dvKindWeb', image: 'dvKindImage', artifact: 'dvKindArtifact' } as const;
  const HOW = { create: 'dvCreated', rewrite: 'dvRewritten', edit: 'dvEdited' } as const;
  const PUBLISHED = { create: 'dvPublished', rewrite: 'dvRepublished', edit: 'dvRepublished' } as const;
  const how = (d: Deliverable, v: DeliverableVersion): string => S[(d.kind === 'artifact' ? PUBLISHED : HOW)[v.how]];
  /** The name as text: the folder dimmed and the file name, or the title of an artifact. */
  const nameParts = (d: Deliverable): HTMLElement[] => d.path === null
    ? [node('span', 'dv-base dv-title', neutralize(displayName(d, S.dvKindArtifact)))]
    : [node('span', 'dv-dir', neutralize(dirName(d.path.display))), node('span', 'dv-base', neutralize(baseName(d.path.display)))];
  /** The format pill, for a file. */
  const formatPill = (d: Deliverable): HTMLElement[] => (d.format === '' ? [] : [node('span', 'dv-fmt', neutralize(d.format))]);

  function show(d: Deliverable, n: number | null): void {
    open = d.id; version = n ?? latest(d).n; compare = false;
    draft = ''; sendNote = null; openNote = null;
    redraw();
  }

  // ---- The list.
  function list(): HTMLElement {
    const wrap = node('div', 'rv-list');
    if (loading) { wrap.append(node('div', 'rv-empty', S.dvLoading)); return wrap; }
    if (error !== null) { wrap.append(node('div', 'rv-empty bad', error)); return wrap; }
    if (items.length === 0) { wrap.append(node('div', 'rv-empty', S.dvNone)); wrap.append(node('div', 'rv-note', S.dvCaveat)); return wrap; }
    for (const d of items) {
      const row = button('rv-file dv-row', '', () => show(d, null));
      const kind = node('span', `dv-kind k-${d.kind}`, S[KIND[d.kind]]);
      const name = node('span', 'rv-fname');
      name.append(...nameParts(d));
      row.append(kind, name, ...formatPill(d));
      const total = d.versions.length + d.versionsOmitted;
      // One version is the usual case: the count is said only when there are several.
      if (total > 1) row.append(node('span', 'rv-edits', S.n('dvVersions', total)));
      row.append(node('span', 'rv-edits dv-when', when(d.lastAt)));
      wrap.append(row);
    }
    if (omitted > 0) wrap.append(node('div', 'rv-note', S.n('dvOmitted', omitted)));
    if (partial) wrap.append(node('div', 'rv-note', S.rvPartial));
    return wrap;
  }

  // ---- The preview of one version.
  function table(text: string): HTMLElement {
    const t = parseCsv(text);
    const wrap = node('div', 'dv-tablewrap');
    const tb = node('table', 'dv-table');
    t.rows.forEach((cells, i) => {
      const tr = document.createElement('tr');
      for (const c of cells) tr.append(node(i === 0 ? 'th' : 'td', '', neutralize(c)));
      tb.append(tr);
    });
    wrap.append(tb);
    if (t.rowsCut || t.colsCut) wrap.append(node('div', 'rv-note', S.dvTableCut));
    return wrap;
  }

  /** An image (never SVG) as it is on the disk now: only the latest version is there. */
  function imagePreview(d: Deliverable, v: DeliverableVersion): HTMLElement {
    const box = node('div', 'dv-preview');
    if (v.n !== latest(d).n) { box.append(node('div', 'dv-nopreview', S.dvImageOlder)); return box; }
    const n = latest(d).n;
    let st = images.get(d.id);
    if (st?.n !== n) { forget(d.id); st = { n, state: 'loading' }; images.set(d.id, st); send({ type: 'dv-image', id: d.id, n }); }
    if (st.state === 'loading') box.append(node('div', 'dv-nopreview', S.dvImageLoading));
    else if (st.state === 'failed') box.append(node('div', 'dv-nopreview', st.note));
    else {
      const img = node('img', 'dv-img');
      img.alt = neutralize(baseName(displayName(d, '')));
      img.setAttribute('src', st.url);
      box.append(img, node('div', 'rv-note', S.dvImageNow));
    }
    return box;
  }

  /** The lines that changed since the version before (both texts whole, from the transcript). */
  function changes(d: Deliverable, prev: DeliverableVersion, v: DeliverableVersion): HTMLElement {
    const box = node('div', 'dv-preview');
    const rows = lineDiff(prev.text ?? '', v.text ?? '');
    if (rows === null) { box.append(node('div', 'dv-nopreview', S.dvDiffTooLong)); return box; }
    if (!rows.some((r) => r.kind === 'add' || r.kind === 'del')) { box.append(node('div', 'dv-nopreview', S.dvDiffSame)); return box; }
    const body = node('div', 'rv-diff dv-diff');
    body.setAttribute('aria-label', S.n('dvCompareWith', prev.n + d.versionsOmitted, { n: prev.n + d.versionsOmitted }));
    for (const r of rows) {
      if (r.kind === 'gap') { body.append(node('div', 'dl hunk', S.n('dvDiffGap', r.lines, { n: r.lines }))); continue; }
      const row = node('div', `dl dv-dl ${r.kind}`);
      row.append(node('span', 'sg', r.kind === 'add' ? '+' : r.kind === 'del' ? '−' : ''), node('span', 'lt', r.text === '' ? ' ' : neutralize(r.text)));
      body.append(row);
    }
    box.append(body);
    return box;
  }

  /** An artifact is a live page with its own scripts: never shown here. Its link, as text, says where "Open in browser" goes. */
  function artifactPreview(d: Deliverable): HTMLElement {
    const box = node('div', 'dv-preview');
    box.append(node('div', 'dv-nopreview', S.dvArtifactNote));
    const url = d.artifact?.url ?? '';
    if (isArtifactUrl(url)) box.append(node('div', 'dv-link', url));
    return box;
  }

  function preview(d: Deliverable, v: DeliverableVersion): HTMLElement {
    if (d.kind === 'artifact') return artifactPreview(d);
    // The engine reads PNG, JPEG, GIF and WebP from the disk and says why not for anything else. Never SVG: text that can carry scripts.
    if (d.kind === 'image' && d.format !== 'svg') return imagePreview(d, v);
    const box = node('div', 'dv-preview');
    const p = previewOf(d, v);
    if (p.mode === 'none') {
      const why = p.why === 'binary' ? S.dvNoPreview : p.why === 'edit' ? S.dvEditNote : p.why === 'budget' ? S.dvBudget : S.dvNoContent;
      box.append(node('div', 'dv-nopreview', why));
      return box;
    }
    const text = v.text ?? '';
    if (p.mode === 'markdown') {
      const md = node('div', 'md dv-md');
      patch(md, markdownToVNodes(text, {
        code: (_lang, body) => el('pre', 'dv-pre', el('code', undefined, body)),
        words: { blockedImage: S.imgBlockedRemote },
      }));
      box.append(md);
    } else if (p.mode === 'table') box.append(table(text));
    else {
      box.append(node('pre', 'dv-pre', neutralize(text)));
      if (p.mode === 'source') box.append(node('div', 'rv-note', S.dvSourceNote));
    }
    if (p.cut) box.append(node('div', 'rv-note', S.dvCutNote));
    return box;
  }

  // ---- One file.
  function versionsBar(d: Deliverable, v: DeliverableVersion): HTMLElement {
    const bar = node('div', 'dv-versions');
    bar.setAttribute('role', 'group');
    bar.setAttribute('aria-label', S.dvVersionsLabel);
    const newest = latest(d).n;
    for (const x of [...d.versions].reverse()) {
      const label = `${S.dvVersion} ${x.n + d.versionsOmitted}`;
      const b = button('dv-ver', '', () => { version = x.n; compare = false; openNote = null; redraw(); });
      b.setAttribute('aria-pressed', String(x.n === v.n));
      b.title = `${how(d, x)} · ${when(x.at)}`;
      b.append(node('span', 'dv-vn', label));
      if (x.n === newest) b.append(node('span', 'dv-latest', S.dvLatest));
      bar.append(b);
    }
    if (d.versionsOmitted > 0) bar.append(node('span', 'rv-note', S.n('dvOlder', d.versionsOmitted)));
    return bar;
  }

  function actions(d: Deliverable): HTMLElement {
    const rights = openRights(d);
    const bar = node('div', 'dv-actions');
    const openLabel = d.kind === 'artifact' ? S.dvOpenBrowser : S.dvOpen;
    if (rights.open) bar.append(button('rv-cancel', openLabel, () => send({ type: 'dv-open', id: d.id, action: 'open' })));
    if (rights.reveal) bar.append(button('rv-cancel', S.dvReveal, () => send({ type: 'dv-open', id: d.id, action: 'reveal' })));
    const why = rights.why === 'outside' ? S.dvOutside : rights.why === 'unsafe' ? S.dvUnsafe : rights.why === 'link' ? S.dvArtifactClosed : null;
    if (why !== null) bar.append(node('span', 'rv-note', why));
    if (openNote !== null) bar.append(node('span', `rv-note ${openNote.ok ? 'ok' : 'bad'}`, openNote.text));
    bar.setAttribute('role', 'status');
    return bar;
  }

  function ask(d: Deliverable, v: DeliverableVersion): HTMLElement {
    const box = node('div', 'rv-compose');
    if (sendNote?.ok === true) {
      box.classList.add('rv-done');
      box.append(node('span', 'rv-sentmsg', sendNote.text), button('rv-send', S.rvBackToChat, () => send({ type: 'review-back' })));
      return box;
    }
    const older = v.n !== latest(d).n;
    box.append(node('div', 'rv-where', `${neutralize(displayName(d, S.dvKindArtifact))} · ${S.dvVersion} ${v.n + d.versionsOmitted}${older ? '' : ` · ${S.dvLatest}`}`));
    if (older) box.append(node('div', 'rv-note', S.dvOlderAsk));
    box.append(...composeBox({
      placeholder: d.kind === 'artifact' ? S.dvArtifactPlaceholder : S.dvPlaceholder, send: S.dvSend, sending: S.rvSending, value: draft, rows: 2, isSending: sending, allowed: canSend.allowed,
      onInput: (v) => { draft = v; }, onSend: submit,
    }).children);
    if (!canSend.allowed) box.append(node('div', 'rv-note bad', canSend.reason ?? S.rvCannotSend));
    else if (sendNote !== null) box.append(node('div', 'rv-note bad', sendNote.text));
    return box;
  }

  function submit(): void {
    const d = current();
    if (d === undefined || version === null || !canSend.allowed || sending || cleanComment(draft) === null) return;
    sending = true; sendNote = null;
    send({ type: 'dv-ask', id: d.id, version, comment: draft });
    redraw();
  }

  function file(d: Deliverable): HTMLElement {
    const v = shownVersion(d);
    const wrap = node('div', 'rv-file-view');
    const head = node('div', 'rv-fhead');
    head.append(button('rv-up', `‹ ${S.dvAll}`, () => { open = null; version = null; redraw(); }));
    const nameEl = node('span', 'rv-fname');
    nameEl.append(...nameParts(d));
    head.append(nameEl, ...formatPill(d));
    const at = items.findIndex((x) => x.id === d.id);
    const nav = node('span', 'rv-nav');
    const go = (delta: number): void => { const n = items[at + delta]; if (n !== undefined) show(n, null); };
    const prev = button('rv-step', '‹', () => go(-1)), next = button('rv-step', '›', () => go(1));
    prev.title = prev.ariaLabel = S.dvPrev;
    next.title = next.ariaLabel = S.dvNext;
    prev.disabled = at <= 0; next.disabled = at >= items.length - 1;
    nav.append(prev, node('span', 'rv-pos', `${at + 1} / ${items.length}`), next);
    head.append(nav);
    const scroll = node('div', 'rv-scroll');
    scroll.append(versionsBar(d, v));
    const meta = node('div', 'rv-note dv-meta', `${S[KIND[d.kind]]} · ${how(d, v)} · ${when(v.at)}`);
    const before = comparable(d, v);
    if (before !== null) {
      const label = compare ? S.dvShowText : S.n('dvCompareWith', before.n + d.versionsOmitted, { n: before.n + d.versionsOmitted });
      const toggle = button('rv-cancel dv-compare', label, () => { compare = !compare; redraw(); });
      toggle.setAttribute('aria-pressed', String(compare));
      meta.append(toggle);
    }
    scroll.append(meta, compare && before !== null ? changes(d, before, v) : preview(d, v), actions(d));
    const slot = node('div', 'rv-compose-slot');
    slot.append(ask(d, v));
    wrap.append(head, scroll, slot);
    return wrap;
  }

  return {
    render() {
      const d = current();
      if (open !== null && d === undefined) { open = null; version = null; }
      return d === undefined ? list() : file(d);
    },
    reset(m) {
      items = m.items; omitted = m.omitted; partial = m.partial; loading = m.loading; error = m.error; canSend = m.send;
      // The image of a deliverable gone, or of a version that is no longer the latest, is let go.
      for (const [id, e] of images) { const d = items.find((x) => x.id === id); if (d === undefined || latest(d).n !== e.n) forget(id); }
      const sel = m.select === null ? undefined : items.find((d) => d.id === m.select);
      if (sel !== undefined) { open = sel.id; version = latest(sel).n; draft = ''; sendNote = null; openNote = null; }
      const d = current();
      if (d === undefined) { open = null; version = null; }
      else if (!d.versions.some((v) => v.n === version)) version = latest(d).n;
      redraw();
    },
    sent(m) {
      sending = false;
      sendNote = m.ok ? { ok: true, text: S.dvSent } : { ok: false, text: m.note ?? S.dvSendFailed };
      if (m.ok) draft = '';
      redraw();
    },
    opened(m) {
      openNote = { ok: m.ok, text: m.ok ? S.dvOpened : m.note ?? S.dvOpenFailed };
      redraw();
    },
    image(m) {
      // An answer for a version no longer shown (or a deliverable gone) is dropped.
      if (images.get(m.id)?.n !== m.n) return;
      const url = safeImageUrl(m.blob);
      images.set(m.id, url !== null ? { n: m.n, state: 'ok', url } : { n: m.n, state: 'failed', note: m.note ?? S.dvImageFailed });
      redraw();
    },
    count: () => items.length + omitted,
    back() {
      if (open === null) return false;
      open = null; version = null; redraw();
      return true;
    },
  };
}
