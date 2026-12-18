use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use bimbo_schema::EntityId;
use factory_gates::TepDiff;
use factory_vcs::SemanticDiff;

use crate::schedules::RoomChange;
use crate::state::MrEvalContext;

pub const REVIEW_SNAPSHOT_CACHE_CAPACITY: usize = 8;
pub const BMBP_CACHE_MAX_ENTRIES: usize = 32;
pub const BMBP_CACHE_MAX_BYTES: usize = 96 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReviewSnapshotKey {
    pub repo_id: String,
    pub mr_number: u64,
    pub base_commit: String,
    pub head_commit: String,
    pub draft_revision: Option<u64>,
    pub preview: bool,
}

#[derive(Clone, Debug)]
pub struct CachedReviewSnapshot {
    pub ctx: MrEvalContext,
    pub diff: Arc<SemanticDiff>,
    pub compact_diff: Arc<SemanticDiff>,
    pub changed_ids: Arc<BTreeSet<EntityId>>,
    pub dependent_ids: Arc<BTreeSet<EntityId>>,
    pub affected_ids: Arc<BTreeSet<EntityId>>,
    pub tep_diff: Arc<TepDiff>,
    pub room_changes: Arc<Vec<RoomChange>>,
}

#[derive(Debug)]
pub struct ReviewSnapshotCache {
    capacity: usize,
    entries: Mutex<VecDeque<(ReviewSnapshotKey, Arc<CachedReviewSnapshot>)>>,
}

impl Default for ReviewSnapshotCache {
    fn default() -> Self {
        Self::new(REVIEW_SNAPSHOT_CACHE_CAPACITY)
    }
}

impl ReviewSnapshotCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: Mutex::new(VecDeque::with_capacity(capacity)),
        }
    }

    fn lock_entries(
        &self,
    ) -> MutexGuard<'_, VecDeque<(ReviewSnapshotKey, Arc<CachedReviewSnapshot>)>> {
        match self.entries.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub fn get(&self, key: &ReviewSnapshotKey) -> Option<Arc<CachedReviewSnapshot>> {
        let mut entries = self.lock_entries();
        let pos = entries.iter().position(|(k, _)| k == key)?;
        if pos + 1 == entries.len() {
            return entries.back().map(|(_, val)| Arc::clone(val));
        }
        let entry = entries.remove(pos)?;
        let val = Arc::clone(&entry.1);
        entries.push_back(entry);
        Some(val)
    }

    pub fn insert(&self, key: ReviewSnapshotKey, snapshot: Arc<CachedReviewSnapshot>) {
        if self.capacity == 0 {
            return;
        }
        let mut entries = self.lock_entries();
        if let Some(pos) = entries.iter().position(|(k, _)| k == &key) {
            entries.remove(pos);
        } else if entries.len() >= self.capacity {
            entries.pop_front();
        }
        entries.push_back((key, snapshot));
    }

    pub fn invalidate_mr(&self, repo_id: &str, mr_number: u64) {
        self.lock_entries()
            .retain(|(k, _)| !(k.repo_id == repo_id && k.mr_number == mr_number));
    }

    pub fn invalidate_repo(&self, repo_id: &str) {
        self.lock_entries().retain(|(k, _)| k.repo_id != repo_id);
    }

    pub fn clear(&self) {
        self.lock_entries().clear();
    }

    pub fn len(&self) -> usize {
        self.lock_entries().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
