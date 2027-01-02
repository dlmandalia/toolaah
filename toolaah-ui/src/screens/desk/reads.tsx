/**
 * Shared live reads of the CR-221 screens: `GET /v1/status`, `/v1/pending` and `/v1/events`, every page
 * (`limit=200`, `next_cursor` followed) through the Overview's `allItems`/`callPage`. The provider reads all
 * three when the app starts, so a page switch renders at once; a screen that mounts reads its keys again and
 * keeps the last answer on screen until the new one arrives. GETs only.
 */
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { allItems, type GetPage, type OverviewError } from "../overview";

export type ReadKey = "status" | "pending" | "events";

/** The reads behind the CR-221 screens, one page per call. */
export type DeskPort = Record<ReadKey, GetPage>;

export type ReadError = OverviewError;

export type ReadState = { phase: "loading" } | { phase: "ready"; items: unknown[] } | { phase: "error"; error: ReadError };

const KEYS: readonly ReadKey[] = ["status", "pending", "events"];

class ReadStore {
  private states: Record<ReadKey, ReadState> = {
    status: { phase: "loading" },
    pending: { phase: "loading" },
    events: { phase: "loading" },
  };
  private inFlight: Partial<Record<ReadKey, Promise<void>>> = {};
  private listeners = new Set<() => void>();

  constructor(private readonly port: DeskPort) {}

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  snapshot = () => this.states;

  private set(key: ReadKey, state: ReadState) {
    this.states = { ...this.states, [key]: state };
    for (const l of this.listeners) l();
  }

  /** Reads `key` again; one read per key at a time. An errored key shows loading while it reads. */
  load(key: ReadKey): Promise<void> {
    const running = this.inFlight[key];
    if (running) return running;
    if (this.states[key].phase === "error") this.set(key, { phase: "loading" });
    const run = allItems(this.port[key]).then((res) => {
      delete this.inFlight[key];
      this.set(key, res.ok ? { phase: "ready", items: res.items } : { phase: "error", error: res.error });
    });
    this.inFlight[key] = run;
    return run;
  }

  /** Retry: shows loading for `keys`, then reads them again. */
  retry(keys: readonly ReadKey[]) {
    for (const k of keys) {
      if (!this.inFlight[k]) this.set(k, { phase: "loading" });
      void this.load(k);
    }
  }
}

const ReadsContext = createContext<ReadStore | null>(null);

/** Holds the reads for everything below it and starts all three when it mounts. */
export function ReadsProvider({ port, children }: { port: DeskPort; children?: ReactNode }) {
  const [store] = useState(() => new ReadStore(port));
  useEffect(() => {
    for (const k of KEYS) void store.load(k);
  }, [store]);
  return <ReadsContext.Provider value={store}>{children}</ReadsContext.Provider>;
}

export type Reads =
  | { phase: "loading"; retry: () => void }
  | { phase: "ready"; items: Record<ReadKey, unknown[]>; retry: () => void }
  | { phase: "error"; error: ReadError; retry: () => void };

/** The items of `keys` once all have answered (the first error otherwise). Reads them again on mount. */
export function useReads(...keys: ReadKey[]): Reads {
  const store = useContext(ReadsContext);
  if (!store) throw new Error("useReads needs a ReadsProvider");
  const states = useSyncExternalStore(store.subscribe, store.snapshot);
  const id = keys.join();
  useEffect(() => {
    for (const k of id.split(",") as ReadKey[]) void store.load(k);
  }, [store, id]);
  const retry = useCallback(() => store.retry(id.split(",") as ReadKey[]), [store, id]);

  const items = {} as Record<ReadKey, unknown[]>;
  let loading = false;
  for (const k of keys) {
    const s = states[k];
    if (s.phase === "error") return { phase: "error", error: s.error, retry };
    if (s.phase === "loading") loading = true;
    else items[k] = s.items;
  }
  return loading ? { phase: "loading", retry } : { phase: "ready", items, retry };
}

function errorMessage(what: string, error: ReadError): string {
  switch (error.kind) {
    case "PROBLEM":
      return `The ${what} could not be loaded (${error.code}).`;
    case "NETWORK":
      return `The ${what} could not be reached.`;
    case "RESULT_SHAPE":
      return `The ${what} answer was not in the expected shape.`;
    case "UNEXPECTED_RESPONSE":
      return `The ${what} gave an unexpected answer (status ${error.status}).`;
  }
}

/** Loading (`role="status"`) or error (`role="alert"` + Retry) in the Overview's panel layout. */
export function ReadStatus({
  what,
  reads,
}: {
  what: string;
  reads: { phase: "loading" } | { phase: "error"; error: ReadError; retry: () => void };
}) {
  if (reads.phase === "loading") {
    return (
      <article className="panel">
        <p role="status" className="muted">
          {`Loading ${what}`}
        </p>
      </article>
    );
  }
  return (
    <article className="panel">
      <div role="alert" className="notice">
        <p>{errorMessage(what, reads.error)}</p>
        <div className="actions">
          <button type="button" className="primary" onClick={reads.retry}>
            Retry
          </button>
        </div>
      </div>
    </article>
  );
}
