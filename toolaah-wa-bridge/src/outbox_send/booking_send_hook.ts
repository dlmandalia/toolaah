/**
 * CR-031 (U1.85): two-phase send for `booking_post` outbox rows (04-lld/08-delta-v042-budgets.md §3,
 * 08-delta-v042-api.md §1 and §4). `ATTEMPTING` is fsynced before the one GOWA call;
 * `ACCEPTED(+wa_msg_id)` before `/ack`, which is retried until it lands, then `CONFIRMED`.
 * The hook never resends: GOWA errors and restarts after ATTEMPTING report `/unknown`.
 * The sender reaches it only through the injected `BookingPort`; nothing here is thrown.
 */

import type {
  AbortSignalLike,
  BookingPort,
  CoreResult,
  ErrorSource,
  GowaResult,
  OutboxError,
  Stamps,
  WaAck,
  WallClock,
} from './index.ts';

/** SendLog shape (issue #378; U2.49 `src/send_log`), declared here until U2.49 lands. */
export type SendLogPhase = 'ATTEMPTING' | 'ACCEPTED' | 'CONFIRMED';
export type SendLogError = 'FsyncFailed' | 'Corrupt' | 'Full';
export type Result<T, E> = { ok: true; value: T } | { ok: false; error: E };
export interface SendLog {
  attempting(rec: { idem_key: string; att: number; caller_id?: string }): Promise<Result<void, SendLogError>>;
  accepted(rec: { idem_key: string; att: number; wa_msg_id: string }): Promise<Result<void, SendLogError>>;
  confirmed(rec: { idem_key: string; att: number }): Promise<Result<void, SendLogError>>;
  replayOpen(): Promise<Array<{ idem_key: string; att: number; phase: 'ATTEMPTING' | 'ACCEPTED'; wa_msg_id?: string }>>;
}

/** Which outbox row a report is for. Replay has no `outbox_id`: the log record does not keep one. */
export type BookingRef = { idem_key: string; attempt_no: number; outbox_id?: number };

/** `/fail` body (08-delta-v042-api.md §1); `class` must be in `gowa_presend_class`. */
export type FailBody = { reason: string; class: string; definitive: true; attempt_no: number };
/** `/unknown` body (08-delta-v042-api.md §1). */
export type UnknownBody = { reason: string; phase: 'ATTEMPTING'; attempt_no: number };

/** The `/ack`, `/fail` and `/unknown` ports; the real HTTP calls live outside `outbox_send`. */
export interface BookingCore {
  ack(ref: BookingRef, body: WaAck): Promise<CoreResult<unknown>>;
  fail(ref: BookingRef, body: FailBody): Promise<CoreResult<unknown>>;
  unknown(ref: BookingRef, body: UnknownBody): Promise<CoreResult<unknown>>;
}

export type BookingGowa = { send(payload: unknown): Promise<GowaResult> };

/** One `booking_post` row as the hook sends it. */
export type BookingSendMsg = {
  outbox_id: number;
  idem_key: string;
  att: number;
  payload: unknown;
  caller_id?: string;
  lease_deadline_ms: number;
  stamps: Stamps | null;
};

export type BookingEnv = { clock: WallClock; wait(ms: number): Promise<void>; signal: AbortSignalLike };

/** Pause between `/ack` tries. */
export const ACK_RETRY_MS = 250;

const FAIL_REJECTED = 2018;
const INTERNAL = { code: 'INTERNAL', num: 9001 };
/** Keys the `query_escalate` hook owns in the shared log (CR-033); booking replay leaves them alone. */
const QUERY_ESCALATE_PREFIX = 'query_escalate:';

const describe = (e: unknown): string => (e instanceof Error ? e.message : String(e));

const internal = (source: ErrorSource, outboxId: number | undefined, message: string): OutboxError => ({
  ...INTERNAL,
  source,
  ...(outboxId === undefined ? {} : { outbox_id: outboxId }),
  message,
});

const coreProblem = (r: CoreResult<unknown>): string | null => (r.ok ? null : `${r.error.code} ${r.error.num}`);

/** Posts `/unknown`; returns why it failed, or null. */
async function reportUnknown(core: BookingCore, ref: BookingRef, reason: string): Promise<string | null> {
  try {
    const p = coreProblem(await core.unknown(ref, { reason, phase: 'ATTEMPTING', attempt_no: ref.attempt_no }));
    return p === null ? null : `/unknown failed: ${p}`;
  } catch (e) {
    return `/unknown failed: ${describe(e)}`;
  }
}

/** Posts `/fail` with class `local_log`; a 2018 refusal falls back to `/unknown`. Returns why it failed, or null. */
async function reportLocalLog(core: BookingCore, ref: BookingRef, reason: string): Promise<string | null> {
  let r: CoreResult<unknown>;
  try {
    r = await core.fail(ref, { reason, class: 'local_log', definitive: true, attempt_no: ref.attempt_no });
  } catch (e) {
    return `/fail failed: ${describe(e)}`;
  }
  if (!r.ok && r.error.num === FAIL_REJECTED) return reportUnknown(core, ref, 'fail_rejected');
  const p = coreProblem(r);
  return p === null ? null : `/fail failed: ${p}`;
}

/** Posts `/ack` until it succeeds or the signal aborts. Returns why it stopped short, or null. */
async function ackUntilOk(core: BookingCore, ref: BookingRef, body: WaAck, env: BookingEnv): Promise<string | null> {
  for (;;) {
    let why: string | null;
    try {
      why = coreProblem(await core.ack(ref, body));
    } catch (e) {
      why = describe(e);
    }
    if (why === null) return null;
    if (env.signal.aborted) return `/ack stopped on abort: ${why}`;
    try {
      await env.wait(ACK_RETRY_MS);
    } catch (e) {
      return `/ack retry wait failed: ${describe(e)}`;
    }
    if (env.signal.aborted) return `/ack stopped on abort: ${why}`;
  }
}

/** Writes `confirmed`; returns why it failed, or null. The key then stays ACCEPTED and replay re-acks it. */
async function confirm(log: SendLog, idem_key: string, att: number): Promise<string | null> {
  try {
    const r = await log.confirmed({ idem_key, att });
    return r.ok ? null : `send_log confirmed failed: ${r.error}`;
  } catch (e) {
    return `send_log confirmed failed: ${describe(e)}`;
  }
}

/** Sends one `booking_post` row: lease guard, ATTEMPTING, one GOWA call, ACCEPTED, ack, CONFIRMED. */
export async function sendBookingPost(
  log: SendLog,
  core: BookingCore,
  gowa: BookingGowa,
  msg: BookingSendMsg,
  env: BookingEnv,
): Promise<OutboxError | null> {
  const { outbox_id, idem_key, att } = msg;
  const ref: BookingRef = { idem_key, attempt_no: att, outbox_id };
  const err = (source: ErrorSource, what: string, report: string | null): OutboxError =>
    report === null ? internal(source, outbox_id, what) : internal('core', outbox_id, `${what}; ${report}`);
  try {
    if (Date.now() >= msg.lease_deadline_ms) {
      return err('booking', 'lease deadline passed: not sent', await reportUnknown(core, ref, 'lease_expired'));
    }

    let refused: string | null = null;
    try {
      const r = await log.attempting({ idem_key, att, ...(msg.caller_id === undefined ? {} : { caller_id: msg.caller_id }) });
      if (!r.ok) refused = r.error;
    } catch (e) {
      refused = describe(e);
    }
    if (refused !== null) {
      return err('booking', `send_log attempting failed: ${refused}`, await reportLocalLog(core, ref, refused));
    }

    let waMsgId: string;
    try {
      const r = await gowa.send(msg.payload);
      if (!r.ok) return err('gowa', r.message, await reportUnknown(core, ref, 'gowa_error'));
      waMsgId = r.gowa_msg_id;
    } catch (e) {
      return err('gowa', describe(e), await reportUnknown(core, ref, 'gowa_error'));
    }

    // The message is out: from here on the only report is the ack.
    const sentAt = env.clock.now();
    let logProblem: string | null = null;
    try {
      const r = await log.accepted({ idem_key, att, wa_msg_id: waMsgId });
      if (!r.ok) logProblem = `send_log accepted failed: ${r.error}`;
    } catch (e) {
      logProblem = `send_log accepted failed: ${describe(e)}`;
    }
    const t0 = msg.stamps?.t0 ?? sentAt;
    const t1 = msg.stamps?.t1 ?? sentAt;
    const ackProblem = await ackUntilOk(core, ref, { gowa_msg_id: waMsgId, sent_at: sentAt, t0, t1, t7: sentAt }, env);
    if (ackProblem !== null) return err('core', [logProblem, ackProblem].filter((p) => p !== null).join('; '), null);
    const problems = [logProblem, await confirm(log, idem_key, att)].filter((p) => p !== null);
    return problems.length === 0 ? null : internal('booking', outbox_id, problems.join('; '));
  } catch (e) {
    return internal('booking', outbox_id, `booking send failed: ${describe(e)}`);
  }
}

/** Reports the open booking keys a restart left: ATTEMPTING posts `/unknown`, ACCEPTED re-acks. Never sends. */
export async function replayBookingSends(log: SendLog, core: BookingCore, env: BookingEnv): Promise<OutboxError[]> {
  let open: Awaited<ReturnType<SendLog['replayOpen']>>;
  try {
    open = await log.replayOpen();
  } catch (e) {
    return [internal('booking', undefined, `send_log replayOpen failed: ${describe(e)}`)];
  }
  const errors: OutboxError[] = [];
  for (const k of open) {
    if (k.idem_key.startsWith(QUERY_ESCALATE_PREFIX)) continue;
    const ref: BookingRef = { idem_key: k.idem_key, attempt_no: k.att };
    try {
      if (k.phase === 'ATTEMPTING') {
        const p = await reportUnknown(core, ref, 'restart_attempting');
        if (p !== null) errors.push(internal('core', undefined, `replay ${k.idem_key}: ${p}`));
        continue;
      }
      if (k.wa_msg_id === undefined) {
        errors.push(internal('booking', undefined, `replay ${k.idem_key}: ACCEPTED with no wa_msg_id`));
        continue;
      }
      const at = env.clock.now();
      const p = await ackUntilOk(core, ref, { gowa_msg_id: k.wa_msg_id, sent_at: at, t0: at, t1: at, t7: at }, env);
      if (p !== null) {
        errors.push(internal('core', undefined, `replay ${k.idem_key}: ${p}`));
        continue;
      }
      const c = await confirm(log, k.idem_key, k.att);
      if (c !== null) errors.push(internal('booking', undefined, `replay ${k.idem_key}: ${c}`));
    } catch (e) {
      errors.push(internal('booking', undefined, `replay ${k.idem_key}: ${describe(e)}`));
    }
  }
  return errors;
}

const isSendLog = (v: unknown): v is SendLog =>
  typeof v === 'object' &&
  v !== null &&
  (['attempting', 'accepted', 'confirmed', 'replayOpen'] as const).every(
    (k) => typeof (v as Record<string, unknown>)[k] === 'function',
  );

/**
 * Loads U2.49's `src/send_log` at run time and opens it with `openSendLog()`, the export the
 * `query_escalate` hook (CR-033) already expects. Undefined when the module is missing, throws
 * or has the wrong shape.
 */
export async function loadSendLog(): Promise<SendLog | undefined> {
  try {
    // Same extension as this module (.ts under tests, .js in dist); computed so tsc does not resolve it.
    const ext = new URL(import.meta.url).pathname.match(/\.[^./]+$/)?.[0];
    if (ext === undefined) return undefined;
    const specifier = new URL(['..', 'send_log', `index${ext}`].join('/'), import.meta.url).href;
    const mod: { openSendLog?: unknown } = await import(specifier);
    if (typeof mod.openSendLog !== 'function') return undefined;
    const log: unknown = await mod.openSendLog();
    return isSendLog(log) ? log : undefined;
  } catch {
    return undefined;
  }
}

/** The sender's booking path. With no log it fails closed; a started `idem_key:att` is never sent again. */
export function createBookingPort(o: {
  log: SendLog | undefined;
  core: BookingCore;
  gowa: BookingGowa;
  clock: WallClock;
  wait(ms: number): Promise<void>;
}): BookingPort {
  const { log, core, gowa, clock, wait } = o;
  const started = new Set<string>();
  return {
    async send(msg, signal) {
      if (!log) return internal('booking', msg.outbox_id, 'send_log not loaded: booking_post is not sent');
      // No await between the check and the add, so a pair served twice sends once.
      const pair = `${msg.idem_key}:${msg.att}`;
      if (started.has(pair)) return internal('booking', msg.outbox_id, `duplicate ${pair}: already started, not resent`);
      started.add(pair);
      return sendBookingPost(log, core, gowa, msg, { clock, wait, signal });
    },
    replay(signal) {
      if (!log) return Promise.resolve([]);
      return replayBookingSends(log, core, { clock, wait, signal });
    },
  };
}
