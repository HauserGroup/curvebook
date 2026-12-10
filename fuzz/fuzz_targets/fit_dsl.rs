#![no_main]

use curvebook_fit::ParametricModel;
use curvebook_fit::dsl::CompiledDslModel;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(src) = std::str::from_utf8(data)
        && let Ok(model) = CompiledDslModel::compile("fuzz-dsl", src)
    {
        let params = vec![1.0; model.param_names().len()];
        let _ = model.eval(&[0.5], &params, 0);
        let _ = model.eval(&[0.0], &params, 0);
    }
});
