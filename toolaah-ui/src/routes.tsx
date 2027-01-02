import { OverviewScreen, overviewPort } from "./screens/overview";
import { Shell, type ScreenProps } from "./shell";

/** Overview: the prototype's Overview on live same-origin `GET /v1/status` and `GET /v1/pending` (CR-220). */
function Overview({ go, now }: ScreenProps) {
  return <OverviewScreen port={overviewPort} go={go} now={now} />;
}

/** The app: the Shell with only Overview mounted; every other destination shows "Not built yet". */
export function App() {
  return <Shell screens={{ overview: Overview }} />;
}
