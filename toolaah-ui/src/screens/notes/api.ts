/**
 * Default loaders of the notes screens, through the UI API client only (`src/api/client.ts`). The notes
 * paths are not in `src/api/gen` yet and `client.get` takes no query, so `get` is widened to a string path
 * here; see `evidence/U2.36/defects.md`.
 */
import { createApiClient, type ApiClient, type ApiResult } from "../../api/client";
import type { LoadNote, LoadNotes, NotesResult } from "./types";

type UntypedGet = (path: string, params: Record<string, number>) => Promise<ApiResult<unknown>>;

let client: ApiClient | null = null;

function get(path: string, params: Record<string, number>): Promise<ApiResult<unknown>> {
  client ??= createApiClient(fetch);
  return (client.get as unknown as UntypedGet)(path, params);
}

// A GET never answers 202 IN_PROGRESS in the contract; one is reported as a bad response.
function settle<T>(result: ApiResult<unknown>): NotesResult<T> {
  if (result.kind === "in_progress") return { kind: "bad_response", status: result.status };
  return result as NotesResult<T>;
}

export const loadNotes: LoadNotes = async (filter) => {
  const query = new URLSearchParams(filter as Record<string, string>).toString();
  return settle(await get(query === "" ? "/notes" : `/notes?${query}`, {}));
};

export const loadNote: LoadNote = async (id) => settle(await get("/notes/{id}", { id }));
