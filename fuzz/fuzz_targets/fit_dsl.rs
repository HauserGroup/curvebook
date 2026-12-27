#![no_main]

use curvebook_fit::dsl::CompiledDslModel;
use curvebook_fit::{DataPoint, ParametricModel};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(src) = std::str::from_utf8(data)
        && let Ok(model) = CompiledDslModel::compile("fuzz-dsl", src)
    {
        let points = [DataPoint::xy(0.1, 1.0), DataPoint::xy(1.0, 2.5), DataPoint::xy(10.0, 9.0)];
        let guessed = model.initial_guess(&points);
        let params = if guessed.len() == model.param_names().len() { guessed } else { vec![1.0; model.param_names().len()] };
        for ds_idx in 0..2 {
            for x in [-1.0, 0.0, 0.5, 10.0] {
                let _ = model.eval(&[x], &params, ds_idx);
            }
            let _ = model.derived_transforms_for_dataset(&params, ds_idx);
        }
    }
});
