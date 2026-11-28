# U1.38 defects (for the merger)

## D1: `toolaah-vault` cannot see `toolaah-ports` (RESOLVED)

Raised 2026-11-27 on origin/main 03e04de: `crates/toolaah-vault/Cargo.toml` had no
`toolaah-ports` dependency and root `Cargo.toml` excluded `contracts` from the
workspace, so U1.38 stopped per spec Requirement 12 without editing any Cargo.toml.

Resolved 2026-11-28 by CR-002 (PR #246, on main): `contracts/{ports,types,clock}`
are workspace members and `toolaah-vault` depends on `toolaah-ports` and
`toolaah-types`. U1.38 was rebuilt on origin/main ca6171d with no manifest edits.

Remaining note: `toolaah-ports` is not a dev-dependency with feature `mock`, so
`MockTemplateStore` from the ports crate is not available to the tests.
`templates_implements_port_against_mock` builds an equivalent `MockTemplateStore`
with `mockall::mock!` (mockall is already a vault dev-dependency) over the same
`TemplateStore` trait, as the spec allows. No manifest change is needed.
