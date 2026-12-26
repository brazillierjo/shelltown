// Pixel world: the office (the floor) from the Claude Design mockup (removed from the repository), wired to the real model.
// A single internal grid (nyc.ts), without smoothing. One zoom step out of the office's overview is Manhattan, the whole island
// (city/, issue #135): the office shrinks and dissolves into it, the weather falls over it, and the person's lock screen lies on it.
// Characters animate at 8 frames per second like the mockup; the camera glides to the pixel, without flicker.
// This class holds the world's state, its loop, the floor's life cycle, the office cat and the public face the interface uses; the
// rest lives in modules of its own: the camera (rig.ts, framing.ts), the characters (agent.ts, walking.ts, desks.ts, capacity.ts,
// cast.ts, focus.ts), the picture (scene.ts and its painters, city-link.ts, perf.ts), where things are on screen (screen.ts) and the
// inputs (input.ts).
import type { AppEvents } from '../core/appcontext.ts';
import type { Bus } from '../core/bus.ts';
import type { Client, Room } from '../core/client.ts';
import { prefs } from '../core/prefs.ts';
import { onStageChange, sideWidth, stageLeft, stageWidth } from '../core/stage.ts';
import { parseAssistantId } from '../core/team.ts';
import { workerScriptURL } from '../core/worker-url.ts';
import type { Cell } from '../sim/astar.ts';
import { analyzeBranches, type BranchInfo, type BranchMap } from '../sim/branches.ts';
import { activeEvents, enabledEvents, eventsToday } from '../sim/events.ts';
import type { FloorLayout } from '../sim/layout.ts';
import { catVisitOf } from '../sim/office-life.ts';
import { deskOf, lookFor } from '../sim/persona.ts';
import { intentOf } from '../sim/truth.ts';
import { PLAYER_LOOK, makeAgent, makeCat, type CatPet, type Office, type PxAgent, type Pt } from './agent.ts';
import { layFloor, refreshCaps, type CapBook } from './capacity.ts';
import { arriveAssistants, liveAgents, reseat, walkAvatar } from './cast.ts';
import { CityView } from './city/city.ts';
import { CityWeather } from './city/weather.ts';
import cityWorkerUrl from './city/worker.ts?worker&url';
import { CityLink, cityMix } from './city-link.ts';
import { claimSeat, leave, placeAtSeat, releaseDesk, takeSpot } from './desks.ts';
import { directionFor, type Theme } from './directions.ts';
import { closestTo, nextToward, readingOrder } from './focus.ts';
import { Framing } from './framing.ts';
import { bindInput } from './input.ts';
import { addMemoryCabinets, hasMemoryCabinet, type MemoryCabinet, type MemoryLook } from './memory-board.ts';
import * as N from './nyc.ts';
import { RAMPS } from './palette.ts';
import { PerfMeter } from './perf.ts';
import { buildPlan, type PixelPlan } from './plan.ts';
import { PixelRig } from './rig.ts';
import { ScenePainter } from './scene.ts';
import { agentAt, agentPositions, agentScreens, catAt, floorView, memoryScreens, plaqueRects, roomAtPoint, roomScreen, toFloor, toScreen, viewRect, wholeFloorInView } from './screen.ts';
import { NO_SEASON, seasonOf, type Season } from './seasonal.ts';
import type { LabelHit } from './tags.ts';
import { cellOf, freeCell, go, step, unstick } from './walking.ts';
import { officeRests, settleProgress } from './zoom.ts';

export interface Bubble { id: string; kind: 'wait' | 'error' | 'tool' | 'unknown'; icon: string; label: string; x: number; y: number; priority: number; terminal: boolean; selected: boolean }
export interface FloorView { /** Left edge of the plan (units): the rooms of the rows under the first start there. */ x0: number; width: number; depth: number; rooms: { id: string; name: string; x: number; z: number; w: number; d: number; kind: string; sessions: number; wait: number; x2: number }[]; sign: number }
export interface PerfSample { fps: number; avg: number; p99: number; draws: number; triangles: number; agents: number; rooms: number; frames: number }

const finite = (v: number): boolean => Number.isFinite(v);
/** A room the engine removed stays drawn at most this long (ms) while a character still walks out of it. */
const ROOM_HOLD_MS = 8000;
const realHour = (): number => { const d = new Date(); return d.getHours() + d.getMinutes() / 60; };

export class PixelWorld {
  readonly rig = new PixelRig();
  readonly bubbles: Bubble[] = [];
  layout: FloorLayout | null = null;
  hoveredId: string | null = null;
  hoveredRoom: string | null = null;
  /** The agent chosen with the keyboard (Tab, arrows): outlined on the floor, its card is shown, Enter opens its conversation. */
  focusedId: string | null = null;
  selectedId: string | null = null;
  /** Option held: every agent that can be clicked wears its brass marker, as if pointed at. */
  reveal = false;
  /** Agents put forward (hovering a toolbar tool): the others fade. Null: everyone. */
  spotlight: ReadonlySet<string> | null = null;
  talkPrompt: { id: string; x: number; y: number } | null = null;
  perf: PerfSample = { fps: 0, avg: 0, p99: 0, draws: 0, triangles: 0, agents: 0, rooms: 0, frames: 0 };
  backend = 'canvas2d';
  firstFrame = false;
  typing = false;
  hourOverride: number | null = null;
  onFrame: (() => void) | null = null;
  onFirstFrame: (() => void) | null = null;
  /** Closes the top layer set over the scene and says whether there was one: Escape closes it before the conversation. */
  closeOverlay: (() => boolean) | null = null;
  private returnTo: HTMLElement | null = null;

  private ctx!: CanvasRenderingContext2D;
  private dpr = window.devicePixelRatio || 1;
  private dir = { key: '', T: null as any };
  private plan: PixelPlan | null = null;
  /** The picture a zoom cut away from with reduced motion, and when (`dissolveCut`). */
  private cutPicture = { canvas: document.createElement('canvas'), at: -Infinity };
  /** What the camera keeps in view, and when it frames again (framing.ts). */
  private readonly framing = new Framing({
    rig: this.rig, plan: () => this.plan, session: (id) => this.client.model.sessions.get(id),
    roomOf: (id) => this.standsIn(id), relayout: () => this.queueResize(),
  });
  /** The canvas holds a picture (false until the first frame, and after a resize clears it). */
  private painted = false;
  /** The office's picture: the baked floor, the scene painted over it, their caches (scene.ts). */
  private readonly painter = new ScenePainter();
  private agents = new Map<string, PxAgent>();
  private player: PxAgent | null = null;
  /** The office cat: it wanders, sits down, naps on the rugs. Never counted as an agent. */
  private cat: PxAgent | null = null;
  private catUntil = 0;
  /** The agent the cat sits by, or walks to, because it has waited a few minutes for the person (#82, P11). */
  private catWith: string | null = null;
  private catCheckAt = 0;
  /** A pat on the cat (#82, P12): since and until when (ms), woken from a nap (a puff, not a heart), and whether it sat by an agent. */
  private catPet: CatPet | null = null;
  private keys = new Set<string>();
  private raf = 0;
  private running = false;
  private last = 0;
  private t0 = performance.now();
  private screenOf = new Map<string, { x: number; y: number; scale: number }>();
  private pending: string | null = null;
  private roomBorn = new Map<string, number>();
  /** Rooms the engine removed while someone was still in them (an archived conversation's character walking out): drawn until
   *  everyone is out, so the floor is not laid out again under their feet (`holdRoom`). */
  private leaving = new Map<string, { room: Room; until: number }>();
  private rebuildTimer: ReturnType<typeof setTimeout> | null = null;
  private dirCheck = 0;
  /** The frames' timings behind `perf` (perf.ts). */
  private readonly meter = new PerfMeter();
  /** Content capacity and cabin owners. Projects follow active teams; special rooms retain the delayed shrink. */
  private capBook: CapBook = new Map();
  private capClock = 0;
  private resizeTimer: ReturnType<typeof setTimeout> | null = null;
  private systemReduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  private listeners: (() => void)[] = [];
  /** Branches of the floor: recomputed only when a session changes, never on every frame. */
  private branchMapCache: BranchMap | null = null;
  /** How many of its subagents each agent has at work right now: a brass "+N" over its head tells the agent from its assistants. */
  private assistantCount = new Map<string, number>();
  /** "Show assistants" setting: off, no subagent is drawn or takes a desk (the agent keeps its "+N"). */
  private showAssistants = prefs.assistants();
  /** The "Assistant" labels drawn on screen now (world pixels): a click on one is a click on its assistant (`agentAt`), and the
   *  next label drawn stays clear of them (`drawLabels`). */
  private labelHits: LabelHit[] = [];
  /** What each project room's memory cabinet shows (count, recent mark), set by the memory panel. */
  private memoryLook = new Map<string, MemoryLook>();
  private cabinets: MemoryCabinet[] = [];
  /** Manhattan beyond the office (issue #135), painted off the rendering thread when a worker is available. */
  readonly city = new CityView(typeof Worker === 'undefined' ? null : () => new Worker(workerScriptURL(cityWorkerUrl), { type: 'module' }));
  /** The weather over Manhattan: what the host last read for the person's city (city/weather.ts). */
  readonly weather = new CityWeather();
  /** The city as this world shows it: the island, the office dissolving into it, the weather, when it is drawn again (city-link.ts). */
  private readonly cityLink = new CityLink(this.city, this.weather);
  /** Today's seasonal decorations (Settings › Office), re-read each minute and on a settings change. */
  private season: Season = NO_SEASON;
  constructor(readonly canvas: HTMLCanvasElement, readonly client: Client, readonly events: Bus<AppEvents>) {}

  init(): Promise<void> {
    const ctx = this.canvas.getContext('2d', { alpha: false });
    if (ctx === null) return Promise.reject(new Error('Canvas 2D unavailable'));
    this.ctx = ctx;
    this.canvas.style.imageRendering = 'pixelated';
    this.resize();
    // The canvas and the fit follow the window, once per frame.
    window.addEventListener('resize', () => this.queueResize());
    bindInput(this.canvas, this, {
      catAt: (x, y) => catAt(this.cat, this.rig, x, y), toFloor: (x, y) => this.toInternal(x, y), plan: () => this.plan, player: () => this.player,
      cat: () => this.cat, keys: this.keys,
    });
    this.rig.onFit = () => this.fitView(false);
    this.rig.locked = () => this.selectedId !== null;
    // The studio in full screen keeps to the space the panels leave: it follows them when they open, close or are resized (once a frame).
    this.listeners.push(onStageChange(() => this.framing.stageChanged()));
    // The camera frames what has the focus: the room of the conversation the panel shows, else the whole studio.
    this.listeners.push(this.events.on('conversation-shown', ({ sessionId, shown }) => this.framing.shown(sessionId, shown)));
    this.city.onReady = () => this.cityLink.redraw();
    const bus = this.client.bus;
    this.listeners.push(
      // The office is laid out as soon as the first snapshot arrives, and again on the later ones.
      bus.on('snapshot', () => { this.branchMapCache = null; this.leaving.clear(); if (this.plan === null) this.rebuild(true); else this.scheduleRebuild(); }),
      bus.on('session:updated', (e) => {
        if (e.patch.state !== undefined || e.patch.branch !== undefined || e.patch.worktree !== undefined || e.patch.currentTool !== undefined || e.patch.archived !== undefined) this.branchMapCache = null; }),
      bus.on('room:changed', ({ room }) => { this.leaving.delete(room.id); this.scheduleRebuild(); }),
      bus.on('room:removed', (room) => { if (!this.holdRoom(room)) this.scheduleRebuild(); }),
      bus.on('session:added', () => { this.branchMapCache = null; this.syncAgents(false); }),
      bus.on('session:removed', (s) => { this.branchMapCache = null; const a = this.agents.get(s.id); if (a) leave(this.plan, a); }),
    );
    this.season = this.seasonNow();
    this.pickDirection(true);
    return Promise.resolve();
  }

  /** Branches of the office's sessions (colour, group, two-writer alert). */
  branchMap(): BranchMap {
    if (this.branchMapCache === null) this.branchMapCache = analyzeBranches(this.client.model.sessions.values());
    return this.branchMapCache;
  }
  branchOf(id: string): BranchInfo | undefined { return this.branchMap().byId.get(id); }

  hour(): number { return this.hourOverride ?? realHour(); }
  /** Ambience changed in the settings: the decor is repainted right away. */
  refreshLook(): void { this.pickDirection(true); }
  /** The seasonal decorations for today and the events the person ticked; the floor is laid out again only when they change. */
  refreshSeason(): void { if (this.updateSeason() && this.plan !== null) this.rebuild(false); }
  /** Reads today's season; says whether it changed. */
  private updateSeason(): boolean {
    const next = this.seasonNow();
    if (next.key === this.season.key) return false;
    this.season = next;
    return true;
  }
  private seasonNow(): Season {
    return seasonOf(activeEvents(eventsToday(), enabledEvents(prefs.seasonal(), prefs.seasonalOff())));
  }

  /** Palette of the moment (chat portrait). */
  theme(): Theme | null { return this.dir.T; }

  private resizeQueued = false;
  private queueResize(): void {
    if (this.resizeQueued) return;
    this.resizeQueued = true;
    requestAnimationFrame(() => { this.resizeQueued = false; this.resize(); });
  }
  private resize(): void {
    this.dpr = window.devicePixelRatio || 1; this.rig.dpr = this.dpr;
    const w = window.innerWidth;
    this.rig.width = w; this.rig.height = window.innerHeight;
    this.canvas.width = Math.round(w * this.dpr); this.canvas.height = Math.round(window.innerHeight * this.dpr);
    this.canvas.style.width = `${w}px`; this.canvas.style.height = `${window.innerHeight}px`;
    this.painter.invalidate(); this.painted = false;
    this.framing.laidFor(sideWidth());
    if (!this.rig.reframe()) this.rig.clampTarget();
    // During a resize, the floor is only recomputed once the window stops moving.
    if (this.resizeTimer !== null) clearTimeout(this.resizeTimer);
    this.resizeTimer = setTimeout(() => { this.resizeTimer = null; this.scheduleRebuild(); }, 220);
  }

  /** Says whether the floor was laid out again. */
  private pickDirection(force: boolean): boolean {
    const d = directionFor(this.hour(), prefs.ambiance());
    if (!force && d.key === this.dir.key) return false;
    this.dir = d;
    if (this.plan === null) return false;
    this.rebuild(false);
    return true;
  }

  // ------------------------------------------------------------------ loop

  start(): void {
    if (this.running) return;
    this.running = true; this.last = performance.now();
    const loop = (now: number): void => {
      if (!this.running) return;
      this.raf = requestAnimationFrame(loop);
      this.frame(now);
    };
    this.raf = requestAnimationFrame(loop);
  }
  stop(): void { this.running = false; cancelAnimationFrame(this.raf); }

  private frame(now: number): void {
    const dt = Math.min(0.05, (now - this.last) / 1000); this.last = now;
    const t = (now - this.t0) / 1000;
    if (now - this.dirCheck > 60000) {
      this.dirCheck = now;
      // A new hour and a new day can come together (midnight): one rebuild for both.
      const season = this.updateSeason();
      if (!this.pickDirection(false) && season && this.plan !== null) this.rebuild(false);
    }
    const motion = prefs.motion();
    this.rig.reduce = motion === 'reduced' ? true : motion === 'full' ? false : this.client.motionKnown ? this.client.motionReduced : this.systemReduce;
    this.followStage();
    if (this.rig.update(dt)) this.holdPicture(now);
    // Once the office has dissolved into Manhattan it is not drawn: its agents, its room sizes and its overlays wait until it shows again.
    const city = this.rig.inCity, officeAlpha = cityMix(this.rig.cityProgress).office, office = officeAlpha > 0;
    if (this.plan !== null && office) this.tickAgents(dt, Date.now(), t);
    if (this.plan !== null && office && now - this.capClock > 250) { this.capClock = now; this.syncSubs(); const caps = this.refreshCaps(now), out = this.releaseRooms(now); if (caps || out) this.scheduleRebuild(); }
    if (city) this.drawCity(t); else this.draw(t);
    this.dissolveCut(now);
    this.painted = true;
    this.updateOverlays(officeAlpha > 0.5);
    // Measurements.
    const m = this.meter.add(dt);
    if (m !== null) this.perf = { ...m, draws: 0, triangles: 0, agents: this.agents.size, rooms: this.plan?.rooms.size ?? 0, frames: this.perf.frames };
    this.perf.frames++;
    this.onFrame?.();
    if (!this.firstFrame) { this.firstFrame = true; this.onFirstFrame?.(); }
  }

  // ------------------------------------------------------------------ floor

  /** A room the engine removed (its last conversation archived) while a character is still in it: it stays in the plan until they
   *  have walked out (`releaseRooms`), at most `ROOM_HOLD_MS`; says whether it is held. Otherwise it goes at the next rebuild. */
  private holdRoom(room: Room): boolean {
    if (!this.someoneIn(room.id)) return false;
    this.leaving.set(room.id, { room, until: performance.now() + ROOM_HOLD_MS });
    return true;
  }
  /** A character stands inside this room of the plan. */
  private someoneIn(roomId: string): boolean {
    const r = this.plan?.rooms.get(roomId);
    if (r === undefined) return false;
    for (const a of this.agents.values()) if (a.ux >= r.x && a.ux <= r.x + r.w && a.uy >= r.z && a.uy <= r.z + r.d) return true;
    return false;
  }
  /** Lets go of the removed rooms everyone has walked out of, or held long enough; says whether one went. */
  private releaseRooms(now: number): boolean {
    let out = false;
    for (const [id, held] of this.leaving) if (now >= held.until || !this.someoneIn(id)) { this.leaving.delete(id); out = true; }
    return out;
  }

  /** The office laid out again in a moment (nothing before the first snapshot has laid it out). */
  private scheduleRebuild(): void {
    if (this.plan === null || this.rebuildTimer !== null) return;
    this.rebuildTimer = setTimeout(() => { this.rebuildTimer = null; this.rebuild(false); }, 30);
  }

  /** Lays the office out from the model's rooms; `initial`: from scratch, the characters at their places (no arrival). */
  private rebuild(initial: boolean): void {
    const model = this.client.model;
    // The rooms, and those removed that a character is still walking out of (`holdRoom`).
    const held = [...this.leaving.values()].map((x) => x.room).filter((r) => !model.rooms.has(r.id));
    const rooms = [...model.rooms.values(), ...held];
    this.refreshCaps(performance.now());
    const { layout, sources } = layFloor(rooms, this.capBook, this.rig.view(), this.dpr);
    const old = this.plan;
    const T = this.dir.T;
    this.painter.keep(!initial && old !== null, this.rig.reduce);
    const plan = buildPlan(T, layout, sources, this.season);
    const demoActive = model.demo?.active === true;
    this.cabinets = addMemoryCabinets(plan, T, rooms.filter((r) => hasMemoryCabinet(r, r.projectId === null ? undefined : model.projects.get(r.projectId), demoActive)).map((r) => r.id), (id) => this.memoryLook.get(id) ?? { count: 0, latestAt: null });
    if (!initial && old !== null) { const now = performance.now(); for (const id of plan.rooms.keys()) if (!old.rooms.has(id)) { this.roomBorn.set(id, now); } }
    this.plan = plan; this.layout = layout;
    this.rig.geom = { fw: plan.fw, fh: plan.fh, ox: plan.ox };
    // The elevator's doors rise 18 px above the floor's first row (z = 0): the highest thing of the office.
    this.rig.office = { x0: plan.ox + plan.x0 * N.U, y0: N.FY - 20, x1: plan.ox + plan.width * N.U, y1: N.FY + plan.depth * N.D };
    this.painter.bake(plan, T);
    // The camera fits the whole floor, the office centred, until the person zooms or pans; the floor then never leaves the window.
    // A camera out in Manhattan stays there (its scale follows the new plan, the island's picture does not move).
    const rig = this.rig, city = rig.cityTarget, resting = Math.abs(rig.zoom.x - rig.zoom.to) < 1e-3;
    rig.homeS = rig.fitScale(plan.fw, plan.fh);
    const rests = officeRests(rig.homeS * rig.dpr);
    rig.glanceS = rests.glance / rig.dpr;
    rig.minS = rests.overview / rig.dpr;
    this.framing.refit(initial);
    this.syncCity();
    if (city && !initial) { rig.zoom.to = Math.log(rig.cityS); if (resting) rig.zoom.snap(); }
    // Characters find their seat or their spot again in the new plan (cast.ts).
    reseat({ plan, agents: this.agents, model });
    // The cat by an agent finds it again in the new plan.
    const cat = this.cat;
    if (cat !== null && this.catWith !== null) { this.catWith = null; cat.path = []; cat.moving = false; cat.goal = null; unstick(plan, cat); }
    this.syncAgents(initial);
  }

  /** Manhattan for this window and ambience: its raster painted in the background. */
  private syncCity(): void { this.cityLink.setup(this.rig, this.dpr, this.dir); }
  /** True while the camera shows something of Manhattan (on its way out or back included). */
  inCity(): boolean { return this.rig.inCity; }
  /** How far the camera is on its way to Manhattan: 0 in the office (its overview and closer), 1 at Manhattan, the lock screen. */
  cityProgress(): number { return this.rig.cityProgress; }
  /** The floor's own controls (mini-map, memory buttons) show: in the office, with no conversation open. */
  floorChromeVisible(): boolean { return !this.rig.inCity; }
  /** Back to the fitted framing of the office. */
  fit(): void { this.rig.zoomTo(this.rig.homeS); }
  /** The whole studio in full screen, from any zoom (the city included): the zoom box's first button, and the 0 key. */
  fill(): void { this.rig.fill(); }
  /** One zoom step from the buttons or the keys, around the middle of the stage (the space the panels leave). */
  zoomBy(factor: number): void { this.rig.zoomBy(factor, { x: (stageLeft() + stageWidth()) / 2, y: this.rig.height / 2 }); }
  /** Manhattan shown with the camera at rest and nothing falling over it: a still picture. */
  cityAtRest(): boolean { return this.rig.cityTarget && Math.abs(this.rig.zoom.x - this.rig.zoom.to) < 1e-3 && !this.weatherMoving(); }
  /** Rain or snow falls over Manhattan in view, motion not reduced: the picture changes at the weather's tick (8 a second). */
  weatherMoving(): boolean { return this.rig.inCity && this.weather.falls && !this.rig.reduce; }
  /** The office where the camera rests, nobody walks or fades, no room is being born and no picture dissolves into the next: only its
   *  animation tick (8 a second) changes the picture (the cat walks, and the heart or puff of a pat rises, at that tick too). */
  officeAtRest(): boolean {
    return !this.rig.cityTarget && !this.rig.inCity && this.rig.resting && !this.anyoneMoving() && this.roomBorn.size === 0
      && this.painter.settled(this.rig.reduce)
      && settleProgress(performance.now() - this.cutPicture.at, false) >= 1;
  }
  private anyoneMoving(): boolean {
    if (this.player?.moving === true) return true;
    // A refill in the break room walks at the animation tick: it keeps the office calm, like the cat (#137).
    for (const a of this.agents.values()) if ((a.moving && a.errand?.calm !== true) || a.alpha < 1) return true;
    return false;
  }
  /** Back to the office from Manhattan: the zoom returns to the fitted floor. */
  enterOffice(): void { if (this.rig.cityTarget || this.rig.inCity) this.rig.zoomTo(this.rig.homeS); }
  /** Frames the whole floor at the largest crisp scale (framing.ts). */
  private fitView(snap: boolean): void { this.framing.fit(snap); }

  /** The rooms' capacities and cabin owners (capacity.ts); says whether they changed. */
  private refreshCaps(now: number): boolean { return refreshCaps(this.capBook, this.office(), this.showAssistants, now); }
  /** What the characters' rules read (agent.ts). */
  private office(): Office { return { plan: this.plan, agents: this.agents, model: this.client.model }; }

  /** Creates the missing characters from the model (arrival by elevator, except on load). */
  private syncAgents(initial: boolean): void {
    const plan = this.plan;
    if (plan === null) return;
    const model = this.client.model;
    if (this.player === null && prefs.avatar()) {
      const e = plan.elevator;
      this.player = this.newAgent('__player', 'player', PLAYER_LOOK, 0, { x: e.x + 0.6, z: e.z + 0.6 });
    }
    if (this.cat === null) {
      this.cat = makeCat(plan.elevator);
      unstick(plan, this.cat);
      this.catUntil = performance.now() + 4000;
    }
    const wall = Date.now();
    for (const s of model.sessions.values()) {
      if (s.archived) continue;
      // A session back while its character still walks out (the demo started again, an archive undone): that one goes, a new one comes
      // in. Kept, the leaving one would vanish at the door and leave the session with no one.
      const old = this.agents.get(s.id);
      if (old !== undefined && !old.gone) continue;
      if (old !== undefined) this.agents.delete(s.id);
      const a = this.newAgent(s.id, 'session', lookFor(s), s.appearanceSeed, plan.elevator);
      a.deco = deskOf(s); a.pref = s.persona;
      a.roomId = s.roomId;
      const resting = intentOf(s, wall).kind === 'pause';
      if (!resting) a.seat = claimSeat(this.office(), a);
      if (initial && a.seat !== null) placeAtSeat(a);
      else if (initial && resting) this.takeSpot(a, true);
      else if (!initial) { a.arriving = true; a.holdUntil = performance.now() + 200 * [...this.agents.values()].filter((x) => x.holdUntil > performance.now()).length; }
    }
    this.syncSubs(initial);
  }

  /** The assistants at work get their characters (cast.ts); the agents' "+N" follows. */
  private syncSubs(initial = false): void {
    const plan = this.plan;
    if (plan === null) return;
    arriveAssistants({ plan, agents: this.agents, model: this.client.model }, this.assistantCount, this.showAssistants, initial);
  }

  private newAgent(id: string, kind: PxAgent['kind'], look: unknown[], seed: number, p: Pt): PxAgent {
    const a = makeAgent(id, kind, look, seed, p);
    if (kind === 'player') this.player = a; else this.agents.set(id, a);
    return a;
  }

  /** A free spot of the break room (desks.ts). */
  private takeSpot(a: PxAgent, instant: boolean): boolean { return takeSpot(this.plan, a, instant) !== null; }

  // ------------------------------------------------------------------ walking (walking.ts)

  private cellOf(p: Pt): Cell { return cellOf(this.plan as PixelPlan, p); }
  private go(a: PxAgent, to: Pt, goal: PxAgent['goal'], final: Pt | null): boolean { return go(this.plan, a, to, goal, final); }
  private step(a: PxAgent, dt: number, speed: number): void { step(a, dt, speed); }

  // ------------------------------------------------------------------ truth

  private tickAgents(dt: number, now: number, t: number): void {
    const perfNow = performance.now();
    liveAgents({ plan: this.plan as PixelPlan, agents: this.agents, model: this.client.model }, dt, now, t, perfNow, this.rig.reduce);
    const p = this.player;
    if (p !== null) this.playerTick(p, dt);
    if (this.cat !== null) this.catTick(this.cat, dt, perfNow, now);
    this.framing.keepAgent();
  }
  /** The room an agent's character stands in, once it has arrived (null while it walks; undefined: no such character). */
  private standsIn(id: string): string | null | undefined {
    const a = this.agents.get(id);
    if (a === undefined) return undefined;
    if (a.moving || this.plan === null) return null;
    for (const r of this.plan.rooms.values()) if (a.ux >= r.x && a.ux <= r.x + r.w && a.uy >= r.z && a.uy <= r.z + r.d) return r.id;
    return null;
  }

  /** The cat: nap on a rug (20 to 40 s), slow stroll to a free cell, sitting pause. An agent that has waited a few minutes for the
   *  person gets its visit (#82, P11): it sits by its desk facing the room until the wait ends. A pat (P12) holds it a moment. */
  private catTick(c: PxAgent, dt: number, now: number, wall: number): void {
    const plan = this.plan as PixelPlan, pet = this.catPet;
    if (pet !== null) {
      if (now < pet.until) return;
      this.catPet = null;
      // Back by its agent if it sat there; otherwise a moment awake, then its life goes on (and a visit is looked for again).
      if (pet.visiting && this.catWith !== null) c.cur = 'visit';
      else { this.catWith = null; c.cur = 'sit'; this.catUntil = now + 3000; }
    }
    if (now >= this.catCheckAt) { this.catCheckAt = now + 500; this.catVisit(c, wall, now); }
    if (c.moving) {
      this.step(c, dt, 0.9);
      if (!c.moving) {
        if (c.goal === 'visit') { c.cur = 'visit'; c.face = 'S'; }
        else { c.cur = c.goal === 'spot' ? 'sleep' : 'sit'; this.catUntil = now + (c.cur === 'sleep' ? 20000 + (now % 20000) : 5000 + (now % 5000)); }
        c.goal = null;
      }
      return;
    }
    if (this.catWith !== null || now < this.catUntil) return;
    const rugs = plan.zones.filter((z) => z[4] === 'rug');
    const r = N.rng(Math.floor(now / 1000));
    if (rugs.length > 0 && r() < 0.55) {
      const z = rugs[Math.floor(r() * rugs.length)];
      this.go(c, { x: z[0] + 0.8 + r() * Math.max(0.1, z[2] - 1.6), z: z[1] + z[3] - 0.5 }, 'spot', null);
    } else {
      for (let k = 0; k < 12; k++) {
        const pt = { x: plan.x0 + 1 + r() * (plan.width - plan.x0 - 2), z: 1 + r() * (plan.depth - 2) };
        if (freeCell(plan, this.cellOf(pt))) { this.go(c, pt, 'free', null); break; }
      }
    }
    c.cur = 'walk';
    if (!c.moving) this.catUntil = now + 3000;
  }

  /** Whom the cat sits by (#82, P11): the longest wait for the person once it is a few minutes old (`catVisitOf`); when that wait
   *  ends, its life goes on. With reduced motion, or no way there, it is simply there. */
  private catVisit(c: PxAgent, wall: number, now: number): void {
    const waits: { id: string; since: number }[] = [];
    for (const a of this.agents.values()) if (a.kind === 'session' && !a.gone && a.intent.kind === 'wait') waits.push({ id: a.id, since: a.intent.since });
    const id = catVisitOf(waits, wall);
    if (id === this.catWith) return;
    this.catWith = id;
    const tg = id === null ? undefined : this.agents.get(id);
    c.path = []; c.moving = false; c.goal = null;
    if (tg === undefined) { c.cur = 'sit'; this.catUntil = now + 2000; return; }
    const to = this.besideAgent(tg);
    if (!this.rig.reduce && this.go(c, to, 'visit', null)) { c.cur = 'walk'; return; }
    c.ux = to.x; c.uy = to.z; c.cur = 'visit'; c.face = 'S';
  }
  /** A free cell beside an agent's chair (or beside the agent where it stands), level with it rather than in front, so an office's
   *  front partition hides as little of the cat as it can; otherwise just inside its door. Never on the agent itself: its bubble
   *  and badge stay clear. */
  private besideAgent(a: PxAgent): Pt {
    const plan = this.plan as PixelPlan, base = a.seat !== null && a.pose === 'sit' ? { x: a.seat.x, z: a.seat.z } : { x: a.ux, z: a.uy };
    for (const [dx, dz] of [[1, -0.25], [-1, -0.25], [1, 0.25], [-1, 0.25]]) {
      const cell = this.cellOf({ x: base.x + dx, z: base.z + dz });
      if (freeCell(plan, cell)) return { x: plan.x0 + (cell.i + 0.5) * 0.5, z: (cell.j + 0.5) * 0.5 };
    }
    return a.seat?.approach ?? base;
  }
  /** A pat on the cat, the person's own gesture (#82, P12): a small heart and a roll on its back; woken from a nap, a grumpy puff. */
  petCat(): void {
    const c = this.cat;
    if (c === null || this.catPet !== null) return;
    const now = performance.now(), grumpy = c.cur === 'sleep' && !c.moving;
    this.catPet = { at: now, until: now + (grumpy ? 1400 : 1800), grumpy, visiting: c.cur === 'visit' };
    c.path = []; c.moving = false; c.goal = null; c.cur = grumpy ? 'huff' : 'roll';
  }

  private playerTick(p: PxAgent, dt: number): void {
    if (this.typing) this.keys.clear();
    if (walkAvatar(this.plan as PixelPlan, p, dt, this.keys)) this.pending = null;
    if (this.pending !== null && p.path.length === 0) {
      const id = this.pending, tg = this.agents.get(id);
      this.pending = null;
      if (tg !== undefined) { const dx = tg.ux - p.ux, dz = tg.uy - p.uy; p.face = Math.abs(dx) > Math.abs(dz) ? (dx > 0 ? 'E' : 'W') : dz > 0 ? 'S' : 'N'; this.openConversation(id); }
    }
  }

  // ------------------------------------------------------------------ drawing

  /** Internal pixels → CSS points, and back (screen.ts). */
  private toScreen(px: number, py: number): { x: number; y: number } { return toScreen(this.rig, px, py); }
  private toInternal(x: number, y: number): { px: number; py: number } { return toFloor(this.rig, x, y); }

  /** The office: the floor over the stage's ink, or (`alpha` < 1, no clear) over the city while the camera leaves or comes back. */
  private draw(t: number, alpha = 1, clear = true): void {
    const ctx = this.ctx, W = this.canvas.width, Hc = this.canvas.height;
    ctx.imageSmoothingEnabled = false;
    this.cityLink.redraw();
    if (this.plan === null) { ctx.setTransform(1, 0, 0, 1, 0, 0); ctx.fillStyle = RAMPS.graphite[0]; ctx.fillRect(0, 0, W, Hc); return; }
    this.paintScene(t);
    const s = this.rig.s, K = s * this.dpr, g = this.rig.geom;
    const pcx = g.ox + this.rig.cx.x * N.U, pcy = N.FY + this.rig.cz.x * N.D;
    const ox = Math.round((this.rig.width / 2 - pcx * s) * this.dpr), oy = Math.round((this.rig.height / 2 - pcy * s) * this.dpr);
    if (!finite(K) || !finite(ox) || !finite(oy)) { this.recoverCamera(); return; }
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    if (clear) { ctx.fillStyle = this.dir.T.ink; ctx.fillRect(0, 0, W, Hc); }
    this.painter.lay(ctx, K, ox, oy, alpha, this.rig.reduce, this.dir.T, this.dpr, this.labelHits);
  }

  /** Manhattan: the island, the office dissolving over it, the weather. Nothing is redrawn while the camera rests and the weather
   *  stands still: the frame is a blit or nothing. */
  private drawCity(t: number): void {
    this.cityLink.draw(this.ctx, this.rig, this.dpr, this.dir, t, (alpha) => this.draw(t, alpha, false));
  }

  /** The studio in full screen frames itself again in the space a panel that moved leaves (framing.ts). */
  private followStage(): void { this.framing.follow(); }
  /** Reduced motion: the last picture is kept, to dissolve from it into the one the camera cut to (as short as a reflow's dissolve). */
  private holdPicture(now: number): void {
    if (!this.painted) return;
    const c = this.cutPicture.canvas;
    c.width = this.canvas.width; c.height = this.canvas.height;
    c.getContext('2d')?.drawImage(this.canvas, 0, 0);
    this.cutPicture.at = now;
  }
  private dissolveCut(now: number): void {
    const c = this.cutPicture.canvas, p = settleProgress(now - this.cutPicture.at, false);
    if (p >= 1) { if (c.width > 1) { c.width = 1; c.height = 1; } return; }
    const ctx = this.ctx;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.globalAlpha = 1 - p; ctx.drawImage(c, 0, 0); ctx.globalAlpha = 1;
    // The city redraws nothing while its picture stays the same: under the dissolve it must, or the old picture would pile up.
    this.cityLink.redraw();
  }

  /** Last safety net: if the camera is lost, it returns to the floor's entry framing. */
  private recoverCamera(): void {
    this.fitView(true);
    this.painter.invalidate();
  }

  /** This frame's scene (scene.ts): the plan, the part in view, the characters and what the world says of them. */
  private paintScene(t: number): void {
    const a0 = this.toInternal(0, 0), a1 = this.toInternal(this.rig.width, this.rig.height);
    this.painter.paint({
      plan: this.plan as PixelPlan, a0, a1, moving: this.anyoneMoving(), roomBorn: this.roomBorn, agents: this.agents, player: this.player, cat: this.cat,
      T: this.dir.T, t, s: this.rig.s, reduce: this.rig.reduce, spotlight: this.spotlight, hoveredId: this.hoveredId, selectedId: this.selectedId,
      focusedId: this.focusedId, reveal: this.reveal, branches: () => this.branchMap(), helpers: this.assistantCount, sessions: this.client.model.sessions,
      catPet: this.catPet,
    });
  }

  // ------------------------------------------------------------------ interface

  /** Bubbles, card anchors and the prompt to talk; none while the office is not shown (out in the city, nothing is hovered either). */
  private updateOverlays(office = true): void {
    this.screenOf.clear();
    this.bubbles.length = 0;
    this.talkPrompt = null;
    if (!office) { this.hoveredId = null; this.hoveredRoom = null; return; }
    if (this.plan === null) return;
    const s = this.rig.s, p = this.player;
    let near: { id: string; d: number } | null = null;
    for (const a of this.agents.values()) {
      if (a.kind === 'player' || a.gone) continue;
      const sc = this.toScreen(N.sx(a.ux), N.sy(a.uy));
      this.screenOf.set(a.id, { x: sc.x, y: sc.y, scale: s });
      const i = a.intent, topY = sc.y - (a.pose === 'sit' ? 31 : 34) * s;
      if (i.kind === 'tool') this.bubbles.push({ id: a.id, kind: 'tool', icon: i.icon, label: i.label, x: sc.x, y: topY, priority: 1, terminal: i.family === 'command', selected: a.id === this.selectedId });
      else if (i.kind === 'error') this.bubbles.push({ id: a.id, kind: 'error', icon: 'error', label: '', x: sc.x, y: topY, priority: 3, terminal: false, selected: a.id === this.selectedId });
      // The avatar talks to agents only: an assistant is reached through its agent.
      if (p !== null && a.kind !== 'sub') { const d = Math.hypot(a.ux - p.ux, a.uy - p.uy); if (d < 1.8 && (near === null || d < near.d)) near = { id: a.id, d }; }
    }
    if (near !== null && this.selectedId === null) { const sc = this.screenOf.get(near.id); if (sc) this.talkPrompt = { id: near.id, x: sc.x, y: sc.y - 34 * s }; }
  }

  screenOfAgent(id: string): { x: number; y: number; scale: number } | undefined { return this.screenOf.get(id); }

  /** `subagentId`: one of its assistants was clicked, which the conversation names. */
  openConversation(id: string, subagentId?: string): void {
    // What had the focus when the conversation opens ("waiting" button, dashboard row, scene): we return to it on close.
    if (this.selectedId === null) { const at = document.activeElement; this.returnTo = at instanceof HTMLElement && at !== document.body && at !== this.canvas ? at : null; }
    this.selectedId = id;
    this.events.emit('open-conversation', { sessionId: id, subagentId });
    this.events.emit('session-focus', { sessionId: id });
  }
  closeConversation(): void {
    const id = this.selectedId;
    this.selectedId = null;
    this.events.emit('close-conversation', { sessionId: id });
    this.events.emit('session-focus', { sessionId: null });
    if (id !== null) this.restoreFocus(id);
  }
  /** The focus returns to whatever opened the conversation if it is still there; otherwise to the scene, where the agent frame lands on the same agent again (keyboard) to continue without a mouse. */
  private restoreFocus(id: string): void {
    const back = this.returnTo;
    this.returnTo = null;
    if (back !== null && back.isConnected && back.getClientRects().length > 0 && getComputedStyle(back).visibility !== 'hidden') { back.focus({ preventScroll: true }); return; }
    // Closed from the keyboard (the scene or a conversation field had the focus): the frame lands on the same agent again. Set before the focus, which then does not have to pick an agent.
    if (this.focusedId === id || document.activeElement?.closest('.cw') != null) this.focusedId = id;
    this.canvas.focus({ preventScroll: true });
  }

  /** The floor's agents in reading order: room by room (top to bottom, left to right), then by seat. Assistants and the cat are not part of it. */
  focusOrder(): string[] { return readingOrder(this.agents.values(), this.plan?.rooms); }
  private setFocus(id: string | null): void {
    this.focusedId = id;
    const a = id === null ? undefined : this.agents.get(id);
    if (a !== undefined) this.revealAgent(a);
  }
  /** Keeps an agent in sight (from the keyboard, the bar, the search): see `PixelRig.reveal`. */
  private revealAgent(a: PxAgent): void { this.rig.reveal(a.ux, a.uy - 1, stageLeft(), stageWidth(), 64); }
  /** Tab / Shift+Tab: the next or previous agent. False at the end of the list: the key then leaves the floor, towards the bar. */
  stepFocus(dir: 1 | -1): boolean {
    const order = this.focusOrder();
    if (order.length === 0) return false;
    const i = this.focusedId === null ? -1 : order.indexOf(this.focusedId);
    const next = i < 0 ? (dir > 0 ? 0 : order.length - 1) : i + dir;
    if (next < 0 || next >= order.length) return false;
    this.setFocus(order[next]);
    return true;
  }
  /** Arrows (no avatar): the nearest agent in that direction; with no choice yet, the one at the centre of the screen. */
  moveFocus(dir: 'left' | 'right' | 'up' | 'down'): boolean {
    const from = this.focusedId === null ? undefined : this.agents.get(this.focusedId);
    const list = this.focusOrder().map((id) => this.agents.get(id)).filter((a): a is PxAgent => a !== undefined);
    if (list.length === 0) return false;
    if (from === undefined) { this.setFocus(closestTo(list, this.rig.cx.to, this.rig.cz.to).id); return true; }
    const best = nextToward(list, from, dir);
    if (best === null) return false;
    this.setFocus(best.id);
    return true;
  }

  /** "Show assistants" setting. Off: the assistants leave the floor at once and free their desks; on: they come back to work. */
  setAssistants(on: boolean): void {
    this.showAssistants = on;
    if (on) { this.syncSubs(); return; }
    for (const a of [...this.agents.values()]) if (a.kind === 'sub') { releaseDesk(a); this.agents.delete(a.id); }
    if (this.hoveredId !== null && parseAssistantId(this.hoveredId) !== null) this.hoveredId = null;
  }

  /** "Avatar" setting: without an avatar, no character to drive, and a click on an agent opens its conversation. */
  setAvatar(on: boolean): void {
    if (!on) { this.player = null; this.pending = null; this.keys.clear(); this.talkPrompt = null; return; }
    if (this.player === null && this.plan !== null) this.syncAgents(true);
  }

  /** The agent of this session is in the office (an archived or unknown session has none). */
  hasAgent(id: string): boolean { return this.agents.has(id); }
  /** Click on an agent: the avatar joins it, then the conversation opens. `instant`, or no avatar: opens without walking. Once the
   *  panel shows the conversation, the camera frames the agent's room (`frameSession`). */
  walkToAgent(id: string, instant: boolean, subagentId?: string): void {
    const tg = this.agents.get(id), p = this.player;
    if (tg === undefined) return;
    if (this.rig.cityTarget) this.fit();
    if (instant || p === null) { this.pending = null; this.openConversation(id, subagentId); return; }
    const base = tg.pose === 'sit' && tg.seat !== null ? tg.seat.approach : { x: tg.ux, z: tg.uy + 0.8 };
    this.go(p, base, 'free', null);
    this.pending = id;
  }
  /** Brings an agent into view from outside the scene (the bar, the search, the dashboard): the city comes back to the office, a view the
   *  person framed moves only if the agent is out of it (beside the panels), by the smallest pan. */
  focusAgent(id: string): void {
    const a = this.agents.get(id);
    if (a === undefined) return;
    if (this.rig.cityTarget) this.fit();
    else this.revealAgent(a);
  }
  walkTo(pt: Pt): void { const p = this.player; if (p === null) return; this.pending = null; this.go(p, pt, 'free', null); }
  /** Frames a room of the office whole in the stage, its back wall and plate included, and keeps it framed through panels and
   *  reflows until the person zooms or pans. False when the plan has no such room. */
  frameRoom(roomId: string): boolean { return this.framing.frameRoom(roomId); }
  /** Frames the room of a conversation's agent (an assistant's: its agent's): where the agent is now, else its own room (once it
   *  is laid out). */
  frameSession(id: string): void { this.framing.frameSession(id); }

  /** What a room's memory cabinet shows. Redraws the scene on the next frame. */
  setMemoryLook(roomId: string, look: MemoryLook): void {
    const old = this.memoryLook.get(roomId);
    if (old?.count === look.count && old.latestAt === look.latestAt) return;
    this.memoryLook.set(roomId, look);
    this.painter.invalidate();
  }
  // Where the floor's things are for the interface (screen.ts).
  /** Screen boxes of the memory cabinets, for the buttons laid over them. */
  memoryScreens(): { roomId: string; x: number; y: number; w: number; h: number }[] { return memoryScreens(this.cabinets, this.rig); }
  /** The floor as the minimap draws it: its bounds, its rooms with their agents and their waits. */
  floorView(): FloorView { return floorView(this.plan, this.layout, this.client.model.sessions.values()); }
  /** Screen frames of the rooms' painted plates: bubbles keep clear of them so as never to hide a name, and a button lies over each. */
  plaqueRects(): { roomId: string; x: number; y: number; w: number; h: number }[] { return plaqueRects(this.plan, this.rig); }
  /** Screen box of a room of the office, its back wall included (the guided tour frames it); null out in the city. */
  roomScreen(roomId: string): { x: number; y: number; w: number; h: number } | null { return roomScreen(this.plan, this.rig, roomId); }
  /** Where the agents and their assistants stand on screen (their feet) this frame; none out in the city. */
  agentScreens(): { id: string; sub: boolean; x: number; y: number; scale: number }[] { return agentScreens(this.screenOf, this.agents); }
  viewRect(): { x0: number; z0: number; x1: number; z1: number } { return viewRect(this.rig); }
  /** The whole floor is in `v`, the view (at the fit, or farther): a map of it would only repeat the scene. */
  wholeFloorInView(v = this.viewRect()): boolean { return wholeFloorInView(this.plan, v); }
  agentPositions(): { id: string; x: number; z: number; state: string }[] { return agentPositions(this.agents.values(), this.player); }

  /** The agent or assistant under a point of the window, or its label. */
  agentAt(clientX: number, clientY: number): string | null { return agentAt(this.agents, this.labelHits, this.rig, clientX, clientY); }
  /** The room under a point of the window. */
  roomAtPoint(clientX: number, clientY: number): string | null { return roomAtPoint(this.plan, this.rig, clientX, clientY); }

  dispose(): void {
    this.stop(); for (const l of this.listeners) l();
    this.cityLink.dispose();
    this.city.dispose();
  }
}
