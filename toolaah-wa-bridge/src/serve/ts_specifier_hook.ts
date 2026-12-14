/**
 * Resolve hook for the compiled output (CR-154, Defect 1 in evidence/CR-154/defects.md).
 *
 * `src/live/index.ts` and `src/outbox_send/index.ts` import their siblings with `.ts` specifiers
 * (TS5097 suppressed). `tsc` emits specifiers unchanged, so `dist/live/index.js` asks for
 * `../core_client/index.ts`, which is not in `dist/`, and fails with ERR_MODULE_NOT_FOUND.
 * This hook rewrites a relative `.ts` specifier to `.js` when the importing module is a `.js`
 * file; every other specifier passes through unchanged, so running the `.ts` sources directly is
 * not affected. Remove it once those unit imports are fixed.
 */
import { registerHooks } from 'node:module';

const RELATIVE = /^\.\.?\//;

export function registerTsSpecifierHook(): void {
  registerHooks({
    resolve(specifier, context, nextResolve) {
      if (RELATIVE.test(specifier) && specifier.endsWith('.ts') && context.parentURL?.endsWith('.js') === true) {
        return nextResolve(`${specifier.slice(0, -'.ts'.length)}.js`, context);
      }
      return nextResolve(specifier, context);
    },
  });
}
