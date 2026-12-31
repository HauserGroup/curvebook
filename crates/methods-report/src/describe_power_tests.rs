use super::*;

#[test]
fn two_group_sample_size_plan_states_unequal_allocation_ratio() {
    let spec = PowerAnalysisSpec {
        family: PowerTestFamily::TwoSampleUnpairedT,
        solve_target: curvebook_doc::PowerSolveTarget::SampleSize,
        allocation_ratio: 2.0,
        sample_size: None,
        sample_size_group2: None,
        target_power: Some(0.8),
        effect: PowerEffectSpec::Standardized(0.5),
        ..PowerAnalysisSpec::default()
    };
    let text = describe_power_analysis_spec_base(&spec);
    assert!(text.contains("allocation ratio k = 2"), "expected unequal allocation ratio in: {text}");
}
