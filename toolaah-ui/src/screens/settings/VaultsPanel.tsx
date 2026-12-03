import { useCallback, useEffect, useState, type FormEvent } from "react";
import type { SettingsPort, Template, Vault } from "./port";
import { loadFailed, read, type Loaded } from "./read";
import { useWrite } from "./useWrite";

type Data = { vaults: Vault[]; templates: Template[] };

/** Highest-version DO template for the vault, if any. */
export function currentDoTemplate(templates: Template[], vaultId: number): Template | null {
  let best: Template | null = null;
  for (const t of templates) {
    if (t.kind === "DO" && t.vault_id === vaultId && (!best || t.version > best.version)) best = t;
  }
  return best;
}

export function VaultsPanel({ port }: { port: SettingsPort }) {
  const [data, setData] = useState<Loaded<Data>>({ state: "loading" });
  const [name, setName] = useState("");
  const [active, setActive] = useState(true);
  const [formError, setFormError] = useState<string | null>(null);
  const { run, saving, error } = useWrite();

  const load = useCallback(async () => {
    const [vaults, templates] = await Promise.all([
      read(() => port.listVaults()),
      read(() => port.listTemplates()),
    ]);
    if (!vaults.ok) setData(loadFailed("vaults", vaults.error));
    else if (!templates.ok) setData(loadFailed("templates", templates.error));
    else setData({ state: "loaded", data: { vaults: vaults.data, templates: templates.data } });
  }, [port]);

  useEffect(() => {
    void load();
  }, [load]);

  async function add(retry: boolean) {
    const trimmed = name.trim();
    if (trimmed === "") {
      setFormError("Enter a vault name.");
      return;
    }
    setFormError(null);
    const outcome = await run(
      (idem) => port.createVault({ name: trimmed, active }, { "Idempotency-Key": idem, "X-Source": "ui" }),
      retry,
    );
    if (outcome?.ok) {
      setName("");
      setActive(true);
      await load();
    }
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    void add(false);
  }

  return (
    <article className="panel" aria-label="Vaults">
      <h2>Vaults</h2>
      <p className="help">Each vault with its current DO template version. Existing vaults are not edited here.</p>
      {data.state === "loading" && <p className="help">Loading vaults…</p>}
      {data.state === "error" && (
        <>
          <p className="notice" role="alert">
            {data.message}
          </p>
          <div className="actions">
            <button type="button" onClick={() => void load()}>
              Reload
            </button>
          </div>
        </>
      )}
      {data.state === "loaded" && data.data.vaults.length === 0 && <p className="help">No vaults yet.</p>}
      {data.state === "loaded" && data.data.vaults.length > 0 && (
        <table aria-label="Vault list">
          <thead>
            <tr>
              <th>Name</th>
              <th>Status</th>
              <th>Version</th>
              <th>DO template</th>
            </tr>
          </thead>
          <tbody>
            {data.data.vaults.map((v) => {
              const t = currentDoTemplate(data.data.templates, v.id);
              return (
                <tr key={v.id}>
                  <td>{v.name}</td>
                  <td>{v.active ? "active" : "inactive"}</td>
                  <td>v{v.version}</td>
                  <td>{t ? `v${t.version}` : "no template"}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
      <form onSubmit={submit} aria-label="Add vault">
        <div className="formgrid">
          <label>
            Vault name
            <input value={name} onChange={(e) => setName(e.target.value)} disabled={saving} />
          </label>
          <label>
            Active
            <input type="checkbox" checked={active} onChange={(e) => setActive(e.target.checked)} disabled={saving} />
          </label>
        </div>
        {formError && (
          <p className="notice" role="alert">
            {formError}
          </p>
        )}
        {error && (
          <p className="notice" role="alert">
            {error.message}
          </p>
        )}
        <div className="actions">
          <button type="submit" disabled={saving}>
            {saving ? "Saving…" : "Add vault"}
          </button>
          {error?.kind === "RETRY" && (
            <button type="button" disabled={saving} onClick={() => void add(true)}>
              Retry
            </button>
          )}
        </div>
      </form>
    </article>
  );
}
