import { useState } from "react";
import { businessDate } from "./format";

type DateProps = { now: () => Date; value?: string; onChange?: (date: string) => void; required?: boolean };

/** A date input that starts at the Shell clock's Asia/Kolkata business date. */
export function DateInput({ now, value, onChange, required }: DateProps) {
  const [own, setOwn] = useState(() => businessDate(now()));
  return (
    <input type="date" value={value ?? own} required={required} onChange={(e) => (onChange ?? setOwn)(e.target.value)} />
  );
}

/** The prototype's date(): `Business date` with the Shell clock's Asia/Kolkata date as the default. */
export function BusinessDate(props: DateProps) {
  return (
    <label>
      Business date
      <DateInput {...props} />
    </label>
  );
}
