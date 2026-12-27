//! Must-use warning-carrying output wrapper so non-fatal diagnostics cannot be silently dropped.

/// Output value paired with non-fatal warnings produced while constructing or importing it.
///
/// Marked `#[must_use]` so callers must explicitly inspect or propagate `warnings` rather than
/// discarding them at conversion or import boundaries.
#[must_use = "warnings attached to this output must be inspected or propagated"]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Warned<T, W> {
    /// Primary output value.
    pub output: T,
    /// Non-fatal warnings accumulated while producing [`Self::output`].
    pub warnings: Vec<W>,
}

impl<T, W> Warned<T, W> {
    /// Construct a [`Warned`] value with an explicit list of warnings.
    pub const fn new(output: T, warnings: Vec<W>) -> Self {
        Self { output, warnings }
    }

    /// Construct a [`Warned`] value with no warnings.
    pub const fn ok(output: T) -> Self {
        Self { output, warnings: Vec::new() }
    }

    /// Transform [`Self::output`] with `f` while preserving all attached warnings unchanged.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Warned<U, W> {
        Warned { output: f(self.output), warnings: self.warnings }
    }

    /// Destructure into `(output, warnings)`.
    #[must_use]
    pub fn into_parts(self) -> (T, Vec<W>) {
        (self.output, self.warnings)
    }

    /// Append additional warnings to this value in order.
    pub fn extend_warnings(&mut self, warnings: impl IntoIterator<Item = W>) {
        self.warnings.extend(warnings);
    }
}

#[cfg(test)]
mod tests {
    use super::Warned;

    #[test]
    fn warned_constructors_map_extend_and_into_parts_preserve_warnings() {
        let clean = Warned::<u32, &'static str>::ok(42);
        assert_eq!(clean.output, 42);
        assert!(clean.warnings.is_empty());

        let mut carried = Warned::new(10_usize, vec!["first warning"]);
        carried.extend_warnings(["second warning", "third warning"]);

        let mapped = carried.map(|n| n * 2);
        assert_eq!(mapped.output, 20);
        assert_eq!(mapped.warnings, vec!["first warning", "second warning", "third warning"]);

        let (val, warnings) = mapped.into_parts();
        assert_eq!(val, 20);
        assert_eq!(warnings, vec!["first warning", "second warning", "third warning"]);
    }
}
