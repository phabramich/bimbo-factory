use std::collections::BTreeMap;

use bimbo_schema::EntityId;
use uuid::Uuid;

pub trait IdGenerator {
    fn next_id(&mut self, prefix: &str) -> EntityId;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UuidIdGenerator;

impl UuidIdGenerator {
    pub fn new() -> Self {
        Self
    }
}

impl IdGenerator for UuidIdGenerator {
    fn next_id(&mut self, prefix: &str) -> EntityId {
        format!("{prefix}:{}", Uuid::new_v4())
    }
}

#[derive(Clone, Debug, Default)]
pub struct SequentialIdGenerator {
    counters: BTreeMap<String, u64>,
}

impl SequentialIdGenerator {
    pub fn new() -> Self {
        Self::default()
    }
}

impl IdGenerator for SequentialIdGenerator {
    fn next_id(&mut self, prefix: &str) -> EntityId {
        let entry = self.counters.entry(prefix.to_owned()).or_insert(0);
        *entry = entry.saturating_add(1);
        format!("{prefix}:{}", *entry)
    }
}
