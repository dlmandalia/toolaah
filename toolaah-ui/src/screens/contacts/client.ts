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

/** A party as the screen gets it: the generated fields plus the numbers known for it. */
export type ContactParty = Party & { numbers: string[] };
