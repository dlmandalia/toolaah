# CR-063 name check (Q-1..Q-4)

Checked against `contracts/sql/` on this branch (U2.61's 0214 to 0217 are merged). No column or
status was added by this CR; every name below already exists.

| Q | Name in the LLD | Real name | Read by CR-063 |
|---|---|---|---|
| Q-1 | ISSUED invoice | `invoice.issued_at IS NOT NULL` (0215) | No |
| Q-2 | DO of a released peti allocation | `allocation.do_id` (0215) | No |
| Q-3 | invoice of a line, net key of a line | `invoice_line.invoice_id`; the net key is `invoice_line.net_id` (0215, `ux_inv_line_net`) | Yes: `invoice_line.net_id` |
| Q-4 | net note kind | `note.net_kind` (`'NET_EXTRA'` / `'NET_SHORT'`, 0215), its own column; `note.kind` stays `CN` / `DN` | Yes: `note.net_kind = 'NET_EXTRA'` with `note.status = 'ISSUED'` |

The net q2 in `0218_extra_short_settlement_q2_net.sql` is
`EXISTS (SELECT 1 FROM invoice_line WHERE net_id = <net_id>) OR EXISTS (SELECT 1 FROM note WHERE net_id = <net_id> AND net_kind = 'NET_EXTRA' AND status = 'ISSUED')`,
as in `04-lld/12-delta-v061-api.md` §6.
