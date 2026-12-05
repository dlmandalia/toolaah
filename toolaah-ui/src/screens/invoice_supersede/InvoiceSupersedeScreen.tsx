import type { InvoiceSupersedeClient } from "./port";

export interface InvoiceSupersedeScreenProps {
  client: InvoiceSupersedeClient;
  oldInvoice: { id: number; version: number };
  newInvoice: { id: number; version: number };
  user: string;
  deviceId: string;
}

/** Red stub (U2.53): draws nothing yet. */
export function InvoiceSupersedeScreen(_props: InvoiceSupersedeScreenProps) {
  return null;
}
