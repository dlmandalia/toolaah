/**
 * Live loaders of the CR-221 screens: `GET /v1/status`, `/v1/pending` and `/v1/events` through the UI API
 * client only (`src/api/client.ts`), the same loaders as the Overview. GETs only.
 */
import { getPending, getStatus, pageLoader } from "../overview";
import type { DeskPort } from "./reads";

export const getEvents = pageLoader("/events");

export const deskPort: DeskPort = { status: getStatus, pending: getPending, events: getEvents };
