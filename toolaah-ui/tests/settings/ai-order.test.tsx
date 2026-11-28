import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { AiOrderPanel, DEFAULT_AI_CHAIN, type PatchHeaders } from "../../src/screens/settings";
import { CHAIN_V4, makeDb } from "./fixtures";
import { createMockPort } from "./mockPort";

const KEY = "ai.chain.wa_intent";

function providers(list: HTMLElement): string[] {
  return within(list)
    .getAllByRole("listitem")
    .map((li) => li.querySelector("span")?.textContent ?? "");
}

describe("AT-FR-13-a", () => {
  it("shows the chain in order, saves a reorder once with caps fixed by position, then shows the new version", async () => {
    const mock = createMockPort(makeDb());
    render(<AiOrderPanel port={mock.port} />);

    const section = await screen.findByRole("region", { name: KEY });
    const list = within(section).getByRole("list", { name: `${KEY} order` });
    expect(providers(list)).toEqual(CHAIN_V4.map((s) => s.provider));
    expect(within(section).getByText("Version 4")).toBeTruthy();

    fireEvent.click(within(section).getByRole("button", { name: `Move ${CHAIN_V4[1].provider} up` }));
    fireEvent.click(within(section).getByRole("button", { name: "Save order" }));

    expect(await within(section).findByText("Version 5")).toBeTruthy();
    const patches = mock.of("patchSetting");
    expect(patches).toHaveLength(1);
    const [key, body, headers] = patches[0].args as [string, { value: unknown }, PatchHeaders];
    expect(key).toBe(KEY);
    expect(body.value).toEqual([
      { provider: CHAIN_V4[1].provider, cap_ms: 3000 },
      { provider: CHAIN_V4[0].provider, cap_ms: 1500 },
      { provider: CHAIN_V4[2].provider, cap_ms: null },
    ]);
    expect(headers["If-Match"]).toBe("4");
    expect(headers["Idempotency-Key"]).toBeTruthy();
    expect(headers["X-Source"]).toBe("ui");
    expect(providers(within(section).getByRole("list", { name: `${KEY} order` }))).toEqual([
      CHAIN_V4[1].provider,
      CHAIN_V4[0].provider,
      CHAIN_V4[2].provider,
    ]);
  });

  it("shows the contract default chain marked 'default, not saved' on 404", async () => {
    const db = makeDb();
    delete db.settings["ai.chain.doc_extract"];
    const mock = createMockPort(db);
    render(<AiOrderPanel port={mock.port} />);

    const section = await screen.findByRole("region", { name: "ai.chain.doc_extract" });
    expect(within(section).getByText("default, not saved")).toBeTruthy();
    const list = within(section).getByRole("list", { name: "ai.chain.doc_extract order" });
    expect(providers(list)).toEqual(DEFAULT_AI_CHAIN.map((s) => s.provider));
    expect(mock.writes()).toHaveLength(0);
  });

  it("has no vendor or model name in screen source outside the default-chain constant", () => {
    const dir = join(__dirname, "../../src/screens/settings");
    const vendor = /openai|gpt|claude|haiku|anthropic|qwen/i;
    const hits: string[] = [];
    for (const file of readdirSync(dir)) {
      readFileSync(join(dir, file), "utf8")
        .split("\n")
        .forEach((line, i) => {
          if (vendor.test(line)) hits.push(`${file}:${i + 1}`);
        });
    }
    expect(hits.length).toBeGreaterThan(0);
    expect(hits.every((h) => h.startsWith("defaultChain.ts:"))).toBe(true);
    const src = readFileSync(join(dir, "defaultChain.ts"), "utf8");
    const constant = src.slice(src.indexOf("export const DEFAULT_AI_CHAIN"), src.indexOf("];") + 2);
    for (const h of hits) {
      const line = src.split("\n")[Number(h.split(":")[1]) - 1];
      expect(constant).toContain(line);
    }
  });
});
