/** In-memory settings port for the U1.93 tests. Records every call; handlers can be overridden. */
import type {
  AiStep,
  EventsPage,
  Issuer,
  PortResult,
  Setting,
  SettingsPort,
  Template,
  Vault,
} from "../../src/screens/settings";

export type Call = { op: keyof SettingsPort; args: unknown[] };

export type MockDb = {
  settings: Record<string, { version: number; value: AiStep[] }>;
  vaults: Vault[];
  templates: Template[];
  issuers: Issuer[];
  events: unknown[];
};

export function ok<T>(data: T, status = 200): PortResult<T> {
  return { ok: true, status, data };
}

export function fail(status: number, body: unknown): PortResult<never> {
  return { ok: false, status, body };
}

export function problem(status: number, code: string): PortResult<never> {
  return fail(status, {
    type: `urn:toolaah:err:${code}`,
    title: `${code} title`,
    status,
    code,
    code_num: 9999,
    trace_id: "trace-raw-json-marker",
  });
}

export const WRITE_OPS: ReadonlyArray<keyof SettingsPort> = ["patchSetting", "createVault", "createTemplate"];

export function createMockPort(db: MockDb, overrides: Partial<SettingsPort> = {}) {
  const calls: Call[] = [];
  const base: SettingsPort = {
    async getSetting(key) {
      const s = db.settings[key];
      if (!s) return problem(404, "NOT_FOUND");
      return ok<Setting>({ key, version: s.version, value: s.value });
    },
    async patchSetting(key, body) {
      const prev = db.settings[key];
      const next = { version: (prev?.version ?? 0) + 1, value: body.value as AiStep[] };
      db.settings[key] = next;
      return ok({ key, version: next.version, value: next.value });
    },
    async listVaults() {
      return ok([...db.vaults]);
    },
    async createVault(body) {
      const v: Vault = { id: db.vaults.length + 100, version: 1, ...body };
      db.vaults.push(v);
      return ok(v, 201);
    },
    async listTemplates() {
      return ok([...db.templates]);
    },
    async createTemplate(body) {
      const same = db.templates.filter(
        (t) => t.kind === body.kind && t.vault_id === body.vault_id && t.issuer_id === body.issuer_id,
      );
      const version = Math.max(0, ...same.map((x) => x.version)) + 1;
      const t: Template = { id: db.templates.length + 500, version, ...body };
      db.templates.push(t);
      return ok(t, 201);
    },
    async listIssuers() {
      return ok([...db.issuers]);
    },
    async listEvents() {
      return ok<EventsPage>({ items: [...db.events], next_cursor: null });
    },
  };
  const port = {} as SettingsPort;
  for (const op of Object.keys(base) as (keyof SettingsPort)[]) {
    const impl = (overrides[op] ?? base[op]) as (...a: unknown[]) => Promise<unknown>;
    (port as unknown as Record<string, unknown>)[op] = (...args: unknown[]) => {
      calls.push({ op, args });
      return impl(...args);
    };
  }
  const of = (op: keyof SettingsPort) => calls.filter((c) => c.op === op);
  const writes = () => calls.filter((c) => WRITE_OPS.includes(c.op));
  return { port, calls, of, writes };
}
