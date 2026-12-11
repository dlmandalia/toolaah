/**
 * Durable "holding sent" marks for the bridge holding timer (U2.12). The W1 queue log has no
 * holding record (defect D2 in evidence/U2.12/defects.md), so the marks live beside it in
 * `<dir>/holding.log`: UTF-8, one `{"msg_id":"…"}` line per mark, written then fsynced before
 * `mark` resolves. On open, lines that do not parse are skipped and a torn last line is cut.
 */
import * as nodeFs from 'node:fs/promises';
import { join } from 'node:path';

import type { QueueFs } from '../webhook_queue/index.ts';

export const HOLDING_LOG_FILE = 'holding.log';

export interface HoldingMarks {
  has(msgId: string): boolean;
  /** Appends one fsynced mark. Rejects when the write or fsync fails. */
  mark(msgId: string): Promise<void>;
}

/** Opens (or creates) the marks file in `dir`. Rejects on a storage error. `fs` is the queue's seam. */
export async function openHoldingMarks(dir: string, fs: QueueFs = nodeFs): Promise<HoldingMarks> {
  const file = join(dir, HOLDING_LOG_FILE);
  const marked = new Set<string>();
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
    try {
      const rec: unknown = JSON.parse(line);
      if (typeof rec === 'object' && rec !== null && typeof (rec as { msg_id?: unknown }).msg_id === 'string') {
        marked.add((rec as { msg_id: string }).msg_id);
      }
    } catch {
      // Empty or partial line.
    }
  }

  let tail: Promise<unknown> = Promise.resolve();

  async function append(msgId: string): Promise<void> {
    const handle = await fs.open(file, 'a');
    try {
      await handle.write(new TextEncoder().encode(JSON.stringify({ msg_id: msgId }) + '\n'));
      await handle.sync();
    } finally {
      await handle.close();
    }
    marked.add(msgId);
  }

  return {
    has: (msgId) => marked.has(msgId),
    mark(msgId) {
      if (marked.has(msgId)) return Promise.resolve();
      const run = tail.then(
        () => append(msgId),
        () => append(msgId),
      );
      tail = run.catch(() => undefined);
      return run;
    },
  };
}
