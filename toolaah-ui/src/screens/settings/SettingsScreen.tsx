import { AiOrderPanel } from "./AiOrderPanel";
import { TemplatesPanel } from "./TemplatesPanel";
import { UnitChangesPanel } from "./UnitChangesPanel";
import { VaultsPanel } from "./VaultsPanel";
import type { SettingsPort } from "./port";

/** Settings screen (U1.93): AI order, vaults, templates, unit changes. Server access only via `port`. */
export function SettingsScreen({ port }: { port: SettingsPort }) {
  return (
    <>
      <AiOrderPanel port={port} />
      <VaultsPanel port={port} />
      <TemplatesPanel port={port} />
      <UnitChangesPanel port={port} />
    </>
  );
}
