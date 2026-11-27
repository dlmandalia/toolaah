/**
 * The bridge's only source of time: the TS twin of `contracts/clock`.
 * Every module takes a `Clock` as a parameter. `SystemClock` is the only code
 * in the bridge that reads system time or uses host timers (03-hld-test.md §4).
 * Times are epoch milliseconds (UTC) for wall time and milliseconds since the
 * clock's own origin for monotonic time.
 */

/** The part of `AbortSignal` the clock uses; a real `AbortSignal` satisfies it. */
export interface AbortSignalLike {
  readonly aborted: boolean;
  addEventListener(type: 'abort', listener: () => void, options?: { once?: boolean }): void;
  removeEventListener(type: 'abort', listener: () => void): void;
}

export interface Clock {
  /** Wall time, epoch milliseconds UTC. */
  nowUtcMs(): number;
  /** Milliseconds since this clock's origin; never goes backwards. */
  monotonicMs(): number;
  /**
   * Resolves once `monotonicMs() >= deadlineMonoMs`. If `signal` aborts first,
   * it resolves at abort time instead; callers check `signal.aborted`.
   */
  sleepUntil(deadlineMonoMs: number, signal?: AbortSignalLike): Promise<void>;
}

// Host globals the ES2022 lib does not type; read only here.
interface TimerHost {
  setTimeout(callback: () => void, ms: number): unknown;
  clearTimeout(handle: unknown): void;
  performance: { now(): number };
}

const host = globalThis as unknown as TimerHost;

export class SystemClock implements Clock {
  readonly #originMs = host.performance.now();

  nowUtcMs(): number {
    return Date.now();
  }

  monotonicMs(): number {
    return host.performance.now() - this.#originMs;
  }

  sleepUntil(deadlineMonoMs: number, signal?: AbortSignalLike): Promise<void> {
    return new Promise((resolve) => {
      if (signal?.aborted) {
        resolve();
        return;
      }
      let handle: unknown;
      const finish = (): void => {
        signal?.removeEventListener('abort', onAbort);
        resolve();
      };
      const onAbort = (): void => {
        host.clearTimeout(handle);
        finish();
      };
      // Host timers may fire a fraction of a millisecond early; re-arm until due.
      const wait = (): void => {
        const left = deadlineMonoMs - this.monotonicMs();
        if (left <= 0) {
          finish();
          return;
        }
        handle = host.setTimeout(wait, left);
      };
      signal?.addEventListener('abort', onAbort, { once: true });
      wait();
    });
  }
}

interface Sleeper {
  deadline: number;
  wake: () => void;
}

// Microtask turns `advance` yields after each wake so woken continuations
// (and the promise chains they start) run before it returns.
const MICROTASK_FLUSH_TURNS = 64;

async function flushMicrotasks(): Promise<void> {
  for (let i = 0; i < MICROTASK_FLUSH_TURNS; i++) {
    await Promise.resolve();
  }
}

/** Test clock. Never touches host time or timers. */
export class FakeClock implements Clock {
  #wallMs: number;
  #monoMs = 0;
  #sleepers: Sleeper[] = [];

  constructor(startWallMs: number) {
    this.#wallMs = startWallMs;
  }

  nowUtcMs(): number {
    return this.#wallMs;
  }

  monotonicMs(): number {
    return this.#monoMs;
  }

  /** Moves wall time only. */
  set(wallMs: number): void {
    this.#wallMs = wallMs;
  }

  /**
   * Moves wall and monotonic time together by `ms`, waking due sleepers in
   * deadline order and letting their continuations run before returning.
   */
  async advance(ms: number): Promise<void> {
    const target = this.#monoMs + ms;
    await flushMicrotasks();
    for (;;) {
      const next = this.#sleepers[0];
      if (next === undefined || next.deadline > target) {
        break;
      }
      this.#sleepers.shift();
      this.#moveTo(next.deadline);
      next.wake();
      await flushMicrotasks();
    }
    this.#moveTo(target);
  }

  sleepUntil(deadlineMonoMs: number, signal?: AbortSignalLike): Promise<void> {
    if (signal?.aborted || deadlineMonoMs <= this.#monoMs) {
      return Promise.resolve();
    }
    return new Promise((resolve) => {
      const sleeper: Sleeper = {
        deadline: deadlineMonoMs,
        wake: () => {
          signal?.removeEventListener('abort', onAbort);
          resolve();
        },
      };
      const onAbort = (): void => {
        this.#sleepers = this.#sleepers.filter((s) => s !== sleeper);
        resolve();
      };
      signal?.addEventListener('abort', onAbort, { once: true });
      // Keep deadline order; equal deadlines wake in arrival order.
      const at = this.#sleepers.findIndex((s) => s.deadline > sleeper.deadline);
      this.#sleepers.splice(at === -1 ? this.#sleepers.length : at, 0, sleeper);
    });
  }

  #moveTo(monoMs: number): void {
    if (monoMs > this.#monoMs) {
      this.#wallMs += monoMs - this.#monoMs;
      this.#monoMs = monoMs;
    }
  }
}
