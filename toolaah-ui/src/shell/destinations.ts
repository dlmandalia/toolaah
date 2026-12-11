/** Nav destinations in prototype order. `title` is the page name go(p) puts in #title. */
export const DESTINATIONS = [
  { id: "overview", label: "Overview", title: "Overview" },
  { id: "today", label: "Today", title: "Today" },
  { id: "gold-ledger", label: "Gold Ledger", title: "Gold Ledger" },
  { id: "silver-ledger", label: "Silver Ledger", title: "Silver Ledger" },
  { id: "deliveries", label: "Delivery Dashboard", title: "Deliveries" },
  { id: "reference-rate-pending", label: "Reference Rate Pending", title: "Reference Rate Pending" },
  { id: "received-due", label: "Received & Due", title: "Received & Due" },
  { id: "stock", label: "Stock", title: "Stock" },
  { id: "contacts", label: "Contacts", title: "Contacts" },
  { id: "activity-history", label: "Activity history", title: "Activity history" },
  { id: "settings", label: "Settings", title: "Settings" },
] as const;

export type Destination = (typeof DESTINATIONS)[number];
export type DestinationId = Destination["id"];

export const DESTINATION_IDS: readonly DestinationId[] = DESTINATIONS.map((d) => d.id);

const SUBTITLES: Partial<Record<DestinationId, string>> = {
  overview: "Open positions and work that needs your attention",
  today: "Activity by business date",
  deliveries: "Selected quantities stay pending until receipt is confirmed",
  stock: "Review incoming bars before making stock available",
  "silver-ledger": "Nominal trades and separate customer / supplier weight accounts",
  "received-due": "Manual entries with dated balances; no automatic money ledger",
};

/** The prototype's go(p) subtitle map, with its shared text for every other page. */
export function subtitleFor(id: DestinationId): string {
  return SUBTITLES[id] ?? "Operational records and linked history";
}

const BY_ID = Object.fromEntries(DESTINATIONS.map((d) => [d.id, d])) as Record<DestinationId, Destination>;

export function destination(id: DestinationId): Destination {
  return BY_ID[id];
}

export function isDestinationId(value: string): value is DestinationId {
  return DESTINATIONS.some((d) => d.id === value);
}
