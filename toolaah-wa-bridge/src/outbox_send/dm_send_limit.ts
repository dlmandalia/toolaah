/**
 * Sliding-window send limit for `reply`/`holding` items to `@s.whatsapp.net` and `@lid` DMs
 * (#964, #966), keyed on the jid as `dmLimitKey` normalises it.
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

/**
 * The limiter key for a DM jid: lowercased, `:device` removed from the user part. `null` when
 * the server part is not `s.whatsapp.net` or `lid`, or there is no `@`, so the jid is not limited.
 */
export function dmLimitKey(chatJid: string): string | null {
  const jid = chatJid.toLowerCase();
  const at = jid.lastIndexOf('@');
  if (at < 0) return null;
  const server = jid.slice(at + 1);
  if (server !== 's.whatsapp.net' && server !== 'lid') return null;
  const user = jid.slice(0, at);
  const colon = user.indexOf(':');
  return `${colon < 0 ? user : user.slice(0, colon)}@${server}`;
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
