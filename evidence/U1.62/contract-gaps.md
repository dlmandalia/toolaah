# U1.62 contract gaps (for an M00 change request)

- Date: 2026-11-28
- Checked at: branch `factory/074-u1-62-m25-toolaah` on `origin/main` `396fd71`
- Scope: intake rescoped U1.62 to `getDocFile`, `createDo` and `approveDo`. The gaps below are why
  `POST /deliveries`, `POST /recon/eod` and `AT-FR-28-a` were left out. No `contracts/**` file was
  changed (read-only for this unit).

## G1: `createDelivery` has no port method

- Fixture `contracts/fixtures/endpoints/createDelivery/`: request `{"do_id": 41}`, response
  `{"delivery_id": 61}`.
- `DeliveryService` (`contracts/ports/src/service.rs`, M18) has only
  `handover(&WriteCtx, Vec<AllocationId>, IstDate) -> Result<(), Error>` and
  `extra_short(&WriteCtx, TradeId, UnitQty, bool) -> Result<(), Error>`.
- Neither takes a DO id or returns a delivery id, so `POST /deliveries` cannot be routed to a port
  that produces the fixture.
- CR needed: a `DeliveryService` method `create(&WriteCtx, DocId) -> Result<DeliveryId, Error>`
  (or the fixture changed to match `handover`).

## G2: `runReconEod` fixture and `Recon::eod` disagree

- Fixture `contracts/fixtures/endpoints/runReconEod/`: request `{"date": "2026-11-27"}`, response
  `{"date": "2026-11-27", "mismatches": []}`.
- `Recon::eod(&self, ctx: &WriteCtx, file: Vec<u8>) -> Result<Vec<ReconFlag>, Error>` takes the
  day's file bytes, not a date, and returns `ReconFlag`s, not `{date, mismatches}`.
- CR needed: pick one shape (date-driven or file-upload) for `paths/recon.yaml`, the fixture and
  the port.

## G3: `AT-FR-28-a` deferred

- `AT-FR-28-a` (EOD recon, FR-28) is listed in the issue's `at_ids`, but it runs over
  `POST /recon/eod`, which G2 blocks. It is deferred to the unit that lands after the CR.

## G4: `getDocFile` fixture directory is empty

- `contracts/fixtures/endpoints/getDocFile/` holds only `.gitkeep`.
- The route is tested against the `paths/docs.yaml` contract instead: `application/octet-stream`
  bytes and `ETag` matching `^[0-9a-f]{64}$`. The test checks the `abc` sha256
  `ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad`.
- CR needed: a golden `getDocFile` response (bytes and `ETag`), if the fixture set should cover it.
