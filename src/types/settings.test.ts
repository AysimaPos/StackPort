import type { ConfigPatch, ServiceConfig } from './settings';

// `commands::settings_save::merge_patch` merges objects recursively, at every depth. The TS
// mirror has to allow the same shape, or the only way to send a nested patch is to cast it away.
// This is a compile-time assertion: `pnpm typecheck` is what fails when `PatchValue` stops
// recursing, not the runtime expectation below.
test('a patch may be partial at every level, the way merge_patch merges', () => {
  // `services` is the one map-of-objects in AppConfig: one entry, one field of it.
  const entry: Partial<ServiceConfig> = {};
  const patch: ConfigPatch = { services: { nginx: entry }, ports: { http: 8080 } };

  expect(patch.ports?.http).toBe(8080);
});
