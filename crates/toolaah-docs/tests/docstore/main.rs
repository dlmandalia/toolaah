// U1.27 visible tests. Full names are `docstore::<name>` so
// `cargo nextest run -p toolaah-docs -E 'test(/docstore/)'` selects them.

mod fake;

// Helpers return `Result<_, Error>`; the Error shape is fixed by 04-lld/00-error-codes §1.
#[allow(clippy::result_large_err)]
mod docstore {
    use std::sync::Arc;
    use std::time::Duration;

    use toolaah_docs::docstore::{AssetState, CHUNK_GAP, DocStoreImpl};
    use toolaah_ports::{DocState, DocStore, ErrorCode};
    use toolaah_types::DocId;

    use crate::fake::{FakeStorage, Op, TestClock, Write, block_on, join_all, payload, sha};

    const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

    fn setup() -> (TestClock, Arc<FakeStorage>, Arc<dyn DocStore>) {
        let clock = TestClock::default();
        let fake = FakeStorage::new(&clock);
        let store: Arc<dyn DocStore> =
            Arc::new(DocStoreImpl::new(fake.clone(), Arc::new(clock.clone())));
        (clock, fake, store)
    }

    fn add(
        clock: &TestClock,
        store: &Arc<dyn DocStore>,
        doc: i64,
        bytes: &[u8],
    ) -> Result<toolaah_ports::DocVersion, toolaah_ports::Error> {
        block_on(
            clock,
            store.add_version(DocId::new(doc), bytes.to_vec(), 3, r#"{"k":1}"#.into()),
        )
    }

    fn file(
        clock: &TestClock,
        store: &Arc<dyn DocStore>,
        doc: i64,
        ver: i32,
    ) -> Result<Vec<u8>, toolaah_ports::Error> {
        block_on(clock, store.file(DocId::new(doc), ver))
    }

    fn code<T: std::fmt::Debug>(r: Result<T, toolaah_ports::Error>) -> ErrorCode {
        match r {
            Ok(v) => unreachable!("expected an error, got {v:?}"),
            Err(e) => e.code,
        }
    }

    fn chunk_writes(w: &[Write]) -> usize {
        w.iter()
            .filter(|w| matches!(w, Write::Chunk { .. }))
            .count()
    }

    fn has_version_write(w: &[Write]) -> bool {
        w.iter().any(|w| matches!(w, Write::Version { .. }))
    }

    /// FR-26: edit -> vN+1 DRAFT, vN SUPERSEDED with its sha256 and bytes unchanged.
    #[test]
    fn at_fr_26_a() {
        let (clock, fake, store) = setup();
        let v1_bytes = payload(70_000, 1);
        let v1_sha = fake.seed_version(
            5,
            1,
            &v1_bytes,
            DocState::Issued,
            AssetState::Complete,
            true,
        );
        let v2_bytes = payload(70_000, 2);

        let v2 = add(&clock, &store, 5, &v2_bytes).unwrap();

        assert_eq!(v2.ver, 2);
        assert_eq!(v2.state, DocState::Draft);
        assert_eq!(v2.doc_id, DocId::new(5));
        assert_eq!(v2.asset_sha256, sha(&v2_bytes));
        let v1_row = fake.version(5, 1).unwrap();
        assert_eq!(v1_row.state, DocState::Superseded);
        assert_eq!(v1_row.sha, v1_sha);
        assert_eq!(v1_row.snapshot, "{}");
        assert_eq!(v1_row.template_ver, 1);
        let v2_row = fake.version(5, 2).unwrap();
        assert_eq!(v2_row.supersedes_ver, Some(1));
        assert_eq!(v2_row.state, DocState::Draft);
        assert_eq!(v2_row.template_ver, 3);
        assert_eq!(v2_row.snapshot, r#"{"k":1}"#);
        assert_eq!(v2.id.get(), v2_row.id);
        assert_eq!(fake.doc_ver(5), Some(2));
        assert_eq!(file(&clock, &store, 5, 1).unwrap(), v1_bytes);
        assert_eq!(file(&clock, &store, 5, 2).unwrap(), v2_bytes);
    }

    /// FR-123: an allotment doc for one delivery date gets v1, v2, v3, never reused.
    #[test]
    fn at_fr_123_a() {
        let (clock, fake, store) = setup();
        // The ALLOTMENT doc row for the delivery date exists before M14 runs (doc_allotment_date_uq).
        fake.add_doc(9, 0);
        let docs: Vec<Vec<u8>> = (1..=3).map(|n| payload(1_000 * n, n as u8)).collect();

        let vers: Vec<i32> = docs
            .iter()
            .map(|b| add(&clock, &store, 9, b).unwrap().ver)
            .collect();

        assert_eq!(vers, [1, 2, 3]);
        assert_eq!(fake.version(9, 1).unwrap().supersedes_ver, None);
        assert_eq!(fake.version(9, 3).unwrap().supersedes_ver, Some(2));
        let version_writes: Vec<Write> = fake
            .writes()
            .into_iter()
            .filter(|w| matches!(w, Write::Version { .. }))
            .collect();
        assert_eq!(
            version_writes,
            [1, 2, 3].map(|ver| Write::Version { doc: 9, ver })
        );
        for (n, b) in (1..).zip(&docs) {
            assert_eq!(&file(&clock, &store, 9, n).unwrap(), b);
        }
    }

    /// The impl works as `Arc<dyn DocStore>`: 200 KB -> 4 chunks, COMPLETE, then the version txn.
    #[test]
    fn docstore_implements_port_against_mock() {
        let (clock, fake, store) = setup();
        fake.add_doc(1, 0);
        let bytes = payload(200 * 1024, 7);
        let h = sha(&bytes);

        let v = add(&clock, &store, 1, &bytes).unwrap();

        assert_eq!(v.asset_sha256, h);
        assert_eq!(v.ver, 1);
        let lens = [65_536, 65_536, 65_536, 200 * 1024 - 3 * 65_536];
        let mut expected = vec![Write::Asset {
            sha: h,
            size: 200 * 1024,
            chunks: 4,
            mime: "application/octet-stream",
        }];
        expected.extend((0..4).map(|seq| Write::Chunk {
            sha: h,
            seq,
            len: lens[seq as usize],
        }));
        expected.push(Write::Complete { sha: h });
        expected.push(Write::Version { doc: 1, ver: 1 });
        assert_eq!(fake.writes(), expected);
        assert_eq!(fake.asset(h).unwrap().state, AssetState::Complete);
        assert_eq!(file(&clock, &store, 1, 1).unwrap(), bytes);
    }

    /// Chunk transactions are >= 50 ms apart on the fake monotonic clock; 10 MB gives 160 chunks.
    #[test]
    fn docstore_paces_chunks_on_clock() {
        let (clock, fake, store) = setup();
        fake.add_doc(1, 0);
        let bytes = payload(10_485_760, 3);

        let v = add(&clock, &store, 1, &bytes).unwrap();

        assert_eq!(CHUNK_GAP, Duration::from_millis(50));
        let times: Vec<Duration> = fake
            .timed_writes()
            .into_iter()
            .filter(|(_, w)| matches!(w, Write::Chunk { .. }))
            .map(|(t, _)| t)
            .collect();
        assert_eq!(times.len(), 160);
        for pair in times.windows(2) {
            assert!(pair[1] - pair[0] >= CHUNK_GAP, "{pair:?}");
        }
        // Only the fake clock moved: 159 gaps of at least 50 ms each.
        assert!(clock.now() >= CHUNK_GAP * 159);
        assert_eq!(file(&clock, &store, 1, v.ver).unwrap(), bytes);
    }

    /// Every error is typed, and none writes a version row.
    #[test]
    fn docstore_errors_typed_zero_writes() {
        let (clock, fake, store) = setup();
        fake.add_doc(1, 0);

        let too_big = vec![0u8; 10_485_761];
        assert_eq!(
            code(add(&clock, &store, 1, &too_big)),
            ErrorCode::PayloadTooLarge
        );
        assert!(fake.writes().is_empty());

        assert_eq!(code(add(&clock, &store, 404, b"x")), ErrorCode::NotFound);
        assert!(fake.writes().is_empty());

        // doc 2 says current_ver 1 but a v2 row already exists: N+1 clashes.
        let v1 = fake.seed_version(2, 1, b"one", DocState::Issued, AssetState::Complete, true);
        let v2 = fake.seed_version(2, 2, b"two", DocState::Draft, AssetState::Complete, false);
        assert_eq!(
            code(add(&clock, &store, 2, b"three")),
            ErrorCode::SeriesConflict
        );
        assert!(!has_version_write(&fake.writes()));
        assert_eq!(fake.doc_ver(2), Some(1));
        assert_eq!(fake.version(2, 1).unwrap().state, DocState::Issued);
        assert_eq!(fake.version(2, 1).unwrap().sha, v1);
        assert_eq!(fake.version(2, 2).unwrap().sha, v2);
        assert_eq!(fake.version(2, 3), None);

        fake.clear_writes();
        fake.fail(Op::WriteChunk);
        assert_eq!(
            code(add(&clock, &store, 1, &payload(100_000, 4))),
            ErrorCode::Internal
        );
        assert!(!has_version_write(&fake.writes()));
        assert_eq!(fake.version(1, 1), None);
        assert_eq!(fake.doc_ver(1), Some(0));

        assert_eq!(code(file(&clock, &store, 404, 1)), ErrorCode::NotFound);
        assert_eq!(code(file(&clock, &store, 2, 9)), ErrorCode::NotFound);
        assert_eq!(code(file(&clock, &store, 2, 0)), ErrorCode::NotFound);
        assert_eq!(code(file(&clock, &store, 2, -1)), ErrorCode::NotFound);
    }

    /// A storage error at any step stops the call and leaves no version row.
    #[test]
    fn docstore_storage_errors_write_no_version() {
        for op in [
            Op::CurrentVer,
            Op::AssetState,
            Op::UpsertAsset,
            Op::WriteChunk,
            Op::MarkComplete,
            Op::VersionTx,
        ] {
            let (clock, fake, store) = setup();
            fake.add_doc(1, 0);
            fake.fail(op);
            assert_eq!(
                code(add(&clock, &store, 1, &payload(70_000, 5))),
                ErrorCode::Internal,
                "{op:?}"
            );
            assert!(!has_version_write(&fake.writes()), "{op:?}");
            assert_eq!(fake.version(1, 1), None, "{op:?}");
            assert_eq!(fake.doc_ver(1), Some(0), "{op:?}");
        }
    }

    /// The same bytes again reuse the COMPLETE asset: no asset or chunk writes.
    #[test]
    fn docstore_dedups_complete_asset() {
        let (clock, fake, store) = setup();
        fake.add_doc(1, 0);
        fake.add_doc(2, 0);
        let bytes = payload(150_000, 6);
        let first = add(&clock, &store, 1, &bytes).unwrap();
        fake.clear_writes();

        let other_doc = add(&clock, &store, 2, &bytes).unwrap();
        let next_ver = add(&clock, &store, 1, &bytes).unwrap();

        assert_eq!(
            fake.writes(),
            [
                Write::Version { doc: 2, ver: 1 },
                Write::Version { doc: 1, ver: 2 }
            ]
        );
        assert_eq!(other_doc.asset_sha256, first.asset_sha256);
        assert_eq!(next_ver.asset_sha256, first.asset_sha256);
        assert_eq!(file(&clock, &store, 2, 1).unwrap(), bytes);
    }

    /// An UPLOADING asset left by an interrupted upload is uploaded again in full.
    #[test]
    fn docstore_reuploads_incomplete_asset() {
        let (clock, fake, store) = setup();
        fake.add_doc(1, 0);
        let bytes = payload(140_000, 8);
        fake.seed_partial_asset(&bytes);

        let v = add(&clock, &store, 1, &bytes).unwrap();

        assert_eq!(chunk_writes(&fake.writes()), 3);
        assert_eq!(
            fake.asset(v.asset_sha256).unwrap().state,
            AssetState::Complete
        );
        assert_eq!(file(&clock, &store, 1, 1).unwrap(), bytes);
    }

    /// `file` reassembles chunks in `seq` order and refuses an asset that is not COMPLETE.
    #[test]
    fn docstore_file_reads_complete_assets_only() {
        let (clock, fake, store) = setup();
        let bytes = payload(200_000, 9);
        fake.seed_version(3, 1, &bytes, DocState::Draft, AssetState::Complete, true);
        fake.seed_version(3, 2, b"half", DocState::Draft, AssetState::Uploading, true);

        assert_eq!(file(&clock, &store, 3, 1).unwrap(), bytes);
        assert_eq!(code(file(&clock, &store, 3, 2)), ErrorCode::NotFound);

        for op in [Op::VersionSha, Op::AssetState, Op::Chunks] {
            fake.fail(op);
            assert_eq!(
                code(file(&clock, &store, 3, 1)),
                ErrorCode::Internal,
                "{op:?}"
            );
        }
    }

    /// Empty bytes are a 0-chunk asset and read back empty.
    #[test]
    fn docstore_accepts_empty_bytes() {
        let (clock, fake, store) = setup();
        fake.add_doc(1, 0);

        let v = add(&clock, &store, 1, b"").unwrap();

        assert_eq!(chunk_writes(&fake.writes()), 0);
        assert_eq!(fake.asset(v.asset_sha256).unwrap().chunks, 0);
        assert_eq!(file(&clock, &store, 1, 1).unwrap(), Vec::<u8>::new());
    }

    /// The asset mime comes from the leading bytes.
    #[test]
    fn docstore_picks_mime_from_magic() {
        let (clock, fake, store) = setup();
        for (doc, bytes, mime) in [
            (1, &b"%PDF-1.7 body"[..], "application/pdf"),
            (2, &b"PK\x03\x04 sheet"[..], XLSX),
            (3, &b"plain"[..], "application/octet-stream"),
        ] {
            fake.add_doc(doc, 0);
            let v = add(&clock, &store, doc, bytes).unwrap();
            assert_eq!(fake.asset(v.asset_sha256).unwrap().mime, mime);
        }
    }

    /// At most 2 uploads write chunks at once; a third waits and still finishes.
    #[test]
    fn docstore_limits_uploads_in_flight() {
        let (clock, fake, store) = setup();
        fake.hold_chunks();
        let docs: Vec<Vec<u8>> = (1..=3).map(|n| payload(150_000, 10 + n)).collect();
        for doc in 1..=3 {
            fake.add_doc(doc, 0);
        }

        let futs = (1..=3)
            .zip(&docs)
            .map(|(doc, b)| store.add_version(DocId::new(doc), b.clone(), 1, "{}".into()))
            .collect();
        let results = block_on(&clock, join_all(futs));

        assert_eq!(fake.max_in_flight(), 2);
        for (doc, r) in (1..=3).zip(results) {
            assert_eq!(r.unwrap().ver, 1);
            assert_eq!(
                &file(&clock, &store, doc, 1).unwrap(),
                &docs[doc as usize - 1]
            );
        }
    }
}
