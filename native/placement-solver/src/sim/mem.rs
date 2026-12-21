//! unit.mem / battle.mem: the JS kits' free-form per-unit state. A string-keyed map like serde_json's preserve_order
//! Map (same insertion order, `remove` = swap_remove), but hashed with FxHasher instead of SipHash — the hot kits look
//! keys up every tick.
use indexmap::IndexMap;
use serde_json::Value;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Mem(IndexMap<String, Value, super::hooks::FxBuild>);

impl Mem {
    #[inline] pub fn new() -> Self { Mem(IndexMap::default()) }
    #[inline] pub fn get(&self, k: &str) -> Option<&Value> { self.0.get(k) }
    #[inline] pub fn get_mut(&mut self, k: &str) -> Option<&mut Value> { self.0.get_mut(k) }
    #[inline] pub fn contains_key(&self, k: &str) -> bool { self.0.contains_key(k) }
    #[inline] pub fn insert(&mut self, k: String, v: Value) -> Option<Value> { self.0.insert(k, v) }
    /// serde_json Map::remove with preserve_order is swap_remove
    #[inline] pub fn remove(&mut self, k: &str) -> Option<Value> { self.0.swap_remove(k) }
    #[inline] pub fn entry<S: Into<String>>(&mut self, k: S) -> indexmap::map::Entry<'_, String, Value> { self.0.entry(k.into()) }
    #[inline] pub fn len(&self) -> usize { self.0.len() }
    #[inline] pub fn is_empty(&self) -> bool { self.0.is_empty() }
    pub fn iter(&self) -> indexmap::map::Iter<'_, String, Value> { self.0.iter() }
    pub fn keys(&self) -> indexmap::map::Keys<'_, String, Value> { self.0.keys() }
}
