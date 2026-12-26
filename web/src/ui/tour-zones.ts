// Where the guided tour's zones are on screen now, for tour.ts to frame them. Apart from index.ts because it asks the whole window
// (the office, the frame, the corner) and remembers which room and which agent a step shows.
import type { PixelWorld as World } from '../pixel/world.ts';
import type { Sidebar } from './sidebar.ts';
import { agentBox, firstInView, type Rect, type TourZone } from './tour-model.ts';

export interface TourZonesDeps {
  root: HTMLElement;
  world: World;
  sidebar: Pick<Sidebar, 'isOpen' | 'el'>;
  /** The top bar's views (the office, the terminals), its tools, the screen kept awake and the text size. */
  views: HTMLElement;
  tools: HTMLElement;
  awake: HTMLElement;
  textSize: HTMLElement;
  /** The buttons of the dashboard and of the help, and the demo's banner. */
  dashboard: HTMLElement;
  help: HTMLElement;
  banner: HTMLElement;
}

export interface TourZones {
  /** Where a zone is on screen (a zone off the screen has no step). */
  locate(zone: TourZone, fresh: boolean): Rect | null;
  /** The room of the agent or assistant a step frames, which the caption stands clear of while it walks; null for other zones. */
  around(zone: TourZone): Rect | null;
  /** The session of the agent the tour framed, whose conversation the terminals' font step opens. */
  agent(): string | null;
}

/** The office's zones are those of its busiest project room, chosen at the step's first look (`fresh`); an agent or an
 *  assistant, one well inside the view, kept while it stays there. The terminals' font is the one of the conversation open, once its
 *  panel has stopped sliding in. */
export function tourZones(d: TourZonesDeps): TourZones {
  const { root, world } = d;
  const rectOf = (el: Element | null): Rect | null => {
    const r = el?.getBoundingClientRect();
    return r === undefined || r.width === 0 || r.height === 0 ? null : { x: r.x, y: r.y, w: r.width, h: r.height };
  };
  /** The rect, when its centre is on the stage (or within `w` × `h`). */
  const inView = (r: Rect | null, w = root.clientWidth, h = root.clientHeight): Rect | null => {
    const cx = r === null ? -1 : r.x + r.w / 2, cy = r === null ? -1 : r.y + r.h / 2;
    return r !== null && cx > 0 && cx < w && cy > 0 && cy < h ? r : null;
  };
  let tourRoomId: string | null = null;
  const tourRoom = (fresh: boolean): string | null => {
    if (fresh) tourRoomId = world.floorView().rooms.filter((r) => r.kind === 'project').sort((a, b) => b.sessions - a.sessions)[0]?.id ?? null;
    return tourRoomId;
  };
  const picked: Partial<Record<TourZone, string>> = {};
  /** The conversation panel lies beside the stage, in the window: its "Aa" once it has stopped sliding in. */
  const termFont = (): Rect | null => {
    const layer = root.querySelector<HTMLElement>('.cw-layer');
    return layer === null || layer.getAnimations().length > 0 ? null : inView(rectOf(layer.querySelector('.sb-font')), window.innerWidth, window.innerHeight);
  };
  function locate(zone: TourZone, fresh: boolean): Rect | null {
    switch (zone) {
      case 'office': { const id = tourRoom(fresh); return id === null ? null : inView(world.roomScreen(id)); }
      case 'agent': case 'assistant': {
        const sub = zone === 'assistant', list = world.agentScreens().filter((a) => a.sub === sub);
        const view = { w: root.clientWidth, h: root.clientHeight };
        const keep = list.find((a) => a.id === picked[zone]);
        const a = keep !== undefined && firstInView([keep], view, 48) !== null ? keep : firstInView(list, view, 48);
        picked[zone] = a?.id;
        return a === null ? null : agentBox(a, sub);
      }
      case 'termfont': return termFont();
      case 'memory': { const id = tourRoom(fresh), all = world.memoryScreens(); return inView(all.find((c) => c.roomId === id) ?? all[0] ?? null); }
      case 'sidebar': return d.sidebar.isOpen() ? rectOf(d.sidebar.el) : null;
      case 'views': return rectOf(d.views);
      case 'awake': return rectOf(d.awake);
      case 'textsize': return rectOf(d.textSize);
      case 'tools': return rectOf(d.tools);
      case 'city': return rectOf(root.querySelector('.zoombox .zoom-out'));
      case 'dashboard': return rectOf(d.dashboard);
      case 'help': return rectOf(d.help);
      case 'demo': return rectOf(d.banner);
    }
  }
  function around(zone: TourZone): Rect | null {
    if (zone !== 'agent' && zone !== 'assistant') return null;
    const a = world.agentScreens().find((s) => s.id === picked[zone]);
    const room = a === undefined ? null : world.roomAtPoint(a.x, a.y);
    return room === null ? null : inView(world.roomScreen(room));
  }
  return { locate, around, agent: () => picked.agent ?? null };
}
