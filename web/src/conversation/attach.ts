// An image for a hosted Claude Code (decision 0032): uploaded with `media.put`, then sent with `session.send` (attachments only), so
// the engine writes it aside and pastes its path at an idle prompt; Claude Code turns that path into `[Image #n]`.
// A hosted Codex takes none from Shelltown, and nothing but the four image types the frame displays goes out (PNG, JPEG, WebP, GIF).
import type { MediaRef, Session } from '../../../shared/protocol/protocol.d.ts';
import { aiOf } from '../core/ai.ts';
import type { Client } from '../core/client.ts';
import { reasonText } from '../core/util.ts';
import { P, type PKey } from './page-strings.ts';
import { SAFE_IMAGE_MIME, neutralize } from './safe.ts';

const MAX_ATTACH = 10 * 1024 * 1024;
/** What the engine takes in one paste (`MAX_ATTACHMENTS`, `MAX_ATTACHMENT_BYTES`, engine/shelltown-engine/src/sessions.rs): checked
 *  here first, so that a drop it would refuse is refused with its reason, before anything is uploaded. */
export const MAX_IMAGES = 8;
export const MAX_IMAGES_BYTES = 20 * 1024 * 1024;
const CHUNK = 192 * 1024;

export type ImageVerdict = 'ok' | 'codex' | 'notHosted' | 'notImage' | 'tooBig' | 'tooMany';
/** Why images were refused, in the person's words. */
const IMAGE_REFUSED: Record<Exclude<ImageVerdict, 'ok'>, PKey> = { codex: 'attachCodex', notHosted: 'termNotRunning', notImage: 'imagesOnly', tooBig: 'tooBig', tooMany: 'tooMany' };

/** Whether these files may go to this session, before anything is read. One refused file refuses the whole drop. */
export function imageVerdict(s: Session, files: readonly { type: string; size: number }[]): ImageVerdict {
  if (s.terminal.hosted !== true) return 'notHosted';
  if (aiOf(s) === 'codex') return 'codex';
  if (files.length > MAX_IMAGES) return 'tooMany';
  if (files.some((f) => !SAFE_IMAGE_MIME.test(f.type))) return 'notImage';
  if (files.some((f) => f.size > MAX_ATTACH) || files.reduce((n, f) => n + f.size, 0) > MAX_IMAGES_BYTES) return 'tooBig';
  return 'ok';
}

/** Uploads one file to the engine, in chunks; returns its reference. Throws on any failure. */
async function upload(client: Client, f: File): Promise<MediaRef> {
  let uploadId: string | undefined;
  for (let off = 0; ; off += CHUNK) {
    const buf = new Uint8Array(await f.slice(off, off + CHUNK).arrayBuffer());
    let bin = '';
    for (let i = 0; i < buf.length; i += 0x8000) bin += String.fromCharCode(...buf.subarray(i, i + 0x8000));
    const final = off + CHUNK >= f.size;
    const r: { uploadId: string; media: MediaRef | null } = await client.request('media.put', { uploadId, name: f.name, mime: f.type, size: f.size, offset: off, data: btoa(bin), final });
    uploadId = r.uploadId;
    if (final) {
      if (r.media === null) throw new Error('media missing');
      return r.media;
    }
  }
}

/** Images dropped or pasted on a hosted Claude Code's terminal (the panel's, or a pane of the wall): uploaded, then put into its
 *  input box where the cursor is, as `[Image #n]`, with nothing sent: the person adds their words and presses Enter, as in their own
 *  terminal. `terminal` pastes them (terminal-view.ts `attach`); `say` tells the person each step, `bad` for a refusal or a failure.
 *  Returns whether the images were added. */
export async function putImages(client: Client, s: Session | undefined, files: File[], terminal: { attach(sessionId: string, media: string[]): Promise<number> },
  say: (text: string, tone?: 'bad') => void): Promise<boolean> {
  if (s === undefined || files.length === 0) return false;
  const verdict = imageVerdict(s, files);
  if (verdict !== 'ok') { say(P(IMAGE_REFUSED[verdict]), 'bad'); return false; }
  say(P('imageUploading'));
  try {
    const ids = (await Promise.all(files.map((f) => upload(client, f)))).map((m) => m.id);
    await terminal.attach(s.id, ids);
    say(P('imageAdded'));
    return true;
  } catch (e) {
    // The engine says why (a question open in the terminal…); its words are shown as plain text.
    say(neutralize(reasonText(e) ?? P('imageFailed')), 'bad');
    return false;
  }
}
