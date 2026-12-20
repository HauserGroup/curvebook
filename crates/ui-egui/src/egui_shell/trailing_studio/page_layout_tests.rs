use super::panel_dim_stepper_ids;

#[test]
fn panel_dim_stepper_ids_isolate_layout_and_panel_index() {
    let (d0, e0) = panel_dim_stepper_ids("layout-1", 0, "inspector.layout.panel.width_pt");
    let (d1, e1) = panel_dim_stepper_ids("layout-1", 1, "inspector.layout.panel.width_pt");
    let (d2, e2) = panel_dim_stepper_ids("layout-2", 0, "inspector.layout.panel.width_pt");
    assert_ne!(d0, d1);
    assert_ne!(e0, e1);
    assert_ne!(d0, d2);
    assert_ne!(e0, e2);
}
