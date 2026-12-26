// Shelltown: startup. The transport (native bridge, development WebSocket or local replay), the protocol client, the pixel world,
// the interface on top, the sounds, and the conversation window when it exists (src/conversation/index.ts, written elsewhere).
import './core/worker-url.ts';
import './styles/ui.css';
import './styles/memory.css';
import './styles/capabilities.css';
import './styles/knowledge.css';
import './styles/handover.css';
import { Bus } from './core/bus.ts';
import type { AppEvents, ConversationContext } from './core/appcontext.ts';
import { Client } from './core/client.ts';
import { signalFirstFrame, signalLanguage } from './core/host.ts';
import { installTitlebarHoles } from './ui/titlebar-holes.ts';
import { detectLang, getLang, isLang, setLang, t } from './core/i18n.ts';
import { prefs } from './core/prefs.ts';
import { eventsToday, forceEventsDate } from './sim/events.ts';
import { REPLAY_LOAD, REPLAY_SMALL, createReplayTransport } from './core/replay.ts';
import { installGovernor } from './core/idle.ts';
import { createTransport, type Transport } from './core/transport.ts';
import { mountUI } from './ui/index.ts';
import { SoundEngine } from './sound/engine.ts';
import { PixelWorld as World } from './pixel/world.ts';
import { lookOf } from './sim/persona.ts';
import { createPixelPortrait } from './pixel/portrait.ts';
import { installNativeSettings } from './ui/settings-native.ts';
import { dictationLocaleLoaded } from './conversation/dictation-languages.ts';
import { redrawTerminals } from './conversation/term-font.ts';

const conversationModules = import.meta.glob<{ mountConversation?: (ctx: ConversationContext) => void }>('./conversation/index.ts');

if (__SHELLTOWN_TEST__) {
  // Test build: a page error is shown on screen, so that screenshots show it.
  const show = (m: string): void => { let pre = document.querySelector('.fatal'); if (pre === null) { pre = document.createElement('pre'); pre.className = 'fatal'; document.body.append(pre); } pre.textContent = `${pre.textContent ?? ''}\n${m}`.slice(-900); };
  // WebKit reports a ResizeObserver whose callback changes a size as an error; it is benign (the
  // notifications are delivered at the next frame) and not a page error.
  window.addEventListener('error', (e) => { if (!e.message.startsWith('ResizeObserver loop')) show(`${e.message} @${e.filename}:${e.lineno}`); });
  window.addEventListener('unhandledrejection', (e) => show(`rejection: ${String(e.reason)}`));
}

async function main(): Promise<void> {
  const query = new URLSearchParams(location.search);
  const wanted = query.get('lang');
  setLang(isLang(wanted) ? wanted : prefs.lang() ?? detectLang());
  // Test build: no introduction (the flows bring it back through __shelltown.ui.panels.showOnboarding).
  if (__SHELLTOWN_TEST__) prefs.setOnboarded();
  const canvas = document.querySelector<HTMLCanvasElement>('#scene');
  if (canvas === null) throw new Error('canvas missing');

  let transport: Transport;
  const replay = __SHELLTOWN_DEV_TRANSPORT__ ? query.get('replay') : null;
  if (replay === 'load') transport = createReplayTransport(REPLAY_LOAD);
  else if (replay === 'small') transport = createReplayTransport(REPLAY_SMALL);
  else {
    transport = createTransport();
  }

  const events = new Bus<AppEvents>();
  const client = new Client(transport, document.documentElement.lang);
  const world = new World(canvas, client, events);
  const sound = new SoundEngine(transport.kind === 'native' ? (name, looking, preview) => {
    void client.request('sound.play', { name, looking, preview }).catch(() => undefined);
  } : undefined);
  if (query.has('hour')) world.hourOverride = Number(query.get('hour'));
  await world.init();

  const ui = mountUI({ world, client, events, sound });
  installTitlebarHoles(ui.root);
  installNativeSettings({ client, world, sound, events, startDemo: (s) => ui.panels.startDemo(s), replayIntro: () => ui.panels.showOnboarding(), openWhatsNew: () => ui.panels.openWhatsNew(), openSeasons: () => ui.panels.openSeasons(), stopDemo: async () => { try { await client.request('demo.stop', {}); } catch { /* nothing changed */ } } });
  // Preferences: copied into the engine on every change, read back on every connection (the web view keeps nothing on disk).
  prefs.attach((key, value) => { void client.request('settings.set', { scope: 'principal', values: { [key]: value } }).catch(() => undefined); });
  client.bus.on('snapshot', () => { void restorePrefs(); });
  async function restorePrefs(): Promise<void> {
    let p: Record<string, unknown>;
    try { p = (await client.request<{ principal: Record<string, unknown> }>('settings.get', {})).principal ?? {}; } catch { return; }
    const before = getLang();
    const dictationBefore = prefs.dictationLocale();
    prefs.load(p);
    signalLanguage(prefs.lang() ?? 'system');
    if (typeof p['sound.enabled'] === 'boolean') {
      sound.restore(p['sound.enabled'], typeof p['sound.volume'] === 'number' ? p['sound.volume'] : sound.volume, p);
      const btn = document.querySelector('.btn.icon.sound');
      btn?.classList.toggle('on', sound.enabled); btn?.setAttribute('aria-pressed', String(sound.enabled));
    }
    if (prefs.ambiance() !== 'auto') world.refreshLook();
    world.setAvatar(prefs.avatar());
    world.setAssistants(prefs.assistants());
    ui.restoreToolbar();
    ui.restoreTopbar();
    redrawTerminals();
    if (prefs.dictationLocale() !== dictationBefore) dictationLocaleLoaded();
    world.refreshSeason();
    if (prefs.onboarded()) ui.panels.dismissOnboarding();
    ui.panels.announceVersion();
    const lang = prefs.lang() ?? detectLang();
    if (lang !== before && query.get('lang') === null) {
      setLang(lang);
      try { if (sessionStorage.getItem('shelltown.langReload') !== lang) { sessionStorage.setItem('shelltown.langReload', lang); location.reload(); } } catch { /* no storage: the language will apply at the next launch */ }
    }
  }
  const ctx: ConversationContext = {
    client, events, root: ui.root,
    session: (id) => client.model.sessions.get(id),
    setTyping: (typing) => { world.typing = typing; },
    reducedMotion: () => world.rig.reduce,
    cue: (name) => sound.play(name),
    close: () => world.closeConversation(),
    closeOverlay: () => world.closeOverlay?.() === true,
    open: (id) => world.walkToAgent(id, true),
    portrait: () => createPixelPortrait(() => world.theme(), lookOf),
    palette: () => { const T = world.theme(); return T === null || T === undefined ? null : { skins: T.skins, hairs: T.hairs, shirts: T.shirts, pants: T.pants }; },
  };
  for (const load of Object.values(conversationModules)) {
    const mod = await load();
    mod.mountConversation?.(ctx);
  }

  // Idle: adaptive pacing of the world loop (src/core/idle.ts), resumed immediately on the slightest input or event.
  let conversationOpen = false;
  events.on('open-conversation', () => { conversationOpen = true; });
  events.on('close-conversation', () => { conversationOpen = false; });
  // "Open the conversation" or "Terminal" on the notch (`ui.focus`): the session's window, which is its terminal.
  client.bus.on('stream', ({ type, data }) => {
    const sessionId = (data as { data?: { sessionId?: unknown } }).data?.sessionId;
    if (type === 'ui.focus' && typeof sessionId === 'string') world.openConversation(sessionId);
  });
  const governor = installGovernor({ conversation: () => conversationOpen, reduced: () => world.rig.reduce, still: () => world.cityAtRest(), calm: () => world.officeAtRest() || world.weatherMoving() }, client, events);

  // Rendering stopped when the page is hidden or covered, and under the terminals' wall: it is opaque over the whole window, and
  // every key typed in it would wake the governor. The connection follows the page alone: a hidden one receives no terminal frames.
  let wallOpen = false;
  const pace = (): void => { if (document.visibilityState === 'visible' && !wallOpen) governor.adopt(() => world.start()); else world.stop(); };
  const sync = (): void => { pace(); client.setVisibility(document.visibilityState === 'visible'); };
  events.on('terminals-shown', ({ open }) => { wallOpen = open; pace(); });
  document.addEventListener('visibilitychange', sync);
  world.onFirstFrame = () => signalFirstFrame();
  sync();

  // Test build: ?demo=<scenario> starts the real engine's demo mode (never a real conversation).
  if (__SHELLTOWN_TEST__ && replay === null && query.has('demo')) {
    const once = client.bus.on('snapshot', (m) => {
      once();
      if (m.demo?.active !== true) void client.request('demo.start', { scenario: query.get('demo') || 'load-100-30', seed: 42 }).catch(() => undefined);
    });
  }
  // Test build: what the host's end-to-end tests read (tests/host/e2e.py). After the client, which keeps the first lines.
  if (__SHELLTOWN_TEST__) {
    const { installPageProbe } = await import('./test/page-probe.ts');
    installPageProbe({ transport, frameCount: () => world.perf.frames });
  }
  if (__SHELLTOWN_TEST__ || (__SHELLTOWN_DEV_TRANSPORT__ && query.has('probe'))) {
    (window as unknown as Record<string, unknown>).__shelltown = { world, client, ui, sound, events, governor };
    // Test build: `world.eventsDate = new Date('2026-12-20')` shows that day's seasonal decorations; null goes back to today.
    if (__SHELLTOWN_TEST__) Object.defineProperty(world, 'eventsDate', { configurable: true, get: () => eventsToday(), set: (d: Date | null) => { forceEventsDate(d); world.refreshSeason(); } });
  }
}

void main().catch((error: unknown) => {
  console.error(error);
  const pre = document.createElement('pre');
  pre.className = 'fatal';
  pre.textContent = t('app.start_error', { message: String(error) });
  document.body.append(pre);
  signalFirstFrame();
});
