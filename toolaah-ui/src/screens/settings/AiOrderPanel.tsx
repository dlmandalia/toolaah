import { useCallback, useEffect, useState } from "react";
import { DEFAULT_AI_CHAIN } from "./defaultChain";
import type { AiStep, SettingsPort } from "./port";
import { loadFailed, read, type Loaded } from "./read";
import { useWrite } from "./useWrite";

export const AI_JOBS = ["wa_intent", "doc_extract", "allot_extract"] as const;
export type AiJob = (typeof AI_JOBS)[number];

/** Last server value; `version` 0 with `isDefault` means the key does not exist yet. */
type Saved = { version: number; chain: AiStep[]; isDefault: boolean };

function toChain(value: unknown): AiStep[] | null {
  if (!Array.isArray(value)) return null;
  const steps: AiStep[] = [];
  for (const item of value) {
    if (typeof item !== "object" || item === null) return null;
    const { provider, cap_ms } = item as { provider?: unknown; cap_ms?: unknown };
    if (typeof provider !== "string") return null;
    if (cap_ms !== null && typeof cap_ms !== "number") return null;
    steps.push({ provider, cap_ms });
  }
  return steps;
}

function capText(cap: number | null): string {
  return cap === null ? "no cap (rest of window)" : `${cap} ms`;
}

/** Swaps providers only; each cap stays at its position. */
function swap(chain: AiStep[], i: number, j: number): AiStep[] {
  const next = chain.map((s) => ({ ...s }));
  next[i].provider = chain[j].provider;
  next[j].provider = chain[i].provider;
  return next;
}

function sameOrder(a: AiStep[], b: AiStep[]): boolean {
  return a.length === b.length && a.every((s, i) => s.provider === b[i].provider);
}

function ChainEditor({ port, job }: { port: SettingsPort; job: AiJob }) {
  const key = `ai.chain.${job}`;
  const [saved, setSaved] = useState<Loaded<Saved>>({ state: "loading" });
  const [draft, setDraft] = useState<AiStep[]>([]);
  const [stale, setStale] = useState(false);
  const { run, saving, error, clearError } = useWrite();

  const load = useCallback(
    async (keepDraft: boolean) => {
      const res = await read(() => port.getSetting(key));
      let next: Saved | null = null;
      if (res.ok) {
        const chain = toChain(res.data.value);
        if (chain) next = { version: res.data.version, chain, isDefault: false };
        else setSaved({ state: "error", message: `Could not load ${key}: the value is not an AI order.` });
      } else if (res.status === 404) {
        next = { version: 0, chain: DEFAULT_AI_CHAIN.map((s) => ({ ...s })), isDefault: true };
      } else {
        setSaved(loadFailed(key, res.error));
      }
      if (next) {
        const value = next;
        setSaved({ state: "loaded", data: value });
        if (!keepDraft) setDraft(value.chain);
      }
    },
    [port, key],
  );

  useEffect(() => {
    void load(false);
  }, [load]);

  if (saved.state === "loading") return <p className="help">Loading {key}…</p>;
  if (saved.state === "error") {
    return (
      <div>
        <p className="notice" role="alert">
          {saved.message}
        </p>
        <div className="actions">
          <button type="button" onClick={() => void load(false)}>
            Reload
          </button>
        </div>
      </div>
    );
  }
  const current = saved.data;

  async function save(retry: boolean) {
    setStale(false);
    const outcome = await run(
      (idem) =>
        port.patchSetting(
          key,
          { value: draft },
          { "Idempotency-Key": idem, "If-Match": String(current.version), "X-Source": "ui" },
        ),
      retry,
    );
    if (!outcome) return;
    if (outcome.ok) {
      const chain = toChain(outcome.data.value) ?? draft;
      setSaved({ state: "loaded", data: { version: outcome.data.version, chain, isDefault: false } });
      setDraft(chain);
    } else if (outcome.error.kind === "VERSION_STALE") {
      setStale(true);
      await load(true);
    }
  }

  function move(i: number, j: number) {
    clearError();
    setDraft((d) => swap(d, i, j));
  }

  const dirty = !sameOrder(draft, current.chain);
  return (
    <section aria-label={key}>
      <h3>{job}</h3>
      <p className="help">{current.isDefault ? "default, not saved" : `Version ${current.version}`}</p>
      {stale && <p className="help">Your unsaved order:</p>}
      <ol aria-label={`${key} order`}>
        {draft.map((step, i) => (
          <li key={i}>
            <span>{step.provider}</span> · <span>{capText(step.cap_ms)}</span>{" "}
            <button
              type="button"
              aria-label={`Move ${step.provider} up`}
              disabled={saving || i === 0}
              onClick={() => move(i, i - 1)}
            >
              Up
            </button>
            <button
              type="button"
              aria-label={`Move ${step.provider} down`}
              disabled={saving || i === draft.length - 1}
              onClick={() => move(i, i + 1)}
            >
              Down
            </button>
          </li>
        ))}
      </ol>
      {stale && (
        <div>
          <p className="help">Current saved order (version {current.version}):</p>
          <ol aria-label={`${key} current saved order`}>
            {current.chain.map((step, i) => (
              <li key={i}>
                {step.provider} · {capText(step.cap_ms)}
              </li>
            ))}
          </ol>
        </div>
      )}
      {error && (
        <p className="notice" role="alert">
          {error.message}
        </p>
      )}
      <div className="actions">
        <button
          type="button"
          disabled={saving || (!dirty && !current.isDefault && !stale)}
          onClick={() => void save(false)}
        >
          {saving ? "Saving…" : "Save order"}
        </button>
        {error?.kind === "RETRY" && (
          <button type="button" disabled={saving} onClick={() => void save(true)}>
            Retry
          </button>
        )}
      </div>
    </section>
  );
}

export function AiOrderPanel({ port }: { port: SettingsPort }) {
  return (
    <article className="panel" aria-label="AI order">
      <h2>AI order</h2>
      <p className="help">
        Order in which AI providers are tried for each job. Time caps stay with their position and are
        not edited here.
      </p>
      <div className="formgrid">
        {AI_JOBS.map((job) => (
          <ChainEditor key={job} port={port} job={job} />
        ))}
      </div>
    </article>
  );
}
