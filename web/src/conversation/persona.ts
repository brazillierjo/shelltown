// "Customize the agent" (issue #2): role, appearance and desk objects, in a panel over the conversation.
// Each gesture goes straight to the engine (`session.customize`), which stores the choice with the session: the page keeps nothing.
import type { AgentLook, DeskItem, Session } from '../../../shared/protocol/protocol.d.ts';
import type { ConversationContext } from '../core/appcontext.ts';
import { h } from '../core/dom.ts';
import { t, type Key } from '../core/i18n.ts';
import { ACCESSORIES, DESK_ITEMS, DESK_MAX, deskDraw, lookFor, lookFromArray, ROLE_MAX, ROLE_PRESETS, STYLES, toggleDesk } from '../sim/persona.ts';
import { pixelGlyph as glyph, type PixelGlyphName as GlyphName } from '../ui/pixel-glyphs.ts';
import { refocusKey } from './persona-focus-model.ts';


interface Deps {
  client: ConversationContext['client'];
  ctx: Pick<ConversationContext, 'portrait' | 'palette'>;
  session(): Session | undefined;
  notice(text: string): void;
}

export interface PersonaPanel {
  button: HTMLButtonElement;
  panel: HTMLElement;
  isOpen(): boolean;
  toggle(): void;
  close(): void;
  /** The session changed (or another one opens): the open panel gets back in order. */
  refresh(s: Session): void;
}

export function createPersonaPanel(deps: Deps): PersonaPanel {
  const button = h('button', { class: 'cw-ibtn', type: 'button', title: t('persona.customize_the_agent'), aria: { label: t('persona.customize_the_agent'), haspopup: 'dialog', expanded: 'false' }, on: { click: () => toggle() } }, glyph('person' satisfies GlyphName, 'gl main'));
  const panel = h('div', { class: 'cw-persona', role: 'dialog', aria: { label: t('persona.customize_the_agent') } });
  panel.hidden = true;
  const preview = deps.ctx.portrait?.() ?? null;
  const previewBox = h('div', { class: 'pz-prev', aria: { hidden: 'true' } });
  if (preview !== null) previewBox.append(preview.canvas);

  let sessionId: string | null = null;
  // `desk` is the person's choice as the protocol says it: null until the first click, and the desk shows the seed's draw (issue #79).
  let role = '', look: AgentLook | null = null, lookChosen = false, desk: DeskItem[] | null = null;
  let timer = 0;
  // Only the fields the person changed go out: an absent field stays as it is in the engine, so a field this panel never touched
  // (a desk chosen elsewhere meanwhile) is not sent back stale.
  const changed = new Set<'role' | 'look' | 'desk'>();

  /** Sends what changed now: on the timer, and before the panel closes or shows another session. */
  function flush(): void {
    window.clearTimeout(timer);
    if (sessionId === null || changed.size === 0) return;
    const params: Record<string, unknown> = { sessionId };
    if (changed.has('role')) params.role = role.trim() === '' ? null : role.trim();
    if (changed.has('look')) params.look = lookChosen ? look : null;
    if (changed.has('desk')) params.desk = desk;
    changed.clear();
    void deps.client.request('session.customize', params).catch(() => deps.notice(t('persona.choice_not_saved')));
  }
  function send(...fields: ('role' | 'look' | 'desk')[]): void {
    for (const f of fields) changed.add(f);
    window.clearTimeout(timer);
    timer = window.setTimeout(flush, 180);
  }
  const redrawPreview = (s: Session): void => { preview?.setSeed(s.appearanceSeed); preview?.setLook(look !== null && lookChosen ? lookArray(look) : null); };
  const lookArray = (l: AgentLook): unknown[] => [l.skin, l.hair, l.style, l.shirt, l.pants, l.accessory === 'none' ? 0 : l.accessory, l.tie];

  const roleInput = h('input', { class: 'pz-role', type: 'text', attrs: { maxlength: String(ROLE_MAX), placeholder: t('persona.architect_debugger'), 'aria-label': t('persona.role'), autocomplete: 'off', spellcheck: 'false' } });
  roleInput.addEventListener('input', () => { role = roleInput.value; send('role'); });
  const presets = h('div', { class: 'pz-chips' });
  const body = h('div', { class: 'pz-body' });
  const resetBtn = h('button', { class: 'btn small ghost', type: 'button', text: t('persona.back_to_the_original'), attrs: { 'data-pz': 'reset:all' }, on: { click: () => {
    role = ''; lookChosen = false; desk = null;
    const s = deps.session(); if (s !== undefined) { look = lookFromArray(lookFor({ appearanceSeed: s.appearanceSeed, persona: null })); fill(s); }
    send('role', 'look', 'desk');
  } } });
  const closeBtn = h('button', { class: 'cw-ibtn', type: 'button', title: t('panel.close'), aria: { label: t('panel.close') }, on: { click: () => close() } }, glyph('close'));
  panel.append(h('div', { class: 'pz-head' }, previewBox, h('b', { text: t('persona.customize_the_agent') }), closeBtn), body);

  function section(label: string, ...kids: HTMLElement[]): HTMLElement { return h('div', { class: 'pz-sec' }, h('div', { class: 'pz-lab', text: label }), ...kids); }
  /** `key`: `group:value`, so that the focus finds the same control once the choices are drawn again (persona-focus-model.ts). */
  function chip(key: string, text: string, on: boolean, click: () => void, disabled = false): HTMLButtonElement {
    const b = h('button', { class: `pz-chip${on ? ' on' : ''}`, type: 'button', text, aria: { pressed: String(on) }, attrs: { 'data-pz': key }, on: { click } });
    b.disabled = disabled;
    return b;
  }
  function swatches(group: string, colors: readonly string[], current: number, pick: (i: number) => void, names: string, none = false): HTMLElement {
    const row = h('div', { class: 'pz-sw', role: 'radiogroup', aria: { label: names } });
    if (none) row.append(h('button', { class: `pz-dot none${current === 0 ? ' on' : ''}`, type: 'button', role: 'radio', title: t('persona.none'), aria: { checked: String(current === 0), label: t('persona.none') }, attrs: { 'data-pz': `${group}:0` }, on: { click: () => pick(0) } }));
    colors.forEach((c, i) => {
      const idx = none ? i + 1 : i;
      const b = h('button', { class: `pz-dot${current === idx ? ' on' : ''}`, type: 'button', role: 'radio', aria: { checked: String(current === idx), label: `${names} ${idx + (none ? 0 : 1)}` }, attrs: { 'data-pz': `${group}:${idx}` }, on: { click: () => pick(idx) } });
      b.style.background = c;
      row.append(b);
    });
    return row;
  }

  function fill(s: Session): void {
    // The control that has the focus is drawn again: the focus follows it.
    const active = document.activeElement;
    const had = active instanceof HTMLElement && body.contains(active) ? (active.dataset.pz ?? null) : null;
    const pal = deps.ctx.palette?.() ?? null;
    const cur = look ?? lookFromArray(lookFor({ appearanceSeed: s.appearanceSeed, persona: null }));
    const shown = desk ?? deskDraw(s.appearanceSeed);
    look = cur;
    const edit = (patch: Partial<AgentLook>): void => { look = { ...(look as AgentLook), ...patch }; lookChosen = true; fill(s); send('look'); };
    roleInput.value = role;
    presets.replaceChildren(...ROLE_PRESETS.map((id) => [id, t(`persona.role.${id}` as Key)] as const).map(([id, p]) => chip(`role:${id}`, p, role === p, () => { role = role === p ? '' : p; roleInput.value = role; fill(s); send('role'); })));
    const nodes: HTMLElement[] = [
      section(t('persona.role'), roleInput, presets),
      section(t('persona.hairstyle'), h('div', { class: 'pz-chips' }, ...STYLES.map((st) => chip(`style:${st}`, t(`persona.style.${st}` as Key), cur.style === st, () => edit({ style: st }))))),
    ];
    if (pal !== null) {
      nodes.push(
        section(t('persona.skin'), swatches('skin', pal.skins, cur.skin, (i) => edit({ skin: i }), t('persona.skin'))),
        section(t('persona.hair'), swatches('hair', pal.hairs, cur.hair, (i) => edit({ hair: i }), t('persona.hair'))),
        section(t('persona.top'), swatches('shirt', pal.shirts, cur.shirt, (i) => edit({ shirt: i }), t('persona.top'))),
        section(t('persona.trousers'), swatches('pants', pal.pants, cur.pants, (i) => edit({ pants: i }), t('persona.trousers'))),
        section(cur.style === 'cap' ? t('persona.cap') : t('persona.tie'), swatches('tie', pal.shirts.slice(1), cur.tie, (i) => edit({ tie: i }), t('persona.colour'), true)),
      );
    }
    nodes.push(
      section(t('persona.accessory'), h('div', { class: 'pz-chips' }, ...ACCESSORIES.map((a) => chip(`acc:${a}`, t(`persona.acc.${a}` as Key), cur.accessory === a, () => edit({ accessory: a }))))),
      section(`${t('persona.desk')} · ${shown.length}/${DESK_MAX}`, h('div', { class: 'pz-chips' }, ...DESK_ITEMS.map((d) => chip(`desk:${d}`, t(`persona.item.${d}` as Key), shown.includes(d), () => { desk = toggleDesk(shown, d); fill(s); send('desk'); }, !shown.includes(d) && shown.length >= DESK_MAX)))),
      h('div', { class: 'pz-foot' }, resetBtn),
    );
    body.replaceChildren(...nodes);
    const controls = [...body.querySelectorAll<HTMLButtonElement>('[data-pz]')];
    const next = refocusKey(had, controls.map((c) => ({ key: c.dataset.pz ?? '', disabled: c.disabled })));
    if (next !== null) controls.find((c) => c.dataset.pz === next)?.focus({ preventScroll: true });
    redrawPreview(s);
  }

  function load(s: Session): void {
    flush();
    sessionId = s.id;
    role = s.persona?.role ?? '';
    lookChosen = s.persona?.look != null;
    look = s.persona?.look ?? null;
    desk = s.persona?.desk ?? null;
    fill(s);
  }
  function close(): void {
    if (panel.hidden) return;
    flush();
    panel.hidden = true;
    preview?.stop();
    button.classList.remove('on');
    button.setAttribute('aria-expanded', 'false');
  }
  function toggle(): void {
    if (!panel.hidden) { close(); return; }
    const s = deps.session();
    if (s === undefined) return;
    load(s);
    panel.hidden = false;
    preview?.start();
    button.classList.add('on');
    button.setAttribute('aria-expanded', 'true');
    roleInput.focus();
  }
  return {
    button, panel,
    isOpen: () => !panel.hidden,
    toggle, close,
    refresh(s) {
      if (panel.hidden) return;
      if (sessionId !== s.id) { load(s); return; }
      redrawPreview(s);
    },
  };
}
