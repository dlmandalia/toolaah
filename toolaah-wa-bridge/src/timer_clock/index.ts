/**
 * U1.86 holding timer: reports "holding due" for a queued message at
 * fsynced t1 + 45 s. It only reports; sending is U1.85 and the who-sends
 * rule is U2.12. See README.md.
 */
import type { Clock } from '../clock';

export const HOLDING_DELAY_MS = 45_000;
/** t1 comes from this host's clock; more than this ahead of now is corrupt. */
export const T1_FUTURE_TOLERANCE_MS = 1_000;

export interface PendingEntry {
  msgId: string;
  chatJid: string;
  /** fsync time of the queue entry, epoch ms UTC. */
  t1Ms: number;
  holdingMarked: boolean;
}

/** Implemented by the queue (U1.83) at wiring time. */
export interface HoldingStore {
  listPending(): Promise<PendingEntry[]>;
  markHoldingDue(msgId: string): Promise<void>;
}

export type TimerClockErrorCode = 'INVALID_INPUT' | 'STORE_WRITE_FAILED';

export interface TimerClockError {
  code: TimerClockErrorCode;
  message: string;
  msgId?: string;
  cause?: unknown;
}

export interface HoldingDue {
  msgId: string;
  chatJid: string;
}

export interface TimerClockOptions {
  clock: Clock;
  store: HoldingStore;
  onHoldingDue: (due: HoldingDue) => void;
  onError: (error: TimerClockError) => void;
  delayMs?: number;
}

export type ArmResult = { ok: true } | { ok: false; error: TimerClockError };

function invalid(message: string, msgId?: string): ArmResult {
  return { ok: false, error: { code: 'INVALID_INPUT', message, msgId } };
}

export class TimerClock {
  readonly #clock: Clock;
  readonly #store: HoldingStore;
  readonly #onHoldingDue: (due: HoldingDue) => void;
  readonly #onError: (error: TimerClockError) => void;
  readonly #delayMs: number;
  readonly #timers = new Map<string, AbortController>();

  constructor(options: TimerClockOptions) {
    this.#clock = options.clock;
    this.#store = options.store;
    this.#onHoldingDue = options.onHoldingDue;
    this.#onError = options.onError;
    this.#delayMs = options.delayMs ?? HOLDING_DELAY_MS;
  }

  /** Schedules the holding timer for one entry. Never throws. */
  arm(entry: PendingEntry): ArmResult {
    if (typeof entry !== 'object' || entry === null) {
      return invalid('entry is missing');
    }
    const { msgId, chatJid, t1Ms } = entry;
    if (typeof msgId !== 'string' || msgId === '') {
      return invalid('msgId is missing or empty');
    }
    if (typeof chatJid !== 'string' || chatJid === '') {
      return invalid('chatJid is missing or empty', msgId);
    }
    if (typeof t1Ms !== 'number' || !Number.isFinite(t1Ms)) {
      return invalid('t1Ms is not a finite time', msgId);
    }
    if (t1Ms - this.#clock.nowUtcMs() > T1_FUTURE_TOLERANCE_MS) {
      return invalid('t1Ms is in the future', msgId);
    }
    if (entry.holdingMarked || this.#timers.has(msgId)) {
      return { ok: true };
    }
    const controller = new AbortController();
    this.#timers.set(msgId, controller);
    // Callbacks are caller code; a throw from them must not escape as an
    // unhandled rejection.
    this.#run(msgId, chatJid, t1Ms, controller).catch(() => undefined);
    return { ok: true };
  }

  /** Re-arms every pending entry from its stored t1. Rejects only if `listPending` does. */
  async start(): Promise<void> {
    const entries = await this.#store.listPending();
    for (const entry of entries) {
      const result = this.arm(entry);
      if (!result.ok) {
        this.#onError(result.error);
      }
    }
  }

  /** Cancels one timer. Unknown or already fired ids are a no-op. */
  cancel(msgId: string): void {
    this.#timers.get(msgId)?.abort();
    this.#timers.delete(msgId);
  }

  /** Cancels every timer. */
  stop(): void {
    for (const controller of this.#timers.values()) {
      controller.abort();
    }
    this.#timers.clear();
  }

  async #run(
    msgId: string,
    chatJid: string,
    t1Ms: number,
    controller: AbortController,
  ): Promise<void> {
    const { signal } = controller;
    const waitMs = Math.max(0, t1Ms + this.#delayMs - this.#clock.nowUtcMs());
    await this.#clock.sleepUntil(this.#clock.monotonicMs() + waitMs, signal);
    if (signal.aborted) {
      return;
    }
    try {
      await this.#store.markHoldingDue(msgId);
    } catch (cause) {
      this.#release(msgId, controller);
      this.#onError({
        code: 'STORE_WRITE_FAILED',
        message: 'markHoldingDue failed; holding not reported',
        msgId,
        cause,
      });
      return;
    }
    this.#release(msgId, controller);
    if (signal.aborted) {
      return;
    }
    this.#onHoldingDue({ msgId, chatJid });
  }

  #release(msgId: string, controller: AbortController): void {
    if (this.#timers.get(msgId) === controller) {
      this.#timers.delete(msgId);
    }
  }
}
