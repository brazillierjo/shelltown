// Page side: reads an engine answer that comes in Base64 chunks (`media.get`, `deliverable.read`) into one Blob.

export interface Chunk { mime: string; data: string; eof: boolean }

/** `next(offset)` asks for the chunk at `offset`; at most `maxChunks` are read. `stop()` true after a chunk: null (the reader moved on). */
export async function readChunked(next: (offset: number) => Promise<Chunk>, maxChunks: number, stop: () => boolean = () => false): Promise<Blob | null> {
  const parts: Uint8Array[] = [];
  let offset = 0, mime = 'application/octet-stream';
  for (let i = 0; i < maxChunks; i++) {
    const r = await next(offset);
    if (stop()) return null;
    mime = r.mime;
    const bin = atob(r.data);
    const chunk = new Uint8Array(bin.length);
    for (let j = 0; j < bin.length; j++) chunk[j] = bin.charCodeAt(j);
    parts.push(chunk); offset += chunk.length;
    if (r.eof || chunk.length === 0) break;
  }
  return new Blob(parts as BlobPart[], { type: mime });
}
