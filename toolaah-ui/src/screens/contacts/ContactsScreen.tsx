/** Contacts screen (U1.92, CR-221): edit a party and add many WhatsApp numbers. Layout follows the prototype's Contacts page. */
import { useRef, useState, type ReactNode, type Ref } from "react";
import { useToast } from "../../components";
import type { ContactParty, ContactsClient, ContactView, Party, PatchPartyArgs } from "./client";
import { messageFor, toWriteError } from "./errors";

type Role = "client" | "supplier";
const ROLES: Role[] = ["client", "supplier"];

interface Draft {
  display_name: string;
  code: string;
  tds_rate_bp: string;
  roles: Role[];
}

function draftOf(p: Party): Draft {
  return {
    display_name: p.display_name,
    code: p.code,
    tds_rate_bp: p.tds_rate_bp === undefined ? "" : String(p.tds_rate_bp),
    roles: ROLES.filter((r) => p.roles?.includes(r)),
  };
}

/** A link around the first party heading that opens another view (the FR-33 dashboard subview). */
export interface HeadingEntry {
  open: () => void;
  ref?: Ref<HTMLAnchorElement>;
}

export interface ContactsScreenProps {
  parties: ContactParty[];
  client: ContactsClient;
  /** Wraps the first party heading in a same-looking link that calls `open`. */
  headingEntry?: HeadingEntry;
}

const ADD_TOAST = "Demo: create contact with nickname, legal company, relationship and recipient purposes.";

export function ContactsScreen({ parties, client, headingEntry }: ContactsScreenProps) {
  const toast = useToast();
  const add = (
    <button type="button" onClick={() => toast(ADD_TOAST)}>
      Add company or contact
    </button>
  );
  if (parties.length === 0) return add;
  return (
    <>
      {parties.map((p, i) => (
        <PartyPanel
          key={p.id}
          initial={p}
          client={client}
          entry={i === 0 ? headingEntry : undefined}
          last={i === parties.length - 1 ? add : undefined}
        />
      ))}
    </>
  );
}

/** The heading link: it looks like the heading text around it. */
const ENTRY_STYLE = { color: "inherit", textDecoration: "none" } as const;

function NumberRow({ n, view, onEdit }: { n: string; view?: ContactView; onEdit: () => void }) {
  const label = view?.number_labels.find((l) => l.wa_number === n);
  return (
    <div className="row">
      <div data-wa-number={n}>
        {label ? (
          <>
            {`${label.label} · ${n}`}
            <br />
            <small>{label.purpose}</small>
          </>
        ) : (
          <>WhatsApp · {n}</>
        )}
      </div>
      <div>
        <button type="button" onClick={onEdit}>
          Edit
        </button>
      </div>
    </div>
  );
}

function PartyPanel({
  initial,
  client,
  entry,
  last,
}: {
  initial: ContactParty;
  client: ContactsClient;
  entry?: HeadingEntry;
  last?: ReactNode;
}) {
  const { numbers: initialNumbers, view, ...initialParty } = initial;
  const [party, setParty] = useState<Party>(initialParty);
  const [numbers, setNumbers] = useState<string[]>(initialNumbers);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [waNumber, setWaNumber] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [invalid, setInvalid] = useState<string[]>([]);
  const busyRef = useRef(false);
  // Key of the last failed write; a retry of the same input reuses it.
  const failed = useRef<{ fingerprint: string; key: string } | null>(null);

  function keyFor(fingerprint: string): string {
    if (failed.current?.fingerprint === fingerprint) return failed.current.key;
    return crypto.randomUUID();
  }

  function refuse(text: string) {
    setInvalid([]);
    setMessage(text);
  }

  async function write(
    op: string,
    body: object,
    send: (header: PatchPartyArgs["header"]) => Promise<Party>,
    done: (p: Party) => void,
  ) {
    if (busyRef.current) return;
    const fingerprint = `${op}|${party.version}|${JSON.stringify(body)}`;
    const key = keyFor(fingerprint);
    busyRef.current = true;
    setBusy(true);
    setMessage(null);
    setInvalid([]);
    try {
      const next = await send({ "Idempotency-Key": key, "If-Match": String(party.version), "X-Source": "ui" });
      failed.current = null;
      setParty(next);
      done(next);
    } catch (e) {
      failed.current = { fingerprint, key };
      const err = toWriteError(e);
      setMessage(messageFor(err));
      setInvalid(err.kind === "VALIDATION" ? err.fields : []);
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  }

  function addNumber() {
    if (busyRef.current) return;
    const wa_number = waNumber.trim();
    if (wa_number === "") return refuse("Enter a WhatsApp number.");
    if (numbers.includes(wa_number)) return refuse("This number is already listed for this party.");
    const body = { wa_number };
    const send = (header: PatchPartyArgs["header"]) => client.addPartyNumber({ path: { id: party.id }, header, body });
    void write("addPartyNumber", body, send, () => {
      setNumbers((ns) => [...ns, wa_number]);
      setWaNumber("");
    });
  }

  function save() {
    if (busyRef.current || !draft) return;
    const body: PatchPartyArgs["body"] = {};
    if (draft.display_name !== party.display_name) body.display_name = draft.display_name;
    if (draft.code !== party.code) body.code = draft.code;
    if (draft.tds_rate_bp !== "" && Number(draft.tds_rate_bp) !== party.tds_rate_bp) {
      if (!/^\d+$/.test(draft.tds_rate_bp)) return refuse("Enter the TDS rate in basis points as a whole number.");
      body.tds_rate_bp = Number(draft.tds_rate_bp);
    }
    if (draft.roles.join() !== draftOf(party).roles.join()) body.roles = draft.roles;
    if (Object.keys(body).length === 0) return refuse("Nothing to save: no field changed.");
    const send = (header: PatchPartyArgs["header"]) => client.patchParty({ path: { id: party.id }, header, body });
    void write("patchParty", body, send, () => setDraft(null));
  }

  const edit = () => {
    setMessage(null);
    setInvalid([]);
    setDraft(draft ?? draftOf(party));
  };
  const marked = (field: string) => (invalid.includes(field) ? true : undefined);
  const summary = [
    `Legal company ${party.legal_entity_id}`,
    ...ROLES.filter((r) => party.roles?.includes(r)).map((r) => r.toUpperCase()),
  ];

  const numberRows = numbers.map((n) => <NumberRow key={n} n={n} view={view} onEdit={edit} />);
  const heading = (
    <>
      {(view?.is_nickname ?? true) ? `${party.display_name} ` : party.display_name}
      {(view?.is_nickname ?? true) && <small>nickname</small>}
    </>
  );

  return (
    <article className="panel">
      <h2>
        {entry ? (
          <a
            href="#"
            ref={entry.ref}
            style={ENTRY_STYLE}
            onClick={(e) => {
              e.preventDefault();
              entry.open();
            }}
          >
            {heading}
          </a>
        ) : (
          heading
        )}
      </h2>
      {view ? (
        <>
          {view.companies.length === 0 && view.note !== undefined && <p>{view.note}</p>}
          {view.companies.length === 0 && numberRows}
          {view.companies.map((c, i) => (
            <details open={c.open} key={i}>
              <summary>{`${c.legal_name} · ${c.relationship}`}</summary>
              <p>{c.note}</p>
              {i === 0 && numberRows}
              {c.rows.map((r, j) => (
                <div className="row" key={j}>
                  <div>
                    {`${r.label} · ${r.address}`}
                    <br />
                    <small>{r.purpose}</small>
                  </div>
                  <div>{r.badge !== undefined && <span className="badge">{r.badge}</span>}</div>
                </div>
              ))}
            </details>
          ))}
        </>
      ) : (
        <details open>
          <summary>{summary.join(" · ")}</summary>
          {numberRows}
          {numbers.length === 0 && (
            <div className="row">
              <div>No WhatsApp number yet</div>
              <div>
                <button type="button" onClick={edit}>
                  Edit
                </button>
              </div>
            </div>
          )}
        </details>
      )}
      {draft && (
        <div>
          <label>
            Nickname{" "}
            <input
              value={draft.display_name}
              aria-invalid={marked("display_name")}
              onChange={(e) => setDraft({ ...draft, display_name: e.target.value })}
            />
          </label>
          <label>
            Code{" "}
            <input
              value={draft.code}
              aria-invalid={marked("code")}
              onChange={(e) => setDraft({ ...draft, code: e.target.value })}
            />
          </label>
          <label>
            TDS rate (bp){" "}
            <input
              inputMode="numeric"
              value={draft.tds_rate_bp}
              aria-invalid={marked("tds_rate_bp")}
              onChange={(e) => setDraft({ ...draft, tds_rate_bp: e.target.value })}
            />
          </label>
          {ROLES.map((r) => (
            <label key={r}>
              <input
                type="checkbox"
                checked={draft.roles.includes(r)}
                aria-invalid={marked("roles")}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    roles: ROLES.filter((x) => (x === r ? e.target.checked : draft.roles.includes(x))),
                  })
                }
              />{" "}
              {r === "client" ? "Client" : "Supplier"}
            </label>
          ))}
          <button type="button" disabled={busy} onClick={save}>
            Save
          </button>
          <button type="button" disabled={busy} onClick={() => setDraft(null)}>
            Cancel
          </button>
          <div className="row">
            <label>
              WhatsApp number{" "}
              <input
                value={waNumber}
                aria-invalid={marked("wa_number")}
                onChange={(e) => setWaNumber(e.target.value)}
              />
            </label>
            <button type="button" disabled={busy} onClick={addNumber}>
              Add number
            </button>
          </div>
        </div>
      )}
      {message && <p role="alert">{message}</p>}
      {last}
    </article>
  );
}
