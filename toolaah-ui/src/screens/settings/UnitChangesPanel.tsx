import { useCallback, useEffect, useState } from "react";
import type { SettingsPort } from "./port";
import { loadFailed, read, type Loaded } from "./read";
import { UNIT_CHANGE_EVENT, unitChangeRows, type UnitChangeRow } from "./unitChange";

/** Read-only history of confirmed unit changes (FR-96). No input or edit control. */
export function UnitChangesPanel({ port }: { port: SettingsPort }) {
  const [data, setData] = useState<Loaded<UnitChangeRow[]>>({ state: "loading" });

  const load = useCallback(async () => {
    const res = await read(() => port.listEvents({ object_type: UNIT_CHANGE_EVENT.object_type, limit: 200 }));
    if (res.ok) setData({ state: "loaded", data: unitChangeRows(res.data.items) });
    else setData(loadFailed("unit changes", res.error));
  }, [port]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <article className="panel" aria-label="Unit changes">
      <h2>Unit changes</h2>
      <p className="help">Confirmed unit changes from the WA group, newest first. Read only.</p>
      {data.state === "loading" && <p className="help">Loading unit changes…</p>}
      {data.state === "error" && (
        <p className="notice" role="alert">
          {data.message}
        </p>
      )}
      {data.state === "loaded" && data.data.length === 0 && <p className="help">No unit changes recorded.</p>}
      {data.state === "loaded" && data.data.length > 0 && (
        <table aria-label="Unit change list">
          <thead>
            <tr>
              <th>Old unit</th>
              <th>New unit</th>
              <th>Who</th>
              <th>When</th>
            </tr>
          </thead>
          <tbody>
            {data.data.map((row) =>
              row.complete ? (
                <tr key={row.key}>
                  <td>{row.oldUnit}</td>
                  <td>{row.newUnit}</td>
                  <td>{row.who}</td>
                  <td>{row.when}</td>
                </tr>
              ) : (
                <tr key={row.key}>
                  <td colSpan={4}>incomplete record</td>
                </tr>
              ),
            )}
          </tbody>
        </table>
      )}
    </article>
  );
}
