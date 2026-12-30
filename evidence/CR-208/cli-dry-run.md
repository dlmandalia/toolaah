# sheet_import reconciliation report

- mode: `dry_run`
- committed: `false`
- result: `ok`

## Inputs

| entity | file | sha256 |
|---|---|---|
| parties | parties.csv | `2e41cf58709f7c0c538691e5469f55b2582acee6c256bc7120a3c3722934ac5a` |
| contacts | contacts.csv | `4aeb42ee9628ca32de18b4e91d4a9a3e342403d61cbd6a2bf8cec3c521451ffc` |
| vaults | vaults.csv | `faf0156ca4bc3b03a40cd6fbd5bbc80d2ae5f191a8958a98bc7907f60db419e5` |
| bookings | bookings.csv | `382da27b704c145d1c0c79ed826f948e20dfb1c7aa77ca99521111bcbd442ad5` |

## Rows

| entity | source | created | skipped | db |
|---|---:|---:|---:|---:|
| parties | 3 | 3 | 0 | 3 |
| contacts | 3 | 3 | 0 | 3 |
| vaults | 2 | 2 | 0 | 2 |
| bookings | 3 | 3 | 0 | 3 |
| old_excess_notes | 2 | 2 | 0 | 2 |

## Bookings per commodity

| commodity | source rows | db rows | source kg | db kg |
|---|---:|---:|---:|---:|
| gold | 1 | 1 | 0.01012340000 | 0.01012340000 |
| silver | 2 | 2 | 31.75000000000 | 31.75000000000 |

## Bookings per party and commodity

| party_code | commodity | source rows | db rows | source kg | db kg |
|---|---|---:|---:|---:|---:|
| EXA | gold | 1 | 1 | 0.01012340000 | 0.01012340000 |
| EXB | silver | 1 | 1 | 30.50000000000 | 30.50000000000 |
| EXC | silver | 1 | 1 | 1.25000000000 | 1.25000000000 |

## Rejected (0)

| file | record | row_key | field | code | detail |
|---|---:|---|---|---|---|

## Mismatches (0)

| scope | field | source | db |
|---|---|---|---|
