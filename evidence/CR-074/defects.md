# CR-074 defects: gaps left open by the native-host Qwen address change

Base: origin/main e8a898d. CR-074 edits only `toolaah-ai-adapter/src/**`, `toolaah-ai-adapter/tests/**` and
`evidence/CR-074/**`. Each gap below is logged, not fixed.

| # | Gap | What is missing | Owner | Effect here |
|---|---|---|---|---|
| a | `ops/qwen/README.md` "Not yet" section is stale | It still says the running adapter binary dials `toolaah-qwen:8080` and cannot reach the native server. After CR-074 the binary picks `TOOLAAH_QWEN_ADDR`, else `toolaah-qwen:8080` if it resolves, else `127.0.0.1:18091`. `ops/qwen/**` is outside this change's owned paths. | Follow-up docs CR on `ops/qwen/README.md`: describe the selector order and the `TOOLAAH_QWEN_ADDR` override. | Docs only; the binary behaves as this change describes. |
| b | `evidence/CR-059/defects.md` row (a) is only partly addressed | The binary no longer hard-codes `LOCAL_ADDR`: it reaches the native listener on `127.0.0.1:18091`. site.toml still has no key for the local address or model (`contracts/schemas/site.schema.json` is unchanged), and `LOCAL_MODEL = "qwen3.5-4b"` is still a constant in `main.rs`. | The schema follow-up named in CR-059 row (a). | The address comes from the env override or the start-up detect, not from site.toml. |
| c | U2.13a live re-run not done | Cases (c) and (e) of U2.13a need a re-run against a real native Qwen with this change. Out of scope here (no weights, no Qwen start, no CLI sign-in). | #576. | Only fake-listener tests cover the dial path here. |
| d | Compose detect trusts name resolution of `toolaah-qwen` | With no override, the binary uses `toolaah-qwen:8080` whenever that name resolves. On a native host, a LAN DNS, LLMNR or mDNS answer for `toolaah-qwen` would make the adapter dial that host. The spec chose resolution as the detect. | Ops: set `TOOLAAH_QWEN_ADDR=127.0.0.1:18091` in the native service definition (`ops/qwen/**`, follow-up with row (a)). | The override pins the loopback address and skips the lookup; without it the risk depends on the host's resolver. |
