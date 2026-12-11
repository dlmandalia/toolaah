import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { Badge, Button, Notice, Panel } from "../../src/components";
import { formatDateLine, Shell } from "../../src/shell";

afterEach(cleanup);

const read = (rel: string) => readFileSync(join(import.meta.dirname, rel), "utf8");

describe("shell_frame", () => {
  it("shell_frame: renders the prototype frame elements, ids, classes, text and ARIA", () => {
    const { container } = render(<Shell now={() => new Date("2026-11-07T06:00:00Z")} />);
    const q = (s: string) => container.querySelector(s);
    expect(q("#app > aside > strong")?.textContent).toBe("Bullion Trading Dashboard");
    const ps = [...container.querySelectorAll("#app > aside > p")].map((p) => p.textContent);
    expect(ps).toEqual(["Single-operator workspace · API-first", "DEMO · No live transactions"]);
    expect(q("#app > aside > nav#nav")?.getAttribute("aria-label")).toBe("Main navigation");
    expect(q("#app > main > header > div > .eyebrow")?.textContent).toBe("Saturday, 7 November 2026 · IST");
    expect(q("#app > main > header > div > h1#title")?.textContent).toBe("Overview");
    expect(q("#app > main > header > div > .muted#subtitle")).not.toBeNull();
    expect(q("#app > main > header > button.primary")?.textContent).toBe("+ New booking");
    expect(q("#app > main > .notice")?.textContent).toBe(
      "Interactive design demo. Figures and parties are illustrative; refresh resets all changes.",
    );
    expect(q("#app > main > section#content")).not.toBeNull();
    expect(q("#app > main > footer")?.textContent).toBe(
      "Phase one · Money balances entered manually · Tally connection planned later",
    );
    const top = [...container.children].map((c) => c.id);
    expect(top).toEqual(["app", "toast", "modal"]);
    expect(q("#toast")?.getAttribute("role")).toBe("status");
    expect(q("#toast")?.classList.contains("hidden")).toBe(true);
    expect(q("dialog#modal > #modalBody")).not.toBeNull();
  });

  it("shell_frame: date line uses the prototype format in Asia/Kolkata", () => {
    // 20:00 UTC on Friday is already Saturday in IST.
    expect(formatDateLine(new Date("2026-11-06T20:00:00Z"))).toBe("Saturday, 7 November 2026 · IST");
    expect(formatDateLine(new Date("2026-01-01T00:00:00Z"))).toBe("Thursday, 1 January 2026 · IST");
  });

  it("shell_frame: stylesheet is the prototype's two <style> blocks verbatim, in order", () => {
    // factory/checks.sh runs this from a mirror of toolaah-ui/ only, so the prototype
    // is pinned by hash: sha256 of design/prototype/screens/index.html lines 3-5 (999b82d).
    // LF-normalised so a Windows autocrlf checkout hashes the same.
    const css = read("../../src/shell/prototype.css").replace(/\r\n/g, "\n");
    expect(createHash("sha256").update(css).digest("hex")).toBe(
      "f77eefffe317b362f4cf5791e9c5b52234bbc00f2242e4b2c185faf8e63028b9",
    );
    expect(css).toContain("nav button.active{background:#07854c;color:white}");
    expect(css).toContain("@media(max-width:900px)");
    expect(css).toContain("@media(max-width:650px)");
    expect(read("../../src/shell/Shell.tsx")).toContain('import "./prototype.css";');
  });

  it("shell_frame: shared components use the prototype classes", () => {
    const { container } = render(
      <>
        <Button variant="primary">a</Button>
        <Button>b</Button>
        <Panel>c</Panel>
        <Notice>d</Notice>
        <Badge>e</Badge>
        <Badge variant="amber">f</Badge>
      </>,
    );
    const html = [...container.children].map((c) => `${c.tagName}.${c.className}`);
    expect(html).toEqual(["BUTTON.primary", "BUTTON.", "DIV.panel", "DIV.notice", "SPAN.badge", "SPAN.badge amber"]);
  });
});
