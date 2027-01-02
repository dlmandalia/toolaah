/**
 * Contacts as mounted in the app (CR-221): `ContactsScreen` on the live `GET /v1/status` parties, and the
 * FR-33 "Net position by party and period" table (`DashboardScreen`, live `GET /v1/dashboard`) as a subview
 * opened from the first party heading, with "Back to Contacts".
 */
import { useEffect, useRef, useState } from "react";
import { DashboardScreen, type GetDashboard } from "../dashboard";
import { ReadStatus, useReads } from "../desk/reads";
import type { ContactsClient } from "./client";
import { ContactsScreen } from "./ContactsScreen";
import { parseContacts } from "./parse";

export interface LiveContactsProps {
  client: ContactsClient;
  getDashboard: GetDashboard;
}

export function LiveContacts({ client, getDashboard }: LiveContactsProps) {
  const reads = useReads("status");
  // `null` until the subview has been opened; then the view whose control gets focus.
  const [view, setView] = useState<"dashboard" | "contacts" | null>(null);
  const dashboard = view === "dashboard";
  const entry = useRef<HTMLAnchorElement>(null);
  const back = useRef<HTMLButtonElement>(null);

  // Focus follows the view: into the subview when it opens, back to the entry when it closes.
  useEffect(() => {
    if (view === "dashboard") back.current?.focus();
    else if (view === "contacts") entry.current?.focus();
  }, [view]);

  if (dashboard) {
    return (
      <>
        <div className="actions">
          <button type="button" ref={back} onClick={() => setView("contacts")}>
            Back to Contacts
          </button>
        </div>
        <DashboardScreen getDashboard={getDashboard} />
      </>
    );
  }
  if (reads.phase !== "ready") return <ReadStatus what="contacts" reads={reads} />;
  const parsed = parseContacts(reads.items.status);
  if (!parsed.ok) return <ReadStatus what="contacts" reads={{ phase: "error", error: parsed.error, retry: reads.retry }} />;
  return <ContactsScreen parties={parsed.value} client={client} headingEntry={{ open: () => setView("dashboard"), ref: entry }} />;
}
