// Interface windows: new session and discussion, settings (sound, language, quality, demo mode, capabilities),
// first launch, engine state, empty screen. Everything goes through the protocol client: no invented data.
// When the engine answers "not available", the window says so: it never simulates a creation.
import { releases, runsOf } from '../core/release-notes.ts';
import type { AppEvents, SettingsPaneId } from '../core/appcontext.ts';
import type { Bus } from '../core/bus.ts';
import type { Client, Project } from '../core/client.ts';
import { errorCode } from '../conversation/send.ts';
import { clear, fillSelect, h } from '../core/dom.ts';
import { getLang, t, tn } from '../core/i18n.ts';
import type { CapabilityItem, SetupInfo } from '../../../shared/protocol/protocol.d.ts';
import { AGENTS, aiLabel, type Ai } from '../core/ai.ts';
import { CLAUDE_MODEL_CHOICES, CLAUDE_MODEL_IDS, NO_CLAUDE_DEFAULTS, claudeModelLabel, ownChoice, type ClaudeDefaults } from '../core/claude-models.ts';
import { openNativeSettings, sendFeedback } from '../core/host.ts';
import { glyph } from './glyphs.ts';
import { buildFeedback } from './feedback.ts';
import { buildHandover } from './handover.ts';
import { NO_CODEX_MODELS, codexEffortOptions, codexEffortValue, codexModelOptions, codexModelValue, type CodexModels } from './handover-model.ts';
import { prefs, type LastNew } from '../core/prefs.ts';
import { focusSettingsPane, settingsApi } from './settings-native.ts';
import { renderRows } from './settings-view.ts';
import { buildSeasons } from './seasons.ts';
import { dismiss } from './slide.ts';
import type { PixelWorld as World } from '../pixel/world.ts';
import { agentsParam, turnsParam } from './meeting-model.ts';
import { CAUTIOUS, CLAUDE_MODES, CODEX_PRESETS, modeLabel, codexPreset, startMode } from './modes-model.ts';

/** A question before an action: its title, one line on what it does, and the two buttons (the action named, in brass). */
export interface Confirm { title: string; text: string; cancel: string; action: string }

/** `slots`: where this module places "New session" (the command bar) and "Settings" (the corner's "More" menu). `tryDemo`: starts
 *  the demo and its guided tour (`always`: even when the tour was seen). */
export interface PanelDeps { root: HTMLElement; slots: { primary: HTMLElement; tuck(btn: HTMLButtonElement, name: string): void }; client: Client; world: World; events: Bus<AppEvents>; tryDemo(always: boolean): void }

import { offeredProjects, reasonText, uid } from '../core/util.ts';
import { afterFailure, awaitGesture, canCreate, cliMissing, folderAfter, NO_FOLDER, remembered, failureOf, gestureOutcome, isAwaited, missedAnswer, pickedFolder, startFlow, worktreeOffer, type CliState, type CreateFlow, type Failure } from './new-session-model.ts';


export function mountPanels(deps: PanelDeps): { closeModal(): boolean; confirm(q: Confirm): Promise<boolean>; openSettings(): void; openNew(projectId?: string): void; openHandover(sessionId: string, append?: string): void; openFeedback(sessionId: string): void; startDemo(scenario?: string): Promise<boolean>; demoFailed(): void; showOnboarding(): void; dismissOnboarding(): void; openWhatsNew(): void; openSeasons(): void; announceVersion(): void } {
  const { root, slots, client, world, events } = deps;

  // --- Generic modal window.
  /** `opener`: what had the focus when the first of a chain of dialogs opened (one replacing another keeps it); it gets it back. */
  let current: { el: HTMLElement; close: () => void; back?: () => boolean; opener: HTMLElement | null } | null = null;
  const focused = (): HTMLElement | null => (document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : null);
  /** A dialog (or the welcome card) takes the place of the one open at once: one shade, never two. Returns the opener it keeps. */
  function replaceCurrent(): HTMLElement | null {
    const was = current;
    const opener = was?.opener ?? focused();
    if (was !== null) { current = null; was.close(); was.el.remove(); }
    return opener;
  }
  /** A dialog's shade leaves. Replaced by another dialog: that one keeps the opener; closed for good: the opener takes the focus back. */
  function release(shade: HTMLElement, opener: HTMLElement | null): void {
    const mine = current?.el === shade;
    if (mine) current = null;
    dismiss(shade, mine ? opener : null);
  }
  /** `back`: closes a layer of the modal's own first (Escape), and says whether there was one. */
  function modal(title: string, body: HTMLElement, opts: { wide?: boolean; onClose?: () => void; back?: () => boolean } = {}): { el: HTMLElement; card: HTMLElement; close: () => void } {
    const opener = replaceCurrent();
    const card = h('div', { class: `mdl-card${opts.wide === true ? ' wide' : ''}`, role: 'dialog', aria: { label: title, modal: 'true' } });
    const head = h('div', { class: 'mdl-head' }, h('div', { class: 'mdl-title', text: title }));
    const shade = h('div', { class: 'mdl' }, card);
    let closed = false;
    const close = (): void => {
      if (closed) return;
      closed = true;
      release(shade, opener);
      opts.onClose?.();
    };
    head.append(h('button', { class: 'btn icon ghost', type: 'button', title: t('panel.close'), aria: { label: t('panel.close') }, on: { click: close } }, glyph('close')));
    card.append(head, body);
    shade.addEventListener('pointerdown', (e) => { if (e.target === shade) close(); });
    root.append(shade);
    current = { el: shade, close, back: opts.back, opener };
    // The first field of what shows: a tab laid under another one is inert.
    queueMicrotask(() => card.querySelector<HTMLElement>(':is(input, select, textarea, button.primary):not([inert] *)')?.focus());
    return { ...current, card };
  }
  window.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && closeModal()) { e.preventDefault(); e.stopPropagation(); }
  }, true);

  const field = (label: string, control: HTMLElement, hint?: string): HTMLElement =>
    h('label', { class: 'fld' }, h('span', { class: 'fl', text: label }), control, hint === undefined ? null : h('span', { class: 'fh', text: hint }));
  const select = (options: [string, string][], value: string): HTMLSelectElement => {
    const s = h('select', {});
    fillSelect(s, options, value);
    return s;
  };

  // --- Start or leave the demo.
  async function startDemo(scenario = 'tour'): Promise<boolean> {
    try { await client.request('demo.start', { scenario, seed: 42 }); return true; } catch { return false; }
  }
  /** "Try the demo" from a card: the demo starts first; `then` runs (the card leaves, the tour follows) only once it runs. A refusal,
   *  or no engine to ask, says so in one line of the card (`line`), which stays. */
  async function tryDemoFrom(line: HTMLElement, btn: HTMLButtonElement, then: () => void): Promise<void> {
    btn.disabled = true;
    line.hidden = true;
    const ok = client.model.demo?.active === true || await startDemo('tour');
    btn.disabled = false;
    if (!ok) { line.textContent = t('panel.demo_failed'); line.hidden = false; return; }
    then();
  }
  /** One warning line of a card, hidden until something goes wrong. */
  const warnLine = (): HTMLElement => { const p = h('p', { class: 'status warn', role: 'alert' }); p.hidden = true; return p; };
  /** A card's "Try the demo" button: a refusal says so in `line`; `then` runs once the demo runs. */
  const demoButton = (line: HTMLElement, then: () => void): HTMLButtonElement => {
    const demo = h('button', { class: 'btn', type: 'button', text: t('panel.try_the_demo'), on: { click: () => void tryDemoFrom(line, demo, then) } });
    return demo;
  };

  /** Values offered to new sessions (Settings › Claude Code, Codex, Conversations). Absent: the previous behaviour. */
  interface NewDefaults { mode: Record<Ai, string>; worktree: boolean; discussionModel: string; meetingModel: string; maxAgents: number; maxTurns: number; defaultTurns: number; codexOn: boolean; claude: ClaudeDefaults }
  const NO_DEFAULTS: NewDefaults = { mode: { ...CAUTIOUS }, worktree: false, discussionModel: '', meetingModel: '', maxAgents: 4, maxTurns: 24, defaultTurns: 12, codexOn: true, claude: NO_CLAUDE_DEFAULTS };
  async function loadNewDefaults(): Promise<NewDefaults> {
    try {
      const { engine } = await client.request<{ engine: Record<string, unknown> }>('settings.get', {});
      const str = (k: string, d: string, ok: string[]): string => (typeof engine[k] === 'string' && ok.includes(engine[k]) ? engine[k] : d);
      const num = (k: string, d: number, lo: number, hi: number): number => (typeof engine[k] === 'number' && Number.isInteger(engine[k]) && engine[k] >= lo && engine[k] <= hi ? engine[k] : d);
      const models = [...CLAUDE_MODEL_IDS];
      // What Claude Code runs by itself, from its own settings: the pickers name it rather than "default" (issue 113).
      const claude = await client.request<ClaudeDefaults>('claude.defaults', {}).catch(() => NO_CLAUDE_DEFAULTS);
      const maxTurns = num('meetings.maxTurns', 24, 1, 24);
      return {
        mode: { claude: str('defaults.permissionMode', 'auto', [...CLAUDE_MODES]), codex: codexPreset(engine['adapters.codex.approval'], engine['adapters.codex.sandbox']) },
        worktree: engine['defaults.worktree'] === true,
        discussionModel: str('defaults.discussionModel', '', models), meetingModel: str('defaults.meetingModel', '', models),
        maxAgents: num('meetings.maxAgents', 4, 2, 4), maxTurns, defaultTurns: Math.min(num('meetings.defaultTurns', 12, 1, 24), maxTurns),
        codexOn: engine['adapters.codex.enabled'] !== false,
        claude,
      };
    } catch { return NO_DEFAULTS; }
  }

  /** The `session.create` source of a session in a folder, per agent. */
  const FOLDER_SOURCE: Record<Ai, 'claude-spawned' | 'codex'> = { claude: 'claude-spawned', codex: 'codex' };
  /** Each CLI's modes, in its own words: what the dialog's mode list offers for it. */
  const MODES: Record<Ai, readonly string[]> = { claude: CLAUDE_MODES, codex: CODEX_PRESETS };
  const modeOptions = (ai: Ai): [string, string][] => MODES[ai].map((m) => [m, t(modeLabel(m))]);

  // --- New session / new discussion.
  function openNew(projectId?: string): void {
    type Tab = 'session' | 'meeting';
    /** A tab's form, the primary button's label and what it does. `ready`: Create can be pressed. `note`: its own status line.
     *  `folders`: the folder list changed, or the person picked one on the notch. `agents`: what is known of the CLIs changed. */
    interface Pane { el: HTMLElement; label: string; submit(): void; ready(): boolean; note: { text: string; warn: boolean }; folders(): void; agents(): void }
    let tab: Tab = 'session';
    const body = h('div', { class: 'mdl-body mdl-new' });
    const tabs = h('div', { class: 'tabs', role: 'tablist' });
    // The three forms lie on top of each other: the dialog keeps the height of the tallest, so changing tabs never moves the tabs,
    // the close button or the primary button. The forms scroll between them when the window is short.
    const form = h('div', { class: 'form mdl-stack' });
    const status = h('div', { class: 'status', role: 'status' });
    const submit = h('button', { class: 'btn primary', type: 'button' });
    body.append(tabs, form, status, h('div', { class: 'actions' }, submit));
    let panes: (Pane & { tab: Tab; button: HTMLElement })[] = [];
    const demoOn = (): boolean => client.model.demo?.active === true;
    /** A pane's own line under the forms: shown while its tab is. */
    const tell = (p: Pane, text: string, warn: boolean): void => {
      p.note = { text, warn };
      if (panes.find((x) => x.tab === tab) === p) { status.className = warn ? 'status warn' : 'status'; status.textContent = text; }
    };
    const refreshSubmit = (): void => { submit.disabled = panes.find((x) => x.tab === tab)?.ready() !== true; };
    const failureText = (f: Failure): string => ('text' in f ? f.text : t(f.key, f.params));
    /** A new idempotency key: a fresh try at Create. */
    const freshFlow = (): CreateFlow => startFlow(uid());
    // A folder joins the list: only the folder lists change; what was typed and chosen stays. After "Choose another folder…", the
    // folder shown is the one the person picked on the notch, once the notch says so (`picking`: that approval's id), whether it
    // joined the list or was already in it.
    let listed = new Set<string>();
    let picking: string | null = null;
    // What the dialog listens to, for itself and for its forms (theirs go when the forms are built again).
    const offs: (() => void)[] = [];
    let paneOffs: (() => void)[] = [];
    const refolder = (): void => { for (const p of panes) p.folders(); };
    offs.push(client.bus.on('event', (e) => {
      if (e.name === 'project.added' || e.name === 'project.updated') {
        const now = new Set(projects().map((p) => p.id));
        const joined = [...now].some((id) => !listed.has(id));
        listed = now;
        if (joined) refolder();
        return;
      }
      const picked = gestureOutcome(picking, e);
      if (picked === null) return;
      picking = null;
      if (picked.kind === 'confirmed') chosenFolder = pickedFolder(projects()) ?? chosenFolder;
      refolder();
      if (picked.kind === 'failed') for (const p of panes) if (p.tab === 'session') tell(p, t('panel.folder_not_added'), true);
    }), client.bus.on('snapshot', () => {
      // Connected again: a pick whose answer was missed is over (missed events are not replayed).
      if (picking !== null && !client.model.gestures.has(picking)) { picking = null; refolder(); }
    }));
    // The Settings defaults arrive a moment after opening: they only take over if nothing has been entered.
    let defaults = NO_DEFAULTS;
    let touched = false;
    form.addEventListener('input', () => { touched = true; });
    form.addEventListener('change', () => { touched = true; });
    void loadNewDefaults().then((d) => { defaults = d; if (!touched) render(); else { for (const p of panes) p.agents(); refreshSubmit(); } });
    // Which CLIs this Mac has (`setup.get`): an agent that cannot start is said next to its choice, before Create.
    let setup: CliState | null = null;
    const cliState = (): CliState | null => (setup === null ? null : { ...setup, codexOn: defaults.codexOn });
    void client.request<{ setup?: SetupInfo }>('setup.get', {}).then((r) => {
      if (r.setup === undefined) return;
      setup = { claude: r.setup.claude, codex: r.setup.codex, codexOn: true };
      for (const p of panes) p.agents();
      refreshSubmit();
    }).catch(() => undefined);
    const dlg = modal(t('panel.new_session_or_discussion'), body, { wide: true, onClose: () => { for (const off of [...offs, ...paneOffs]) off(); } });
    const { card } = dlg;
    // What most people leave as it is (model, effort, mode, worktree…) waits behind "Options": folded when the dialog opens, then
    // open or closed as last left, the same in every tab. Opening it may make the dialog taller: it grows smoothly, from the height
    // it had.
    let optionsOpen = false;
    const optionsBox = (...children: (HTMLElement | null)[]): HTMLElement => {
      const summary = h('summary', { text: t('panel.options') });
      const box = h('details', { class: 'mdl-more' }, summary, ...children);
      box.open = optionsOpen;
      summary.addEventListener('click', (e) => {
        e.preventDefault();
        const from = card.offsetHeight;
        optionsOpen = !box.open;
        for (const d of form.querySelectorAll<HTMLDetailsElement>('details.mdl-more')) d.open = optionsOpen;
        const to = card.offsetHeight;
        if (from !== to && !world.rig.reduce) card.animate([{ height: `${from}px` }, { height: `${to}px` }], { duration: 200, easing: getComputedStyle(card).getPropertyValue('--ease-out').trim() || 'ease-out' });
      });
      return box;
    };

    const projects = (): Project[] => offeredProjects(client.model.projects.values());
    /** Where a session can start: the person's projects, and the demo's own while it runs (the engine simulates the agent there). */
    const sessionProjects = (): Project[] => [...projects(), ...(demoOn() ? [...client.model.projects.values()].filter((p) => p.kind === 'virtual') : [])];
    const folderOptions = (list: Project[]): [string, string][] => list.map((p) => [p.id, `${p.name}${p.hint !== null ? `  ${p.hint}` : ''}`]);
    /** The folders, after "No folder" (`''`): a discussion in Shelltown's neutral folder. */
    const withNoFolder = (list: Project[]): [string, string][] => [['', t('meeting.no_folder')], ...folderOptions(list)];
    /** The folder chosen in the session form (`''` for none, null until there is one): kept when the forms are built again. */
    let chosenFolder = projectId ?? null;
    // Claude Code's models and efforts (issue 114), the first entry named after what it runs by itself (issue 113).
    const fromSettings = (name: string): string => t('panel.from_claude_settings', { value: name });
    const EFFORT_WORDS: [string, string][] = [['low', t('panel.low_effort')], ['medium', t('panel.medium_effort')], ['high', t('panel.high_effort')], ['xhigh', t('panel.extra_high_effort')], ['max', t('panel.max_effort')]];
    const effortLabel = (e: string): string => EFFORT_WORDS.find(([v]) => v === e)?.[1] ?? e;
    const MODELS = (): [string, string][] => [['', ownChoice(defaults.claude.model, claudeModelLabel, fromSettings, t('panel.default_model'))], ...CLAUDE_MODEL_CHOICES.map(([id, name]): [string, string] => [id, name])];
    const EFFORTS = (): [string, string][] => [['', ownChoice(defaults.claude.effort, effortLabel, fromSettings, t('panel.default_effort'))], ...EFFORT_WORDS];
    // What Codex lists on this Mac (`codex debug models`, through the engine), asked once, when the person first picks Codex.
    let codexModels: CodexModels | null = null;
    let codexAnswer: Promise<CodexModels> | null = null;
    /** Codex's list is there, or `then` runs once it arrives. */
    const withCodexModels = (then: () => void): void => {
      codexAnswer ??= client.request<CodexModels>('codex.models', {}).catch(() => NO_CODEX_MODELS).then((m) => (codexModels = m));
      if (codexModels === null) void codexAnswer.then(then);
    };
    const TABS: [Tab, string][] = [['session', t('panel.session_tab')], ['meeting', t('meeting.tab')]];

    /** Builds the forms again (the defaults arrived before anything was entered), the shown tab kept. */
    function render(): void {
      for (const off of paneOffs) off();
      paneOffs = [];
      clear(tabs); clear(form);
      panes = TABS.map(([k, name]) => {
        const button = h('button', { class: 'tab', type: 'button', role: 'tab', text: name, title: name, on: { click: () => show(k) } });
        const pane = k === 'meeting' ? renderMeeting() : renderSession();
        tabs.append(button); form.append(pane.el);
        return Object.assign(pane, { tab: k, button });
      });
      show(tab);
    }
    /** Shows one tab: the others stay laid out underneath, inert, so that the dialog keeps its height. */
    function show(k: Tab): void {
      tab = k;
      for (const p of panes) {
        const on = p.tab === k;
        p.button.classList.toggle('on', on); p.button.setAttribute('aria-selected', String(on));
        p.el.inert = !on;
        if (on) {
          submit.textContent = p.label;
          // Once Create was pressed the forms are never built again (a request or the notch may be pending on them).
          submit.onclick = () => { touched = true; p.submit(); };
          status.className = p.note.warn ? 'status warn' : 'status'; status.textContent = p.note.text;
        }
      }
      refreshSubmit();
    }
    /** The line next to an agent's choice when its CLI cannot start here (absent, or Codex switched off), else hidden. */
    const cliLine = (): HTMLElement => { const p = h('p', { class: 'status warn' }); p.hidden = true; return p; };
    const paintCli = (line: HTMLElement, ai: Ai): boolean => {
      const missing = cliMissing(ai, cliState(), demoOn());
      line.textContent = missing ? t('panel.cli_absent', { cli: aiLabel(ai) }) : '';
      line.hidden = !missing;
      return missing;
    };

    /** "Session": an agent first, then where it works: one of the person's folders, or none (Shelltown's neutral discussion
     *  folder). Creating it opens its terminal at once: the person types the first message there. */
    function renderSession(): Pane {
      const el = h('div', { class: 'mdl-pane', role: 'tabpanel' });
      const list = sessionProjects();
      // The last choices (issue 132): the CLI, the folder and each CLI's model and effort; an explicit context (the dialog opened
      // from a project) beats the folder, and what no longer exists falls back on the Settings defaults.
      const last = remembered(prefs.lastNew(), AGENTS, list.map((p) => p.id), projectId ?? null, { missing: (a) => cliMissing(a, cliState(), demoOn()) },
        [...CLAUDE_MODEL_IDS], EFFORT_WORDS.map(([v]) => v));
      if (chosenFolder === null && last.folder !== null) chosenFolder = last.folder;
      const start = chosenFolder !== null && (chosenFolder === '' || list.some((p) => p.id === chosenFolder)) ? chosenFolder : list[0]?.id ?? '';
      const ps = select(withNoFolder(list), start);
      chosenFolder = ps.value;
      const getProject = (): Project | null => client.model.projects.get(ps.value) ?? null;
      const model = select(MODELS(), last.claude.model ?? ((ps.value === '' ? defaults.discussionModel : '') || prefs.defaultModel()));
      const permission = select(modeOptions(last.agent), defaults.mode[last.agent]);
      const effort = select(EFFORTS(), last.claude.effort ?? prefs.defaultEffort());
      const modelNote = h('span', { class: 'fh' });
      modelNote.hidden = true;
      const notes = h('input', { type: 'checkbox' }); notes.checked = true;
      const agent = select(AGENTS.map((a) => [a, aiLabel(a)] as [string, string]), last.agent);
      const chosen = (): Ai => agent.value as Ai;
      const agentLine = cliLine();
      const missing = (): boolean => cliMissing(chosen(), cliState(), demoOn());
      const caps = h('details', { class: 'detail' });
      let capTicket = 0;
      const showCaps = (): void => {
        const ticket = ++capTicket;
        void client.request<{ items: CapabilityItem[] }>('capabilities.get', { ...(getProject() === null ? {} : { projectId: getProject()?.id }) }).then((r) => {
          if (ticket !== capTicket || !caps.isConnected) return;
          const items = r.items.filter((i) => i.provider === chosen());
          clear(caps); caps.append(h('summary', { text: t('capabilities.preview') }));
          for (const i of items) caps.append(h('p', { class: 'memnote', text: `${i.name} · ${t(`capabilities.state.${i.state}`)}` }));
          if (items.length === 0) caps.append(h('p', { class: 'memnote', text: t('capabilities.none') }));
          caps.append(h('p', { class: 'memnote', text: t('capabilities.manage') }));
        }).catch(() => { if (ticket === capTicket) caps.textContent = t('capabilities.unavailable'); });
      };
      // What Shelltown passes to the CLI it launches: a model, an effort and a mode from the chosen agent's own list (Claude Code's
      // aliases and modes, what Codex lists and its presets), each agent keeping the choice made for it. The mode starts as
      // `startMode` preselects it (the folder's detail says why when it is held).
      const picked: Record<Ai, { model: string; effort: string; mode: string | null }> = { claude: { model: model.value, effort: effort.value, mode: null }, codex: { model: last.codex.model ?? '', effort: last.codex.effort ?? '', mode: null } };
      // Held, one line says why, and its way out: the repository's approval, on the notch (issue 152). Approved, the folder's
      // detail is filled again and the default comes back.
      const heldText = h('span', {});
      const approveRepo = h('button', { class: 'btn small', type: 'button', text: t('knowledge.approve_root'), on: { click: () => {
        const p = getProject();
        if (p !== null) void client.request('project.requestTrust', { projectId: p.id }).catch(() => tell(pane, t('managed.failed'), true));
      } } });
      const modeHeld = h('div', { class: 'row' }, heldText, approveRepo);
      modeHeld.hidden = true;
      const refillMode = (): void => {
        const ai = chosen();
        const begin = startMode(ai, defaults.mode[ai], getProject()?.repoConfig.state ?? null);
        fillSelect(permission, modeOptions(ai), picked[ai].mode ?? begin.mode);
        heldText.textContent = begin.held && picked[ai].mode === null ? t('panel.mode_held', { mode: t(modeLabel(begin.mode)) }) : '';
        modeHeld.hidden = heldText.textContent === '';
      };
      permission.addEventListener('change', () => { picked[chosen()].mode = permission.value; refillMode(); });
      const refillChoice = (): void => {
        const ai = chosen(), choice = picked[ai];
        const codex = ai === 'codex';
        if (codex) withCodexModels(refillChoice);
        const listed = codex ? codexModels : null;
        // Codex: each model by its name, the one it runs when none is passed preselected, and that model's efforts (issue 104).
        fillSelect(model, codex ? codexModelOptions(listed, t('handover.model_codex_default')) : MODELS(), codex ? codexModelValue(listed, choice.model) : choice.model);
        fillSelect(effort, codex ? codexEffortOptions(listed, model.value, effortLabel, t('handover.effort_default')) : EFFORTS(), codex ? codexEffortValue(listed, model.value, choice.effort) : choice.effort);
        modelNote.textContent = codex && listed?.available === false ? t('handover.models_missing') : '';
        modelNote.hidden = modelNote.textContent === '';
        refillMode();
      };
      model.addEventListener('change', () => { picked[chosen()].model = model.value; refillChoice(); });
      effort.addEventListener('change', () => { picked[chosen()].effort = effort.value; });

      const detail = h('div', { class: 'detail' });
      const worktree = h('input', { type: 'checkbox' });
      const wtNote = h('span', { class: 'fh' });
      const noFolderHint = h('span', { class: 'fh', text: t('panel.no_folder_web_search_and') });
      // What only a folder has (its repository's configuration, the mode, a worktree, its notes) hides without one.
      const modeField = field(t('panel.permission_mode'), permission);
      const wtField = h('label', { class: 'chk' }, worktree, h('span', { text: t('panel.in_a_git_worktree') }), wtNote);
      const notesField = h('label', { class: 'chk' }, notes, h('span', { text: t('knowledge.include') }));
      /** The state of the repository configuration the detail shows. */
      let shownRepo: string | null = null;
      const fill = (): void => {
        clear(detail);
        const none = ps.value === '';
        noFolderHint.hidden = !none;
        for (const x of [modeField, wtField, notesField]) x.hidden = none;
        const p = getProject();
        shownRepo = p?.repoConfig.state ?? null;
        if (p === null) return;
        const rc = p.repoConfig;
        const items: string[] = [];
        if (rc.hooks > 0) items.push(tn('panel.hooks_run_on', rc.hooks));
        if (rc.mcpServers > 0) items.push(tn('panel.mcp_servers_started', rc.mcpServers));
        if (rc.envKeys > 0) items.push(tn('panel.env_vars_set', rc.envKeys));
        if (rc.permissionRules > 0) items.push(tn('panel.permission_rules', rc.permissionRules));
        detail.append(h('div', { class: 'fl', text: t('panel.what_this_repository_would_run') }));
        if (rc.state === 'not_applicable') detail.append(h('div', { class: 'fh', text: t('panel.no_repository_configuration_nothing_to') }));
        else if (items.length === 0) detail.append(h('div', { class: 'fh', text: t('panel.nothing_declared_by_the_repository') }));
        else { const ul = h('ul', {}); for (const i of items) ul.append(h('li', { text: i })); detail.append(ul); }
        if (rc.state === 'unreviewed' || rc.state === 'changed') {
          detail.append(h('div', { class: 'warn', text: rc.state === 'changed'
            ? t('panel.the_configuration_changed_since_the')
            : t('panel.repository_not_reviewed_the_session') }));
        }
        refillMode();
        detail.append(modeHeld);
        const offer = worktreeOffer(chosen(), p.kind, rc.state);
        worktree.disabled = !offer.ok;
        worktree.checked = offer.ok && defaults.worktree && !touched ? true : offer.ok && worktree.checked;
        wtNote.textContent = t(offer.note);
      };
      // The repository's configuration read again, or approved on the notch: its detail and the mode it allows follow.
      paneOffs.push(client.bus.on('event', ({ name, data }) => {
        const p = name === 'project.updated' ? data.project as Project : null;
        if (p !== null && p.id === ps.value && p.repoConfig.state !== shownRepo) fill();
      }));
      agent.addEventListener('change', () => { refillChoice(); fill(); showCaps(); paintCli(agentLine, chosen()); refreshSubmit(); });
      ps.addEventListener('change', () => { chosenFolder = ps.value; fill(); showCaps(); });
      // The folder picker says "a folder" until one is known, then "another".
      const pick = h('button', { class: 'btn small', type: 'button', text: list.length === 0 ? t('panel.choose_folder') : t('panel.choose_another_folder'), on: { click: () => {
        client.request<{ status?: string; gesture?: { id: string } }>('project.add', { idempotencyKey: uid() }).then((r) => {
          picking = r.status === 'needs_gesture' ? r.gesture?.id ?? null : null;
          tell(pane, picking !== null ? t('panel.pick_the_folder_in_the') : '', false);
        }).catch((e: unknown) => {
          picking = null;
          tell(pane, failureText(failureOf(errorCode(e), reasonText(e), 'project.add', null)), true);
        });
      } } });
      // Not a <label>: a click on the heading must never press "Choose a folder…".
      ps.setAttribute('aria-label', t('panel.folder'));
      el.append(h('label', { class: 'fld' }, h('span', { class: 'fl', text: t('panel.agent') }), agent, agentLine),
        h('div', { class: 'fld' }, h('span', { class: 'fl', text: t('panel.folder') }), h('div', { class: 'row' }, ps, pick), noFolderHint),
        detail,
        optionsBox(h('label', { class: 'fld' }, h('span', { class: 'fl', text: t('panel.model') }), model, modelNote), field(t('panel.effort'), effort), modeField, wtField, notesField, caps));
      fill();
      showCaps();
      if (chosen() !== 'claude') refillChoice();
      const refolderPane = (): void => {
        const now = sessionProjects();
        fillSelect(ps, withNoFolder(now), folderAfter(['', ...now.map((p) => p.id)], chosenFolder ?? ''));
        chosenFolder = ps.value;
        pick.textContent = now.length === 0 ? t('panel.choose_folder') : t('panel.choose_another_folder');
        // The notch answered: "Pick the folder…" is over.
        if (picking === null && pane.note.text === t('panel.pick_the_folder_in_the')) tell(pane, '', false);
        fill(); showCaps();
      };
      // One idempotency key for the dialog: a second click while the notch confirms, or a retry after no answer, never starts a second
      // session (new-session-model.ts).
      let flow: CreateFlow = freshFlow();
      // The new conversation opens at once, its terminal focused: the person types the first message there.
      // Written only once Create succeeded (issue 132), never on a cancel: the next dialog opens on these.
      let asked: { params: Record<string, unknown>; ai: Ai; choices: LastNew } | null = null;
      const arrive = (id: string): void => { if (asked !== null) prefs.setLastNew(asked.choices); dlg.close(); world.walkToAgent(id, true); };
      /** `session.create` with the flow's key. Asked again with the same key once the notch confirmed, the engine gives back the
       *  session that approval created: the dialog goes to that one, never to another session of the folder. */
      const ask = (params: Record<string, unknown>, ai: Ai): void => {
        flow = { ...flow, sending: true };
        refreshSubmit();
        client.request<{ status?: string; session?: { id: string }; gesture?: { id: string; expiresAt?: number | null } }>('session.create', { ...params, idempotencyKey: flow.key }, 30000)
          .then((r) => {
            if (r.status === 'needs_gesture') {
              // Create waits for the notch: the dialog closes once the session appears, or says so if the notch refused.
              flow = awaitGesture(flow, r.gesture ?? { id: '' });
              tell(pane, t('panel.approval_requested_in_the_native'), true);
              refreshSubmit();
              watchExpiry();
              return;
            }
            if (r.session !== undefined) arrive(r.session.id); else dlg.close();
          })
          .catch((e: unknown) => {
            const code = errorCode(e);
            flow = afterFailure(flow, code, uid);
            tell(pane, failureText(failureOf(code, reasonText(e), 'session.create', ai)), true);
            refreshSubmit();
          });
      };
      const run = (): void => {
        if (!canCreate(flow) || missing()) return;
        const project = getProject();
        if (ps.value !== '' && project === null) { tell(pane, t('panel.pick_a_folder_first'), true); return; }
        // No folder: a discussion, in Shelltown's neutral folder, with its own mode.
        const params: Record<string, unknown> = project === null ? { source: 'discussion', agent: chosen() } : { source: FOLDER_SOURCE[chosen()], projectId: project.id, includeProjectNotes: notes.checked };
        if (model.value !== '') params.model = model.value;
        if (effort.value !== '') params.effort = effort.value;
        if (project !== null) {
          if (worktree.checked) params.worktree = true;
          // The mode shown goes out as is: the engine starts it at once when the default of Settings covers it, otherwise a more
          // permissive one waits for the native gesture.
          params[chosen() === 'codex' ? 'codexMode' : 'permissionMode'] = permission.value;
        }
        const was = prefs.lastNew(), ai = chosen();
        const choices: LastNew = { ...was, agent: ai, project: ps.value === '' ? NO_FOLDER : ps.value };
        if (ai === 'claude') { choices.claudeModel = model.value; choices.claudeEffort = effort.value; } else { choices.codexModel = model.value; choices.codexEffort = effort.value; }
        asked = { params, ai, choices };
        ask(params, asked.ai);
      };
      // The notch's answer may never come (the link dropped, the approval expired unseen): Create is free again, with the same key.
      let expiry = 0;
      const recheck = (): void => {
        if (flow.created !== null && client.model.sessions.has(flow.created)) { arrive(flow.created); return; }
        const next = missedAnswer(flow, flow.gesture !== null && client.model.gestures.has(flow.gesture), Date.now());
        if (next === null) return;
        flow = next;
        tell(pane, t('panel.notch_answer_missed'), true);
        refreshSubmit();
      };
      function watchExpiry(): void {
        window.clearTimeout(expiry);
        if (flow.expiresAt !== null) expiry = window.setTimeout(recheck, Math.max(0, flow.expiresAt - Date.now()) + 2000);
      }
      paneOffs.push(() => window.clearTimeout(expiry), client.bus.on('snapshot', recheck), client.bus.on('event', (e) => {
        const outcome = gestureOutcome(flow.gesture, e);
        if (outcome === null) return;
        window.clearTimeout(expiry);
        if (outcome.kind === 'confirmed') {
          // The session started: the dialog goes to it, by the id the event gives, or by asking again with the same key.
          const id = outcome.sessionId;
          if (id !== null && client.model.sessions.has(id)) arrive(id);
          else if (id !== null) flow = { ...flow, created: id };
          else if (asked !== null) ask(asked.params, asked.ai);
          return;
        }
        flow = freshFlow();
        tell(pane, outcome.kind === 'failed' ? outcome.reason ?? t('panel.create_failed_after_notch') : t('panel.refused_on_the_notch'), true);
        refreshSubmit();
      }), client.bus.on('session:added', (s) => { if (isAwaited(flow, s)) arrive(s.id); }));
      const pane: Pane = {
        el, label: t('panel.create_session'), submit: run,
        ready: () => canCreate(flow) && !missing(), note: { text: '', warn: false },
        folders: () => refolderPane(),
        agents: () => { paintCli(agentLine, chosen()); },
      };
      paintCli(agentLine, chosen());
      return pane;
    }
    /** Meeting: a topic, 2 to 4 agents (each Claude Code or Codex, an optional role), a turn cap. Shelltown creates the sessions
     *  and passes the messages around. It cannot start while one of the CLIs chosen cannot run here, and says which. */
    function renderMeeting(): Pane {
      const el = h('div', { class: 'mdl-pane', role: 'tabpanel' });
      const subject = h('textarea', { attrs: { rows: '3', maxlength: '600', placeholder: t('meeting.subject_ph') } });
      const list = projects();
      const folder = select(withNoFolder(list), list.find((p) => p.id === projectId)?.id ?? '');
      const folderHint = h('span', { class: 'fh', text: t('panel.no_known_folder_yet') });
      folderHint.hidden = list.length > 0;
      const count = select([2, 3, 4].filter((n) => n <= defaults.maxAgents).map((n) => [String(n), String(n)] as [string, string]), '2');
      const roles = h('div', { class: 'roles' });
      const turns = h('input', { type: 'number', attrs: { min: '1', max: String(defaults.maxTurns), step: '1', value: String(defaults.defaultTurns) } });
      const model = select(MODELS(), defaults.meetingModel || prefs.defaultModel());
      const cliNote = cliLine();
      /** Each participant: its CLI, then its role. */
      const participants = (): { role: string; agent: Ai }[] => [...roles.querySelectorAll('.row')].map((r) => ({ role: r.querySelector('input')?.value ?? '', agent: (r.querySelector('select')?.value ?? 'claude') as Ai }));
      /** The first CLI chosen that cannot run here, if any. */
      const absent = (): Ai | null => [...new Set(participants().map((p) => p.agent))].find((ai) => cliMissing(ai, cliState(), demoOn())) ?? null;
      const missing = (): boolean => absent() !== null;
      const paintAbsent = (): void => { const ai = absent(); if (ai === null) { cliNote.hidden = true; cliNote.textContent = ''; } else paintCli(cliNote, ai); };
      const drawRoles = (): void => {
        const kept = participants();
        clear(roles);
        for (let i = 0; i < Number(count.value); i++) {
          const input = h('input', { type: 'text', attrs: { maxlength: '60', placeholder: t('meeting.agent_role', { n: i + 1 }), 'aria-label': t('meeting.agent_role', { n: i + 1 }) } });
          input.value = kept[i]?.role ?? '';
          const cli = select(AGENTS.map((a) => [a, aiLabel(a)] as [string, string]), kept[i]?.agent ?? AGENTS[0]);
          cli.setAttribute('aria-label', t('meeting.agent_cli', { n: i + 1 }));
          cli.addEventListener('change', () => { paintAbsent(); refreshSubmit(); });
          roles.append(h('div', { class: 'row' }, cli, input));
        }
        paintAbsent();
      };
      count.addEventListener('change', drawRoles);
      drawRoles();
      el.append(
        field(t('meeting.subject'), subject),
        h('label', { class: 'fld' }, h('span', { class: 'fl', text: t('meeting.folder') }), folder, folderHint),
        field(t('meeting.agents'), count), roles, cliNote,
        optionsBox(field(t('meeting.max_turns'), turns, t('meeting.cost_hint')), field(t('panel.model'), model)));
      let flow: CreateFlow = freshFlow();
      const run = (): void => {
        if (!canCreate(flow) || missing()) return;
        if (subject.value.trim() === '') { tell(pane, t('meeting.subject_ph'), true); subject.focus(); return; }
        flow = { ...flow, sending: true };
        refreshSubmit();
        const params: Record<string, unknown> = { subject: subject.value.trim(), agents: agentsParam(participants()), maxTurns: turnsParam(turns.value), idempotencyKey: flow.key };
        if (folder.value !== '') params.projectId = folder.value;
        if (!model.disabled && model.value !== '') params.model = model.value;
        client.request('meeting.create', params, 30000)
          .then(() => dlg.close())
          .catch((e: unknown) => {
            const code = errorCode(e);
            flow = afterFailure(flow, code, uid);
            tell(pane, failureText(failureOf(code, reasonText(e), 'meeting.create', 'claude')), true);
            refreshSubmit();
          });
      };
      const pane: Pane = {
        el, label: t('meeting.start'), submit: run, ready: () => canCreate(flow) && !missing(), note: { text: '', warn: false },
        folders: () => {
          const now = projects();
          fillSelect(folder, withNoFolder(now), folderAfter(['', ...now.map((p) => p.id)], folder.value));
          folderHint.hidden = now.length > 0;
        },
        agents: () => { paintAbsent(); },
      };
      return pane;
    }
    listed = new Set(projects().map((p) => p.id));
    render();
  }

  // --- Settings: the modal of a browser tab draws the same panels as the native window (settings-native.ts).
  function openSettings(pane?: SettingsPaneId): void {
    const api = settingsApi();
    if (api === null) return;
    const tabs = h('div', { class: 'tabs sv-tabs', role: 'tablist' });
    const view = h('div', { class: 'sv-pane', role: 'tabpanel' });
    const dlg = modal(t('panel.settings'), h('div', { class: 'mdl-body' }, tabs, view), { wide: true });
    void api.describe().then((d) => {
      let cur = d.panes.find((p) => p.id === pane)?.id ?? d.panes[0].id;
      const render = (focusTab: boolean): void => {
        clear(tabs); clear(view);
        for (const p of d.panes) {
          const tab = h('button', { class: `tab${p.id === cur ? ' on' : ''}`, type: 'button', role: 'tab', text: p.title, aria: { selected: String(p.id === cur) }, on: { click: () => { cur = p.id; render(true); } } });
          tab.id = `sv-tab-${p.id}`;
          tabs.append(tab);
        }
        view.setAttribute('aria-labelledby', `sv-tab-${cur}`);
        view.append(...renderRows(d.panes.find((p) => p.id === cur)?.rows ?? [], api, { onAction: (key) => { if (key === 'intro.replay') dlg.close(); } }));
        if (focusTab) tabs.querySelector<HTMLElement>('.tab.on')?.focus();
      };
      render(false);
    });
  }

  // --- Seasonal decorations (Settings › Office): the events, their vignettes, their switches.
  function openSeasons(): void {
    const api = settingsApi();
    if (api === null) return;
    const panel = buildSeasons(api);
    modal(t('set.seasonal'), panel.el, { back: panel.back });
  }

  // --- What's new: what each version brings, from the notes bundled with the app (in English only).
  function openWhatsNew(): void {
    const body = h('div', { class: 'mdl-body wn' });
    const all = releases();
    if (all.length === 0) body.append(h('p', { class: 'wn-none', text: t('panel.whats_new.empty') }));
    for (const r of all) {
      body.append(h('section', {},
        h('div', { class: 'wn-head' }, h('span', { class: 'wn-v', text: t('panel.whats_new.version', { version: r.version }) }), h('span', { class: 'wn-t', text: r.title })),
        h('ul', {}, ...r.items.map((item) => h('li', {}, ...runsOf(item).map((run) => (run.kind === 'plain' ? run.text : h(run.kind === 'strong' ? 'strong' : 'code', { text: run.text })))))),
      ));
    }
    if (getLang() !== 'en' && all.length > 0) body.append(h('p', { class: 'wn-none', text: t('panel.whats_new.english') }));
    modal(t('panel.whats_new'), body);
  }
  /** After an update, once: the news of the version that just arrived. The first run of the app records its version and shows
   *  nothing (the introduction is enough), and so does a version that has no notes. */
  let announced = false;
  function announceVersion(): void {
    if (announced) return;
    announced = true;
    const seen = prefs.seenVersion();
    if (seen === __SHELLTOWN_VERSION__) return;
    prefs.setSeenVersion(__SHELLTOWN_VERSION__);
    if (seen !== '' && onboarding === null && releases().some((r) => r.version === __SHELLTOWN_VERSION__)) openWhatsNew();
  }

  /** The general settings: the native window in the app, the modal in a tab. `pane`: the panel to show. */
  function openGeneral(pane?: SettingsPaneId): void {
    if (pane !== undefined) focusSettingsPane(pane);
    if (!openNativeSettings()) openSettings(pane);
  }
  deps.events.on('open-settings', ({ pane }) => openGeneral(pane));

  /** "Set up with Claude Code" (or Codex), beside "Try the demo" (issue #90): a discussion where the agent goes through the comfort
   *  settings with the person, through Shelltown's MCP server given to that session only. Shown only when the engine says a CLI can
   *  start a real session now (found, not the demo). */
  function setupButton(line: HTMLElement, leave: () => void): HTMLButtonElement {
    const btn = h('button', { class: 'btn', type: 'button' });
    btn.hidden = true;
    void client.request<{ status: Record<Ai, { setup: boolean }> }>('mcp.status', {}).then(({ status }) => {
      const cli: Ai | null = status.claude.setup ? 'claude' : status.codex.setup ? 'codex' : null;
      if (cli === null) return;
      btn.textContent = t('panel.setup_with', { cli: aiLabel(cli) });
      btn.hidden = false;
      btn.onclick = () => {
        btn.disabled = true;
        client.request<{ session: { id: string } }>('mcp.setup', { agent: cli, idempotencyKey: `setup-${uid()}` }, 30000)
          .then(({ session }) => { leave(); world.walkToAgent(session.id, false); })
          .catch((e: unknown) => { btn.disabled = false; line.textContent = reasonText(e) ?? t('panel.setup_failed'); line.hidden = false; });
      };
    }).catch(() => undefined);
    return btn;
  }

  // --- First launch: three screens, can be skipped.
  let onboarding: HTMLElement | null = null;
  function showOnboarding(): void {
    let step = 0;
    const card = h('div', { class: 'mdl-card ob', role: 'dialog', aria: { label: t('panel.welcome'), modal: 'true' } });
    const shade = h('div', { class: 'mdl' }, card);
    // The welcome card is the registered dialog: Escape skips it (as "Skip" does) and another dialog takes its place.
    const opener = replaceCurrent();
    onboarding?.remove();
    onboarding = shade;
    let closed = false;
    const done = (): void => {
      if (closed) return;
      closed = true;
      prefs.setOnboarded();
      release(shade, opener);
      if (onboarding === shade) onboarding = null;
    };
    current = { el: shade, close: done, opener };
    const steps: { title: string; text: string; keys?: string[] }[] = [
      { title: t('panel.welcome_to_shelltown'), text: t('panel.your_work_with_claude_seen') },
      { title: t('panel.walk_in_and_talk'), text: t('panel.pick_a_room_step_up'), keys: ['← ↑ → ↓ / WASD', 'E', '⌘K', t('legend.esc')] },
      { title: t('panel.your_real_sessions_or_the'), text: t('panel.by_default_shelltown_reads_your') },
    ];
    function render(): void {
      clear(card);
      const s = steps[step];
      card.append(h('div', { class: 'ob-dots' }, ...steps.map((_, i) => h('span', { class: i === step ? 'on' : '' }))), h('h2', { text: s.title }), h('p', { text: s.text }));
      if (s.keys !== undefined) card.append(h('div', { class: 'keys' }, ...s.keys.map((k) => h('kbd', { text: k }))));
      const actions = h('div', { class: 'actions' });
      if (step < steps.length - 1) {
        actions.append(h('button', { class: 'btn', type: 'button', text: t('panel.skip'), on: { click: done } }), h('button', { class: 'btn primary', type: 'button', text: t('panel.next'), on: { click: () => { step++; render(); } } }));
      } else {
        // The card leaves for the demo only once the demo runs.
        const line = warnLine();
        const demo = demoButton(line, () => { done(); deps.tryDemo(true); });
        actions.append(setupButton(line, done), demo,
          h('button', { class: 'btn primary', type: 'button', text: t('panel.see_my_sessions'), on: { click: done } }));
        card.append(line);
      }
      card.append(actions);
      queueMicrotask(() => card.querySelector<HTMLElement>('button.primary')?.focus());
    }
    render();
    root.append(shade);
  }

  // --- Command bar: creation carries a label (main action); settings go under the corner's "More".
  const newBtn = h('button', { class: 'btn new', type: 'button', aria: { label: t('panel.new_session_or_discussion'), haspopup: 'dialog', keyshortcuts: 'Meta+N' }, title: t('panel.new_session_or_discussion'), on: { click: () => openNew() } },
    glyph('plus'), h('span', { text: t('panel.new_session') }));
  const setBtn = h('button', { class: 'btn icon', type: 'button', aria: { label: t('panel.settings') }, title: t('panel.settings'), on: { click: () => openGeneral('general') } }, glyph('gear'));
  slots.primary.append(newBtn);
  slots.tuck(setBtn, t('panel.settings'));

  // --- Engine state and empty screen: one card, never false data.
  const notice = h('div', { class: 'notice', role: 'status' });
  notice.hidden = true;
  root.append(notice);
  let noticeKey = '';
  let linkSince = performance.now();
  /** The demo was asked for outside a card (the help, the Help menu) and did not start: said for a few seconds. */
  let demoFailedUntil = 0;
  function demoFailed(): void { demoFailedUntil = performance.now() + 6000; refreshNotice(); }
  /** The card that says the notch helper was refused, closed by the person: until the host says it again. */
  let notchCardClosed = false;
  function refreshNotice(): void {
    const ls = client.link;
    const up = ls.state === 'open' && ls.synced;
    if (up) linkSince = performance.now();
    if (!ls.notchRefused) notchCardClosed = false;
    let key = '';
    // An engine that keeps stopping is said at once, whatever the link's state between two restarts; one then refused or missing
    // says that instead.
    if (!up && ls.crashing && ls.state !== 'absent' && ls.state !== 'refused') key = 'crashing';
    else if (!up && performance.now() - linkSince > 2500) key = ls.state === 'absent' ? 'absent' : ls.state === 'refused' ? 'refused' : ls.state === 'open' ? 'silent' : 'down';
    else if (up && ls.notchRefused && !notchCardClosed) key = 'notch_refused';
    else if (up && performance.now() < demoFailedUntil) key = 'demo_failed';
    else if (up && client.model.sessions.size === 0 && client.model.demo?.active !== true && onboarding === null) key = 'empty';
    if (key === noticeKey) return;
    noticeKey = key;
    // Going away, the card fades out as it was (its text kept).
    notice.hidden = key === '';
    if (key === '') return;
    clear(notice);
    if (key === 'demo_failed') {
      notice.append(h('p', { class: 'status warn', role: 'alert', text: t('panel.demo_failed') }));
      return;
    }
    if (key === 'crashing') {
      notice.append(h('div', { class: 'nt', text: t('panel.engine_keeps_stopping') }), h('p', { text: t('panel.engine_keeps_stopping_text') }),
        h('div', { class: 'actions' }, h('button', { class: 'btn primary', type: 'button', text: t('panel.report_problem'), on: { click: (e: MouseEvent) => sendFeedback(e) } })));
      return;
    }
    if (key === 'notch_refused') {
      notice.append(h('div', { class: 'nt', text: t('panel.notch_refused') }), h('p', { text: t('panel.notch_refused_text') }),
        h('div', { class: 'actions' }, h('button', { class: 'btn', type: 'button', text: t('panel.close'), on: { click: () => { notchCardClosed = true; refreshNotice(); } } })));
      return;
    }
    if (key === 'empty') {
      const line = warnLine();
      const demo = demoButton(line, () => deps.tryDemo(false));
      notice.append(h('div', { class: 'nt', text: t('panel.no_session_yet') }),
        h('p', { text: t('panel.run_claude_in_a_terminal') }), line,
        h('div', { class: 'actions' }, demo,
          h('button', { class: 'btn primary', type: 'button', text: t('panel.new_session'), on: { click: () => openNew() } })));
    } else {
      const text = key === 'absent' ? t('panel.shelltown_s_engine_is_missing')
        : key === 'refused' ? t('panel.the_engine_refused_this_window')
          : key === 'silent' ? t('panel.the_engine_is_running_but')
          : t('panel.the_connection_to_the_engine');
      notice.append(h('div', { class: 'nt', text: key === 'down' ? t('panel.connection_lost') : key === 'silent' ? t('panel.the_engine_is_not_answering') : t('panel.engine_missing') }), h('p', { text }));
    }
  }
  client.bus.on('link', refreshNotice);
  client.bus.on('snapshot', refreshNotice);
  client.bus.on('session:added', refreshNotice);
  client.bus.on('session:removed', refreshNotice);
  client.bus.on('demo', refreshNotice);
  setInterval(refreshNotice, 1000);

  if (!prefs.onboarded()) showOnboarding();

  /** Closes the open modal window, if any (Escape, top layer). */
  /** Hand a conversation's work over to the other agent: the person reads and edits the note first (issue #42). */
  function openHandover(sessionId: string, append?: string): void {
    const session = client.model.sessions.get(sessionId);
    if (session === undefined) return;
    const dlg = modal(t('handover.title'), buildHandover({
      client, session, append, close: () => dlg.close(),
      done: (id) => { dlg.close(); if (id !== null) { events.emit('handover-done', { from: sessionId, to: id }); world.walkToAgent(id, false); } },
    }), { wide: true });
  }

  /** The points a reviewing conversation left, handed back in one click to the conversation the work came from (issue #42). */
  function openFeedback(sessionId: string): void {
    const session = client.model.sessions.get(sessionId);
    if (session === undefined) return;
    const dlg = modal(t('handback.title'), buildFeedback({
      client, session, close: () => dlg.close(),
      done: (to) => { dlg.close(); events.emit('handover-done', { from: sessionId, to }); world.walkToAgent(to, false); },
      // The conversation cannot take a message: the same text is the next step of a new one.
      startNew: (text) => { dlg.close(); openHandover(sessionId, text); },
    }), { wide: true });
  }

  /** Resolves true on the action, false on Cancel, Escape or a click outside. */
  function confirm(q: Confirm): Promise<boolean> {
    return new Promise((resolve) => {
      let answered = false;
      const answer = (yes: boolean): void => { if (answered) return; answered = true; resolve(yes); dlg.close(); };
      const dlg = modal(q.title, h('div', { class: 'mdl-body' }, h('p', { text: q.text }), h('div', { class: 'actions' },
        h('button', { class: 'btn', type: 'button', text: q.cancel, on: { click: () => answer(false) } }),
        h('button', { class: 'btn primary', type: 'button', text: q.action, on: { click: () => answer(true) } }))), { onClose: () => answer(false) });
    });
  }

  const closeModal = (): boolean => { if (current === null) return false; if (current.back?.() !== true) current.close(); return true; };
  return { closeModal, confirm, openSettings, openNew: (projectId) => openNew(projectId), openHandover, openFeedback, startDemo, demoFailed, showOnboarding, dismissOnboarding: () => { if (onboarding !== null && current?.el === onboarding) current = null; onboarding?.remove(); onboarding = null; }, openWhatsNew, openSeasons, announceVersion };
}
