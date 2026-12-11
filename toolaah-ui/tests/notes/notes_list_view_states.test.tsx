import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { loadNote, loadNotes, NotesList, NoteView, type LoadNote, type LoadNotes, type NotesResult, type Note } from "../../src/screens/notes";
import { CN, DN, listLoader, ok, problem } from "./fixtures";

afterEach(cleanup);

const SUPERSEDED: Note = { ...DN, id: 50, note_number: "7-R1", status: "SUPERSEDED" };
const CANCELLED: Note = { ...CN, id: 51, note_number: null, status: "CANCELLED" };

describe("notes_list_view_states", () => {
  it("notes_list_view_states: filter changes pass type, issuer and fy, leaving empty ones out", async () => {
    const loadNotes = listLoader([DN]);
    render(<NotesList onOpen={() => {}} loadNotes={loadNotes} />);
    await screen.findByText("12");
    expect(loadNotes).toHaveBeenLastCalledWith({});

    fireEvent.change(screen.getByLabelText("Type"), { target: { value: "CN" } });
    await screen.findByText("12");
    expect(loadNotes).toHaveBeenLastCalledWith({ type: "CN" });

    fireEvent.change(screen.getByLabelText("Issuer"), { target: { value: "2" } });
    await screen.findByText("12");
    expect(loadNotes).toHaveBeenLastCalledWith({ type: "CN", issuer: "2" });

    fireEvent.change(screen.getByLabelText("FY"), { target: { value: "2026-27" } });
    await screen.findByText("12");
    expect(loadNotes).toHaveBeenLastCalledWith({ type: "CN", issuer: "2", fy: "2026-27" });

    fireEvent.change(screen.getByLabelText("Type"), { target: { value: "" } });
    fireEvent.change(screen.getByLabelText("Issuer"), { target: { value: "" } });
    await screen.findByText("12");
    expect(loadNotes).toHaveBeenLastCalledWith({ fy: "2026-27" });
  });

  it("notes_list_view_states: SUPERSEDED and CANCELLED rows are listed with amber badges", async () => {
    render(<NotesList onOpen={() => {}} loadNotes={listLoader([DN, SUPERSEDED, CANCELLED])} />);
    await screen.findByText("7-R1");
    const rows = screen.getAllByRole("row").slice(1);
    expect(rows).toHaveLength(3);

    const badge = (row: HTMLElement) => row.querySelector(".badge")!;
    expect(badge(rows[0]).className).toBe("badge");
    expect(badge(rows[0]).textContent).toBe("ISSUED");
    expect(badge(rows[1]).className).toBe("badge amber");
    expect(badge(rows[1]).textContent).toBe("SUPERSEDED");
    expect(rows[1].textContent).toContain("7-R1");
    expect(badge(rows[2]).className).toBe("badge amber");
    expect(badge(rows[2]).textContent).toBe("CANCELLED");
  });

  it("notes_list_view_states: the list columns are in order", async () => {
    render(<NotesList onOpen={() => {}} loadNotes={listLoader([DN])} />);
    await screen.findByText("12");
    const heads = screen.getAllByRole("columnheader").map((h) => h.textContent);
    expect(heads).toEqual(["Note no.", "Date", "Type", "Party", "Amount", "Direction", "Status"]);
  });

  it("notes_list_view_states: loading, then empty", async () => {
    let answer: (r: NotesResult<Note[]>) => void = () => {};
    const loadNotes = vi.fn<LoadNotes>(() => new Promise((r) => (answer = r)));
    const { container } = render(<NotesList onOpen={() => {}} loadNotes={loadNotes} />);
    const loading = container.querySelector(".muted")!;
    expect(loading.textContent).toBe("Loading…");
    await act(async () => answer(ok([])));
    expect(container.querySelector(".muted")).toBeNull();
    expect(container.querySelector(".panel")!.textContent).toBe("No notes.");
    expect(container.querySelector("table")).toBeNull();
  });

  it("notes_list_view_states: the list shows the error title, or Network error, once with no retry", async () => {
    const loadNotes = vi.fn<LoadNotes>(async () => problem(503, "Busy"));
    const { container } = render(<NotesList onOpen={() => {}} loadNotes={loadNotes} />);
    await screen.findByText("Busy");
    expect(container.querySelector(".notice")!.textContent).toBe("Busy");
    expect(loadNotes).toHaveBeenCalledTimes(1);
    cleanup();

    const net = vi.fn<LoadNotes>(async () => ({ kind: "network", error: new TypeError("offline") }));
    const second = render(<NotesList onOpen={() => {}} loadNotes={net} />);
    await screen.findByText("Network error");
    expect(second.container.querySelector(".notice")!.textContent).toBe("Network error");
    expect(net).toHaveBeenCalledTimes(1);
  });

  it("notes_list_view_states: the view shows loading, then a 404 as the error state", async () => {
    let answer: (r: NotesResult<Note>) => void = () => {};
    const loadNote = vi.fn<LoadNote>(() => new Promise((r) => (answer = r)));
    const { container } = render(<NoteView id={99} loadNote={loadNote} />);
    expect(container.querySelector(".muted")!.textContent).toBe("Loading…");
    await act(async () => answer(problem(404, "Not found")));
    expect(container.querySelector(".notice")!.textContent).toBe("Not found");
    expect(container.querySelector("dl")).toBeNull();
    expect(loadNote).toHaveBeenCalledTimes(1);
  });

  it("notes_list_view_states: the default loaders read /v1/notes through the UI API client", async () => {
    const calls: { url: string; init: RequestInit }[] = [];
    vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
      calls.push({ url, init });
      return new Response(JSON.stringify(url.endsWith("/41") ? DN : [DN]), { status: 200 });
    });
    try {
      expect(await loadNotes({ type: "DN", fy: "2026-27" })).toMatchObject({ kind: "ok", body: [DN] });
      expect(await loadNote(41)).toMatchObject({ kind: "ok", body: DN });
    } finally {
      vi.unstubAllGlobals();
    }
    expect(calls.map((c) => c.url)).toEqual(["/v1/notes?type=DN&fy=2026-27", "/v1/notes/41"]);
    for (const c of calls) {
      expect(c.init.method).toBe("GET");
      expect((c.init.headers as Record<string, string>)["X-Source"]).toBe("ui");
    }
  });

  it("notes_list_view_states: the view is read-only", async () => {
    const { container } = render(<NoteView id={DN.id} loadNote={async () => ok(DN)} />);
    await screen.findByText("Total");
    expect(container.querySelectorAll("input, form, button, select, textarea, a")).toHaveLength(0);
  });
});
