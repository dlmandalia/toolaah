/**
 * CR-033 (U1.85): two-phase send for `query_escalate` outbox rows
 * (04-lld/09-delta-v048-budgets.md §3, 09-delta-v048-txn.md §5, 09-delta-v048-api.md §1).
 * `ATTEMPTING` is fsynced before the one GOWA call; `ACCEPTED(+wa_msg_id)` before `/ack`.
 * The hook never resends: GOWA errors and restarts after ATTEMPTING report `/unknown`.
 * The SendLog (U2.49, `src/send_log`) is loaded at run time; with none, nothing is sent.
 */

import type { CoreError, CoreResult, ErrorSource, GowaSender, OutboxError, WaAck, WaOutboxItem, WallClock } from './index.ts';

/** SendLog shape (04-lld/08-delta-v042-budgets.md §3, 08-delta-v042-api.md §4), declared here until U2.49 lands. */
export type SendLogPhase = 'ATTEMPTING' | 'ACCEPTED' | 'CONFIRMED';
export type SendLogError = 'FsyncFailed' | 'Corrupt' | 'Full';
export type SendLogResult<T, E> = { ok: true; value: T } | { ok: false; error: E };

type LogWrite = SendLogResult<void, SendLogError> | Promise<SendLogResult<void, SendLogError>>;

export interface SendLogOpenKey {
  idem_key: string;
  att: number;
  phase: Exclude<SendLogPhase, 'CONFIRMED'>;
  wa_msg_id?: string;
}

export interface SendLog {
  attempting(r: { idem_key: string; att: number; caller_id?: string }): LogWrite;
  accepted(r: { idem_key: string; att: number; wa_msg_id: string }): LogWrite;
  confirmed(r: { idem_key: string; att: number }): LogWrite;
  replayOpen(): SendLogOpenKey[] | Promise<SendLogOpenKey[]>;
}

/** `/unknown` body (09-delta-v048-api.md §1). */
export interface UnknownBody {
  reason: string;
  phase: 'ATTEMPTING';
  attempt_no: number;
}

/** `/fail` body (09-delta-v048-api.md §1); `class` must be in `gowa_presend_class`. */
export interface FailBody {
  reason: string;
  class: string;
  definitive: true;
  attempt_no: number;
}

/** The `/unknown` and `/fail` ports; the real HTTP calls live outside `outbox_send`. */
export interface QueryEscalateCore {
  unknown(id: number, body: UnknownBody, idempotencyKey: string): Promise<CoreResult<unknown>>;
  fail(id: number, body: FailBody, idempotencyKey: string): Promise<CoreResult<unknown>>;
}

export interface QueryEscalateDeps {
  core: QueryEscalateCore;
  loadSendLog?: () => Promise<SendLog | undefined>;
}

/** One `query_escalate` row as the hook sends it. */
export interface QueryEscalateMsg {
  id: number;
  idem_key: string;
  chat_jid: string;
  text: string;
  attempt_no: number;
  lease_remaining_ms: number;
}

const KEY_PREFIX = 'query_escalate:';
const NOT_FOUND = 1003;
const FAIL_REJECTED = 2018;
const INTERNAL = { code: 'INTERNAL', num: 9001 };

/** The one place a page row becomes a hook message (align with paths/query_escalate.yaml, U2.50). */
export function toQueryEscalateMsg(item: WaOutboxItem): QueryEscalateMsg {
  return {
    id: item.id,
    idem_key: `${KEY_PREFIX}${item.id}`,
    chat_jid: item.chat_jid,
    text: item.text ?? '',
    attempt_no: item.attempt_no ?? 0,
    lease_remaining_ms: item.lease_remaining_ms ?? 0,
  };
}

/** Loads U2.49's `openSendLog()`; undefined when the module, the export or the call fails. */
export async function loadSendLog(specifier = '../send_log/index.ts'): Promise<SendLog | undefined> {
  try {
    const mod: { openSendLog?: unknown } = await import(specifier);
    if (typeof mod.openSendLog !== 'function') return undefined;
    return (await mod.openSendLog()) as SendLog;
  } catch {
    return undefined;
  }
}

const describe = (e: unknown): string => (e instanceof Error ? e.message : String(e));

const internal = (source: ErrorSource, outboxId: number | undefined, message: string): OutboxError => ({
  ...INTERNAL,
  source,
  ...(outboxId === undefined ? {} : { outbox_id: outboxId }),
  message,
});

const fromCore = (error: CoreError, outboxId: number): OutboxError => ({
  code: error.code,
  num: error.num,
  source: 'core',
  outbox_id: outboxId,
});

/** The outbox id of a key of this kind, or null for any other key. */
function keyId(idemKey: string): number | null {
  if (!idemKey.startsWith(KEY_PREFIX)) return null;
  const id = Number(idemKey.slice(KEY_PREFIX.length));
  return Number.isInteger(id) && id >= 1 ? id : null;
}

/** A report still owed to core. `logged` keys are closed with `confirmed` once it lands. */
type Report = { logged: boolean; att: number } & (
  | { kind: 'ack'; body: WaAck }
  | { kind: 'unknown'; body: UnknownBody }
  | { kind: 'fail'; body: FailBody }
);

export interface QueryEscalateHook {
  /** Sends one `query_escalate` row; the only GOWA call for this kind. */
  send(item: WaOutboxItem): Promise<OutboxError[]>;
  /** Retries every pending report (never GOWA). */
  retryReports(): Promise<OutboxError[]>;
  /** Reports this kind's open log keys after a restart. */
  replay(): Promise<OutboxError[]>;
}

export function createQueryEscalateHook(o: {
  ack(id: number, body: WaAck, idempotencyKey: string): Promise<CoreResult<unknown>>;
  gowa: GowaSender;
  clock: WallClock;
  deps?: QueryEscalateDeps;
}): QueryEscalateHook {
  const { gowa, clock, deps } = o;
  /** Pending reports by outbox id; apart from the sender's generic `pending` map. */
  const reports = new Map<number, Report>();
  /** Every `id:attempt_no` passed to `attempting` or replayed: never sent again by this process. */
  const seen = new Set<string>();
  let loading: Promise<SendLog | undefined> | undefined;

  function getLog(): Promise<SendLog | undefined> {
    if (!deps) return Promise.resolve(undefined);
    const load = deps.loadSendLog ?? (() => loadSendLog());
    loading ??= load().catch(() => undefined);
    return loading;
  }

  /** Runs one log write; a refusal or a throw becomes a typed error naming the step. */
  async function write(id: number, step: string, run: () => LogWrite): Promise<OutboxError | null> {
    try {
      const r = await run();
      return r.ok ? null : internal('gowa', id, `send_log ${step} failed: ${r.error}`);
    } catch (e) {
      return internal('gowa', id, `send_log ${step} failed: ${describe(e)}`);
    }
  }

  function post(id: number, r: Report): Promise<CoreResult<unknown>> {
    if (r.kind === 'ack') return o.ack(id, r.body, String(id));
    if (!deps) return Promise.resolve({ ok: false, error: { ...INTERNAL } });
    return r.kind === 'unknown' ? deps.core.unknown(id, r.body, String(id)) : deps.core.fail(id, r.body, String(id));
  }

  /** Posts one report; keeps it pending on failure, closes the log key on success or 404. */
  async function report(log: SendLog, id: number, r: Report): Promise<OutboxError[]> {
    let res: CoreResult<unknown>;
    try {
      res = await post(id, r);
    } catch (e) {
      reports.set(id, r);
      return [internal('core', id, describe(e))];
    }
    if (!res.ok && r.kind === 'fail' && res.error.num === FAIL_REJECTED) {
      reports.delete(id);
      const unknown: Report = {
        kind: 'unknown',
        body: { reason: 'fail_rejected', phase: 'ATTEMPTING', attempt_no: r.body.attempt_no },
        logged: r.logged,
        att: r.att,
      };
      return [fromCore(res.error, id), ...(await report(log, id, unknown))];
    }
    if (!res.ok && res.error.num !== NOT_FOUND) {
      reports.set(id, r);
      return [fromCore(res.error, id)];
    }
    reports.delete(id);
    const errors = res.ok ? [] : [fromCore(res.error, id)];
    if (r.logged) {
      const e = await write(id, 'confirmed', () => log.confirmed({ idem_key: `${KEY_PREFIX}${id}`, att: r.att }));
      if (e) errors.push(e);
    }
    return errors;
  }

  async function send(item: WaOutboxItem): Promise<OutboxError[]> {
    const msg = toQueryEscalateMsg(item);
    const { id, idem_key, attempt_no } = msg;
    const log = await getLog();
    if (!log) return [internal('gowa', id, 'send_log not loaded: query_escalate is not sent')];

    // No await between the check and the add, so a row served twice on one page sends once.
    const pair = `${id}:${attempt_no}`;
    if (seen.has(pair)) {
      const waiting = reports.get(id);
      return waiting ? report(log, id, waiting) : [];
    }
    seen.add(pair);

    const unknown = (reason: string, logged: boolean): Report => ({
      kind: 'unknown',
      body: { reason, phase: 'ATTEMPTING', attempt_no },
      logged,
      att: attempt_no,
    });

    if (msg.lease_remaining_ms <= 0) return report(log, id, unknown('lease_expired', false));

    let refused: string | null = null;
    try {
      const r = await log.attempting({ idem_key, att: attempt_no });
      if (!r.ok) refused = r.error;
    } catch (e) {
      refused = describe(e);
    }
    if (refused !== null) {
      const fail: Report = {
        kind: 'fail',
        body: { reason: refused, class: 'local_log', definitive: true, attempt_no },
        logged: false,
        att: attempt_no,
      };
      return [internal('gowa', id, `send_log attempting failed: ${refused}`), ...(await report(log, id, fail))];
    }

    let waMsgId: string;
    try {
      const r = await gowa.sendText(msg.chat_jid, msg.text, null);
      if (!r.ok) return [internal('gowa', id, r.message), ...(await report(log, id, unknown('gowa_error', true)))];
      waMsgId = r.gowa_msg_id;
    } catch (e) {
      return [internal('gowa', id, describe(e)), ...(await report(log, id, unknown('gowa_error', true)))];
    }

    // The message is out: from here on the only report is the ack.
    const errors: OutboxError[] = [];
    let at: string | null = null;
    try {
      at = clock.now();
    } catch (e) {
      errors.push(internal('gowa', id, `clock failed after accept: ${describe(e)}`));
    }
    const logErr = await write(id, 'accepted', () => log.accepted({ idem_key, att: attempt_no, wa_msg_id: waMsgId }));
    if (logErr) errors.push(logErr);
    // With no time there is no ack body; the ACCEPTED key is re-acked by the next replay.
    if (at === null) return errors;
    const body: WaAck = { gowa_msg_id: waMsgId, sent_at: at, t0: at, t1: at, t7: at };
    return [...errors, ...(await report(log, id, { kind: 'ack', body, logged: true, att: attempt_no }))];
  }

  async function retryReports(): Promise<OutboxError[]> {
    if (reports.size === 0) return [];
    const log = await getLog();
    if (!log) return [];
    const errors: OutboxError[] = [];
    for (const [id, r] of [...reports]) errors.push(...(await report(log, id, r)));
    return errors;
  }

  async function replay(): Promise<OutboxError[]> {
    const log = await getLog();
    if (!log) return [];
    let open: SendLogOpenKey[];
    try {
      open = await log.replayOpen();
    } catch (e) {
      return [internal('gowa', undefined, `send_log replayOpen failed: ${describe(e)}`)];
    }
    const errors: OutboxError[] = [];
    for (const k of open) {
      const id = keyId(k.idem_key);
      if (id === null) continue;
      seen.add(`${id}:${k.att}`);
      if (k.phase === 'ATTEMPTING') {
        const body: UnknownBody = { reason: 'restart_attempting', phase: 'ATTEMPTING', attempt_no: k.att };
        errors.push(...(await report(log, id, { kind: 'unknown', body, logged: true, att: k.att })));
      } else if (k.phase === 'ACCEPTED' && k.wa_msg_id !== undefined) {
        let at: string;
        try {
          at = clock.now();
        } catch (e) {
          errors.push(internal('gowa', id, `clock failed on replay: ${describe(e)}`));
          continue;
        }
        const body: WaAck = { gowa_msg_id: k.wa_msg_id, sent_at: at, t0: at, t1: at, t7: at };
        errors.push(...(await report(log, id, { kind: 'ack', body, logged: true, att: k.att })));
      } else {
        errors.push(internal('gowa', id, `send_log key ${k.idem_key} is ${k.phase} with no wa_msg_id`));
      }
    }
    return errors;
  }

  return { send, retryReports, replay };
}
