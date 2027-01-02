/**
 * What a delivery shows (CR-222): the read's own state, or the prototype's session flag once it is set
 * (`desk/session.tsx`). Pure.
 */
import type { SessionFlags } from "../desk/session";
import type { Delivery } from "./parse";

export type DeliveryView = {
  reserved: boolean;
  /** The allocated actual weight, null while nothing is allocated. */
  allocated: string | null;
  approved: boolean;
  issued: boolean;
  received: boolean;
  confirmed_nominal: string;
  treatmentChosen: boolean;
};

export function deliveryView(d: Delivery, f: SessionFlags): DeliveryView {
  return {
    reserved: f.reserved || d.allocated_actual !== null,
    allocated: f.reserved ? d.actual_weight : d.allocated_actual,
    approved: f.approved || d.shortfall_decision_recorded,
    issued: f.issued,
    received: f.received || d.receipt_confirmed,
    confirmed_nominal: f.received ? d.selected_nominal : d.confirmed_nominal,
    treatmentChosen: f.weightTreatmentChosen,
  };
}
