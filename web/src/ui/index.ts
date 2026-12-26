// Interface around and over the scene. Around it, the frame of a desktop app: the top bar across the window (sidebar.ts's button, where
// you are, the conversation panel's button) and the sidebar on the left (New session, search, the places, the counters, every
// conversation). Over the office, game objects: an inventory bar, hover cards, signs, a minimap, the zoom. Placement: at the bottom,
// the tool inventory; bottom corners, map and zoom. Zoomed out, the lock screen over Manhattan (city/lock.ts).
// Each part lives in its own module; this file mounts them in order (their order here is their order in the page and the order of
// their listeners) and wires them to each other: what goes from one to another, the commands, the frame.
import type { AppEvents } from '../core/appcontext.ts';
import type { Bus } from '../core/bus.ts';
import type { Client, Session } from '../core/client.ts';
import { h, isTextField } from '../core/dom.ts';
import { oncePerFrame } from '../core/pace.ts';
import { t } from '../core/i18n.ts';
import type { SoundEngine } from '../sound/engine.ts';
import type { PixelWorld as World } from '../pixel/world.ts';
import { glyph } from './glyphs.ts';
import { installSoundEvents } from '../sound/events.ts';
import { mountSearch } from './search.ts';
import { mountQuick } from './quick.ts';
import { liveTerminal } from '../conversation/wall-model.ts';
import { mountPanels } from './panels.ts';
import { mountHelp } from './help-panel.ts';
import { mountMemory } from './memory.ts';
import { mountSidePanel } from './side-panel.ts';
import { mountCapabilities } from './capabilities.ts';
import { mountKnowledge } from './knowledge.ts';
import { mountQuota } from './quota.ts';
import { mountCornerMenu } from './corner-menu.ts';
import { mountDashboard } from './dashboard.ts';
import { mountMeeting } from './meeting.ts';
import { STATE_KEY } from './legend-model.ts';
import { fitSelectsIn } from './fit-select.ts';
import { isWaiting, toneCounts } from './dashboard-model.ts';
import { mountSidebar } from './sidebar.ts';
import { closesSearch, shortcutHeld } from './shortcuts-model.ts';
import { mountTopbar } from './topbar.ts';
import { mountToolDock } from './tooldock.ts';
import { createBrowser } from './tools/browser.ts';
import { createTerminal } from './tools/terminal.ts';
import { createSimulator } from './tools/simulator.ts';
import { createArtifacts } from './tools/artifacts.ts';
import { setHudBands } from '../core/stage.ts';
import { inNativeHost, sendFeedback } from '../core/host.ts';
import { prefs } from '../core/prefs.ts';
import { mountTour } from './tour.ts';
import { endWithDemo, type TourZone } from './tour-model.ts';
import { mountDemoBanner } from './demo-banner.ts';
import { mountArchive } from './archive.ts';
import { mountToolbar } from './toolbar.ts';
import { mountCards } from './cards.ts';
import { mountBubbles, mountTalk } from './bubbles.ts';
import { mountPlates } from './plates.ts';
import { mountMinimap } from './minimap.ts';
import { mountLock } from '../pixel/city/lock.ts';
import { mountConvStub } from './convstub.ts';
import { mountPointing } from './pointing.ts';
import { tourZones } from './tour-zones.ts';
import { mountAgentNotice } from './agent-notice.ts';
import { mountTooltips } from './tooltip.ts';

export interface UIDeps { world: World; client: Client; events: Bus<AppEvents>; sound: SoundEngine }
export interface UI { root: HTMLElement; frame(): void; openSearch(): void; panels: ReturnType<typeof mountPanels>; restoreToolbar(): void; restoreTopbar(): void }

export function mountUI(deps: UIDeps): UI {
  const { world, client, events, sound } = deps;
  const root = h('div', { class: 'hud', attrs: { id: 'hud' } });
  document.body.append(root);
  // A select narrower than its longest option shows its label cut in the middle, wherever it is built.
  fitSelectsIn(root);
  // Every control pointed at says what it does, in a tip of the interface (tooltip.ts).
  mountTooltips();

  // --- Demo-mode banner: what it is, and the way out, always in reach (demo-banner.ts). Link state.
  const banner = mountDemoBanner({ client, stopTour: () => tour.stop() });
  const link = h('div', { class: 'linkstate', role: 'status' });
  const live = h('div', { class: 'sr-only', role: 'status', aria: { live: 'polite' } });
  root.append(link, live);

  // --- The guided tour of the demo (issue #69): one zone of the window at a time. Mounted before the other panels: its keys
  // come first while it shows.
  const tour = mountTour({
    root, locate: (z, fresh) => zones.locate(z, fresh), around: (z) => zones.around(z), stage: (z) => stageTour(z), cameraMoving: () => !world.rig.resting,
    leaveDemo: () => void banner.leave(),
  });
  // It never outlives the demo, however the demo ends: its layer would otherwise stay over the real sessions, with their keys.
  endWithDemo(client, () => tour.stop());

  let waitTurn = 0;
  function goWaiting(): void {
    // The order of the rows under the counters: the longest wait first.
    const list = [...client.model.sessions.values()].filter(isWaiting).sort((a, b) => a.waiting.since - b.waiting.since || a.id.localeCompare(b.id));
    if (list.length === 0) return;
    openAgent(list[waitTurn++ % list.length]);
  }
  /** Goes to the agent, then opens its conversation. */
  function openAgent(s: Session): void {
    goTo(s, false);
    setTimeout(() => { world.walkToAgent(s.id, true); world.focusAgent(s.id); }, 400);
  }
  /** Unless the conversation is about to open (it reveals the agent beside its panel), keeps the agent in view. The toolbar lets go
   *  of its sheet and its spotlight first. */
  function goTo(s: Session, reveal = true): void {
    toolbar.release();
    if (reveal) setTimeout(() => world.focusAgent(s.id), 120);
  }

  // --- Top right: three groups, from most to least frequent. Search (field), creation (labelled), system (icons).
  const soundBtn = h('button', { class: 'btn icon sound', type: 'button', aria: { label: t('sound.toggle'), pressed: 'false' }, title: t('sound.toggle') }, glyph('sound-off', 'gl off-i'), glyph('sound-on', 'gl on-i'));
  soundBtn.addEventListener('click', () => { void sound.toggle().then((on) => { void client.request('settings.set', { scope: 'principal', values: { 'sound.enabled': on } }).catch(() => undefined); soundBtn.setAttribute('aria-pressed', String(on)); soundBtn.classList.toggle('on', on); live.textContent = on ? t('sound.on') : t('sound.off'); }); });
  const searchBtn = h('button', { class: 'btn find', type: 'button', aria: { label: t('search.open'), haspopup: 'dialog' }, title: t('search.open'), on: { click: () => search.open() } },
    glyph('search'), h('span', { class: 'lbl', text: t('ui.search') }), h('kbd', { text: '⌘K' }));
  const archBtn = h('button', { class: 'btn icon', type: 'button', aria: { label: t('archive'), haspopup: 'dialog', expanded: 'false' }, title: t('archive'), on: { click: () => void archives.toggle() } }, glyph('archive'));
  // "All tools" (the history since the start) also lives under "More": the bar that holds it is away while no tool is in use.
  const allBtn = h('button', { class: 'btn icon', type: 'button', title: t('ui.all_tools'), aria: { label: t('ui.all_tools'), haspopup: 'dialog' }, on: { click: () => toolbar.showAllTools(allBtn) } }, glyph('clock'));
  allBtn.hidden = true;
  const primarySlot = h('div', { class: 'grp' });
  // Help ("?"): its "Replay the introduction" opens the welcome screens, mounted further down with the windows; its "Show" points at
  // a zone of the window (pointing.ts, further down).
  const help = mountHelp({ root, client, onIntro: () => panels.showOnboarding(), onTour: () => void tryDemo(true), show: (to) => pointing.pointAt(to) });
  const quota = mountQuota({ root, client });
  // The tools' panel on the left: memories, capabilities, project knowledge and the projects dashboard open in it.
  const side = mountSidePanel({ root, reduce: () => world.rig.reduce, cue: (name) => sound.play(name) });
  events.on('void-click', () => side.close(false));
  const memory = mountMemory({ root, side, client, world });
  const capabilities = mountCapabilities({ side, client });
  const knowledge = mountKnowledge({ side, client });
  const dashboard = mountDashboard({
    side, client,
    openRoom: (roomId) => world.frameRoom(roomId),
    openAgent: (id) => { const s = client.model.sessions.get(id); if (s !== undefined) openAgent(s); },
    openDeliverable: (sessionId, deliverableId) => {
      const s = client.model.sessions.get(sessionId);
      if (s === undefined) return;
      events.emit('show-deliverable', { sessionId, deliverableId });
      openAgent(s);
    },
    newTask: (projectId) => panels.openNew(projectId ?? undefined),
    // Mounted after the dashboard: read when the button is pressed.
    archiveProject: (id) => void archives.archiveProject(id),
    beforeOpen: () => { help.close(); quota.close(); meeting.close(); },
  });
  // The icons looked at often stay in the corner's row; the tools used now and then go under "More" (settings join them in
  // panels.ts). Mounted before the meeting, whose `blocked` reads it while it mounts.
  const cornerMenu = mountCornerMenu(root);
  // Meeting room: a button that only exists if there is a meeting, its panel and the speaker's bubble. The panel goes
  // behind the other panels of the corner (dashboard, quotas, help) instead of covering them.
  const meeting = mountMeeting({ root, client, world, beforeOpen: () => { help.close(); quota.close(); dashboard.close(); }, blocked: () => side.isOpen() || quota.isOpen() || help.isOpen() || cornerMenu.isOpen() });
  // Every terminal at once, side by side (conversation/wall.ts).
  const wallBtn = h('button', { class: 'btn icon', type: 'button', title: t('wall.open'), aria: { label: t('wall.open'), haspopup: 'dialog', keyshortcuts: 'Meta+T' }, on: { click: () => events.emit('toggle-terminals', {}) } }, glyph('terminal'));
  cornerMenu.tuck(capabilities.button, t('capabilities.title'));
  cornerMenu.tuck(knowledge.button, t('knowledge.title'));
  cornerMenu.tuck(allBtn, t('ui.all_tools'));
  cornerMenu.tuck(soundBtn, t('set.sound'));

  // --- The frame: the sidebar (New session, the search, the places, the counters, every conversation), then the top bar.
  const sidebar = mountSidebar({
    root, client, events, reduce: () => world.rig.reduce,
    create: primarySlot, search: searchBtn,
    places: [
      { btn: dashboard.button, name: t('dash.project_dashboard') },
      { btn: wallBtn, name: t('wall.open') },
      { btn: meeting.button, name: t('meeting.title') },
      { btn: archBtn, name: t('archive') },
    ],
    foot: [help.button, cornerMenu.button],
    open: (s) => openAgent(s),
    rename: (s) => { openAgent(s); events.emit('rename-session', { sessionId: s.id }); },
    archive: (ids) => void archives.archiveMany(ids),
    archiveProject: (id) => void archives.archiveProject(id),
    frameRoom: (roomId) => world.frameRoom(roomId),
    shown: () => world.selectedId,
  });
  // The tools' dock on the right edge, and its tools: a shell of the person's own, the browser, the artifacts (opened in the browser).
  // The quotas' gauge sits beside the Terminal button.
  const toolDock = mountToolDock({ root, reduce: () => world.rig.reduce });
  const shownProject = (): string | null => { const id = world.selectedId; return id === null ? null : client.model.sessions.get(id)?.projectId ?? null; };
  const terminal = createTerminal({ client, setTyping: (on) => { world.typing = on; }, shownProject });
  const browser = createBrowser({ client, root, dock: () => toolDock });
  const simulator = createSimulator({ client, root, dock: () => toolDock });
  const artifacts = createArtifacts({ client, shown: () => world.selectedId, open: (url) => browser.open(url) });
  const liveTerminals = (): number => { let n = 0; for (const s of client.model.sessions.values()) if (liveTerminal(s)) n++; return n; };
  const topbar = mountTopbar({ root, events, sidebar, banner: banner.el, liveTerminals, tools: [terminal.tool, browser.tool, simulator.tool, artifacts.tool].map((x) => toolDock.add(x)).toSpliced(1, 0, quota.button) });

  // --- The archive: the archived conversations to recall, and archiving one with Undo (archive.ts).
  const archives = mountArchive({ root, world, client, button: archBtn, confirm: (q) => panels.confirm(q) });
  events.on('archive-session', ({ sessionId }) => void archives.archive(sessionId));
  // The terminals' view takes the whole window: the sidebar folds away while it shows. What the top bar or the sidebar opens comes
  // in front of it by the HUD's layers alone (`--z-wall`, tokens.css; issue 151).
  events.on('terminals-shown', ({ open }) => sidebar.hold(open));

  // --- Inventory-style toolbar: the live view, one slot per tool in use, with the agents using it (toolbar.ts).
  const toolbar = mountToolbar({ root, world, client, allButton: allBtn, goTo: (s) => goTo(s) });

  // --- Cards on hover or on approach (cards.ts), then the quick message their Write opens, which the search opens too (quick.ts).
  const cards = mountCards({ root, world, client, write: (id) => quick.open(id), writing: () => quick.isOpen(), archive: (id) => void archives.archive(id) });
  const quick = mountQuick({ root, world, client });

  // --- Over the scene: the agents' bubbles and the "Talk" prompt (bubbles.ts), the rooms' plates (plates.ts), the minimap.
  const bubbles = mountBubbles({ root, world });
  const talk = mountTalk({ root, world });
  const plates = mountPlates({ root, world, showRoom: (id, from) => dashboard.showRoom(id, from) });
  const minimap = mountMinimap({ root, world });
  const lock = mountLock({ root, world, client });

  // --- Search; zoomed out, the lock screen over Manhattan (city/lock.ts).
  const search = mountSearch({ root, world, client, events, goTo, write: (s) => { goTo(s); setTimeout(() => quick.open(s.id), 450); } });

  // --- Internal counters (test build, or ?perf): fps, average and 99th-percentile frame time, draw calls.
  const perf = h('div', { class: 'perfbox', role: 'status' });
  // Never in the final build; outside the final build, only with an explicit flag (?perf, or shelltown.perf = 1 in local storage).
  const perfFlag = (): boolean => { try { return new URLSearchParams(location.search).has('perf') || localStorage.getItem('shelltown.perf') === '1'; } catch { return false; } };
  perf.hidden = !(__SHELLTOWN_DEV_TRANSPORT__ && perfFlag());
  if (__SHELLTOWN_DEV_TRANSPORT__) root.append(perf);

  // --- Keyboard zoom and buttons: equivalents of the gestures. The first one, always there, shows the whole studio in full screen.
  const zoomBox = h('div', { class: 'zoombox', role: 'group', aria: { label: t('ui.zoom') } },
    h('button', { class: 'btn icon', type: 'button', title: t('ui.fit'), aria: { label: t('ui.fit') }, on: { click: () => world.fill() } }, glyph('fit')),
    h('button', { class: 'btn icon', type: 'button', title: t('zoomIn'), aria: { label: t('zoomIn') }, on: { click: () => world.zoomBy(2) } }, glyph('plus')),
    h('button', { class: 'btn icon zoom-out', type: 'button', title: t('zoomOut'), aria: { label: t('zoomOut') }, on: { click: () => world.zoomBy(0.5) } }, glyph('minus')));
  root.append(zoomBox);
  // The studio in full screen keeps clear of the HUD: its top band (where you are and who waits, the corner's commands) and its
  // bottom one (the toolbar, the zoom). Read when it frames, never each frame; a part not shown takes no room.
  const band = (els: HTMLElement[], edge: (r: DOMRect) => number): number =>
    Math.max(0, ...els.map((el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0 ? edge(r) : 0; }));
  setHudBands(() => ({ top: band([topbar.el], (r) => r.bottom), bottom: band([toolbar.el, zoomBox], (r) => window.innerHeight - r.top) }));

  // --- The panels the conversation window asks for, and the sheet that stands in for that window in a build without it (convstub.ts).
  events.on('open-capabilities', ({ sessionId }) => capabilities.open({ sessionId }, null));
  events.on('open-knowledge', ({ sessionId }) => knowledge.open({ sessionId }, null));
  events.on('open-handover', ({ sessionId, append }) => panels.openHandover(sessionId, append));
  events.on('open-feedback', ({ sessionId }) => panels.openFeedback(sessionId));
  mountConvStub({ root, world, client, events });

  // Native decisions own their request sound; the page never duplicates the notch.
  installSoundEvents(client, sound, () => world.selectedId);

  // --- Model to interface.
  let lastWait = 0;
  function updateModel(): void {
    const m = client.model;
    banner.update();
    root.classList.toggle('demo', m.demo?.active === true);
    const ls = client.link;
    const down = ls.state !== 'open' || !ls.synced;
    link.hidden = true; // the link state is shown by the card in panels.ts
    if (down) link.textContent = ls.state === 'absent' ? t('link.absent') : ls.state === 'refused' ? t('link.refused') : ls.state === 'down' ? t('link.down') : t('link.connecting');
    // Like the office and the dashboard: an archived session is nobody's colleague any more. Counted once, for the sidebar's
    // counters and the lock screen's.
    const counts = toneCounts(m.sessions.values()), waiting = counts.wait;
    sidebar.update(counts);
    topbar.update();
    lock.update(counts);
    if (waiting > lastWait) live.textContent = `${waiting} ${t('counter.waiting')}`;
    lastWait = waiting;
  }

  // Automatic hiding: controls, minimap and zoom fade after CALM_MS without a gesture. The counters and the toolbar stay: you always
  // know where you are. Nothing fades under the pointer nor while a floating
  // window attached to these controls (dashboard, quotas, help, archives, tools, quick message) is open.
  const CALM_MS = 5000;
  let lastMove = performance.now();
  const woke = (): void => { lastMove = performance.now(); root.classList.remove('calm'); };
  for (const ev of ['pointermove', 'pointerdown', 'keydown', 'wheel']) window.addEventListener(ev, woke, { passive: true, capture: true });
  const holdsHud = (): boolean => tour.isOpen() || side.isOpen() || meeting.isOpen() || quota.isOpen() || help.isOpen() || cornerMenu.isOpen() || archives.isOpen() || toolbar.sheetOpen() || quick.isOpen() || root.querySelector('.minimap:hover, .zoombox:hover') !== null;
  // Escape closes the top layer, then the conversation. A single list, read by the world and by the chat (which reads Escape before anyone else).
  world.closeOverlay = () => {
    if (panels.closeModal()) return true;
    for (const p of [search, cornerMenu, meeting, quota, help, quick]) if (p.isOpen()) { p.close(); return true; }
    if (side.isOpen()) { side.close(); return true; }
    if (toolDock.current() !== null) { toolDock.close(); return true; }
    if (archives.isOpen()) { archives.close(true); return true; }
    if (toolbar.sheetOpen()) { toolbar.dismissSheet(); return true; }
    if (sidebar.endPick()) return true;
    return false;
  };
  // --- Option held, and the help's "Show": what can be clicked, pointed at (pointing.ts).
  const pointing = mountPointing({ root, world, dashboard: dashboard.button });
  // --- Where the tour's zones are on screen (tour-zones.ts).
  const zones = tourZones({ root, world, sidebar, views: topbar.views, tools: topbar.tools, awake: topbar.awake, textSize: topbar.textSize, dashboard: dashboard.button, help: help.button, banner: banner.el });
  /** The terminals' font is shown in the conversation of the agent the tour framed: opened for that step, closed after it. */
  let tourOpened = false;
  function stageTour(zone: TourZone | null): void {
    const id = zones.agent();
    if (zone === 'termfont' && id !== null && world.hasAgent(id)) { tourOpened = true; world.openConversation(id); }
    else if (tourOpened) { tourOpened = false; world.closeConversation(); }
  }
  /** "Try the demo": the demo starts if it does not run yet, then its tour, the first time or when asked (`always`: the welcome
   *  card, the help, the Help menu). The tour waits for the demo's office: drawn, framed whole, nothing over it. */
  let tourWait = 0;
  async function tryDemo(always: boolean): Promise<void> {
    // Refused, or no engine to ask: said in a notice (the cards that start it say so in their own line first).
    if (client.model.demo?.active !== true && !(await panels.startDemo('tour'))) { panels.demoFailed(); return; }
    if (!always && prefs.toured()) return;
    window.clearInterval(tourWait);
    const since = performance.now();
    let framed = false;
    tourWait = window.setInterval(() => {
      if (client.model.demo?.active !== true) { window.clearInterval(tourWait); return; }
      if (!framed && world.layout !== null) {
        framed = true;
        panels.closeModal(); help.close(); world.closeConversation();
        for (let i = 0; i < 8 && world.closeOverlay?.() === true; i++) { /* one layer at a time */ }
        world.fill();
      }
      if ((!framed || !world.rig.resting || zones.locate('office', true) === null) && performance.now() - since < 6000) return;
      window.clearInterval(tourWait);
      woke(); // the corner and the zoom, faded after a still moment, come back for the tour to point at them
      tour.start();
    }, 150);
  }
  // The macOS window with a transparent title bar leaves its three buttons on the top-left corner: only full screen removes them.
  const syncChrome = (): void => { root.classList.toggle('fs', window.innerWidth >= screen.width - 2 && window.innerHeight >= screen.height - 4); };
  window.addEventListener('resize', syncChrome);
  syncChrome();

  let t0 = 0;
  const frame = (): void => {
    const now = performance.now();
    if (now - lastMove > CALM_MS && !root.classList.contains('calm') && !holdsHud()) root.classList.add('calm');
    announceFocus(); bubbles.update(); meeting.frame(); tour.frame(); cards.update(); quick.update(); talk.update(); plates.update(); memory.frame(); minimap.draw(now); lock.frame();
    if (!perf.hidden && now - t0 > 250) { const p = world.perf; perf.textContent = `${world.backend} ${p.fps.toFixed(0)} fps · ${p.avg.toFixed(1)} ms · p99 ${p.p99.toFixed(1)} ms · ${p.draws} calls · ${(p.triangles / 1000).toFixed(0)}k tri · ${p.agents} agents · ${p.rooms} rooms`; }
    if (now - t0 > 250) {
      t0 = now; updateModel(); toolbar.update(); root.classList.toggle('reduce', world.rig.reduce);
      // Zoomed out the scene says so, and how to come back (a click, Enter, Escape).
      const label = world.inCity() ? t('ui.city_view') : t('ui.office_tab_or_arrows_pick');
      if (world.canvas.getAttribute('aria-label') !== label) world.canvas.setAttribute('aria-label', label);
    }
  };
  // The agent chosen by keyboard is announced aloud: name, state, project.
  let spoken: string | null = null;
  function announceFocus(): void {
    if (world.focusedId === spoken) return;
    spoken = world.focusedId;
    const s = spoken === null ? undefined : client.model.sessions.get(spoken);
    if (s !== undefined) live.textContent = [s.title ?? t('card.untitled'), t(STATE_KEY[s.state] ?? 'state.unknown'), (s.projectId != null ? client.model.projects.get(s.projectId)?.name : undefined)].filter(Boolean).join(', ');
  }
  world.canvas.setAttribute('role', 'application');
  world.canvas.setAttribute('aria-label', t('ui.office_tab_or_arrows_pick'));
  world.onFrame = frame;
  client.bus.on('snapshot', () => { updateModel(); toolbar.update(true); });
  // The counters and the rows under them follow the engine's events at once, one update per animation frame: the scene's frames,
  // which the governor paces down while the office is calm (up to a quarter of a second apart), only refresh them in passing.
  client.bus.on('event', oncePerFrame(updateModel));
  // The commands by keyboard and in the menu bar: the same name, the same gesture. The native host calls `__shelltownMenu(name)`.
  const COMMANDS: Record<string, () => void> = {
    search: () => search.toggle(),
    new: () => panels.openNew(),
    waiting: () => goWaiting(),
    legend: () => help.toggle(),
    dashboard: () => dashboard.toggle(),
    tour: () => void tryDemo(true),
    sidebar: () => sidebar.toggle(),
    terminals: () => events.emit('toggle-terminals', {}),
  };
  /** A command by its shortcut or the menu bar. What it opens never comes under the search dialog: that one closes first. */
  const command = (name: string): void => {
    if (closesSearch(name) && search.isOpen()) search.close();
    COMMANDS[name]?.();
  };
  const runCommand = (name: string): void => {
    // During the tour, the menu's commands wait: what they open would come under its frame.
    if (tour.isOpen() && name !== 'tour') return;
    command(name);
  };
  (window as unknown as { __shelltownMenu?: (name: string) => void }).__shelltownMenu = (name) => { if (typeof name === 'string' && Object.hasOwn(COMMANDS, name)) runCommand(name); };
  window.addEventListener('keydown', (e) => {
    const k = e.key.toLowerCase();
    // In a text field (the terminal's own text area included) Ctrl+N, K, T, B, D, J are macOS's text-editing keys: only Cmd is ours.
    const inField = isTextField(e.target as Element | null);
    const cmd = shortcutHeld(e, inField);
    const field = inField || world.typing;
    if (cmd && !e.altKey && k === 'k') { e.preventDefault(); search.toggle(); }
    else if (cmd && !e.altKey && !e.shiftKey && k === 'n') { e.preventDefault(); command('new'); }
    else if (cmd && !e.altKey && !e.shiftKey && k === 'j') { e.preventDefault(); command('waiting'); }
    else if (cmd && !e.altKey && !e.shiftKey && k === 'd') { e.preventDefault(); command('dashboard'); }
    else if (cmd && !e.altKey && !e.shiftKey && k === 'b') { e.preventDefault(); command('sidebar'); }
    else if (cmd && !e.altKey && !e.shiftKey && k === 't') { e.preventDefault(); command('terminals'); }
    else if (e.metaKey && !e.altKey && !e.shiftKey && k === 'z' && archives.canUndo() && !field) { e.preventDefault(); archives.undo(); }
    // One press, one layer: the key is used here, so the terminals' wall (read after, on the way up) stays open.
    else if (e.key === 'Escape' && archives.isOpen()) { e.preventDefault(); archives.close(true); }
    else if (e.key === 'Escape' && toolbar.sheetOpen()) { e.preventDefault(); toolbar.dismissSheet(); }
  });
  const panels = mountPanels({ root, slots: { primary: primarySlot, tuck: (b, name) => cornerMenu.tuck(b, name) }, client, world, events, tryDemo: (always) => void tryDemo(always) });
  // What an agent changed or suggests through Shelltown's MCP server: a notice with Undo, or with a button (agent-notice.ts).
  mountAgentNotice({
    root, client, tryDemo: (always) => void tryDemo(always),
    follower: { refreshLook: () => world.refreshLook(), refreshSeason: () => world.refreshSeason(), setAvatar: (on) => world.setAvatar(on), setAssistants: (on) => world.setAssistants(on), restoreToolbar: () => toolbar.applyFold(), soundCategories: sound.categories },
  });
  // Last in "More", under its line: where to write an idea or a bug (the help panel has it too). Only in the app.
  if (inNativeHost()) cornerMenu.action('mail', t('help.feedback'), t('help.feedback.short'), t('help.feedback.t'), (e) => sendFeedback(e));
  return { root, frame, openSearch: () => search.open(), panels, restoreToolbar: () => toolbar.applyFold(), restoreTopbar: () => topbar.restore() };
}
