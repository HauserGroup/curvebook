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
        results.store_completed(slot_key.clone(), request, None, 1.0);
        // Other jobs can complete later despite being submitted earlier after coalescing.
        for idx in 0..MAX_WORKER_RESULTS {
            let sheet_id = SheetId::new(format!("other-{idx}"));
            results.store_completed((String::from("canvas"), sheet_id.clone()), RasterRequestKey { sheet_id, ..pending.clone() }, None, 1.0);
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

#[test]
fn raster_words_to_color_image_is_zero_copy_and_pixel_exact() {
    use curvebook_chart::{FillPaint, Path2D, RectPt, ScenePrimitive};
    use curvebook_palette::Rgba8;

    let mut scene = ChartScene::new("zero-copy", "ZeroCopy", 120.0, 80.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(10.0, 10.0, 50.0, 40.0)),
        fill: Some(FillPaint::solid(Rgba8::rgb(40, 120, 210))),
        stroke: None,
        clip: None,
    });
    let words = render_viewport_words(&scene, 120, 80, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], CanvasPreviewFilter::Normal).expect("words");
    assert!(words.premultiplied);
    let expected_ref = egui::ColorImage::from_rgba_premultiplied([120, 80], words.as_rgba_bytes());
    let orig_ptr = words.pixels.as_ptr() as usize;

    let zero_copy = raster_words_to_color_image(words);
    assert_eq!(zero_copy.pixels().as_ptr() as usize, orig_ptr, "Vec<u32> allocation pointer must be preserved zero-copy");
    assert_eq!(zero_copy.pixels(), expected_ref.pixels(), "zero-copy ColorImage must match from_rgba_premultiplied pixel-for-pixel");
}

#[test]
fn gallery_thumb_settle_debounce_defers_during_drag_and_until_settled() {
    use super::gallery_thumb::{GalleryThumbLruCache, THUMB_SETTLE_SECS};

    let mut cache = GalleryThumbLruCache::default();
    let sid = SheetId::new("g-thumb");

    // First-time load when not dragging submits immediately without artificial 100 ms delay.
    assert_eq!(cache.settle_delay_secs(&sid, 1, 1.0, false), None);

    // Content revision change during an active pointer drag defers submission.
    assert!(cache.settle_delay_secs(&sid, 2, 1.05, true).is_some());
    // Staying in drag keeps deferring even after 0.2s.
    assert!(cache.settle_delay_secs(&sid, 2, 1.25, true).is_some());
    // Immediately after drag release (< 0.1s), still defers with remaining delay.
    let remaining = cache.settle_delay_secs(&sid, 2, 1.30, false).expect("must defer until settle window elapses");
    assert!(remaining > 0.0 && remaining <= THUMB_SETTLE_SECS);
    // Once >= THUMB_SETTLE_SECS has elapsed after drag release, submission proceeds.
    assert_eq!(cache.settle_delay_secs(&sid, 2, 1.36, false), None);

    // Another edit while not dragging starts a fresh settle window.
    assert!(cache.settle_delay_secs(&sid, 3, 2.00, false).is_some());
    assert!(cache.settle_delay_secs(&sid, 3, 2.05, false).is_some());
    assert_eq!(cache.settle_delay_secs(&sid, 3, 2.11, false), None);
}

#[test]
fn coalesce_pending_raster_jobs_replaces_duplicate_slots_in_place() {
    let (tx, rx) = mpsc::channel();
    let pending_counter = Arc::new(AtomicUsize::new(0));
    let scene = Arc::new(ChartScene::new("s", "S", 100.0, 100.0, None));
    let ctx = egui::Context::default();

    let make_job = |slot: &str, sid: &str, rev: u64| RasterJobRequest {
        slot_key: (slot.to_owned(), SheetId::new(sid)),
        req_key: RasterRequestKey {
            sheet_id: SheetId::new(sid),
            mutation_seq: rev,
            width_px: 100,
            height_px: 100,
            dpi: 96,
            filter_slug: String::from("normal"),
            view_affine_bits: [0; 6],
        },
        scene: Arc::clone(&scene),
        filter: CanvasPreviewFilter::Normal,
        view_affine: None,
        may_copy: false,
        ctx_wake: ctx.clone(),
        job_guard: PendingJobGuard::acquire(&pending_counter),
    };

    tx.send(make_job("gallery_thumb", "g-1", 1)).expect("send 1");
    tx.send(make_job("gallery_thumb", "g-2", 1)).expect("send 2");
    tx.send(make_job("gallery_thumb", "g-1", 2)).expect("send 3");
    tx.send(make_job("gallery_thumb", "g-1", 3)).expect("send 4");
    assert_eq!(pending_counter.load(Ordering::Acquire), 4);

    let mut pending = Vec::new();
    coalesce_pending_raster_jobs(&rx, &mut pending);
    assert_eq!(pending.len(), 2, "duplicate slot_key jobs must coalesce in place");
    assert_eq!(pending[0].slot_key.1.as_str(), "g-1");
    assert_eq!(pending[0].req_key.mutation_seq, 3);
    assert_eq!(pending[1].slot_key.1.as_str(), "g-2");
    assert_eq!(pending[1].req_key.mutation_seq, 1);
    assert_eq!(pending_counter.load(Ordering::Acquire), 2, "superseded job guards must be dropped");
}

#[test]
fn dirty_rect_partial_patch_matches_full_render_and_rejects_oversized_dirty_area() {
    use curvebook_chart::{DirtySceneRect, FillPaint, Path2D, RectPt, ScenePrimitive, StrokePaint, scene_dirty_bounds_pt};
    use curvebook_palette::Rgba8;

    use super::partial_patch::{dirty_rect_fits_partial_budget, render_partial_patch_image, snap_dirty_rect_to_eighths_px};

    let (w_px, h_px) = (320u32, 240u32);
    let view_affine = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

    let mut prev = ChartScene::new("patch", "Patch", 320.0, 240.0, Some(Rgba8::WHITE));
    prev.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(20.0, 20.0, 120.0, 100.0)),
        fill: Some(FillPaint::solid(Rgba8::rgb(30, 100, 180))),
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    prev.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(240.0, 170.0, 30.0, 25.0)),
        fill: Some(FillPaint::solid(Rgba8::rgb(200, 50, 50))),
        stroke: None,
        clip: None,
    });

    let mut next = prev.clone();
    if let Some(ScenePrimitive::Path { path, fill, .. }) = next.primitives.last_mut() {
        *path = Path2D::rect(RectPt::new(250.0, 175.0, 30.0, 25.0));
        *fill = Some(FillPaint::solid(Rgba8::rgb(50, 170, 70)));
    }

    let DirtySceneRect::Partial(dirty_pt) = scene_dirty_bounds_pt(&prev, &next) else {
        panic!("expected partial dirty rect for localized edit");
    };
    let rect_px = snap_dirty_rect_to_eighths_px(dirty_pt, view_affine, w_px, h_px).expect("snapped rect");
    assert!(dirty_rect_fits_partial_budget(rect_px, w_px, h_px), "localized edit must fit <= 50% budget");

    let prev_img = raster_words_to_color_image(render_viewport_words(&prev, w_px, h_px, view_affine, CanvasPreviewFilter::Normal).expect("prev"));
    let mut patched_pixels = prev_img.pixels().to_vec();
    let patch_img = render_partial_patch_image(&next, rect_px, view_affine, CanvasPreviewFilter::Normal).expect("patch");
    let [x0, y0, x1, y1] = rect_px;
    let pw = (x1 - x0) as usize;
    let ph = (y1 - y0) as usize;
    for row in 0..ph {
        for col in 0..pw {
            patched_pixels[(y0 as usize + row) * (w_px as usize) + (x0 as usize + col)] = patch_img.pixels()[row * pw + col];
        }
    }
    let full = raster_words_to_color_image(render_viewport_words(&next, w_px, h_px, view_affine, CanvasPreviewFilter::Normal).expect("full"));
    assert_eq!(patched_pixels.as_slice(), full.pixels(), "partial-patched frame must match full-frame render pixel-for-pixel");

    // Oversized dirty rect (> 50% viewport) must be rejected so caller falls back to full render.
    assert!(!dirty_rect_fits_partial_budget([0, 0, 280, 200], w_px, h_px));
}
