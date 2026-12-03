import { useCallback, useEffect, useState, type FormEvent } from "react";
import { TEMPLATE_KINDS, type Issuer, type SettingsPort, type Template, type TemplateKind, type Vault } from "./port";
import { loadFailed, read, type Loaded } from "./read";
import { useWrite } from "./useWrite";

type Data = { templates: Template[]; vaults: Vault[]; issuers: Issuer[] };

function nameOf<T extends { id: number }>(rows: T[], id: number | undefined, label: (r: T) => string): string {
  if (id === undefined) return "any";
  const row = rows.find((r) => r.id === id);
  return row ? label(row) : `#${id}`;
}

export function TemplatesPanel({ port }: { port: SettingsPort }) {
  const [data, setData] = useState<Loaded<Data>>({ state: "loading" });
  const [kind, setKind] = useState<TemplateKind>("DO");
  const [vaultId, setVaultId] = useState("");
  const [issuerId, setIssuerId] = useState("");
  const { run, saving, error } = useWrite();

  const load = useCallback(async () => {
    const [templates, vaults, issuers] = await Promise.all([
      read(() => port.listTemplates()),
      read(() => port.listVaults()),
      read(() => port.listIssuers()),
    ]);
    if (!templates.ok) setData(loadFailed("templates", templates.error));
    else if (!vaults.ok) setData(loadFailed("vaults", vaults.error));
    else if (!issuers.ok) setData(loadFailed("issuers", issuers.error));
    else {
      setData({
        state: "loaded",
        data: { templates: templates.data, vaults: vaults.data, issuers: issuers.data },
      });
    }
  }, [port]);

  useEffect(() => {
    void load();
  }, [load]);

  async function add(retry: boolean) {
    const body = {
      kind,
      ...(vaultId !== "" && { vault_id: Number(vaultId) }),
      ...(issuerId !== "" && { issuer_id: Number(issuerId) }),
    };
    const outcome = await run(
      (idem) => port.createTemplate(body, { "Idempotency-Key": idem, "X-Source": "ui" }),
      retry,
    );
    if (outcome?.ok) await load();
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    void add(false);
  }

  const vaults = data.state === "loaded" ? data.data.vaults : [];
  const issuers = data.state === "loaded" ? data.data.issuers : [];

  return (
    <article className="panel" aria-label="Templates">
      <h2>Templates</h2>
      <p className="help">Each save adds a new template version. Older versions are kept.</p>
      {data.state === "loading" && <p className="help">Loading templates…</p>}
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
      {data.state === "loaded" && data.data.templates.length === 0 && <p className="help">No templates yet.</p>}
      {data.state === "loaded" && data.data.templates.length > 0 && (
        <table aria-label="Template list">
          <thead>
            <tr>
              <th>Kind</th>
              <th>Vault</th>
              <th>Issuer</th>
              <th>Version</th>
            </tr>
          </thead>
          <tbody>
            {data.data.templates.map((t) => (
              <tr key={t.id}>
                <td>{t.kind}</td>
                <td>{nameOf(vaults, t.vault_id, (v) => v.name)}</td>
                <td>{nameOf(issuers, t.issuer_id, (i) => i.legal_co)}</td>
                <td>v{t.version}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <form onSubmit={submit} aria-label="Add template">
        <div className="formgrid">
          <label>
            Kind
            <select value={kind} onChange={(e) => setKind(e.target.value as TemplateKind)} disabled={saving}>
              {TEMPLATE_KINDS.map((k) => (
                <option key={k} value={k}>
                  {k}
                </option>
              ))}
            </select>
          </label>
          <label>
            Vault
            <select value={vaultId} onChange={(e) => setVaultId(e.target.value)} disabled={saving}>
              <option value="">any</option>
              {vaults.map((v) => (
                <option key={v.id} value={String(v.id)}>
                  {v.name}
                </option>
              ))}
            </select>
          </label>
          <label>
            Issuer
            <select value={issuerId} onChange={(e) => setIssuerId(e.target.value)} disabled={saving}>
              <option value="">any</option>
              {issuers.map((i) => (
                <option key={i.id} value={String(i.id)}>
                  {i.legal_co}
                </option>
              ))}
            </select>
          </label>
        </div>
        {error && (
          <p className="notice" role="alert">
            {error.message}
          </p>
        )}
        <div className="actions">
          <button type="submit" disabled={saving}>
            {saving ? "Saving…" : "Add template version"}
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
