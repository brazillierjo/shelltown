// Contract between the world and the conversation window (web/src/conversation, written elsewhere): the window receives a ConversationContext and reacts to events.
import { Bus } from './bus.ts';
import type { Client, Session } from './client.ts';
import type { SoundCue } from '../../../shared/protocol/protocol.d.ts';

/** The panes of Settings (`web/src/ui/settings-native.ts`): what `open-settings` may ask for. */
export type SettingsPaneId = 'general' | 'office' | 'alerts' | 'claude' | 'codex' | 'conversations' | 'advanced' | 'environment';

export interface AppEvents {
  /** A conversation must open, in the panel docked beside the stage. */
  /** An assistant (subagent) has none of its own: a click on one opens its agent's, `subagentId` naming the assistant. */
  'open-conversation': { sessionId: string; subagentId?: string };
  'close-conversation': { sessionId: string | null };
  /** The top bar folds the conversation panel away (`folded` true), brings it back (false) or toggles it (absent); the conversation
   *  goes on either way. */
  'fold-conversation': { folded?: boolean };
  /** The conversation panel shows a conversation (`shown`), or not any more (closed or folded away): the camera and the top bar follow. */
  'conversation-shown': { sessionId: string | null; shown: boolean };
  /** Show or hide the terminals' wall: every conversation running in a terminal, side by side (conversation/wall.ts). */
  'toggle-terminals': Record<string, never>;
  /** The wall shows over the whole window, or went away: the office under it stops drawing meanwhile. */
  'terminals-shown': { open: boolean };
  /** The person clicked an empty spot of the office (not a press that only closed a menu): the panels beside it get out of the way,
   *  the conversation's folds away and the tools' closes. */
  'void-click': Record<string, never>;
  /** Open this deliverable of a session once its conversation is open (from the project list in the dashboard). */
  'show-deliverable': { sessionId: string; deliverableId: string };
  'session-focus': { sessionId: string | null };
  /** Open the general settings (native window, or modal in a tab), on a given pane if possible: "sound", "notch"… */
  'open-settings': { pane?: SettingsPaneId };
  /** Open the capabilities panel (skills, commands, connectors, plugins) for a session, or for the person's own configuration when null. */
  'open-capabilities': { sessionId: string | null };
  /** Open the project knowledge panel (the notes every session of a project receives, and the instruction files agents read) for a session's project. */
  'open-knowledge': { sessionId: string | null };
  /** Open the handover dialog: pass this conversation's work to the other agent, after the person has read and edited the note. */
  'open-handover': { sessionId: string; /** Text put after the note, already built by the engine (the feedback of a reviewer handed back as a new conversation). */ append?: string };
  /** Open the feedback panel of a conversation that continues another one: the points to hand back. */
  'open-feedback': { sessionId: string };
  /** Archive a conversation (its agent leaves the office), with Undo for a few seconds; a running CLI is stopped first, once confirmed. */
  'archive-session': { sessionId: string };
  /** The title of this conversation turns into its rename field (the sidebar's menu), once its window shows it. */
  'rename-session': { sessionId: string };
  /** A handover was made: both conversations refresh the links they show. */
  'handover-done': { from: string; to: string };
}

export interface ConversationContext {
  client: Client;
  events: Bus<AppEvents>;
  session(sessionId: string): Session | undefined;
  /** Keys typed in a field never move the avatar: the window calls this on open and on close. */
  setTyping(typing: boolean): void;
  reducedMotion(): boolean;
  /** Plays a cue of the sound bank (`open`, `close`: the panel slides in or away); silent unless the person turned sounds on. */
  cue(name: SoundCue): void;
  root: HTMLElement;
  /** Closes the conversation (same path as Esc: the world restores the lighting and the camera). */
  close(): void;
  /** Closes the window or panel laid over the scene (search, dashboard, help, quotas, new session, quick message); false if there is none. */
  closeOverlay(): boolean;
  /** Opens another session's conversation, without walking. */
  open(sessionId: string): void;
  /** Portrait in the world's pixel style, provided by the world. */
  portrait?: () => { canvas: HTMLCanvasElement; setSeed(seed: number): void; setLook(look: unknown[] | null): void; start(): void; stop(): void };
  /** Theme colours for the agent editor's swatches (skin tones, hair, tops, bottoms). Null until the world has a theme. */
  palette?: () => { skins: string[]; hairs: string[]; shirts: string[]; pants: string[] } | null;
}
