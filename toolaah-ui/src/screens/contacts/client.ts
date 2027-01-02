/** The client the Contacts screen writes through. Types come from the generated OpenAPI schema only. */
import type { components, operations } from "../../api/gen";

export type { Problem } from "../../api/gen";
export type Party = components["schemas"]["Party"];

type PatchParty = operations["patchParty"];
type AddPartyNumber = operations["addPartyNumber"];

export interface PatchPartyArgs {
  path: PatchParty["parameters"]["path"];
  header: PatchParty["parameters"]["header"];
  body: PatchParty["requestBody"]["content"]["application/json"];
}

export interface AddPartyNumberArgs {
  path: AddPartyNumber["parameters"]["path"];
  header: AddPartyNumber["parameters"]["header"];
  body: AddPartyNumber["requestBody"]["content"]["application/json"];
}

/** Resolves with the 200 body. Rejects with a problem+json body or any other failure. */
export interface ContactsClient {
  patchParty(args: PatchPartyArgs): Promise<PatchParty["responses"][200]["content"]["application/json"]>;
  addPartyNumber(args: AddPartyNumberArgs): Promise<AddPartyNumber["responses"][200]["content"]["application/json"]>;
}

/** A non-WhatsApp contact row of a legal company, e.g. an email recipient, with an optional badge. */
export interface ContactRow {
  label: string;
  address: string;
  purpose: string;
  badge?: string;
}

/** The label and purpose shown for one of the party's WhatsApp numbers. */
export interface NumberLabel {
  wa_number: string;
  label: string;
  purpose: string;
}

/** A legal company under the party: a `details` section; the first one also lists the party's numbers. */
export interface ContactCompany {
  legal_name: string;
  relationship: string;
  note: string;
  open: boolean;
  rows: ContactRow[];
}

/** How the prototype's Contacts page shows a party (CR-221). Without it the screen shows the plain layout. */
export interface ContactView {
  /** Whether `display_name` is a nickname (the heading then says so). */
  is_nickname: boolean;
  /** A line under the heading, shown when the party lists no legal companies. */
  note?: string;
  companies: ContactCompany[];
  number_labels: NumberLabel[];
}

/** A party as the screen gets it: the generated fields plus the numbers known for it. */
export type ContactParty = Party & { numbers: string[]; view?: ContactView };
