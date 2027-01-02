import { ActivityHistoryScreen } from "./screens/activity_history";
import { openBooking } from "./screens/booking";
import { LiveContacts, type ContactsClient } from "./screens/contacts";
import { getDashboard } from "./screens/dashboard";
import { DeliveriesScreen } from "./screens/deliveries";
import { deskPort, ReadsProvider, SessionProvider } from "./screens/desk";
import { GoldLedgerScreen, SilverLedgerScreen } from "./screens/ledger";
import { OverviewScreen, overviewPort } from "./screens/overview";
import { RatePendingScreen } from "./screens/rate_pending";
import { ReceivedDueScreen } from "./screens/received_due";
import { SettingsPageScreen } from "./screens/settings_page";
import { StockScreen } from "./screens/stock";
import { TodayScreen } from "./screens/today";
import { Shell, type ScreenProps } from "./shell";

/** Overview: the prototype's Overview on live same-origin `GET /v1/status` and `GET /v1/pending` (CR-220). */
function Overview({ go, now }: ScreenProps) {
  return <OverviewScreen port={overviewPort} go={go} now={now} />;
}

/**
 * The Contacts writes (`patchParty`, `addPartyNumber`) have no live client yet, and CR-221 adds no write
 * path: each write is refused, so the screen shows its "Could not save" message and nothing is sent.
 */
const contactsWrites: ContactsClient = {
  patchParty: () => Promise.reject(new Error("Contacts writes are not wired in this build")),
  addPartyNumber: () => Promise.reject(new Error("Contacts writes are not wired in this build")),
};

/** Contacts on live `GET /v1/status`, with the FR-33 table (`GET /v1/dashboard`) as its subview (CR-221). */
function Contacts(_: ScreenProps) {
  return <LiveContacts client={contactsWrites} getDashboard={getDashboard} />;
}

/**
 * The app: the Shell with Overview (CR-220) and, on the shared live reads, Today, the Gold and Silver Ledgers,
 * Deliveries, Reference Rate Pending and Contacts (CR-221), and Received & Due, Stock, Activity history and
 * Settings (CR-222). The session provider above the Shell holds the prototype's cross-page demo flags.
 */
export function App() {
  return (
    <ReadsProvider port={deskPort}>
      <SessionProvider>
        <Shell
          screens={{
            overview: Overview,
            today: TodayScreen,
            "gold-ledger": GoldLedgerScreen,
            "silver-ledger": SilverLedgerScreen,
            deliveries: DeliveriesScreen,
            "reference-rate-pending": RatePendingScreen,
            "received-due": ReceivedDueScreen,
            stock: StockScreen,
            contacts: Contacts,
            "activity-history": ActivityHistoryScreen,
            settings: SettingsPageScreen,
          }}
          onNewBooking={openBooking}
        />
      </SessionProvider>
    </ReadsProvider>
  );
}
