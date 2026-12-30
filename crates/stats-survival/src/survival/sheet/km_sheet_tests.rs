use super::{resolve_survival_control_vs_all_procedure, resolve_survival_selected_pairs_procedure};
use curvebook_stats_core::multiplicity::MultiplicityProcedure;

#[test]
fn survival_selected_pairs_and_control_vs_all_preserve_multiplicity_none() {
    let (sel_proc, sel_note) = resolve_survival_selected_pairs_procedure(MultiplicityProcedure::None, 2);
    assert_eq!(sel_proc, MultiplicityProcedure::None);
    let sel_txt = sel_note.as_deref().unwrap_or("");
    assert!(!sel_txt.contains("ANOVA") && !sel_txt.contains("Bonferroni"), "unexpected fallback note: {sel_txt}");

    let (ctrl_proc, ctrl_note) = resolve_survival_control_vs_all_procedure(MultiplicityProcedure::None, "Control", 2);
    assert_eq!(ctrl_proc, MultiplicityProcedure::None);
    let ctrl_txt = ctrl_note.as_deref().unwrap_or("");
    assert!(!ctrl_txt.contains("ANOVA") && !ctrl_txt.contains("Bonferroni"), "unexpected fallback note: {ctrl_txt}");
}
