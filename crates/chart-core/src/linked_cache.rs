//! Fingerprint-keyed thread-local domain cache for linked-axis compilation (`CB-1702`).
//!
//! Exporting `N` graphs in an axis-link group calls `compile_graph` `N` times. Without caching,
//! each call recomputes the unlinked `(x, y)` domains of all `N` members (`O(N²)` total compiles).
//! This module computes an exact 128-bit structural fingerprint of each member graph and its
//! upstream sheets via a zero-allocation `serde::Serializer`, reusing each member's resolved
//! `(x, y)` domain in `O(1)` across all graphs in the export while invalidating immediately on
//! any edit to data, results, graph spec, figure style, locale, or compile options.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::hash::{Hash, Hasher};

use curvebook_doc::{GraphSheet, ProjectDocument, SheetId};
use serde::Serialize;

use crate::CompileOptions;

pub(crate) type DomainPair = (Option<(f64, f64)>, Option<(f64, f64)>);

const MAX_CACHE_ENTRIES: usize = 256;

struct LinkedDomainCache {
    entries: HashMap<(u64, u64), Option<DomainPair>>,
    order: VecDeque<(u64, u64)>,
    #[cfg(test)]
    hits: usize,
    #[cfg(test)]
    misses: usize,
}

impl LinkedDomainCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            #[cfg(test)]
            hits: 0,
            #[cfg(test)]
            misses: 0,
        }
    }

    fn get(&mut self, key: (u64, u64)) -> Option<Option<DomainPair>> {
        if let Some(&val) = self.entries.get(&key) {
            #[cfg(test)]
            {
                self.hits = self.hits.saturating_add(1);
            }
            Some(val)
        } else {
            #[cfg(test)]
            {
                self.misses = self.misses.saturating_add(1);
            }
            None
        }
    }

    fn insert(&mut self, key: (u64, u64), value: Option<DomainPair>) {
        if self.entries.insert(key, value).is_none() {
            self.order.push_back(key);
            while self.order.len() > MAX_CACHE_ENTRIES {
                if let Some(evicted) = self.order.pop_front() {
                    self.entries.remove(&evicted);
                }
            }
        }
    }
}

thread_local! {
    static LINKED_DOMAIN_CACHE: RefCell<LinkedDomainCache> = RefCell::new(LinkedDomainCache::new());
}

pub(crate) fn lookup_linked_domain(key: (u64, u64)) -> Option<Option<DomainPair>> {
    LINKED_DOMAIN_CACHE.with(|cell| cell.borrow_mut().get(key))
}

pub(crate) fn store_linked_domain(key: (u64, u64), value: Option<DomainPair>) {
    LINKED_DOMAIN_CACHE.with(|cell| cell.borrow_mut().insert(key, value));
}

#[cfg(test)]
pub(crate) fn reset_linked_domain_cache_for_test() {
    LINKED_DOMAIN_CACHE.with(|cell| {
        *cell.borrow_mut() = LinkedDomainCache::new();
    });
}

#[cfg(test)]
pub(crate) fn linked_domain_cache_stats_for_test() -> (usize, usize) {
    LINKED_DOMAIN_CACHE.with(|cell| {
        let c = cell.borrow();
        (c.hits, c.misses)
    })
}

/// Compute a 128-bit content fingerprint of `member_graph`, its upstream referenced data/result
/// sheets, project figure-style/locale defaults, and `options`.
pub(crate) fn linked_member_fingerprint(member_graph: &GraphSheet, doc: &ProjectDocument, options: &CompileOptions) -> (u64, u64) {
    let mut h = DualFnvHasher::new();
    h.feed_serialize(member_graph);
    h.feed_serialize(&doc.figure_style);
    h.feed_serialize(options);

    let mut queue: VecDeque<&SheetId> = VecDeque::new();
    let mut visited: HashSet<&SheetId> = HashSet::new();
    fn enqueue<'a>(id: &'static str, sid: &'a SheetId, q: &mut VecDeque<&'a SheetId>, v: &mut HashSet<&'a SheetId>, h: &mut DualFnvHasher) {
        h.write_tag(0x51);
        h.write_bytes(id.as_bytes());
        h.write_bytes(sid.as_str().as_bytes());
        if v.insert(sid) {
            q.push_back(sid);
        }
    }

    // Collect every sheet referenced directly by the graph, then walk upstream result sources.
    if visited.insert(&member_graph.spec.primary_source_sheet_id) {
        queue.push_back(&member_graph.spec.primary_source_sheet_id);
    }
    for s in &member_graph.spec.series {
        enqueue("ser", &s.source_sheet_id, &mut queue, &mut visited, &mut h);
        if let Some(ov) = &s.regression_overlay {
            enqueue("ov", &ov.result_sheet_id, &mut queue, &mut visited, &mut h);
        }
    }
    for cmp in &member_graph.spec.comparisons {
        enqueue("cmp", &cmp.result_sheet_id, &mut queue, &mut visited, &mut h);
    }
    if let Some(cld) = &member_graph.spec.compact_letter_display {
        enqueue("cld", &cld.result_sheet_id, &mut queue, &mut visited, &mut h);
    }

    // Survival and diagnostic graphs also look up results computed from their source table.
    for res in &doc.result_sheets {
        if res.analysis.source_sheet_id.as_ref() == Some(&member_graph.spec.primary_source_sheet_id) {
            enqueue("src", &res.id, &mut queue, &mut visited, &mut h);
        }
    }

    while let Some(sid) = queue.pop_front() {
        h.write_tag(0x60);
        h.write_bytes(sid.as_str().as_bytes());
        if let Some(ds) = doc.data_sheet(sid) {
            h.write_tag(0x61);
            h.feed_serialize(ds);
        } else if let Some(res) = doc.result_sheet(sid) {
            h.write_tag(0x62);
            h.feed_serialize(res);
            if let Some(src) = &res.analysis.source_sheet_id
                && visited.insert(src)
            {
                queue.push_back(src);
            }
        } else {
            h.write_tag(0x63);
        }
    }

    h.finish_pair()
}

/// Two independent 64-bit FNV-1a streams combined with a SipHash mixer for a fast,
/// zero-allocation 128-bit fingerprint.
struct DualFnvHasher {
    h1: u64,
    h2: std::collections::hash_map::DefaultHasher,
}

impl DualFnvHasher {
    fn new() -> Self {
        Self { h1: 0xcbf2_9ce4_8422_2325, h2: std::collections::hash_map::DefaultHasher::new() }
    }

    #[inline]
    fn write_tag(&mut self, tag: u8) {
        self.write_bytes(&[tag]);
    }

    #[inline]
    fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.h1 ^= u64::from(b);
            self.h1 = self.h1.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.h2.write(bytes);
    }

    fn feed_serialize<T: Serialize>(&mut self, value: &T) {
        self.write_tag(0xA5);
        let _ = value.serialize(&mut *self);
    }

    fn finish_pair(self) -> (u64, u64) {
        (self.h1, self.h2.finish())
    }
}

#[derive(Debug)]
struct HashSerError;

impl fmt::Display for HashSerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("hash serialization error")
    }
}

impl std::error::Error for HashSerError {}

impl serde::ser::Error for HashSerError {
    fn custom<T: fmt::Display>(_msg: T) -> Self {
        Self
    }
}

impl serde::Serializer for &mut DualFnvHasher {
    type Ok = ();
    type Error = HashSerError;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    fn serialize_bool(self, v: bool) -> Result<(), Self::Error> {
        self.write_tag(if v { 1 } else { 2 });
        Ok(())
    }
    fn serialize_i8(self, v: i8) -> Result<(), Self::Error> {
        self.write_tag(3);
        self.write_bytes(&v.to_le_bytes());
        Ok(())
    }
    fn serialize_i16(self, v: i16) -> Result<(), Self::Error> {
        self.write_tag(4);
        self.write_bytes(&v.to_le_bytes());
        Ok(())
    }
    fn serialize_i32(self, v: i32) -> Result<(), Self::Error> {
        self.write_tag(5);
        self.write_bytes(&v.to_le_bytes());
        Ok(())
    }
    fn serialize_i64(self, v: i64) -> Result<(), Self::Error> {
        self.write_tag(6);
        self.write_bytes(&v.to_le_bytes());
        Ok(())
    }
    fn serialize_u8(self, v: u8) -> Result<(), Self::Error> {
        self.write_tag(7);
        self.write_bytes(&[v]);
        Ok(())
    }
    fn serialize_u16(self, v: u16) -> Result<(), Self::Error> {
        self.write_tag(8);
        self.write_bytes(&v.to_le_bytes());
        Ok(())
    }
    fn serialize_u32(self, v: u32) -> Result<(), Self::Error> {
        self.write_tag(9);
        self.write_bytes(&v.to_le_bytes());
        Ok(())
    }
    fn serialize_u64(self, v: u64) -> Result<(), Self::Error> {
        self.write_tag(10);
        self.write_bytes(&v.to_le_bytes());
        Ok(())
    }
    fn serialize_f32(self, v: f32) -> Result<(), Self::Error> {
        self.write_tag(11);
        self.write_bytes(&v.to_bits().to_le_bytes());
        Ok(())
    }
    fn serialize_f64(self, v: f64) -> Result<(), Self::Error> {
        self.write_tag(12);
        self.write_bytes(&v.to_bits().to_le_bytes());
        Ok(())
    }
    fn serialize_char(self, v: char) -> Result<(), Self::Error> {
        self.write_tag(13);
        self.write_bytes(&(v as u32).to_le_bytes());
        Ok(())
    }
    fn serialize_str(self, v: &str) -> Result<(), Self::Error> {
        self.write_tag(14);
        self.write_bytes(&(v.len() as u64).to_le_bytes());
        self.write_bytes(v.as_bytes());
        Ok(())
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<(), Self::Error> {
        self.write_tag(15);
        self.write_bytes(&(v.len() as u64).to_le_bytes());
        self.write_bytes(v);
        Ok(())
    }
    fn serialize_none(self) -> Result<(), Self::Error> {
        self.write_tag(16);
        Ok(())
    }
    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<(), Self::Error> {
        self.write_tag(17);
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<(), Self::Error> {
        self.write_tag(18);
        Ok(())
    }
    fn serialize_unit_struct(self, name: &'static str) -> Result<(), Self::Error> {
        self.write_tag(19);
        self.write_bytes(name.as_bytes());
        Ok(())
    }
    fn serialize_unit_variant(self, _name: &'static str, variant_index: u32, _variant: &'static str) -> Result<(), Self::Error> {
        self.write_tag(20);
        self.write_bytes(&variant_index.to_le_bytes());
        Ok(())
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(self, _name: &'static str, value: &T) -> Result<(), Self::Error> {
        self.write_tag(21);
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        variant_index: u32,
        _variant: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        self.write_tag(22);
        self.write_bytes(&variant_index.to_le_bytes());
        value.serialize(self)
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        self.write_tag(23);
        len.hash(&mut self.h2);
        Ok(self)
    }
    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        self.write_tag(24);
        self.write_bytes(&(len as u64).to_le_bytes());
        Ok(self)
    }
    fn serialize_tuple_struct(self, _name: &'static str, len: usize) -> Result<Self::SerializeTupleStruct, Self::Error> {
        self.write_tag(25);
        self.write_bytes(&(len as u64).to_le_bytes());
        Ok(self)
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        variant_index: u32,
        _variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        self.write_tag(26);
        self.write_bytes(&variant_index.to_le_bytes());
        self.write_bytes(&(len as u64).to_le_bytes());
        Ok(self)
    }
    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        self.write_tag(27);
        len.hash(&mut self.h2);
        Ok(self)
    }
    fn serialize_struct(self, _name: &'static str, len: usize) -> Result<Self::SerializeStruct, Self::Error> {
        self.write_tag(28);
        self.write_bytes(&(len as u64).to_le_bytes());
        Ok(self)
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        variant_index: u32,
        _variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        self.write_tag(29);
        self.write_bytes(&variant_index.to_le_bytes());
        self.write_bytes(&(len as u64).to_le_bytes());
        Ok(self)
    }
}

impl serde::ser::SerializeSeq for &mut DualFnvHasher {
    type Ok = ();
    type Error = HashSerError;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }
    fn end(self) -> Result<(), Self::Error> {
        self.write_tag(0xFE);
        Ok(())
    }
}

impl serde::ser::SerializeTuple for &mut DualFnvHasher {
    type Ok = ();
    type Error = HashSerError;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }
    fn end(self) -> Result<(), Self::Error> {
        self.write_tag(0xFD);
        Ok(())
    }
}

impl serde::ser::SerializeTupleStruct for &mut DualFnvHasher {
    type Ok = ();
    type Error = HashSerError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }
    fn end(self) -> Result<(), Self::Error> {
        self.write_tag(0xFC);
        Ok(())
    }
}

impl serde::ser::SerializeTupleVariant for &mut DualFnvHasher {
    type Ok = ();
    type Error = HashSerError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }
    fn end(self) -> Result<(), Self::Error> {
        self.write_tag(0xFB);
        Ok(())
    }
}

impl serde::ser::SerializeMap for &mut DualFnvHasher {
    type Ok = ();
    type Error = HashSerError;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), Self::Error> {
        key.serialize(&mut **self)
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }
    fn end(self) -> Result<(), Self::Error> {
        self.write_tag(0xFA);
        Ok(())
    }
}

impl serde::ser::SerializeStruct for &mut DualFnvHasher {
    type Ok = ();
    type Error = HashSerError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, _key: &'static str, value: &T) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }
    fn end(self) -> Result<(), Self::Error> {
        self.write_tag(0xF9);
        Ok(())
    }
}

impl serde::ser::SerializeStructVariant for &mut DualFnvHasher {
    type Ok = ();
    type Error = HashSerError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, _key: &'static str, value: &T) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }
    fn end(self) -> Result<(), Self::Error> {
        self.write_tag(0xF8);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AxisLinkGroup, AxisSlot, Cell, DataSheet, GraphKind, GraphSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable,
    };

    use super::{linked_domain_cache_stats_for_test, reset_linked_domain_cache_for_test};

    #[test]
    fn cb_1702_linked_axis_domain_cache_avoids_quadratic_recompiles_and_invalidates_on_edit() {
        reset_linked_domain_cache_for_test();
        let mut doc = ProjectDocument::default();
        let mut members = Vec::new();
        for idx in 0..8_usize {
            let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy");
            for r in 0..3 {
                xy.x_cells[r][0] = Cell::number((r + 1) as f64);
                xy.data_sets[0].cells[r][0] = Cell::number(((idx + 1) * (r + 1)) as f64);
            }
            let ds_id = SheetId::new(format!("ds-{idx}"));
            let ds = DataSheet::new(ds_id.clone(), format!("D{idx}"), TableArchetype::Xy(xy)).expect("ds");
            doc.add_data_sheet(ds.clone()).expect("add ds");
            let gs_id = SheetId::new(format!("gs-{idx}"));
            let mut gs = GraphSheet::new_uninitialized_for_data(gs_id.clone(), &ds).expect("gs");
            gs.spec.kind = GraphKind::Xy;
            doc.add_graph_sheet(gs).expect("add gs");
            members.push(gs_id);
        }
        doc.axis_link_groups.push(AxisLinkGroup {
            id: String::from("link-y"),
            name: String::from("Linked Y"),
            axis_slot: AxisSlot::Y,
            members: members.clone(),
            manual_limits: None,
        });

        let mut max_hi = 0.0_f64;
        for gs in &doc.graph_sheets {
            let sc = crate::compile_graph(gs, &doc).expect("compile linked");
            let (_, hi) = sc.resolved_y_domain.expect("y domain");
            max_hi = hi;
        }
        let (hits, misses) = linked_domain_cache_stats_for_test();
        assert_eq!(misses, 8, "CB-1702: 8 linked graphs must compute each member domain once, not quadratically (hits={hits}, misses={misses})");
        assert!(hits >= 56, "CB-1702: subsequent graphs must reuse cached member domains (hits={hits}, misses={misses})");
        assert!(max_hi >= 24.0);

        // Edit one member's data and confirm cache invalidates immediately.
        if let TableArchetype::Xy(ref mut xy) = doc.data_sheets[0].archetype {
            xy.data_sets[0].cells[2][0] = Cell::number(500.0);
        }
        let sc_after = crate::compile_graph(&doc.graph_sheets[7], &doc).expect("compile after edit");
        let (_, hi_after) = sc_after.resolved_y_domain.expect("y domain after edit");
        assert!(hi_after >= 500.0, "CB-1702: cache must invalidate on data edit (got hi={hi_after})");
    }
}
