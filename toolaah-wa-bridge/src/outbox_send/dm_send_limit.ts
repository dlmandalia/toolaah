/**
 * Sliding-window send limit for `reply`/`holding` items to `@s.whatsapp.net` DMs (#964).
 * A send at monotonic time `t` counts while `now - t < DM_WINDOW_MS`. Only accepted sends
 * are recorded and expired ones are dropped on every `take`, so the state never holds
 * more than `DM_GLOBAL_MAX` timestamps or recipients.
 */

// @ts-expect-error TS5097: node runs the .ts sources directly and tsconfig has no allowImportingTsExtensions.
import { DM_GLOBAL_MAX, DM_PER_RECIPIENT_MAX, DM_WINDOW_MS } from './index.ts';

export type DmTake = 'ok' | 'recipient' | 'global';

export interface DmSendLimit {
  /** Checks both limits and records the send only when both allow it; synchronous. */
  take(chatJid: string): DmTake;
  size(): { recipients: number; sends: number };
}

export function createDmSendLimit(clock: { monotonicMs(): number }): DmSendLimit {
  /** Accepted send times per jid, oldest first. */
  const byJid = new Map<string, number[]>();
  /** All accepted send times, oldest first. */
  let all: number[] = [];

  function expire(now: number): void {
    const live = (t: number) => now - t < DM_WINDOW_MS;
    all = all.filter(live);
    for (const [jid, times] of byJid) {
      const kept = times.filter(live);
      if (kept.length === 0) byJid.delete(jid);
      else byJid.set(jid, kept);
    }
  }

  function take(chatJid: string): DmTake {
    const now = clock.monotonicMs();
    expire(now);
    const times = byJid.get(chatJid) ?? [];
    if (times.length >= DM_PER_RECIPIENT_MAX) return 'recipient';
    if (all.length >= DM_GLOBAL_MAX) return 'global';
    times.push(now);
    byJid.set(chatJid, times);
    all.push(now);
    return 'ok';
  }

  function size() {
    return { recipients: byJid.size, sends: all.length };
  }

  return { take, size };
}
