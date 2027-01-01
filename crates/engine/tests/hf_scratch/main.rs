#![forbid(unsafe_code)]
#[path = "../common/mod.rs"]
mod common;
#[path = "../core_suite/prelude.rs"]
mod prelude;
#[path = "../core_suite/honest_figures/mod.rs"]
mod honest_figures;

mod dump {
    use crate::honest_figures::{*, axis_window::debug_scene};
    fn show(name: &str, data: usize, signed: bool, w: Window) {
        let sc = debug_scene(name, data, signed, &w);
        eprintln!("== {name} {data} {:?} plot {:?}", w.segs, sc.plot_rect_pt);
        for x in &sc.warnings { eprintln!("  W {:?} {} {}", x.severity, x.code, x.message); }
        for s in data_shapes(&sc) {
            let b = s.bbox();
            eprintln!("  {} x {:.1}..{:.1} y {:.2}..{:.2} n={} fill={} stroke={} clip={:.1?}", if s.closed {"C"} else {"o"}, b.x, b.x+b.width, b.y, b.y+b.height, s.subpaths.iter().map(Vec::len).sum::<usize>(), s.filled, s.stroked, s.clip.map(|c| (c.x, c.y, c.width, c.height)));
        }
    }
    #[test] fn dump_a() {
        let mut s = crate::prelude::Session::new();
        xy_table(&mut s, "d", &[1.0,2.0,3.0], &[vec![some(&[1.0,2.0,3.0])], vec![some(&[3.0,5.0,4.0])]]);
        graph(&mut s, "g", "d", None, Some("xy.scatter_line"));
        use crate::prelude::*;
        for (x,y) in [(60.0,60.0),(120.0,90.0),(10.0,10.0)] {
        spec(&mut s, "g", json!({ "legend": { "visible": true, "position_pt": [x, y], "bordered": true, "mode": "LegendOnly" } }));
        let sc = scene(&s, "g");
        eprintln!("INL {:?} plot {:?}", sc.inlay_bounds, sc.plot_rect_pt);
        eprintln!("ISS {:?}", curvebook_chart::preflight_check_scene(&sc).iter().map(|i| i.code.clone()).collect::<Vec<_>>());
        }
        let marker = |shape: &str| json!({ "shape": shape, "fill_mode": "Filled", "size_pt": 6.0, "fill_color": json!({"r":200,"g":30,"b":30,"a":255}), "stroke_color": json!({"r":200,"g":30,"b":30,"a":255}), "stroke_width_pt": 1.0 });
        for (k, m) in ["Circle", "Square"].iter().enumerate() {
            ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "series_index": k, "legend_label": "Control", "gdo": { "ScatterAndLine": { "marker": marker(m), "line": null, "area_fill": null } } }));
        }
        ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "l", "title": "Figure", "preset": "double_column", "grid_template": [1, 2] }));
        ok_cmd(&mut s, "layout.addPanel", json!({ "sheet_id": "l", "kind": "graph", "graph_sheet_id": "g", "row": 0, "col": 0 }));
        ok_cmd(&mut s, "layout.setSpec", json!({ "sheet_id": "l", "spec": { "shared_legend": { "enabled": true, "merge": true, "unique": true } } }));
        let sc = layout_scene(&s, "l");
        for x in shapes(&sc) { let b = x.bbox(); if b.width < 12.0 && x.closed { eprintln!("  GL {:.1} {:.1} {:.1} n={} clip {}", b.x, b.y, b.width, x.subpaths.iter().map(Vec::len).sum::<usize>(), x.clip.is_some()); } }
    }
}
