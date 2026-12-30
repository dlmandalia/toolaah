import { DashboardScreen, getDashboard } from "./screens/dashboard";
import { Shell } from "./shell";

/** Overview: the dashboard on live same-origin `GET /v1/dashboard` (CR-207). */
function Overview() {
  return <DashboardScreen getDashboard={getDashboard} />;
}

/** The app: the Shell with only Overview mounted; every other destination shows "Not built yet". */
export function App() {
  return <Shell screens={{ overview: Overview }} />;
}
