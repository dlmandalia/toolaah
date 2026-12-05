import type { AskState, QueryEscalateClient } from "./port";

export interface QueryEscalateScreenProps {
  client: QueryEscalateClient;
  ask: { id: number; state: AskState };
  user: string;
  deviceId: string;
}

/** Red stub (U2.53): draws nothing yet. */
export function QueryEscalateScreen(_props: QueryEscalateScreenProps) {
  return null;
}
