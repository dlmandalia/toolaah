/**
 * Settings port (U1.93): the only way the Settings screen reaches the server. Shapes come from the
 * generated contract types; the real client adapter is U2.10.
 */
import type { operations } from "../../api/gen";

type Json<R> = R extends { content: { "application/json": infer B } } ? B : never;

export type AiStep = { provider: string; cap_ms: number | null };
export type Setting = Json<operations["getSetting"]["responses"][200]>;
export type SettingSaved = Json<operations["patchSetting"]["responses"][200]>;
export type SettingPatch = Json<operations["patchSetting"]["requestBody"]>;
export type Vault = Json<operations["listVaults"]["responses"][200]>[number];
export type VaultCreate = Json<operations["createVault"]["requestBody"]>;
export type Template = Json<operations["listTemplates"]["responses"][200]>[number];
export type TemplateKind = Template["kind"];
export type TemplateCreate = Json<operations["createTemplate"]["requestBody"]>;
export type Issuer = Json<operations["listIssuers"]["responses"][200]>[number];
export type EventsQuery = NonNullable<operations["listEvents"]["parameters"]["query"]>;
/** `listEvents` items are untyped in the contract. */
export type EventsPage = { items: unknown[]; next_cursor: string | null };

type Header<Op extends "patchSetting" | "createVault" | "createTemplate"> =
  operations[Op]["parameters"]["header"];
export type WriteHeaders = Pick<Header<"createVault">, "Idempotency-Key" | "X-Source">;
export type PatchHeaders = Pick<Header<"patchSetting">, "Idempotency-Key" | "If-Match" | "X-Source">;

/** Every call resolves; a non-2xx (or 202) comes back as `ok: false` with the raw body. */
export type PortResult<T> =
  | { ok: true; status: number; data: T }
  | { ok: false; status: number; body: unknown };

export interface SettingsPort {
  getSetting(key: string): Promise<PortResult<Setting>>;
  patchSetting(key: string, body: SettingPatch, headers: PatchHeaders): Promise<PortResult<SettingSaved>>;
  listVaults(): Promise<PortResult<Vault[]>>;
  createVault(body: VaultCreate, headers: WriteHeaders): Promise<PortResult<Vault>>;
  listTemplates(): Promise<PortResult<Template[]>>;
  createTemplate(body: TemplateCreate, headers: WriteHeaders): Promise<PortResult<Template>>;
  listIssuers(): Promise<PortResult<Issuer[]>>;
  listEvents(query: EventsQuery): Promise<PortResult<EventsPage>>;
}

export const TEMPLATE_KINDS: readonly TemplateKind[] = [
  "DO",
  "PACKING_LIST",
  "AUTHORITY_LETTER",
  "ALLOTMENT",
  "PROFORMA",
];

export function newIdempotencyKey(): string {
  return crypto.randomUUID();
}
