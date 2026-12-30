/**
 * Durable "suppressed in shadow mode" marks for outbox rows (CR-209, FR-41). While sends are off,
 * `startLive` writes each outbox id it keeps from GOWA to `<dir>/shadow_suppressed.log`: one
 * decimal id per line (`<id>\n`), written then fsynced before `mark` resolves. A row in the log is
 * never sent, in either mode, so turning sends on later never sends it. On open, a torn last line
 * is cut and lines that are not a positive integer are skipped. Modelled on holding_store.ts.
 */
import * as nodeFs from 'node:fs/promises';
import { join } from 'node:path';

import type { QueueFs } from '../webhook_queue/index.ts';

export const SHADOW_LOG_FILE = 'shadow_suppressed.log';

const DIGITS = /^[0-9]+$/;

export interface ShadowSuppressed {
  has(id: number): boolean;
  /** Appends one fsynced id. Rejects when the write or fsync fails. A repeated id is a no-op. */
  mark(id: number): Promise<void>;
}

/** Opens (or creates) the log in `dir`. Rejects on a storage error. `fs` is the queue's seam. */
export async function openShadowSuppressed(dir: string, fs: QueueFs = nodeFs): Promise<ShadowSuppressed> {
  const file = join(dir, SHADOW_LOG_FILE);
  const marked = new Set<number>();
  await fs.mkdir(dir, { recursive: true });
  let raw: Uint8Array = new Uint8Array(0);
  try {
    raw = await fs.readFile(file);
  } catch (e) {
    if ((e as { code?: string }).code !== 'ENOENT') throw e;
  }
  const end = raw.lastIndexOf(0x0a) + 1;
  if (end < raw.length) await fs.truncate(file, end);
  for (const line of new TextDecoder().decode(raw.subarray(0, end)).split('\n')) {
    const id = Number(line);
    if (DIGITS.test(line) && Number.isSafeInteger(id) && id >= 1) marked.add(id);
  }
  // Create the file now, so a storage fault shows at start-up rather than at the first mark.
  await (await fs.open(file, 'a')).close();

  let tail: Promise<unknown> = Promise.resolve();

  async function append(id: number): Promise<void> {
    if (marked.has(id)) return;
    const handle = await fs.open(file, 'a');
    try {
      await handle.write(new TextEncoder().encode(`${id}\n`));
      await handle.sync();
    } finally {
      await handle.close();
    }
    marked.add(id);
  }

  return {
    has: (id) => marked.has(id),
    mark(id) {
      if (marked.has(id)) return Promise.resolve();
      const run = tail.then(
        () => append(id),
        () => append(id),
      );
      tail = run.catch(() => undefined);
      return run;
    },
  };
}
