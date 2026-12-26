// What the camera keeps in view: the fit where the app lands, the studio in full screen, or the room of the conversation that shows;
// framed again when a panel opens, closes or is resized, and when the floor is laid out again. Apart from world.ts because it is the
// camera's policy over the floor, where rig.ts is its mechanics.
import type { Session } from '../core/client.ts';
import { sideWidth, stageLeft, stageWidth } from '../core/stage.ts';
import { leadOf } from './agent.ts';
import * as N from './nyc.ts';
import type { PixelPlan } from './plan.ts';
import type { PixelRig } from './rig.ts';

/** What rises above a room's back wall (floor px): its plate and its memory cabinet's sign; a framed room keeps them in view. */
const ROOM_SIGNS = 12;

export interface FramingDeps {
  rig: PixelRig;
  /** The office's plan (null until it is laid out). */
  plan(): PixelPlan | null;
  session(id: string): Session | undefined;
  /** The room an agent's character stands in now (undefined: it has none in the office). */
  roomOf(id: string): string | null | undefined;
  /** The office laid out and fitted again for the view, as for a resize. */
  relayout(): void;
}

export class Framing {
  /** A panel opened, closed or changed width since the last frame. */
  private stageMoved = false;
  /** The sidebar's width the floor was last laid out for (`follow` lays it out again when it changes). */
  private laidSide = 0;
  /** The room the camera keeps framed (`PixelRig.framing` is `room`): the room of the conversation that has the focus, or one asked
   *  for. */
  private focusRoomId: string | null = null;
  /** The conversation whose agent's room the camera keeps framed: when the agent walks to another room (its desk, the break room),
   *  the camera glides there (`keepAgent`). Null once the person frames something else. */
  private followed: string | null = null;
  /** A conversation whose room is to be framed once the office lays it out (it was not in the plan yet). */
  private pendingFrame: string | null = null;
  /** The whole studio is to be framed once the conversation panel has slid away (a timer; null when none is due). */
  private fillDue: ReturnType<typeof setTimeout> | null = null;

  constructor(private readonly d: FramingDeps) {}

  /** A panel opened, closed or was resized: the next frame follows it (`follow`). */
  stageChanged(): void { this.stageMoved = true; }
  /** The floor was laid out for a sidebar this wide. */
  laidFor(side: number): void { this.laidSide = side; }

  /** The camera frames what has the focus: the room of the conversation the panel shows; once none shows (closed, folded away), the
   *  whole studio, unless the person framed the view themselves. */
  shown(sessionId: string | null, shown: boolean): void {
    const rig = this.d.rig;
    if (shown && sessionId !== null) { this.frameSession(sessionId); return; }
    if (rig.framing !== 'room') return;
    // The whole studio, once the panel has slid away and given its space back: `follow` frames it then, in one glide; the timer
    // does when the stage does not change (a panel already folded away).
    this.focusRoomId = null; this.pendingFrame = null; this.followed = null;
    rig.framing = 'fill'; rig.focusBox = null;
    if (this.fillDue !== null) clearTimeout(this.fillDue);
    this.fillDue = setTimeout(() => { this.fillDue = null; if (rig.framing === 'fill') rig.fill(); }, 240);
  }

  /** The studio in full screen frames itself again in the space a panel that moved leaves (once a frame, whatever changed). */
  follow(): void {
    const rig = this.d.rig;
    if (!this.stageMoved) return;
    this.stageMoved = false;
    // The sidebar is part of the frame: folded or unfolded, the floor is laid out and fitted again for the view, as for a resize.
    if (sideWidth() !== this.laidSide) { this.d.relayout(); return; }
    if (this.fillDue !== null) { clearTimeout(this.fillDue); this.fillDue = null; }
    // The office never stays half under a panel: at the fit (where the app lands), a panel that opens frames the office whole in the
    // room it leaves; a view the person framed stays where they put it.
    if (rig.framing === 'fit' && stageLeft() + rig.width - stageWidth() > sideWidth()) { rig.fill(); return; }
    rig.reframe();
  }

  /** Frames the whole floor at the largest crisp scale, the office centred in the space it is seen in (`PixelRig.frame`). */
  fit(snap: boolean): void {
    const r = this.d.rig;
    r.framing = 'fit';
    r.zoom.to = Math.log(r.homeS);
    r.frame();
    if (snap) r.settle();
  }

  /** The floor was laid out again: the camera keeps to what it framed (the fit, the studio, the focused room where it is now, else
   *  the whole studio), or to the view the person framed; a conversation whose room was not laid out yet gets it now. */
  refit(initial: boolean): void {
    const rig = this.d.rig;
    if (initial || rig.auto) this.fit(initial);
    else if (rig.framing === 'fill') rig.fill();
    // The focused room may have moved in the new plan, or gone: framed again where it is, else the whole studio.
    else if (rig.framing === 'room') { if (this.focusRoomId === null || !this.place(this.focusRoomId)) rig.fill(); }
    else {
      rig.zoom.to = Math.max(rig.zoom.to, Math.log(rig.minS));
      // At a rest below the fit (the glance, the overview) the office stays centred in the new plan, as `zoomTo` put it there;
      // closer in, the view stays where the person put it, kept over the floor.
      if (rig.zoom.to < Math.log(rig.homeS) - 1e-6) rig.frame(); else rig.clampTarget();
    }
    const due = this.pendingFrame;
    if (due !== null && this.d.session(due) !== undefined) { this.pendingFrame = null; this.frameSession(due); }
  }

  /** Frames a room of the office whole in the stage, its back wall and plate included, and keeps it framed through panels and
   *  reflows until the person zooms or pans. False when the plan has no such room. */
  frameRoom(roomId: string): boolean { this.followed = null; return this.place(roomId); }
  private place(roomId: string): boolean {
    const r = this.d.plan()?.rooms.get(roomId);
    if (r === undefined) return false;
    this.focusRoomId = roomId;
    // Its back wall, and above it the plate and the memory cabinet's sign.
    this.d.rig.frameBox({ x0: N.sx(r.x), y0: N.sy(r.z) - N.WALL_F - ROOM_SIGNS, x1: N.sx(r.x + r.w), y1: N.sy(r.z + r.d) });
    return true;
  }
  /** Frames the room of a conversation's agent (an assistant's: its agent's): where the agent is now, else its own room. A room
   *  not laid out yet is framed once the office is laid out again. */
  frameSession(id: string): void {
    const s = this.d.session(leadOf(id));
    if (s === undefined) return;
    if (this.place(this.d.roomOf(s.id) ?? s.roomId)) this.followed = s.id; else this.pendingFrame = s.id;
  }
  /** Once a frame: the agent of the conversation framed has arrived in another room (from its desk to the break room and back); the
   *  camera glides there, as long as it still frames that agent's room (the person has not zoomed, panned or picked a room since). */
  keepAgent(): void {
    const id = this.followed;
    if (id === null) return;
    if (this.d.rig.framing !== 'room') { this.followed = null; return; }
    const room = this.d.roomOf(id);
    if (room !== null && room !== undefined && room !== this.focusRoomId) this.place(room);
  }
}
