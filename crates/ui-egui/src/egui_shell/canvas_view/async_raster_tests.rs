use super::*;

#[test]
fn evicted_raster_can_be_resubmitted_without_forgetting_newer_work() {
    for newer_pending in [false, true] {
        let sheet_id = SheetId::new("graph");
        let slot_key = (String::from("canvas"), sheet_id.clone());
        let request = RasterRequestKey {
            sheet_id,
            mutation_seq: 0,
            width_px: 100,
            height_px: 100,
            dpi: 96,
            filter_slug: String::from("normal"),
            view_affine_bits: [0; 6],
        };
        let pending = RasterRequestKey { mutation_seq: u64::from(newer_pending), ..request.clone() };
        let mut results = RasterWorkerResults::default();
        results.last_submitted.push((slot_key.clone(), pending.clone()));
        results.store_completed(slot_key.clone(), request, None);
        // Other jobs can complete later despite being submitted earlier after coalescing.
        for idx in 0..MAX_WORKER_RESULTS {
            let sheet_id = SheetId::new(format!("other-{idx}"));
            results.store_completed((String::from("canvas"), sheet_id.clone()), RasterRequestKey { sheet_id, ..pending.clone() }, None);
        }
        let (tx, rx) = mpsc::channel();
        let handle = AsyncRasterWorkerHandle {
            owner: Arc::new(AsyncRasterWorkerOwner {
                tx: RwLock::named("test.raster_tx", Some(tx)),
                results: Arc::new(RwLock::named("test.raster_results", results)),
                pending_jobs: Arc::new(AtomicUsize::new(0)),
                join: RwLock::named("test.raster_join", None),
            }),
        };
        let scene = Arc::new(ChartScene::new("graph", "Graph", 100.0, 100.0, None));
        assert!(matches!(
            handle.poll_or_submit(SubmitJobSpec {
                slot_key: slot_key.clone(),
                req_key: pending.clone(),
                scene: &scene,
                filter: CanvasPreviewFilter::Normal,
                view_affine: None,
                may_copy: false,
                ctx_wake: &egui::Context::default(),
            }),
            AsyncRasterPoll::InFlight
        ));
        if newer_pending {
            assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)), "a newer pending request must stay pending");
        } else {
            let retried = rx.try_recv().expect("evicted raster request must be resubmitted");
            assert_eq!((retried.slot_key, retried.req_key), (slot_key, pending));
        }
    }
}

#[test]
fn kept_by_slot_enforces_lru_cap_and_prunes_deleted_sheets() {
    let mut kept = Vec::new();
    for idx in 0..(MAX_KEPT_SLOTS + 4) {
        let key = (String::from("primary"), SheetId::new(format!("g-{idx}")));
        assert!(touch_kept_slot(&mut kept, &key, MAX_KEPT_SLOTS).is_some());
        assert!(kept.len() <= MAX_KEPT_SLOTS);
    }
    assert_eq!(kept.len(), MAX_KEPT_SLOTS);
    // Oldest 4 slots (`g-0..g-3`) were evicted; touching `g-4` promotes it to MRU.
    let promoted = (String::from("primary"), SheetId::new("g-4"));
    assert!(touch_kept_slot(&mut kept, &promoted, MAX_KEPT_SLOTS).is_some());
    assert_eq!(kept.last().map(|(k, _)| k), Some(&promoted));

    // Inserting one more slot evicts `g-5` (now oldest), keeping `g-4`.
    let newest = (String::from("primary"), SheetId::new("g-new"));
    assert!(touch_kept_slot(&mut kept, &newest, MAX_KEPT_SLOTS).is_some());
    assert!(kept.iter().any(|((_, sid), _)| sid.as_str() == "g-4"));
    assert!(!kept.iter().any(|((_, sid), _)| sid.as_str() == "g-5"));

    // Pruning retains only sheets still present in the live document.
    let live: HashSet<SheetId> = [SheetId::new("g-4"), SheetId::new("g-new")].into_iter().collect();
    prune_kept_slots(&mut kept, &live);
    assert_eq!(kept.len(), 2);
}
