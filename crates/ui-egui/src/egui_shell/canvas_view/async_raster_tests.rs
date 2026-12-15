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
