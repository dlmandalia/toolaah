import type { AiStep } from "./port";

/**
 * AiChain schema `default` copied from contracts/openapi/paths/settings.yaml. Shown only when
 * `getSetting` returns 404. The only place provider names may appear in this screen's source.
 */
export const DEFAULT_AI_CHAIN: readonly AiStep[] = [
  { provider: "openai:gpt-6-luna", cap_ms: 3000 },
  { provider: "claude:haiku", cap_ms: null },
  { provider: "local", cap_ms: null },
];
