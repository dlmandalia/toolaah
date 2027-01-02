/**
 * The prototype's cross-page demo flags (CR-222): its globals `reserved`, `approved`, `issued`, `received`,
 * `weightTreatmentChosen` and `apiKeyActive` (design/prototype/screens/index.html). In memory only: nothing
 * is stored or sent, and a reload starts them all false again.
 */
import { createContext, useContext, useMemo, useState, type ReactNode } from "react";

export type SessionFlags = {
  reserved: boolean;
  approved: boolean;
  issued: boolean;
  received: boolean;
  weightTreatmentChosen: boolean;
  apiKeyActive: boolean;
};

export const INITIAL_FLAGS: SessionFlags = {
  reserved: false,
  approved: false,
  issued: false,
  received: false,
  weightTreatmentChosen: false,
  apiKeyActive: false,
};

export type Session = { flags: SessionFlags; set: (patch: Partial<SessionFlags>) => void };

const SessionContext = createContext<Session | null>(null);

/** Holds the flags for every screen below it, so a flag set on one page shows on the others. */
export function SessionProvider({ children }: { children?: ReactNode }) {
  const [flags, setFlags] = useState(INITIAL_FLAGS);
  const session = useMemo<Session>(() => ({ flags, set: (patch) => setFlags((f) => ({ ...f, ...patch })) }), [flags]);
  return <SessionContext.Provider value={session}>{children}</SessionContext.Provider>;
}

/** The flags and their setter. */
export function useSession(): Session {
  const session = useContext(SessionContext);
  if (!session) throw new Error("useSession needs a SessionProvider");
  return session;
}
