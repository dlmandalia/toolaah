import { useDialog, useToast } from "../../components";
import type { ScreenProps } from "../../shell";
import { DialogFrame, type DialogUi } from "../desk/DialogFrame";
import { bound } from "../desk/format";
import { ReadStatus, useReads } from "../desk/reads";
import { useSession } from "../desk/session";
import { parseBusinessSettings } from "./parse";

/** The prototype's createDemoKey() dialog. The value is fixed text: no credential is generated or stored. */
export function ApiKeyCreatedDialog({ ui }: { ui: DialogUi }) {
  return (
    <DialogFrame title="API key created · design preview" close={ui.close}>
      <p>Copy this illustrative value now. It will not be shown again after this dialog closes.</p>
      <p>
        <code>DEMO-ONLY-KEY-NOT-VALID</code>
      </p>
      <p>This value cannot authenticate. Production shows the new secret once and stores only its verification hash.</p>
    </DialogFrame>
  );
}

/** The prototype's revokeDemoKey() dialog. Confirm only clears the session's `apiKeyActive`. */
export function RevokeKeyDialog({ ui }: { ui: DialogUi }) {
  const { set } = useSession();

  function confirm() {
    set({ apiKeyActive: false });
    ui.toast("Illustrative key revoked. No real key changed.");
    ui.close();
  }

  return (
    <DialogFrame title="Revoke API key · design preview" close={ui.close}>
      <p>Production immediately rejects requests authenticated by this key after revocation.</p>
      <button type="button" onClick={confirm}>
        Confirm demo revocation
      </button>
    </DialogFrame>
  );
}

/**
 * The prototype's Settings: Business settings (SCR-23) on the `business_settings` item of `GET /v1/status`,
 * Access and recovery, and the design-preview API credentials. Nothing is saved or sent; "Exit demo / reset"
 * reloads the page, which clears the session flags.
 */
export function SettingsPageScreen({ now }: ScreenProps) {
  const reads = useReads("status");
  const dialog = useDialog();
  const toast = useToast();
  const { flags, set } = useSession();
  if (reads.phase !== "ready") return <ReadStatus what="settings" reads={reads} />;
  const parsed = parseBusinessSettings(reads.items.status);
  if (!parsed.ok) return <ReadStatus what="settings" reads={{ phase: "error", error: parsed.error, retry: reads.retry }} />;
  const s = parsed.value;
  const ui: DialogUi = { close: dialog.close, toast, now };
  const active = flags.apiKeyActive;

  function createKey() {
    if (active) {
      toast("Revoke the existing demo key before creating another.");
      return;
    }
    set({ apiKeyActive: true });
    dialog.open(<ApiKeyCreatedDialog ui={ui} />);
  }

  function revokeKey() {
    if (!active) {
      toast("No active demo key.");
      return;
    }
    dialog.open(<RevokeKeyDialog ui={ui} />);
  }

  return (
    <>
      <article className="panel">
        <h2>Business settings · SCR-23</h2>
        <div className="formgrid">
          <label>
            Business timezone
            <input defaultValue={s.timezone} readOnly />
          </label>
          <label>
            Default GST %
            <input type="number" defaultValue={bound(s.gst_percent)} step="0.01" />
          </label>
          <label>
            Applicable TDS %
            <input type="number" defaultValue={bound(s.tds_percent)} step="0.01" />
          </label>
          <label>
            Profile effective date
            <input type="date" defaultValue={s.effective_date} />
          </label>
        </div>
        <p className="notice">
          Spot and purchase formula profiles require workbook reconciliation. Live use remains blocked until approved.
        </p>
        <button type="button" onClick={() => toast("Demo settings only; production changes are versioned and audited.")}>
          Preview settings change
        </button>
      </article>
      <article className="panel">
        <h2>Access and recovery</h2>
        <p>One operator · no registration or team management</p>
        <p>API-first access · external clients use keys tied to the operator.</p>
        <p>Backup status: illustrative, not a real backup verification</p>
        <button
          type="button"
          onClick={() => toast("Production requires reauthentication for password and API credential changes.")}
        >
          Account access settings
        </button>
        <button type="button" onClick={() => window.location.reload()}>
          Exit demo / reset
        </button>
      </article>
      <article className="panel">
        <h2>API credentials</h2>
        <p>{`Illustrative client key · ${active ? "Active" : "No active key"}`}</p>
        <p className="help">
          Scopes: business records and document retrieval for the operator. Production supports expiry, last-used
          metadata and revocation. The same business rules apply to API and UI actions.
        </p>
        <div className="actions">
          <button type="button" disabled={active} onClick={createKey}>
            Create demo API key
          </button>
          <button type="button" disabled={!active} onClick={revokeKey}>
            Revoke demo API key
          </button>
        </div>
        <p>No working credentials are created. This is a design preview.</p>
      </article>
    </>
  );
}

export default SettingsPageScreen;
