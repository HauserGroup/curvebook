//! Copy-on-write `Arc`-backed vector for structural sharing across document snapshots (`CB-1183`).

use std::borrow::Borrow;
use std::ops::{Deref, DerefMut, Index, IndexMut};
use std::slice::SliceIndex;
use std::sync::Arc;

/// Copy-on-write vector backed by [`Arc<Vec<T>>`] (`CB-1183`).
///
/// Cloning a `SharedVec` is `O(1)` (an atomic reference-count increment), equality short-circuits
/// in `O(1)` when two handles point to the same allocation, and mutable access clones the backing
/// buffer lazily via [`Arc::make_mut`] only when shared.
///
/// Serializes and deserializes identically to `Vec<T>`.
#[derive(Debug)]
pub struct SharedVec<T>(Arc<Vec<T>>);

impl<T> SharedVec<T> {
    /// Create an empty `SharedVec`.
    #[must_use]
    pub fn new() -> Self {
        Self(Arc::new(Vec::new()))
    }

    /// Create an empty `SharedVec` with at least the specified capacity.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self(Arc::new(Vec::with_capacity(capacity)))
    }

    /// Wrap an existing `Vec<T>` without copying its elements.
    #[must_use]
    pub fn from_vec(vec: Vec<T>) -> Self {
        Self(Arc::new(vec))
    }

    /// Return `true` when two `SharedVec` handles share the exact same backing allocation.
    #[must_use]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Return the number of elements in the vector.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Return `true` if the vector contains no elements.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Unwrap into the inner `Vec<T>`, moving without cloning when uniquely owned.
    #[must_use]
    pub fn into_vec(self) -> Vec<T>
    where
        T: Clone,
    {
        Arc::unwrap_or_clone(self.0)
    }
}

impl<T> Default for SharedVec<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Clone for SharedVec<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: PartialEq> PartialEq for SharedVec<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl<T: Eq> Eq for SharedVec<T> {}

impl<T: PartialEq> PartialEq<Vec<T>> for SharedVec<T> {
    fn eq(&self, other: &Vec<T>) -> bool {
        *self.0 == *other
    }
}

impl<T: PartialEq> PartialEq<SharedVec<T>> for Vec<T> {
    fn eq(&self, other: &SharedVec<T>) -> bool {
        *self == *other.0
    }
}

impl<T: PartialEq> PartialEq<[T]> for SharedVec<T> {
    fn eq(&self, other: &[T]) -> bool {
        self.0.as_slice() == other
    }
}

impl<T: PartialEq, const N: usize> PartialEq<[T; N]> for SharedVec<T> {
    fn eq(&self, other: &[T; N]) -> bool {
        self.0.as_slice() == other.as_slice()
    }
}

impl<T> Deref for SharedVec<T> {
    type Target = Vec<T>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T: Clone> DerefMut for SharedVec<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
    }
}

impl<T> AsRef<[T]> for SharedVec<T> {
    fn as_ref(&self) -> &[T] {
        self.0.as_slice()
    }
}

impl<T: Clone> AsMut<[T]> for SharedVec<T> {
    fn as_mut(&mut self) -> &mut [T] {
        Arc::make_mut(&mut self.0).as_mut_slice()
    }
}

impl<T> Borrow<[T]> for SharedVec<T> {
    fn borrow(&self) -> &[T] {
        self.0.as_slice()
    }
}

impl<T, I: SliceIndex<[T]>> Index<I> for SharedVec<T> {
    type Output = I::Output;

    fn index(&self, index: I) -> &Self::Output {
        Index::index(self.0.as_slice(), index)
    }
}

impl<T: Clone, I: SliceIndex<[T]>> IndexMut<I> for SharedVec<T> {
    fn index_mut(&mut self, index: I) -> &mut Self::Output {
        IndexMut::index_mut(Arc::make_mut(&mut self.0).as_mut_slice(), index)
    }
}

impl<T> From<Vec<T>> for SharedVec<T> {
    fn from(vec: Vec<T>) -> Self {
        Self(Arc::new(vec))
    }
}

impl<T: Clone> From<&[T]> for SharedVec<T> {
    fn from(slice: &[T]) -> Self {
        Self(Arc::new(slice.to_vec()))
    }
}

impl<T, const N: usize> From<[T; N]> for SharedVec<T> {
    fn from(arr: [T; N]) -> Self {
        Self(Arc::new(Vec::from(arr)))
    }
}

impl<T: Clone> From<SharedVec<T>> for Vec<T> {
    fn from(sv: SharedVec<T>) -> Self {
        sv.into_vec()
    }
}

impl<T> FromIterator<T> for SharedVec<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self(Arc::new(iter.into_iter().collect()))
    }
}

impl<T: Clone> IntoIterator for SharedVec<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        self.into_vec().into_iter()
    }
}

impl<'a, T> IntoIterator for &'a SharedVec<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a, T: Clone> IntoIterator for &'a mut SharedVec<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        Arc::make_mut(&mut self.0).iter_mut()
    }
}

impl<T: serde::Serialize> serde::Serialize for SharedVec<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for SharedVec<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<T>::deserialize(deserializer).map(Self::from_vec)
    }
}

#[cfg(test)]
mod tests {
    use super::SharedVec;
    use crate::{Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};

    #[test]
    fn clone_shares_allocation_and_mutation_triggers_copy_on_write() {
        let original = SharedVec::from_vec(vec![10_i32, 20, 30]);
        let mut cloned = original.clone();

        // O(1) structural sharing via Arc::ptr_eq
        assert!(original.ptr_eq(&cloned));
        assert_eq!(original, cloned);
        assert_eq!(original, vec![10, 20, 30]);
        assert_eq!(original, [10, 20, 30]);
        assert_eq!(original.len(), 3);
        assert!(!original.is_empty());

        // Copy-on-write on mutation detaches cloned without mutating original
        cloned.push(40);
        assert!(!original.ptr_eq(&cloned));
        assert_eq!(original.as_slice(), &[10, 20, 30]);
        assert_eq!(cloned.as_slice(), &[10, 20, 30, 40]);
        assert_ne!(original, cloned);

        // Mutating via AsMut also detaches a fresh clone
        let mut third = original.clone();
        assert!(original.ptr_eq(&third));
        if let Some(first) = third.as_mut().first_mut() {
            *first = 99;
        }
        assert!(!original.ptr_eq(&third));
        assert_eq!(original.as_slice(), &[10, 20, 30]);
        assert_eq!(third.as_slice(), &[99, 20, 30]);
    }

    #[test]
    fn serde_json_roundtrip_is_identical_to_vec() {
        let vec_data = vec![String::from("alpha"), String::from("beta")];
        let shared = SharedVec::from_vec(vec_data.clone());

        let vec_json = serde_json::to_string(&vec_data).expect("serialize Vec");
        let shared_json = serde_json::to_string(&shared).expect("serialize SharedVec");
        assert_eq!(shared_json, vec_json);

        let decoded: SharedVec<String> = serde_json::from_str(&vec_json).expect("deserialize SharedVec");
        assert_eq!(decoded, shared);
        assert_eq!(decoded.into_vec(), vec_data);

        let empty: SharedVec<i32> = SharedVec::new();
        assert!(empty.is_empty());
        assert_eq!(serde_json::to_string(&empty).expect("serialize empty"), "[]");
    }

    #[test]
    fn project_document_clone_shares_untouched_table_columns_and_detaches_on_edit() {
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).expect("column table");
        let ds = DataSheet::new("ds-cow", "CoW Table", TableArchetype::Column(col)).expect("data sheet");
        let mut doc = ProjectDocument::new("CoW Project").expect("project");
        doc.add_data_sheet(ds).expect("add data sheet");

        let mut snapshot = doc.clone();

        // Both columns share the same backing allocations before mutation
        let (orig_col0, orig_col1) = match doc.data_sheets.first().map(|s| &s.archetype) {
            Some(TableArchetype::Column(t)) => (t.data_sets.first(), t.data_sets.get(1)),
            _ => (None, None),
        };
        let (snap_col0, snap_col1) = match snapshot.data_sheets.first().map(|s| &s.archetype) {
            Some(TableArchetype::Column(t)) => (t.data_sets.first(), t.data_sets.get(1)),
            _ => (None, None),
        };
        assert!(orig_col0.zip(snap_col0).is_some_and(|(a, b)| a.cells.ptr_eq(&b.cells)));
        assert!(orig_col1.zip(snap_col1).is_some_and(|(a, b)| a.cells.ptr_eq(&b.cells)));

        // Mutate only column 0 in snapshot: column 0 detaches, column 1 stays shared!
        if let Some(sheet) = snapshot.data_sheets.first_mut() {
            sheet.set_cell(CellCoord::new(0, 0, 0), Cell::number(42.0)).expect("set cell");
        }
        let (orig_col0, orig_col1) = match doc.data_sheets.first().map(|s| &s.archetype) {
            Some(TableArchetype::Column(t)) => (t.data_sets.first(), t.data_sets.get(1)),
            _ => (None, None),
        };
        let (snap_col0, snap_col1) = match snapshot.data_sheets.first().map(|s| &s.archetype) {
            Some(TableArchetype::Column(t)) => (t.data_sets.first(), t.data_sets.get(1)),
            _ => (None, None),
        };
        assert!(orig_col0.zip(snap_col0).is_some_and(|(a, b)| !a.cells.ptr_eq(&b.cells)));
        assert!(orig_col1.zip(snap_col1).is_some_and(|(a, b)| a.cells.ptr_eq(&b.cells)));
    }
}
