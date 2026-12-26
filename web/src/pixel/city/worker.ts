// Paints the island off the rendering thread (about 100 ms): the page only receives the finished bitmap.
import { paintCity, type CityFrame } from './paint.ts';
import type { Painting } from './city.ts';

interface Job { generation: number; frame: CityFrame; T: unknown }
const scope = self as unknown as Worker & { createImageBitmap?: (img: ImageData) => Promise<ImageBitmap> };

scope.onmessage = (e: MessageEvent<Job>) => {
  const { generation, frame, T } = e.data, out = paintCity(frame, T);
  const send = (m: Painting, transfer: Transferable[]): void => scope.postMessage(m, transfer);
  if (typeof scope.createImageBitmap !== 'function') { send({ generation, w: out.w, h: out.h, data: out.data }, [out.data.buffer]); return; }
  // Without a bitmap (refused), the pixels themselves.
  scope.createImageBitmap(new ImageData(out.data, out.w, out.h)).then(
    (bitmap) => send({ generation, bitmap }, [bitmap]),
    () => send({ generation, w: out.w, h: out.h, data: out.data }, [out.data.buffer]),
  );
};
