/** Fixtures for the U1.93 settings tests. Provider strings here may be real vendor names. */
import { cleanup } from "@testing-library/react";
import { afterEach, vi } from "vitest";
import type { Issuer, Template, Vault } from "../../src/screens/settings";
import type { MockDb } from "./mockPort";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

export const CHAIN_V4 = [
  { provider: "openai:gpt-6-luna", cap_ms: 3000 },
  { provider: "claude:haiku", cap_ms: 1500 },
  { provider: "local", cap_ms: null },
];

export const VAULT_AHMEDABAD: Vault = {
  id: 1,
  version: 3,
  name: "Brinks India Private Limited, Ahmedabad",
  active: true,
};
export const VAULT_GIFT_CITY: Vault = {
  id: 2,
  version: 1,
  name: "Brink's India Private Limited, Gift City",
  active: false,
};

export const ISSUERS: Issuer[] = [
  { id: 7, version: 1, legal_co: "Shree Bullion LLP", gstin: "24AAAAA0000A1Z5", fy_series: "2026-27" },
  { id: 8, version: 2, legal_co: "Navkar Metals Pvt Ltd", gstin: "24BBBBB1111B1Z6", fy_series: "2026-27" },
];

export const TEMPLATES: Template[] = [
  { id: 11, version: 1, kind: "DO", vault_id: 1, issuer_id: 7 },
  { id: 12, version: 2, kind: "DO", vault_id: 1, issuer_id: 7 },
  { id: 13, version: 1, kind: "PROFORMA", issuer_id: 8 },
];

export const UNIT_EVENTS: unknown[] = [
  {
    seq: 41,
    at: "2026-11-20T10:00:00Z",
    actor: "+919800000001",
    source: "wa",
    action: "setting.set",
    object_type: "setting",
    object_id: "unit.default",
    before: { value: "gram", version: 1 },
    after: { value: "tola", version: 2 },
    version: 2,
  },
  {
    seq: 57,
    at: "2026-11-25T08:30:00Z",
    actor: "+919800000002",
    source: "wa",
    action: "setting.set",
    object_type: "setting",
    object_id: "unit.default",
    before: { value: "tola", version: 2 },
    after: { value: "kg", version: 3 },
    version: 3,
  },
  {
    seq: 60,
    at: "2026-11-26T09:00:00Z",
    source: "wa",
    action: "setting.set",
    object_type: "setting",
    object_id: "unit.default",
    before: { value: "kg", version: 3 },
    after: { value: "gram", version: 4 },
    version: 4,
  },
  {
    seq: 61,
    at: "2026-11-27T09:00:00Z",
    actor: "ui",
    source: "ui",
    action: "setting.set",
    object_type: "setting",
    object_id: "ai.chain.wa_intent",
    before: null,
    after: { value: [], version: 1 },
    version: 1,
  },
];

export function makeDb(over: Partial<MockDb> = {}): MockDb {
  return {
    settings: {
      "ai.chain.wa_intent": { version: 4, value: CHAIN_V4.map((s) => ({ ...s })) },
      "ai.chain.doc_extract": { version: 2, value: [{ provider: "local", cap_ms: null }] },
      "ai.chain.allot_extract": { version: 1, value: [{ provider: "local", cap_ms: null }] },
    },
    vaults: [{ ...VAULT_AHMEDABAD }],
    templates: TEMPLATES.map((t) => ({ ...t })),
    issuers: ISSUERS.map((i) => ({ ...i })),
    events: [...UNIT_EVENTS],
    ...over,
  };
}
