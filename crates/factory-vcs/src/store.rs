use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use bimbo_engine::{canonical_json_bytes, sha256_hex};
use bimbo_schema::{
    validate_entity_id, validate_model, BimboModel, ComponentCategory, Entity, EntityId,
    HostingMode,
};
use rusqlite::{
    params, params_from_iter, Connection, OptionalExtension, Transaction, TransactionBehavior,
};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::diff::{canonical_entity_hash, canonical_tree_hash};
use crate::error::VcsError;
use crate::model::{
    ActorType, ArtifactKind, AssetBlobRecord, AssetRecord, BranchRecord, BuildArtifactRecord,
    CommitRecord, FamilyKind, FamilyParamDef, FamilyRecord, GateResult, GateRunRecord, GateStatus,
    MergeRequestRecord, MergeRequestStatus, NewBotThread, OpeningTaskRecord, OpeningTaskStatus,
    RepoPipelineRun, RepoRecord, RepoSummary, ReviewAnchor, ReviewComment, ReviewSeverity,
    ReviewSource, ReviewThreadRecord, StandardsConfig, ThreadStatus,
};

const SCHEMA_VERSION: i32 = 4;
const MODEL_CACHE_CAPACITY: usize = 16;
const BLOB_BATCH_CHUNK_SIZE: usize = 500;

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS repo (
  id TEXT PRIMARY KEY,
  slug TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  description TEXT NOT NULL,
  default_branch TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS entity_blob (
  sha256 TEXT PRIMARY KEY,
  entity_type TEXT NOT NULL,
  data_json TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS commit_obj (
  hash TEXT PRIMARY KEY,
  repo_id TEXT NOT NULL REFERENCES repo(id) ON DELETE CASCADE,
  parents_json TEXT NOT NULL,
  tree_hash TEXT NOT NULL,
  tree_json TEXT NOT NULL,
  roots_json TEXT NOT NULL,
  format TEXT NOT NULL,
  version TEXT NOT NULL,
  author TEXT NOT NULL,
  actor_type TEXT NOT NULL,
  message TEXT NOT NULL,
  intent_summary TEXT,
  entity_count INTEGER NOT NULL,
  created_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_commit_repo_created ON commit_obj(repo_id, created_at_ms DESC);

CREATE TABLE IF NOT EXISTS branch (
  repo_id TEXT NOT NULL REFERENCES repo(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  head_commit TEXT NOT NULL REFERENCES commit_obj(hash),
  workspace_doc_id TEXT NOT NULL UNIQUE,
  protected INTEGER NOT NULL,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  PRIMARY KEY (repo_id, name)
);

CREATE TABLE IF NOT EXISTS repo_standards (
  repo_id TEXT PRIMARY KEY REFERENCES repo(id) ON DELETE CASCADE,
  config_json TEXT NOT NULL,
  updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS merge_request (
  id TEXT PRIMARY KEY,
  repo_id TEXT NOT NULL REFERENCES repo(id) ON DELETE CASCADE,
  number INTEGER NOT NULL,
  title TEXT NOT NULL,
  description TEXT NOT NULL,
  source_branch TEXT NOT NULL,
  target_branch TEXT NOT NULL,
  base_commit TEXT NOT NULL,
  head_commit TEXT NOT NULL,
  status TEXT NOT NULL,
  author TEXT NOT NULL,
  merge_commit TEXT,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  UNIQUE(repo_id, number)
);
CREATE INDEX IF NOT EXISTS idx_mr_repo_status ON merge_request(repo_id, status, number DESC);

CREATE TABLE IF NOT EXISTS gate_run (
  id TEXT PRIMARY KEY,
  mr_id TEXT NOT NULL REFERENCES merge_request(id) ON DELETE CASCADE,
  base_commit TEXT NOT NULL,
  head_commit TEXT NOT NULL,
  overall_status TEXT NOT NULL,
  gates_json TEXT NOT NULL,
  tep_diff_json TEXT NOT NULL,
  delta_clashes_json TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_gate_mr_created ON gate_run(mr_id, created_at_ms DESC);

CREATE TABLE IF NOT EXISTS review_thread (
  id TEXT PRIMARY KEY,
  mr_id TEXT NOT NULL REFERENCES merge_request(id) ON DELETE CASCADE,
  source TEXT NOT NULL,
  severity TEXT NOT NULL,
  status TEXT NOT NULL,
  title TEXT NOT NULL,
  rule_code TEXT,
  bot_key TEXT,
  anchor_json TEXT NOT NULL,
  suggested_intent_json TEXT,
  suggested_fix_label TEXT,
  applied_commit TEXT,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_thread_mr ON review_thread(mr_id, created_at_ms ASC);

CREATE TABLE IF NOT EXISTS review_comment (
  id TEXT PRIMARY KEY,
  thread_id TEXT NOT NULL REFERENCES review_thread(id) ON DELETE CASCADE,
  author TEXT NOT NULL,
  actor_type TEXT NOT NULL,
  body TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_comment_thread ON review_comment(thread_id, created_at_ms ASC);

CREATE TABLE IF NOT EXISTS artifact_blob (
  sha256 TEXT PRIMARY KEY,
  size_bytes INTEGER NOT NULL,
  data_blob BLOB NOT NULL,
  created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS build_artifact (
  id TEXT PRIMARY KEY,
  repo_id TEXT NOT NULL REFERENCES repo(id) ON DELETE CASCADE,
  commit_hash TEXT NOT NULL,
  branch_name TEXT,
  mr_number INTEGER,
  gate_run_id TEXT,
  kind TEXT NOT NULL,
  label TEXT NOT NULL,
  filename TEXT NOT NULL,
  content_type TEXT NOT NULL,
  sha256 TEXT NOT NULL REFERENCES artifact_blob(sha256),
  size_bytes INTEGER NOT NULL,
  created_by TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_artifact_repo_created
  ON build_artifact(repo_id, created_at_ms DESC);
CREATE INDEX IF NOT EXISTS idx_artifact_gate
  ON build_artifact(gate_run_id, kind);

CREATE TABLE IF NOT EXISTS factory_asset (
  sha256 TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  description TEXT NOT NULL,
  format TEXT NOT NULL,
  content_type TEXT NOT NULL,
  size_bytes INTEGER NOT NULL,
  tags_json TEXT NOT NULL,
  data_blob BLOB NOT NULL,
  created_by TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_factory_asset_created
  ON factory_asset(created_at_ms DESC);

CREATE TABLE IF NOT EXISTS family_library (
  id TEXT PRIMARY KEY,
  slug TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  description TEXT NOT NULL,
  category_json TEXT NOT NULL,
  hosting_json TEXT NOT NULL,
  kind TEXT NOT NULL,
  version TEXT NOT NULL,
  ifc_class_hint TEXT,
  tags_json TEXT NOT NULL,
  asset_sha256 TEXT,
  params_schema_json TEXT NOT NULL,
  definition_json TEXT NOT NULL,
  created_by TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_family_slug ON family_library(slug);
CREATE TABLE IF NOT EXISTS family_history (
  family_id TEXT NOT NULL REFERENCES family_library(id),
  version TEXT NOT NULL,
  record_json TEXT NOT NULL,
  PRIMARY KEY (family_id, version)
);
CREATE TABLE IF NOT EXISTS opening_task (
  id TEXT PRIMARY KEY,
  repo_id TEXT NOT NULL REFERENCES repo(id) ON DELETE CASCADE,
  mr_number INTEGER NOT NULL,
  mep_entity_id TEXT NOT NULL,
  host_entity_id TEXT NOT NULL,
  host_kind TEXT NOT NULL,
  storey_id TEXT,
  point_x REAL NOT NULL,
  point_y REAL NOT NULL,
  point_z REAL NOT NULL,
  width_m REAL NOT NULL,
  height_m REAL NOT NULL,
  margin_m REAL NOT NULL,
  status TEXT NOT NULL,
  created_by TEXT NOT NULL,
  decided_by TEXT,
  comment TEXT,
  applied_opening_id TEXT,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  UNIQUE(repo_id, mr_number, mep_entity_id, host_entity_id)
);
CREATE INDEX IF NOT EXISTS idx_opening_task_mr ON opening_task(repo_id, mr_number, status);
"#;

pub fn now_ms() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(dur) => i64::try_from(dur.as_millis()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}

pub fn validate_slug(slug: &str) -> Result<String, VcsError> {
    let trimmed = slug.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(VcsError::InvalidArgument(
            "repo slug must be 1..=64 ASCII characters".to_owned(),
        ));
    }
    let valid = trimmed.bytes().enumerate().all(|(i, b)| match b {
        b'a'..=b'z' | b'0'..=b'9' => true,
        b'-' | b'_' => i > 0,
        _ => false,
    });
    if !valid {
        return Err(VcsError::InvalidArgument(format!(
            "invalid repo slug '{trimmed}': expected lowercase [a-z0-9][a-z0-9_-]*"
        )));
    }
    Ok(trimmed.to_owned())
}

pub fn validate_branch_name(name: &str) -> Result<String, VcsError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 96 {
        return Err(VcsError::InvalidArgument(
            "branch name must be 1..=96 characters".to_owned(),
        ));
    }
    if trimmed.starts_with('/')
        || trimmed.ends_with('/')
        || trimmed.contains("//")
        || trimmed.contains("..")
    {
        return Err(VcsError::InvalidArgument(format!(
            "invalid branch name '{trimmed}'"
        )));
    }
    let valid = trimmed.bytes().all(|b| {
        matches!(
            b,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'/' | b'.'
        )
    });
    if !valid {
        return Err(VcsError::InvalidArgument(format!(
            "invalid branch name '{trimmed}': allowed [A-Za-z0-9._/-]"
        )));
    }
    Ok(trimmed.to_owned())
}

pub fn workspace_doc_id(repo_slug: &str, branch_name: &str) -> String {
    let mut sanitized = String::with_capacity(branch_name.len());
    for ch in branch_name.chars() {
        match ch {
            'A'..='Z' | 'a'..='z' | '0'..='9' | ':' | '_' | '-' => sanitized.push(ch),
            '/' => sanitized.push_str("__"),
            _ => sanitized.push('_'),
        }
    }
    let candidate = format!("ws:{repo_slug}:{sanitized}");
    if candidate.len() <= 128 && validate_entity_id(&candidate) {
        return candidate;
    }
    let digest = sha256_hex(format!("{repo_slug}:{branch_name}").as_bytes());
    let short_hash = &digest[..12];
    let prefix = format!("ws:{repo_slug}:");
    let max_body = 128usize.saturating_sub(prefix.len() + 1 + short_hash.len());
    let truncated: String = sanitized.chars().take(max_body).collect();
    format!("{prefix}{truncated}-{short_hash}")
}

/// An in-memory file ready for publication as part of a single build.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildFile {
    id: String,
    kind: ArtifactKind,
    label: String,
    filename: String,
    content_type: String,
    sha256: String,
    size_bytes: usize,
    #[serde(skip)]
    data: Vec<u8>,
}

impl BuildFile {
    pub fn new(
        kind: ArtifactKind,
        label: impl Into<String>,
        filename: impl Into<String>,
        content_type: impl Into<String>,
        data: Vec<u8>,
    ) -> Self {
        Self {
            id: format!("art:{}", Uuid::new_v4()),
            kind,
            label: label.into(),
            filename: filename.into(),
            content_type: content_type.into(),
            sha256: sha256_hex(&data),
            size_bytes: data.len(),
            data,
        }
    }
}

struct ModelLruCache {
    capacity: usize,
    entries: VecDeque<((String, String), Arc<BimboModel>)>,
}

impl ModelLruCache {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: VecDeque::with_capacity(capacity),
        }
    }

    fn get(&mut self, repo_id: &str, commit_hash: &str) -> Option<Arc<BimboModel>> {
        let pos = self
            .entries
            .iter()
            .position(|((r, c), _)| r == repo_id && c == commit_hash)?;
        if pos + 1 == self.entries.len() {
            return self.entries.back().map(|(_, model)| Arc::clone(model));
        }
        let entry = self.entries.remove(pos)?;
        let model = Arc::clone(&entry.1);
        self.entries.push_back(entry);
        Some(model)
    }

    fn insert(&mut self, key: (String, String), model: Arc<BimboModel>) {
        if self.capacity == 0 {
            return;
        }
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == key) {
            self.entries.remove(pos);
        } else if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back((key, model));
    }

    fn remove_repo(&mut self, repo_id: &str) {
        self.entries.retain(|((r, _), _)| r != repo_id);
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

pub struct VcsStore {
    conn: Connection,
    model_cache: Mutex<ModelLruCache>,
}

impl VcsStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, VcsError> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| VcsError::Storage(e.to_string()))?;
            }
        }
        let conn = Connection::open(path_ref)?;
        Self::init_connection(conn)
    }

    pub fn open_in_memory() -> Result<Self, VcsError> {
        let conn = Connection::open_in_memory()?;
        Self::init_connection(conn)
    }

    fn init_connection(conn: Connection) -> Result<Self, VcsError> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 5000;",
        )?;

        let user_version: i32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if !(0..=SCHEMA_VERSION).contains(&user_version) {
            return Err(VcsError::Storage(format!(
                "unsupported VCS SQLite schema version: {user_version}"
            )));
        }

        conn.execute_batch(SCHEMA_SQL)?;
        if user_version < SCHEMA_VERSION {
            conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
        }

        Ok(Self {
            conn,
            model_cache: Mutex::new(ModelLruCache::new(MODEL_CACHE_CAPACITY)),
        })
    }

    fn lock_model_cache(&self) -> MutexGuard<'_, ModelLruCache> {
        match self.model_cache.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub fn clear_model_cache(&self) {
        self.lock_model_cache().clear();
    }

    pub fn list_repos(&self) -> Result<Vec<RepoSummary>, VcsError> {
        let mut stmt = self.conn.prepare(
            "SELECT r.id, r.slug, r.name, r.description, r.default_branch, r.created_at_ms, r.updated_at_ms,
                    (SELECT COUNT(*) FROM branch b WHERE b.repo_id = r.id),
                    (SELECT COUNT(*) FROM commit_obj c WHERE c.repo_id = r.id),
                    (SELECT COUNT(*) FROM merge_request m WHERE m.repo_id = r.id AND m.status = 'open')
             FROM repo r
             ORDER BY r.created_at_ms DESC, r.slug ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(RepoSummary {
                id: row.get(0)?,
                slug: row.get(1)?,
                name: row.get(2)?,
                description: row.get(3)?,
                default_branch: row.get(4)?,
                branch_count: usize::try_from(row.get::<_, i64>(7)?).unwrap_or(0),
                commit_count: usize::try_from(row.get::<_, i64>(8)?).unwrap_or(0),
                open_mr_count: usize::try_from(row.get::<_, i64>(9)?).unwrap_or(0),
                created_at_ms: row.get(5)?,
                updated_at_ms: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_repo_by_slug(&self, slug: &str) -> Result<RepoRecord, VcsError> {
        let record: Option<RepoRecord> = self
            .conn
            .query_row(
                "SELECT id, slug, name, description, default_branch, created_at_ms, updated_at_ms
                 FROM repo WHERE slug = ?1",
                params![slug],
                |row| {
                    Ok(RepoRecord {
                        id: row.get(0)?,
                        slug: row.get(1)?,
                        name: row.get(2)?,
                        description: row.get(3)?,
                        default_branch: row.get(4)?,
                        created_at_ms: row.get(5)?,
                        updated_at_ms: row.get(6)?,
                    })
                },
            )
            .optional()?;
        record.ok_or_else(|| VcsError::NotFound(format!("repository '{slug}' not found")))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_repo(
        &mut self,
        slug: &str,
        name: &str,
        description: &str,
        initial_model: &BimboModel,
        author: &str,
        actor_type: ActorType,
        initial_message: Option<&str>,
    ) -> Result<(RepoRecord, BranchRecord, CommitRecord), VcsError> {
        let slug = validate_slug(slug)?;
        let clean_name = name.trim();
        if clean_name.is_empty() || clean_name.chars().count() > 256 {
            return Err(VcsError::InvalidArgument(
                "repository name must be 1..=256 characters".to_owned(),
            ));
        }
        if let Err(errors) = validate_model(initial_model) {
            return Err(VcsError::Validation(errors));
        }

        let exists: Option<i64> = self
            .conn
            .query_row("SELECT 1 FROM repo WHERE slug = ?1", params![slug], |row| {
                row.get(0)
            })
            .optional()?;
        if exists.is_some() {
            return Err(VcsError::AlreadyExists(format!(
                "repository '{slug}' already exists"
            )));
        }

        let ts = now_ms();
        let repo_id = format!("repo:{}", Uuid::new_v4());
        let default_branch = "main".to_owned();
        let ws_doc = workspace_doc_id(&slug, &default_branch);
        let msg = initial_message
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .unwrap_or("Initial commit")
            .to_owned();

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        tx.execute(
            "INSERT INTO repo (id, slug, name, description, default_branch, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![repo_id, slug, clean_name, description.trim(), default_branch, ts, ts],
        )?;

        let standards_json = serde_json::to_string(&StandardsConfig::default())?;
        tx.execute(
            "INSERT INTO repo_standards (repo_id, config_json, updated_at_ms) VALUES (?1, ?2, ?3)",
            params![repo_id, standards_json, ts],
        )?;

        let commit = write_commit_in_tx(
            &tx,
            &repo_id,
            Vec::new(),
            initial_model,
            author,
            actor_type,
            &msg,
            None,
            ts,
        )?;

        tx.execute(
            "INSERT INTO branch (repo_id, name, head_commit, workspace_doc_id, protected, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6)",
            params![repo_id, default_branch, commit.hash, ws_doc, ts, ts],
        )?;

        tx.commit()?;

        let repo = RepoRecord {
            id: repo_id.clone(),
            slug,
            name: clean_name.to_owned(),
            description: description.trim().to_owned(),
            default_branch: default_branch.clone(),
            created_at_ms: ts,
            updated_at_ms: ts,
        };
        let branch = BranchRecord {
            repo_id,
            name: default_branch,
            head_commit: commit.hash.clone(),
            workspace_doc_id: ws_doc,
            protected: true,
            created_at_ms: ts,
            updated_at_ms: ts,
        };
        Ok((repo, branch, commit))
    }

    pub fn delete_repo_by_slug(&mut self, slug: &str) -> Result<Vec<String>, VcsError> {
        let repo = self.get_repo_by_slug(slug)?;
        let branches = self.list_branches(&repo.id)?;
        let ws_ids: Vec<String> = branches.into_iter().map(|b| b.workspace_doc_id).collect();
        self.conn
            .execute("DELETE FROM repo WHERE id = ?1", params![repo.id])?;
        self.lock_model_cache().remove_repo(&repo.id);
        Ok(ws_ids)
    }

    pub fn get_standards(&self, repo_id: &str) -> Result<StandardsConfig, VcsError> {
        let json_opt: Option<String> = self
            .conn
            .query_row(
                "SELECT config_json FROM repo_standards WHERE repo_id = ?1",
                params![repo_id],
                |row| row.get(0),
            )
            .optional()?;
        match json_opt {
            Some(raw) => Ok(serde_json::from_str(&raw)?),
            None => Ok(StandardsConfig::default()),
        }
    }

    pub fn put_standards(
        &mut self,
        repo_id: &str,
        config: &StandardsConfig,
    ) -> Result<StandardsConfig, VcsError> {
        if !config.min_storey_height_m.is_finite()
            || !config.max_storey_height_m.is_finite()
            || !config.min_corridor_width_m.is_finite()
            || config.min_storey_height_m <= 0.0
            || config.max_storey_height_m < config.min_storey_height_m
            || config.min_corridor_width_m <= 0.0
        {
            return Err(VcsError::InvalidArgument(
                "invalid storey height or corridor width bounds in standards".to_owned(),
            ));
        }
        let n = &config.norms.config;
        let solar = &n.insolation;
        let k = &n.keo;
        let f = &n.fire;
        let p = &n.parking;
        if [
            config.clearance_m,
            config.worsening_clash_threshold_m,
            k.working_plane_height_m,
        ]
        .iter()
        .any(|v| !v.is_finite() || *v < 0.)
            || [
                k.min_residential_pct,
                k.min_office_pct,
                f.max_dead_end_egress_m,
                f.max_two_way_egress_m,
                f.min_corridor_width_m,
                f.min_egress_door_width_m,
                f.min_habitable_door_width_m,
                f.min_stair_width_m,
                p.min_headroom_m,
                p.max_ramp_slope,
                p.min_ramp_width_m,
                p.min_stall_width_m,
                p.min_stall_length_m,
            ]
            .iter()
            .any(|v| !v.is_finite() || *v <= 0.)
            || !(0.0..=1.0).contains(&k.glazing_transmittance)
            || !(0.05..=0.85).contains(&k.avg_reflectance)
            || !(2..=16).contains(&k.grid_samples)
            || solar
                .latitude_deg
                .is_some_and(|v| !(-90.0..=90.0).contains(&v))
            || solar
                .longitude_deg
                .is_some_and(|v| !(-180.0..=180.0).contains(&v))
            || solar.true_north_rad.is_some_and(|v| !v.is_finite())
            || solar
                .date_day_of_year
                .is_some_and(|v| !(1..=366).contains(&v))
            || !(1..=60).contains(&solar.step_minutes)
            || solar.edge_exclusion_minutes >= 720
            || !(0.0..90.0).contains(&solar.min_sun_altitude_deg)
            || !(0.0..90.0).contains(&solar.grazing_angle_deg)
        {
            return Err(VcsError::InvalidArgument(
                "Invalid building code or clash detection settings.".into(),
            ));
        }
        for (func, min_area) in &config.min_area_by_function {
            if !min_area.is_finite() || *min_area < 0.0 {
                return Err(VcsError::InvalidArgument(format!(
                    "invalid minArea for function '{func}'"
                )));
            }
        }
        let ts = now_ms();
        let json_str = serde_json::to_string(config)?;
        self.conn.execute(
            "INSERT INTO repo_standards (repo_id, config_json, updated_at_ms)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(repo_id) DO UPDATE SET config_json = excluded.config_json, updated_at_ms = excluded.updated_at_ms",
            params![repo_id, json_str, ts],
        )?;
        Ok(config.clone())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn commit_model(
        &mut self,
        repo_id: &str,
        parents: Vec<String>,
        model: &BimboModel,
        author: &str,
        actor_type: ActorType,
        message: &str,
        intent_summary: Option<&str>,
    ) -> Result<CommitRecord, VcsError> {
        self.write_commit(
            repo_id,
            parents,
            model,
            author,
            actor_type,
            message,
            intent_summary,
            None,
            &[],
        )
    }

    /// Publish the snapshot and advance the reviewed branch (and MR, if any)
    /// together. A failed comparison rolls back the commit and its blobs.
    #[allow(clippy::too_many_arguments)]
    pub fn commit_to_branch(
        &mut self,
        branch: &BranchRecord,
        merge: Option<&MergeRequestRecord>,
        model: &BimboModel,
        author: &str,
        actor_type: ActorType,
        message: &str,
        intent_summary: Option<&str>,
    ) -> Result<CommitRecord, VcsError> {
        let mut parents = vec![branch.head_commit.clone()];
        if let Some(mr) = merge {
            if mr.repo_id != branch.repo_id
                || mr.target_branch != branch.name
                || mr.base_commit != branch.head_commit
            {
                return Err(VcsError::MergeBlocked(
                    "The target branch has changed.".into(),
                ));
            }
            parents.push(mr.head_commit.clone());
        } else if branch.protected {
            return Err(VcsError::ProtectedBranch(branch.name.clone()));
        }
        self.write_commit(
            &branch.repo_id,
            parents,
            model,
            author,
            actor_type,
            message,
            intent_summary,
            Some((branch, merge)),
            &[],
        )
    }

    pub fn commit_sync(
        &mut self,
        branch: &BranchRecord,
        target: &BranchRecord,
        model: &BimboModel,
        author: &str,
    ) -> Result<CommitRecord, VcsError> {
        if branch.protected {
            return Err(VcsError::ProtectedBranch(branch.name.clone()));
        }
        if branch.repo_id != target.repo_id {
            return Err(VcsError::InvalidArgument("Different repositories".into()));
        }
        self.write_commit(
            &branch.repo_id,
            vec![branch.head_commit.clone(), target.head_commit.clone()],
            model,
            author,
            ActorType::Human,
            &format!("chore(sync): merge {} into {}", target.name, branch.name),
            Some("ThreeWayMerge"),
            Some((branch, None)),
            &[],
        )
    }

    pub fn commit_openings(
        &mut self,
        branch: &BranchRecord,
        model: &BimboModel,
        author: &str,
        number: u64,
        pairs: &[(String, String)],
    ) -> Result<CommitRecord, VcsError> {
        if branch.protected {
            return Err(VcsError::ProtectedBranch(branch.name.clone()));
        }
        self.write_commit(
            &branch.repo_id,
            vec![branch.head_commit.clone()],
            model,
            author,
            ActorType::Human,
            &format!(
                "feat(openings): cut {} approved openings for MR !{number}",
                pairs.len()
            ),
            Some("CreateOpening(Void)"),
            Some((branch, None)),
            pairs,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn write_commit(
        &mut self,
        repo_id: &str,
        parents: Vec<String>,
        model: &BimboModel,
        author: &str,
        actor_type: ActorType,
        message: &str,
        intent_summary: Option<&str>,
        publish: Option<(&BranchRecord, Option<&MergeRequestRecord>)>,
        applied: &[(String, String)],
    ) -> Result<CommitRecord, VcsError> {
        if let Err(errors) = validate_model(model) {
            return Err(VcsError::Validation(errors));
        }
        let clean_msg = message.trim();
        if clean_msg.is_empty() {
            return Err(VcsError::InvalidArgument(
                "commit message must not be empty".to_owned(),
            ));
        }
        for parent in &parents {
            let _ = self.get_commit(repo_id, parent)?;
        }
        let ts = now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let commit = write_commit_in_tx(
            &tx,
            repo_id,
            parents,
            model,
            author,
            actor_type,
            clean_msg,
            intent_summary,
            ts,
        )?;
        Self::apply_task_statuses(&tx, applied)?;
        if let Some((branch, merge)) = publish {
            let updated = tx.execute(
                "UPDATE branch SET head_commit=?1, updated_at_ms=?2
                 WHERE repo_id=?3 AND name=?4 AND head_commit=?5 AND workspace_doc_id=?6",
                params![
                    commit.hash,
                    ts,
                    repo_id,
                    branch.name,
                    branch.head_commit,
                    branch.workspace_doc_id
                ],
            )?;
            if updated != 1 {
                return Err(VcsError::MergeBlocked(
                    "The branch has changed. Refresh the page.".into(),
                ));
            }
            if let Some(mr) = merge {
                let updated = tx.execute(
                    "UPDATE merge_request SET status='merged', merge_commit=?1, updated_at_ms=?2
                     WHERE repo_id=?3 AND id=?4 AND status='open' AND base_commit=?5 AND head_commit=?6
                       AND target_branch=?7 AND source_branch=?8
                       AND EXISTS (SELECT 1 FROM branch WHERE repo_id=?3 AND name=?8 AND head_commit=?6)",
                    params![commit.hash, ts, repo_id, mr.id, mr.base_commit, mr.head_commit, branch.name, mr.source_branch],
                )?;
                if updated != 1 {
                    return Err(VcsError::MergeBlocked(
                        "The reviewed version of the merge request is out of date.".into(),
                    ));
                }
            }
            // Keep open reviews current in the same transaction, even without CI.
            // A just-merged review keeps its original pair for historical comparison.
            tx.execute(
                "UPDATE merge_request SET
                    head_commit=CASE WHEN source_branch=?1 THEN ?2 ELSE head_commit END,
                    base_commit=CASE WHEN target_branch=?1 THEN ?2 ELSE base_commit END,
                    updated_at_ms=?3
                 WHERE repo_id=?4 AND status='open' AND (source_branch=?1 OR target_branch=?1)",
                params![branch.name, commit.hash, ts, repo_id],
            )?;
        }
        tx.execute(
            "UPDATE repo SET updated_at_ms = ?1 WHERE id = ?2",
            params![ts, repo_id],
        )?;
        tx.commit()?;
        Ok(commit)
    }

    // History walks must not deserialize the entire entity tree for each ancestor.
    pub(crate) fn commit_parents(
        &self,
        repo_id: &str,
        hash: &str,
    ) -> Result<Vec<String>, VcsError> {
        let json: String = self
            .conn
            .query_row(
                "SELECT parents_json FROM commit_obj WHERE repo_id=?1 AND hash=?2",
                params![repo_id, hash],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| VcsError::NotFound(format!("commit '{hash}' not found")))?;
        Ok(serde_json::from_str(&json)?)
    }

    pub fn get_commit(&self, repo_id: &str, hash: &str) -> Result<CommitRecord, VcsError> {
        let rec: Option<CommitRecord> = self
            .conn
            .query_row(
                "SELECT hash, repo_id, parents_json, tree_hash, tree_json, roots_json, format, version,
                        author, actor_type, message, intent_summary, entity_count, created_at_ms
                 FROM commit_obj WHERE repo_id = ?1 AND hash = ?2",
                params![repo_id, hash],
                row_to_commit,
            )
            .optional()?;
        rec.ok_or_else(|| VcsError::NotFound(format!("commit '{hash}' not found")))
    }

    /// Picker data only. Reading tree_json for every candidate multiplies
    /// model size by history length before a user even selects a snapshot.
    pub fn design_refs(&self, repo_id: &str) -> Result<Vec<(String, String)>, VcsError> {
        let mut stmt=self.conn.prepare("SELECT hash, substr(message,1,100) FROM commit_obj WHERE repo_id=?1 ORDER BY created_at_ms DESC, hash")?;
        let rows = stmt.query_map([repo_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn list_commits(
        &self,
        repo_id: &str,
        head_hash: Option<&str>,
        limit: usize,
    ) -> Result<Vec<CommitRecord>, VcsError> {
        let clamped = limit.clamp(1, 500);
        if let Some(start) = head_hash {
            let mut visited = BTreeSet::new();
            let mut commits = Vec::new();
            let mut queue = std::collections::VecDeque::new();
            queue.push_back(start.to_owned());
            while let Some(hash) = queue.pop_front() {
                if !visited.insert(hash.clone()) {
                    continue;
                }
                let commit = self.get_commit(repo_id, &hash)?;
                for p in &commit.parents {
                    if !visited.contains(p) {
                        queue.push_back(p.clone());
                    }
                }
                commits.push(commit);
                if commits.len() >= clamped {
                    break;
                }
            }
            commits.sort_by(|a, b| {
                b.created_at_ms
                    .cmp(&a.created_at_ms)
                    .then_with(|| a.hash.cmp(&b.hash))
            });
            return Ok(commits);
        }

        let mut stmt = self.conn.prepare(
            "SELECT hash, repo_id, parents_json, tree_hash, tree_json, roots_json, format, version,
                    author, actor_type, message, intent_summary, entity_count, created_at_ms
             FROM commit_obj
             WHERE repo_id = ?1
             ORDER BY created_at_ms DESC, hash ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(
            params![repo_id, i64::try_from(clamped).unwrap_or(500)],
            row_to_commit,
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn load_model_arc(
        &self,
        repo_id: &str,
        commit_hash: &str,
    ) -> Result<Arc<BimboModel>, VcsError> {
        if let Some(cached) = self.lock_model_cache().get(repo_id, commit_hash) {
            return Ok(cached);
        }

        let commit = self.get_commit(repo_id, commit_hash)?;
        let unique_hashes: Vec<&str> = commit
            .tree
            .values()
            .map(String::as_str)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        let mut blobs: BTreeMap<String, Arc<Entity>> = BTreeMap::new();
        for chunk in unique_hashes.chunks(BLOB_BATCH_CHUNK_SIZE) {
            let mut sql =
                String::from("SELECT sha256, data_json FROM entity_blob WHERE sha256 IN (");
            for i in 0..chunk.len() {
                if i > 0 {
                    sql.push(',');
                }
                sql.push('?');
            }
            sql.push(')');
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter().copied()), |row| {
                let sha256: String = row.get(0)?;
                let raw_json: String = row.get(1)?;
                Ok((sha256, raw_json))
            })?;
            for row in rows {
                let (sha256, raw_json) = row?;
                let entity: Entity = serde_json::from_str(&raw_json)?;
                blobs.insert(sha256, Arc::new(entity));
            }
        }

        let mut entities = BTreeMap::new();
        for (entity_id, blob_hash) in &commit.tree {
            let entity = blobs.get(blob_hash).ok_or_else(|| {
                VcsError::Storage(format!(
                    "missing entity blob '{blob_hash}' for '{entity_id}'"
                ))
            })?;
            entities.insert(entity_id.clone(), Arc::clone(entity));
        }

        let model = Arc::new(BimboModel {
            format: commit.format,
            version: commit.version,
            revision: 0,
            roots: commit.roots,
            entities,
        });
        self.lock_model_cache().insert(
            (repo_id.to_owned(), commit_hash.to_owned()),
            Arc::clone(&model),
        );
        Ok(model)
    }

    pub fn load_model(&self, repo_id: &str, commit_hash: &str) -> Result<BimboModel, VcsError> {
        let model = self.load_model_arc(repo_id, commit_hash)?;
        Ok((*model).clone())
    }

    pub fn list_branches(&self, repo_id: &str) -> Result<Vec<BranchRecord>, VcsError> {
        let mut stmt = self.conn.prepare(
            "SELECT repo_id, name, head_commit, workspace_doc_id, protected, created_at_ms, updated_at_ms
             FROM branch
             WHERE repo_id = ?1
             ORDER BY protected DESC, name ASC",
        )?;
        let rows = stmt.query_map(params![repo_id], row_to_branch)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_branch(&self, repo_id: &str, name: &str) -> Result<BranchRecord, VcsError> {
        let rec: Option<BranchRecord> = self
            .conn
            .query_row(
                "SELECT repo_id, name, head_commit, workspace_doc_id, protected, created_at_ms, updated_at_ms
                 FROM branch WHERE repo_id = ?1 AND name = ?2",
                params![repo_id, name],
                row_to_branch,
            )
            .optional()?;
        rec.ok_or_else(|| VcsError::NotFound(format!("branch '{name}' not found")))
    }

    pub fn find_branch_by_workspace_doc_id(
        &self,
        doc_id: &str,
    ) -> Result<Option<BranchRecord>, VcsError> {
        self.conn
            .query_row(
                "SELECT repo_id, name, head_commit, workspace_doc_id, protected, created_at_ms, updated_at_ms
                 FROM branch WHERE workspace_doc_id = ?1 LIMIT 1",
                params![doc_id],
                row_to_branch,
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn create_branch(
        &mut self,
        repo: &RepoRecord,
        name: &str,
        from_ref: Option<&str>,
    ) -> Result<BranchRecord, VcsError> {
        let branch_name = validate_branch_name(name)?;
        if self.get_branch(&repo.id, &branch_name).is_ok() {
            return Err(VcsError::AlreadyExists(format!(
                "branch '{branch_name}' already exists"
            )));
        }
        let target_ref = from_ref.unwrap_or(&repo.default_branch);
        let head_commit = self.resolve_ref(&repo.id, target_ref)?;
        let ws_doc = workspace_doc_id(&repo.slug, &branch_name);
        let ts = now_ms();
        self.conn.execute(
            "INSERT INTO branch (repo_id, name, head_commit, workspace_doc_id, protected, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)",
            params![repo.id, branch_name, head_commit, ws_doc, ts, ts],
        )?;
        self.conn.execute(
            "UPDATE repo SET updated_at_ms = ?1 WHERE id = ?2",
            params![ts, repo.id],
        )?;
        Ok(BranchRecord {
            repo_id: repo.id.clone(),
            name: branch_name,
            head_commit,
            workspace_doc_id: ws_doc,
            protected: false,
            created_at_ms: ts,
            updated_at_ms: ts,
        })
    }

    pub fn update_branch_head(
        &mut self,
        repo_id: &str,
        branch_name: &str,
        new_head: &str,
    ) -> Result<BranchRecord, VcsError> {
        let _ = self.get_commit(repo_id, new_head)?;
        let ts = now_ms();
        let affected = self.conn.execute(
            "UPDATE branch SET head_commit = ?1, updated_at_ms = ?2 WHERE repo_id = ?3 AND name = ?4",
            params![new_head, ts, repo_id, branch_name],
        )?;
        if affected == 0 {
            return Err(VcsError::NotFound(format!(
                "branch '{branch_name}' not found"
            )));
        }
        self.conn.execute(
            "UPDATE repo SET updated_at_ms = ?1 WHERE id = ?2",
            params![ts, repo_id],
        )?;
        self.get_branch(repo_id, branch_name)
    }

    pub fn validate_branch_deletion(
        &self,
        repo_id: &str,
        branch_name: &str,
    ) -> Result<BranchRecord, VcsError> {
        let branch = self.get_branch(repo_id, branch_name)?;
        if branch.protected {
            return Err(VcsError::ProtectedBranch(format!(
                "Cannot delete protected branch '{branch_name}'."
            )));
        }
        let open_mrs = self.list_open_mrs_for_branch(repo_id, branch_name)?;
        if !open_mrs.is_empty() {
            return Err(VcsError::InvalidArgument(format!(
                "Cannot delete branch '{branch_name}' with open merge requests ({}).",
                open_mrs.len()
            )));
        }
        Ok(branch)
    }

    pub fn delete_branch(&mut self, repo_id: &str, branch_name: &str) -> Result<String, VcsError> {
        let branch = self.validate_branch_deletion(repo_id, branch_name)?;
        let ts = now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM branch WHERE repo_id = ?1 AND name = ?2",
            params![repo_id, branch_name],
        )?;
        tx.execute(
            "UPDATE repo SET updated_at_ms = ?1 WHERE id = ?2",
            params![ts, repo_id],
        )?;
        tx.commit()?;
        Ok(branch.workspace_doc_id)
    }

    pub fn resolve_ref(&self, repo_id: &str, reference: &str) -> Result<String, VcsError> {
        let trimmed = reference.trim();
        if trimmed.is_empty() {
            return Err(VcsError::InvalidArgument(
                "ref must not be empty".to_owned(),
            ));
        }
        if let Ok(branch) = self.get_branch(repo_id, trimmed) {
            return Ok(branch.head_commit);
        }
        if let Ok(commit) = self.get_commit(repo_id, trimmed) {
            return Ok(commit.hash);
        }
        // Prefix lookup on commit hash (e.g. 8-char short hash).
        if trimmed.len() >= 6 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
            let mut stmt = self.conn.prepare(
                "SELECT hash FROM commit_obj WHERE repo_id = ?1 AND hash LIKE ?2 LIMIT 2",
            )?;
            let pattern = format!("{trimmed}%");
            let matches: Vec<String> = stmt
                .query_map(params![repo_id, pattern], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            if matches.len() == 1 {
                return Ok(matches[0].clone());
            }
            if matches.len() > 1 {
                return Err(VcsError::InvalidArgument(format!(
                    "ambiguous commit prefix '{trimmed}'"
                )));
            }
        }
        Err(VcsError::NotFound(format!(
            "ref '{trimmed}' not found in repository"
        )))
    }

    pub fn create_mr(
        &mut self,
        repo_id: &str,
        title: &str,
        description: &str,
        source_branch: &str,
        target_branch: &str,
        author: &str,
    ) -> Result<MergeRequestRecord, VcsError> {
        let clean_title = title.trim();
        if clean_title.is_empty() {
            return Err(VcsError::InvalidArgument(
                "MR title must not be empty".to_owned(),
            ));
        }
        if source_branch == target_branch {
            return Err(VcsError::InvalidArgument(
                "source and target branches must be different".to_owned(),
            ));
        }
        let source = self.get_branch(repo_id, source_branch)?;
        let target = self.get_branch(repo_id, target_branch)?;
        let dup_num: Option<i64> = self
            .conn
            .query_row(
                "SELECT number FROM merge_request
                 WHERE repo_id = ?1 AND source_branch = ?2 AND target_branch = ?3 AND status = 'open'
                 LIMIT 1",
                params![repo_id, source.name, target.name],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(existing_num) = dup_num {
            return Err(VcsError::AlreadyExists(format!(
                "MR !{existing_num} for '{} -> {}' is already open.",
                source.name, target.name
            )));
        }
        let ts = now_ms();

        let next_num: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(number), 0) + 1 FROM merge_request WHERE repo_id = ?1",
            params![repo_id],
            |row| row.get(0),
        )?;
        let mr_id = format!("mr:{}", Uuid::new_v4());
        let clean_author = normalize_author(author);

        self.conn.execute(
            "INSERT INTO merge_request (
               id, repo_id, number, title, description, source_branch, target_branch,
               base_commit, head_commit, status, author, merge_commit, created_at_ms, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'open', ?10, NULL, ?11, ?12)",
            params![
                mr_id,
                repo_id,
                next_num,
                clean_title,
                description.trim(),
                source.name,
                target.name,
                target.head_commit,
                source.head_commit,
                clean_author,
                ts,
                ts
            ],
        )?;
        self.get_mr_by_number(repo_id, u64::try_from(next_num).unwrap_or(1))
    }

    pub fn list_mrs(&self, repo_id: &str) -> Result<Vec<MergeRequestRecord>, VcsError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, repo_id, number, title, description, source_branch, target_branch,
                    base_commit, head_commit, status, author, merge_commit, created_at_ms, updated_at_ms
             FROM merge_request
             WHERE repo_id = ?1
             ORDER BY number DESC",
        )?;
        let rows = stmt.query_map(params![repo_id], row_to_mr)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_open_mrs_for_branch(
        &self,
        repo_id: &str,
        branch_name: &str,
    ) -> Result<Vec<MergeRequestRecord>, VcsError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, repo_id, number, title, description, source_branch, target_branch,
                    base_commit, head_commit, status, author, merge_commit, created_at_ms, updated_at_ms
             FROM merge_request
             WHERE repo_id = ?1 AND status = 'open' AND (source_branch = ?2 OR target_branch = ?2)
             ORDER BY number DESC",
        )?;
        let rows = stmt.query_map(params![repo_id, branch_name], row_to_mr)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_mr_by_number(
        &self,
        repo_id: &str,
        number: u64,
    ) -> Result<MergeRequestRecord, VcsError> {
        let num_i64 = i64::try_from(number)
            .map_err(|_| VcsError::InvalidArgument("MR number out of range".to_owned()))?;
        let rec: Option<MergeRequestRecord> = self
            .conn
            .query_row(
                "SELECT id, repo_id, number, title, description, source_branch, target_branch,
                        base_commit, head_commit, status, author, merge_commit, created_at_ms, updated_at_ms
                 FROM merge_request WHERE repo_id = ?1 AND number = ?2",
                params![repo_id, num_i64],
                row_to_mr,
            )
            .optional()?;
        rec.ok_or_else(|| VcsError::NotFound(format!("MR !{number} not found")))
    }

    pub fn sync_mr_refs(
        &mut self,
        repo_id: &str,
        mr_id: &str,
        base_commit: &str,
        head_commit: &str,
    ) -> Result<MergeRequestRecord, VcsError> {
        let ts = now_ms();
        self.conn.execute(
            "UPDATE merge_request SET base_commit = ?1, head_commit = ?2, updated_at_ms = ?3
             WHERE repo_id = ?4 AND id = ?5",
            params![base_commit, head_commit, ts, repo_id, mr_id],
        )?;
        let rec: Option<MergeRequestRecord> = self
            .conn
            .query_row(
                "SELECT id, repo_id, number, title, description, source_branch, target_branch,
                        base_commit, head_commit, status, author, merge_commit, created_at_ms, updated_at_ms
                 FROM merge_request WHERE id = ?1",
                params![mr_id],
                row_to_mr,
            )
            .optional()?;
        rec.ok_or_else(|| VcsError::NotFound(format!("MR '{mr_id}' not found")))
    }

    pub fn mark_mr_merged(
        &mut self,
        repo_id: &str,
        mr_id: &str,
        merge_commit: &str,
    ) -> Result<MergeRequestRecord, VcsError> {
        let ts = now_ms();
        self.conn.execute(
            "UPDATE merge_request
             SET status = 'merged', merge_commit = ?1, updated_at_ms = ?2
             WHERE repo_id = ?3 AND id = ?4",
            params![merge_commit, ts, repo_id, mr_id],
        )?;
        let rec: Option<MergeRequestRecord> = self
            .conn
            .query_row(
                "SELECT id, repo_id, number, title, description, source_branch, target_branch,
                        base_commit, head_commit, status, author, merge_commit, created_at_ms, updated_at_ms
                 FROM merge_request WHERE id = ?1",
                params![mr_id],
                row_to_mr,
            )
            .optional()?;
        rec.ok_or_else(|| VcsError::NotFound(format!("MR '{mr_id}' not found")))
    }

    pub fn set_mr_status(
        &mut self,
        repo_id: &str,
        mr_id: &str,
        status: MergeRequestStatus,
    ) -> Result<MergeRequestRecord, VcsError> {
        if status == MergeRequestStatus::Merged {
            return Err(VcsError::InvalidArgument(
                "use merge endpoint to mark MR as merged".to_owned(),
            ));
        }
        let current: Option<(String, String, String)> = self
            .conn
            .query_row(
                "SELECT status, source_branch, target_branch FROM merge_request WHERE repo_id = ?1 AND id = ?2",
                params![repo_id, mr_id],
                |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
            )
            .optional()?;
        let (cur_raw, source, target) =
            current.ok_or_else(|| VcsError::NotFound(format!("MR '{mr_id}' not found")))?;
        if cur_raw == MergeRequestStatus::Merged.as_str() {
            return Err(VcsError::InvalidArgument(
                "Cannot change the status of a merged request.".to_owned(),
            ));
        }
        if status == MergeRequestStatus::Open {
            let src = self.get_branch(repo_id, &source)?;
            let tgt = self.get_branch(repo_id, &target)?;
            if self
                .list_open_mrs_for_branch(repo_id, &source)?
                .iter()
                .any(|other| {
                    other.id != mr_id
                        && other.source_branch == source
                        && other.target_branch == target
                })
            {
                return Err(VcsError::AlreadyExists(format!(
                    "A merge request from {source} to {target} is already open."
                )));
            }
            self.sync_mr_refs(repo_id, mr_id, &tgt.head_commit, &src.head_commit)?;
        }
        let ts = now_ms();
        self.conn.execute(
            "UPDATE merge_request SET status = ?1, updated_at_ms = ?2 WHERE repo_id = ?3 AND id = ?4",
            params![status.as_str(), ts, repo_id, mr_id],
        )?;
        let rec: Option<MergeRequestRecord> = self
            .conn
            .query_row(
                "SELECT id, repo_id, number, title, description, source_branch, target_branch,
                        base_commit, head_commit, status, author, merge_commit, created_at_ms, updated_at_ms
                 FROM merge_request WHERE id = ?1",
                params![mr_id],
                row_to_mr,
            )
            .optional()?;
        rec.ok_or_else(|| VcsError::NotFound(format!("MR '{mr_id}' not found")))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_gate_run(
        &mut self,
        mr_id: &str,
        base_commit: &str,
        head_commit: &str,
        overall_status: GateStatus,
        gates: &[GateResult],
        tep_diff: &Value,
        delta_clashes: &Value,
    ) -> Result<GateRunRecord, VcsError> {
        let id = format!("gate:{}", Uuid::new_v4());
        let ts = now_ms();
        let gates_json = serde_json::to_string(gates)?;
        let tep_json = serde_json::to_string(tep_diff)?;
        let clashes_json = serde_json::to_string(delta_clashes)?;

        self.conn.execute(
            "INSERT INTO gate_run (
               id, mr_id, base_commit, head_commit, overall_status,
               gates_json, tep_diff_json, delta_clashes_json, created_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                mr_id,
                base_commit,
                head_commit,
                overall_status.as_str(),
                gates_json,
                tep_json,
                clashes_json,
                ts
            ],
        )?;

        Ok(GateRunRecord {
            id,
            mr_id: mr_id.to_owned(),
            base_commit: base_commit.to_owned(),
            head_commit: head_commit.to_owned(),
            overall_status,
            gates: gates.to_vec(),
            tep_diff: tep_diff.clone(),
            delta_clashes: delta_clashes.clone(),
            created_at_ms: ts,
        })
    }

    pub fn latest_gate_run(&self, mr_id: &str) -> Result<Option<GateRunRecord>, VcsError> {
        let rec: Option<GateRunRecord> = self
            .conn
            .query_row(
                "SELECT id, mr_id, base_commit, head_commit, overall_status,
                        gates_json, tep_diff_json, delta_clashes_json, created_at_ms
                 FROM gate_run
                 WHERE mr_id = ?1
                 ORDER BY created_at_ms DESC, rowid DESC
                 LIMIT 1",
                params![mr_id],
                row_to_gate_run,
            )
            .optional()?;
        Ok(rec)
    }

    pub fn list_gate_runs_for_mr(
        &self,
        mr_id: &str,
        limit: usize,
    ) -> Result<Vec<GateRunRecord>, VcsError> {
        let lim = i64::try_from(limit.clamp(1, 200)).unwrap_or(50);
        let mut stmt = self.conn.prepare(
            "SELECT id, mr_id, base_commit, head_commit, overall_status,
                    gates_json, tep_diff_json, delta_clashes_json, created_at_ms
             FROM gate_run
             WHERE mr_id = ?1
             ORDER BY created_at_ms DESC, rowid DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![mr_id, lim], row_to_gate_run)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_gate_runs_for_repo(
        &self,
        repo_id: &str,
        limit: usize,
    ) -> Result<Vec<RepoPipelineRun>, VcsError> {
        let lim = i64::try_from(limit.clamp(1, 200)).unwrap_or(50);
        let mut stmt = self.conn.prepare(
            "SELECT g.id, g.mr_id, g.base_commit, g.head_commit, g.overall_status,
                    g.gates_json, g.tep_diff_json, g.delta_clashes_json, g.created_at_ms,
                    m.number, m.title, m.status, m.source_branch, m.target_branch
             FROM gate_run g
             INNER JOIN merge_request m ON m.id = g.mr_id
             WHERE m.repo_id = ?1
             ORDER BY g.created_at_ms DESC, g.rowid DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![repo_id, lim], |row| {
            let run = row_to_gate_run(row)?;
            let number_raw: i64 = row.get(9)?;
            let status_raw: String = row.get(11)?;
            let mr_status = MergeRequestStatus::parse(&status_raw).ok_or_else(|| {
                rusqlite::Error::FromSqlConversionFailure(
                    11,
                    rusqlite::types::Type::Text,
                    Box::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("invalid MR status '{status_raw}'"),
                    )),
                )
            })?;
            Ok(RepoPipelineRun {
                run,
                mr_number: u64::try_from(number_raw).unwrap_or(0),
                mr_title: row.get(10)?,
                mr_status,
                source_branch: row.get(12)?,
                target_branch: row.get(13)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn count_gate_runs_for_repo(&self, repo_id: &str) -> Result<usize, VcsError> {
        let cnt: i64 = self.conn.query_row(
            "SELECT COUNT(*)
             FROM gate_run g
             INNER JOIN merge_request m ON m.id = g.mr_id
             WHERE m.repo_id = ?1",
            params![repo_id],
            |row| row.get(0),
        )?;
        Ok(usize::try_from(cnt).unwrap_or(0))
    }

    pub fn count_commits_for_repo(&self, repo_id: &str) -> Result<usize, VcsError> {
        let cnt: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM commit_obj WHERE repo_id = ?1",
            params![repo_id],
            |row| row.get(0),
        )?;
        Ok(usize::try_from(cnt).unwrap_or(0))
    }

    // ---------- Build Artifacts ----------

    #[allow(clippy::too_many_arguments)]
    pub fn save_build_artifact(
        &mut self,
        repo_id: &str,
        commit_hash: &str,
        branch_name: Option<&str>,
        mr_number: Option<u64>,
        gate_run_id: Option<&str>,
        kind: ArtifactKind,
        label: &str,
        filename: &str,
        content_type: &str,
        data: &[u8],
        created_by: &str,
    ) -> Result<BuildArtifactRecord, VcsError> {
        let one = BuildFile::new(kind, label, filename, content_type, data.to_vec());
        self.save_build_artifacts(
            repo_id,
            commit_hash,
            branch_name,
            mr_number,
            gate_run_id,
            &[one],
            created_by,
        )?
        .pop()
        .ok_or_else(|| VcsError::InvalidArgument("empty build".into()))
    }

    /// The registry must never expose an incomplete set of project files.
    #[allow(clippy::too_many_arguments)]
    pub fn save_build_artifacts(
        &mut self,
        repo_id: &str,
        commit_hash: &str,
        branch_name: Option<&str>,
        mr_number: Option<u64>,
        gate_run_id: Option<&str>,
        files: &[BuildFile],
        created_by: &str,
    ) -> Result<Vec<BuildArtifactRecord>, VcsError> {
        let mr_i64 = match mr_number {
            Some(n) => Some(
                i64::try_from(n)
                    .map_err(|_| VcsError::InvalidArgument("MR number out of range".to_owned()))?,
            ),
            None => None,
        };
        let ts = now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut records = Vec::with_capacity(files.len());
        let mut names = BTreeSet::new();
        for file in files {
            if !names.insert(&file.filename) {
                return Err(VcsError::InvalidArgument(format!(
                    "duplicate artifact filename: {}",
                    file.filename
                )));
            }
            let BuildFile {
                id,
                kind,
                label,
                filename,
                content_type,
                sha256,
                data,
                ..
            } = file;
            let size_bytes = data.len();
            let size_i64 = i64::try_from(size_bytes)
                .map_err(|_| VcsError::InvalidArgument("artifact too large".to_owned()))?;
            tx.execute(
                "INSERT OR IGNORE INTO artifact_blob (sha256, size_bytes, data_blob, created_at_ms)
             VALUES (?1, ?2, ?3, ?4)",
                params![sha256, size_i64, data, ts],
            )?;
            tx.execute(
                "INSERT INTO build_artifact (
               id, repo_id, commit_hash, branch_name, mr_number, gate_run_id,
               kind, label, filename, content_type, sha256, size_bytes, created_by, created_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    id,
                    repo_id,
                    commit_hash,
                    branch_name,
                    mr_i64,
                    gate_run_id,
                    kind.as_str(),
                    label,
                    filename,
                    content_type,
                    sha256,
                    size_i64,
                    created_by,
                    ts,
                ],
            )?;
            records.push(BuildArtifactRecord {
                id: id.clone(),
                repo_id: repo_id.to_owned(),
                commit_hash: commit_hash.to_owned(),
                branch_name: branch_name.map(ToOwned::to_owned),
                mr_number,
                gate_run_id: gate_run_id.map(ToOwned::to_owned),
                kind: *kind,
                label: label.to_owned(),
                filename: filename.to_owned(),
                content_type: content_type.to_owned(),
                sha256: sha256.clone(),
                size_bytes,
                created_by: created_by.to_owned(),
                created_at_ms: ts,
            });
        }
        tx.commit()?;
        Ok(records)
    }

    pub fn list_build_artifacts(
        &self,
        repo_id: &str,
        kind: Option<ArtifactKind>,
        mr_number: Option<u64>,
        gate_run_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BuildArtifactRecord>, VcsError> {
        let lim = i64::try_from(limit.clamp(1, 500)).unwrap_or(100);
        let kind_str = kind.map(ArtifactKind::as_str);
        let mr_i64 = mr_number.and_then(|n| i64::try_from(n).ok());
        let mut stmt = self.conn.prepare(
            "SELECT id, repo_id, commit_hash, branch_name, mr_number, gate_run_id,
                    kind, label, filename, content_type, sha256, size_bytes, created_by, created_at_ms
             FROM build_artifact
             WHERE repo_id = ?1
               AND (?2 IS NULL OR kind = ?2)
               AND (?3 IS NULL OR mr_number = ?3)
               AND (?4 IS NULL OR gate_run_id = ?4)
             ORDER BY created_at_ms DESC, rowid DESC
             LIMIT ?5",
        )?;
        let rows = stmt.query_map(
            params![repo_id, kind_str, mr_i64, gate_run_id, lim],
            row_to_build_artifact,
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn count_build_artifacts_for_repo(&self, repo_id: &str) -> Result<usize, VcsError> {
        let cnt: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM build_artifact WHERE repo_id = ?1",
            params![repo_id],
            |row| row.get(0),
        )?;
        Ok(usize::try_from(cnt).unwrap_or(0))
    }

    pub fn get_build_artifact_download(
        &self,
        repo_id: &str,
        artifact_id: &str,
    ) -> Result<(BuildArtifactRecord, Vec<u8>), VcsError> {
        let rec: Option<BuildArtifactRecord> = self
            .conn
            .query_row(
                "SELECT id, repo_id, commit_hash, branch_name, mr_number, gate_run_id,
                        kind, label, filename, content_type, sha256, size_bytes, created_by, created_at_ms
                 FROM build_artifact
                 WHERE repo_id = ?1 AND id = ?2",
                params![repo_id, artifact_id],
                row_to_build_artifact,
            )
            .optional()?;
        let meta = rec.ok_or_else(|| {
            VcsError::NotFound(format!("build artifact '{artifact_id}' not found"))
        })?;
        let data: Vec<u8> = self.conn.query_row(
            "SELECT data_blob FROM artifact_blob WHERE sha256 = ?1",
            params![meta.sha256],
            |row| row.get(0),
        )?;
        Ok((meta, data))
    }

    // ---------- Global Asset Store ----------

    #[allow(clippy::too_many_arguments)]
    pub fn put_factory_asset(
        &mut self,
        name: &str,
        description: &str,
        format: &str,
        content_type: &str,
        tags: &[String],
        data: &[u8],
        created_by: &str,
    ) -> Result<AssetRecord, VcsError> {
        let clean_name = name.trim();
        if clean_name.is_empty() || clean_name.chars().count() > 200 {
            return Err(VcsError::InvalidArgument(
                "asset name must be 1..=200 characters".to_owned(),
            ));
        }
        let clean_fmt = format.trim().to_ascii_lowercase();
        if clean_fmt.is_empty() || clean_fmt.len() > 24 {
            return Err(VcsError::InvalidArgument(
                "asset format must be 1..=24 characters".to_owned(),
            ));
        }
        if data.is_empty() {
            return Err(VcsError::InvalidArgument(
                "asset payload must not be empty".to_owned(),
            ));
        }
        let sha256 = sha256_hex(data);
        let size_bytes = data.len();
        let size_i64 = i64::try_from(size_bytes)
            .map_err(|_| VcsError::InvalidArgument("asset too large".to_owned()))?;
        let ts = now_ms();
        let tags_json = serde_json::to_string(tags)?;

        self.conn.execute(
            "INSERT INTO factory_asset (
               sha256, name, description, format, content_type, size_bytes,
               tags_json, data_blob, created_by, created_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(sha256) DO UPDATE SET
               name = excluded.name,
               description = CASE
                 WHEN excluded.description != '' THEN excluded.description
                 ELSE factory_asset.description
               END",
            params![
                sha256,
                clean_name,
                description.trim(),
                clean_fmt,
                content_type.trim(),
                size_i64,
                tags_json,
                data,
                created_by.trim(),
                ts,
            ],
        )?;

        self.get_factory_asset(&sha256)?
            .map(|blob| blob.meta)
            .ok_or_else(|| VcsError::Storage("failed to read inserted asset".to_owned()))
    }

    pub fn list_factory_assets(&self) -> Result<Vec<AssetRecord>, VcsError> {
        let mut stmt = self.conn.prepare(
            "SELECT sha256, name, description, format, content_type, size_bytes,
                    tags_json, created_by, created_at_ms
             FROM factory_asset
             ORDER BY created_at_ms DESC, rowid DESC",
        )?;
        let rows = stmt.query_map([], row_to_asset_record)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_factory_asset(&self, sha256: &str) -> Result<Option<AssetBlobRecord>, VcsError> {
        let row: Option<(AssetRecord, Vec<u8>)> = self
            .conn
            .query_row(
                "SELECT sha256, name, description, format, content_type, size_bytes,
                        tags_json, created_by, created_at_ms, data_blob
                 FROM factory_asset
                 WHERE sha256 = ?1",
                params![sha256.trim().to_ascii_lowercase()],
                |row| {
                    let meta = row_to_asset_record(row)?;
                    let data: Vec<u8> = row.get(9)?;
                    Ok((meta, data))
                },
            )
            .optional()?;
        Ok(row.map(|(meta, data)| AssetBlobRecord { meta, data }))
    }

    // ---------- Family Library ----------

    /// The current row is also the first published version when opening a v2
    /// database. Archive it atomically before switching the catalog pointer.
    pub fn publish_family(
        &mut self,
        record: &FamilyRecord,
        expected: &str,
    ) -> Result<FamilyRecord, VcsError> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let current = self.get_family(&record.id)?;
        if current.version != expected {
            return Err(VcsError::AlreadyExists(format!(
                "The version changed to {}. Refresh the library.",
                current.version
            )));
        }
        if current.slug != record.slug
            || current.kind != record.kind
            || current.hosting != record.hosting
            || current.category != record.category
        {
            return Err(VcsError::InvalidArgument(
                "Incompatible release. Create a separate family.".into(),
            ));
        }
        if record.version == current.version
            || tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM family_history WHERE family_id=?1 AND version=?2)",
                params![current.id, record.version],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(VcsError::AlreadyExists(format!(
                "Version {} has already been published.",
                record.version
            )));
        }
        tx.execute(
            "INSERT INTO family_history(family_id,version,record_json) VALUES (?1,?2,?3)",
            params![
                current.id,
                current.version,
                serde_json::to_string(&current)?
            ],
        )?;
        let saved = self.write_family(record, true)?;
        tx.commit()?;
        Ok(saved)
    }

    pub fn family_version(
        &self,
        id: &str,
        version: Option<&str>,
    ) -> Result<FamilyRecord, VcsError> {
        let head = self.get_family(id)?;
        let Some(v) = version.filter(|v| *v != head.version) else {
            return Ok(head);
        };
        let raw: String = self
            .conn
            .query_row(
                "SELECT record_json FROM family_history WHERE family_id=?1 AND version=?2",
                params![head.id, v],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| VcsError::NotFound(format!("Family {id}@{v} not found")))?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn family_versions(&self, id: &str) -> Result<Vec<FamilyRecord>, VcsError> {
        let head = self.get_family(id)?;
        let mut stmt = self.conn.prepare(
            "SELECT record_json FROM family_history WHERE family_id=?1 ORDER BY rowid DESC",
        )?;
        let mut out = vec![head];
        for row in stmt.query_map([&out[0].id], |row| row.get::<_, String>(0))? {
            out.push(serde_json::from_str(&row?)?);
        }
        Ok(out)
    }

    pub fn create_family(&mut self, record: &FamilyRecord) -> Result<FamilyRecord, VcsError> {
        self.write_family(record, false)
    }

    fn write_family(
        &self,
        record: &FamilyRecord,
        allow_update: bool,
    ) -> Result<FamilyRecord, VcsError> {
        let clean_slug = validate_slug(&record.slug)?;
        if record.version.is_empty()
            || record.version.len() > 48
            || !record
                .version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_+".contains(&b))
        {
            return Err(VcsError::InvalidArgument(
                "Use 1–48 letters (A–Z, a–z), digits or .-_+ for the version.".into(),
            ));
        }
        let clean_name = record.name.trim();
        if clean_name.is_empty() || clean_name.chars().count() > 256 {
            return Err(VcsError::InvalidArgument(
                "family name must be 1..=256 characters".to_owned(),
            ));
        }
        let ts = now_ms();
        let created_at = if record.created_at_ms > 0 {
            record.created_at_ms
        } else {
            ts
        };
        let cat_json = serde_json::to_string(&record.category)?;
        let host_json = serde_json::to_string(&record.hosting)?;
        let tags_json = serde_json::to_string(&record.tags)?;
        let schema_json = serde_json::to_string(&record.params_schema)?;
        let def_json = serde_json::to_string(&record.definition)?;

        let changed = self.conn.execute(
            "INSERT INTO family_library (
               id, slug, name, description, category_json, hosting_json, kind, version,
               ifc_class_hint, tags_json, asset_sha256, params_schema_json, definition_json,
               created_by, created_at_ms, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
             ON CONFLICT DO UPDATE SET
               name = excluded.name,
               description = excluded.description,
               category_json = excluded.category_json,
               hosting_json = excluded.hosting_json,
               kind = excluded.kind,
               version = excluded.version,
               ifc_class_hint = excluded.ifc_class_hint,
               tags_json = excluded.tags_json,
               asset_sha256 = COALESCE(excluded.asset_sha256, family_library.asset_sha256),
               params_schema_json = excluded.params_schema_json,
               definition_json = excluded.definition_json,
               created_by = excluded.created_by,
               created_at_ms = excluded.created_at_ms,
               updated_at_ms = excluded.updated_at_ms
             WHERE ?17 AND family_library.id = excluded.id AND family_library.slug = excluded.slug",
            params![
                record.id,
                clean_slug,
                clean_name,
                record.description.trim(),
                cat_json,
                host_json,
                record.kind.as_str(),
                record.version.trim(),
                record.ifc_class_hint,
                tags_json,
                record.asset_sha256,
                schema_json,
                def_json,
                record.created_by.trim(),
                created_at,
                ts,
                allow_update,
            ],
        )?;
        if changed == 0 {
            return Err(VcsError::AlreadyExists(format!(
                "Family '{clean_slug}' already exists. Choose another slug."
            )));
        }
        self.get_family(&record.id)
    }

    pub fn set_family_asset_sha256(
        &mut self,
        family_id: &str,
        sha256: &str,
    ) -> Result<(), VcsError> {
        let ts = now_ms();
        self.conn.execute(
            "UPDATE family_library SET asset_sha256 = ?1, updated_at_ms = ?2 WHERE id = ?3 AND asset_sha256 IS NULL",
            params![sha256, ts, family_id],
        )?;
        Ok(())
    }

    pub fn list_families(&self) -> Result<Vec<FamilyRecord>, VcsError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, slug, name, description, category_json, hosting_json, kind, version,
                    ifc_class_hint, tags_json, asset_sha256, params_schema_json, definition_json,
                    created_by, created_at_ms, updated_at_ms
             FROM family_library
             ORDER BY created_at_ms ASC, slug ASC",
        )?;
        let rows = stmt.query_map([], row_to_family_record)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn count_families(&self) -> Result<usize, VcsError> {
        let cnt: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM family_library", [], |row| row.get(0))?;
        Ok(usize::try_from(cnt).unwrap_or(0))
    }

    pub fn get_family(&self, id_or_slug: &str) -> Result<FamilyRecord, VcsError> {
        let key = id_or_slug.trim();
        let rec: Option<FamilyRecord> = self
            .conn
            .query_row(
                "SELECT id, slug, name, description, category_json, hosting_json, kind, version,
                        ifc_class_hint, tags_json, asset_sha256, params_schema_json, definition_json,
                        created_by, created_at_ms, updated_at_ms
                 FROM family_library
                 WHERE id = ?1 OR slug = ?1",
                params![key],
                row_to_family_record,
            )
            .optional()?;
        rec.ok_or_else(|| VcsError::NotFound(format!("family '{key}' not found")))
    }

    pub fn list_threads(&self, mr_id: &str) -> Result<Vec<ReviewThreadRecord>, VcsError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, mr_id, source, severity, status, title, rule_code, bot_key,
                    anchor_json, suggested_intent_json, suggested_fix_label, applied_commit,
                    created_at_ms, updated_at_ms
             FROM review_thread
             WHERE mr_id = ?1
             ORDER BY
               CASE status WHEN 'open' THEN 0 ELSE 1 END,
               CASE severity WHEN 'blocker' THEN 0 WHEN 'warning' THEN 1 WHEN 'suggestion' THEN 2 ELSE 3 END,
               created_at_ms ASC",
        )?;
        let rows = stmt.query_map(params![mr_id], |row| {
            let source_str: String = row.get(2)?;
            let severity_str: String = row.get(3)?;
            let status_str: String = row.get(4)?;
            let anchor_raw: String = row.get(8)?;
            let intent_raw: Option<String> = row.get(9)?;
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                source_str,
                severity_str,
                status_str,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                anchor_raw,
                intent_raw,
                row.get::<_, Option<String>>(10)?,
                row.get::<_, Option<String>>(11)?,
                row.get::<_, i64>(12)?,
                row.get::<_, i64>(13)?,
            ))
        })?;

        let mut threads = Vec::new();
        for row in rows {
            let (
                id,
                mr_id,
                source_str,
                severity_str,
                status_str,
                title,
                rule_code,
                bot_key,
                anchor_raw,
                intent_raw,
                suggested_fix_label,
                applied_commit,
                created_at_ms,
                updated_at_ms,
            ) = row?;
            let source = ReviewSource::parse(&source_str).ok_or_else(|| {
                VcsError::Storage(format!("invalid review source '{source_str}'"))
            })?;
            let severity = ReviewSeverity::parse(&severity_str).ok_or_else(|| {
                VcsError::Storage(format!("invalid review severity '{severity_str}'"))
            })?;
            let status = ThreadStatus::parse(&status_str).ok_or_else(|| {
                VcsError::Storage(format!("invalid thread status '{status_str}'"))
            })?;
            let anchor: ReviewAnchor = serde_json::from_str(&anchor_raw)?;
            let suggested_intent = intent_raw
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?;
            let comments = self.list_comments(&id)?;
            threads.push(ReviewThreadRecord {
                id,
                mr_id,
                source,
                severity,
                status,
                title,
                rule_code,
                bot_key,
                anchor,
                suggested_intent,
                suggested_fix_label,
                applied_commit,
                comments,
                created_at_ms,
                updated_at_ms,
            });
        }
        Ok(threads)
    }

    pub fn get_thread(&self, mr_id: &str, thread_id: &str) -> Result<ReviewThreadRecord, VcsError> {
        self.list_threads(mr_id)?
            .into_iter()
            .find(|t| t.id == thread_id)
            .ok_or_else(|| VcsError::NotFound(format!("review thread '{thread_id}' not found")))
    }

    fn list_comments(&self, thread_id: &str) -> Result<Vec<ReviewComment>, VcsError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, thread_id, author, actor_type, body, created_at_ms
             FROM review_comment
             WHERE thread_id = ?1
             ORDER BY created_at_ms ASC, rowid ASC",
        )?;
        let rows = stmt.query_map(params![thread_id], |row| {
            let actor_raw: String = row.get(3)?;
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                actor_raw,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, tid, author, actor_raw, body, created_at_ms) = row?;
            let actor_type = ActorType::parse(&actor_raw).unwrap_or(ActorType::Human);
            out.push(ReviewComment {
                id,
                thread_id: tid,
                author,
                actor_type,
                body,
                created_at_ms,
            });
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_thread(
        &mut self,
        mr_id: &str,
        source: ReviewSource,
        severity: ReviewSeverity,
        title: &str,
        rule_code: Option<&str>,
        anchor: &ReviewAnchor,
        author: &str,
        actor_type: ActorType,
        body: &str,
        suggested_intent: Option<&Value>,
        suggested_fix_label: Option<&str>,
    ) -> Result<ReviewThreadRecord, VcsError> {
        let clean_title = title.trim();
        let clean_body = body.trim();
        if clean_title.is_empty() || clean_body.is_empty() {
            return Err(VcsError::InvalidArgument(
                "thread title and comment body must not be empty".to_owned(),
            ));
        }
        let ts = now_ms();
        let thread_id = format!("thread:{}", Uuid::new_v4());
        let comment_id = format!("cmt:{}", Uuid::new_v4());
        let anchor_json = serde_json::to_string(anchor)?;
        let intent_json = suggested_intent.map(serde_json::to_string).transpose()?;
        let clean_author = normalize_author(author);

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO review_thread (
               id, mr_id, source, severity, status, title, rule_code, bot_key,
               anchor_json, suggested_intent_json, suggested_fix_label, applied_commit,
               created_at_ms, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, 'open', ?5, ?6, NULL, ?7, ?8, ?9, NULL, ?10, ?11)",
            params![
                thread_id,
                mr_id,
                source.as_str(),
                severity.as_str(),
                clean_title,
                rule_code,
                anchor_json,
                intent_json,
                suggested_fix_label,
                ts,
                ts
            ],
        )?;
        tx.execute(
            "INSERT INTO review_comment (id, thread_id, author, actor_type, body, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                comment_id,
                thread_id,
                clean_author,
                actor_type.as_str(),
                clean_body,
                ts
            ],
        )?;
        tx.commit()?;

        self.get_thread(mr_id, &thread_id)
    }

    pub fn add_comment(
        &mut self,
        mr_id: &str,
        thread_id: &str,
        author: &str,
        actor_type: ActorType,
        body: &str,
    ) -> Result<ReviewThreadRecord, VcsError> {
        let clean_body = body.trim();
        if clean_body.is_empty() {
            return Err(VcsError::InvalidArgument(
                "comment body must not be empty".to_owned(),
            ));
        }
        let _ = self.get_thread(mr_id, thread_id)?;
        let ts = now_ms();
        let comment_id = format!("cmt:{}", Uuid::new_v4());
        let clean_author = normalize_author(author);

        self.conn.execute(
            "INSERT INTO review_comment (id, thread_id, author, actor_type, body, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                comment_id,
                thread_id,
                clean_author,
                actor_type.as_str(),
                clean_body,
                ts
            ],
        )?;
        self.conn.execute(
            "UPDATE review_thread SET updated_at_ms = ?1 WHERE id = ?2",
            params![ts, thread_id],
        )?;
        self.get_thread(mr_id, thread_id)
    }

    pub fn set_thread_status(
        &mut self,
        mr_id: &str,
        thread_id: &str,
        status: ThreadStatus,
    ) -> Result<ReviewThreadRecord, VcsError> {
        let ts = now_ms();
        let affected = self.conn.execute(
            "UPDATE review_thread SET status = ?1, updated_at_ms = ?2 WHERE id = ?3 AND mr_id = ?4",
            params![status.as_str(), ts, thread_id, mr_id],
        )?;
        if affected == 0 {
            return Err(VcsError::NotFound(format!(
                "review thread '{thread_id}' not found"
            )));
        }
        self.get_thread(mr_id, thread_id)
    }

    pub fn mark_thread_fix_applied(
        &mut self,
        mr_id: &str,
        thread_id: &str,
        commit_hash: &str,
        actor: &str,
    ) -> Result<ReviewThreadRecord, VcsError> {
        let ts = now_ms();
        let affected = self.conn.execute(
            "UPDATE review_thread SET applied_commit = ?1, status = 'resolved', updated_at_ms = ?2
             WHERE id = ?3 AND mr_id = ?4",
            params![commit_hash, ts, thread_id, mr_id],
        )?;
        if affected == 0 {
            return Err(VcsError::NotFound(format!(
                "review thread '{thread_id}' not found"
            )));
        }
        let short = &commit_hash[..commit_hash.len().min(8)];
        let comment_id = format!("cmt:{}", Uuid::new_v4());
        self.conn.execute(
            "INSERT INTO review_comment (id, thread_id, author, actor_type, body, created_at_ms)
             VALUES (?1, ?2, ?3, 'pipeline', ?4, ?5)",
            params![
                comment_id,
                thread_id,
                normalize_author(actor),
                format!("Applied the suggested fix and committed it to the branch (`{short}`)."),
                ts
            ],
        )?;
        self.get_thread(mr_id, thread_id)
    }

    pub fn sync_bot_threads(
        &mut self,
        mr_id: &str,
        bot_threads: &[NewBotThread],
    ) -> Result<(), VcsError> {
        let ts = now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let existing: Vec<(String, String, String)> = {
            let mut stmt = tx.prepare(
                "SELECT id, bot_key, status FROM review_thread WHERE mr_id = ?1 AND bot_key IS NOT NULL",
            )?;
            let rows = stmt.query_map(params![mr_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let mut existing_by_key: BTreeMap<String, (String, String)> = BTreeMap::new();
        for (id, key, status) in existing {
            existing_by_key.insert(key, (id, status));
        }

        let mut active_keys = BTreeSet::new();
        for spec in bot_threads {
            active_keys.insert(spec.bot_key.clone());
            let anchor_json = serde_json::to_string(&spec.anchor)?;
            let intent_json = spec
                .suggested_intent
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?;
            if let Some((thread_id, prev_status)) = existing_by_key.get(&spec.bot_key) {
                let first_comment: Option<(String, String)> = tx
                    .query_row(
                        "SELECT id, body FROM review_comment WHERE thread_id = ?1 ORDER BY created_at_ms ASC, rowid ASC LIMIT 1",
                        params![thread_id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                let body_unchanged = first_comment
                    .as_ref()
                    .is_some_and(|(_, prev_body)| prev_body == &spec.body);
                let next_status = if spec.source == ReviewSource::AiReviewer
                    && prev_status == "resolved"
                    && body_unchanged
                {
                    "resolved"
                } else {
                    "open"
                };

                tx.execute(
                    "UPDATE review_thread
                     SET source = ?1, severity = ?2, status = ?3, title = ?4, rule_code = ?5,
                         anchor_json = ?6, suggested_intent_json = ?7, suggested_fix_label = ?8,
                         applied_commit = CASE WHEN ?3 = 'open' THEN NULL ELSE applied_commit END,
                         updated_at_ms = ?9
                     WHERE id = ?10",
                    params![
                        spec.source.as_str(),
                        spec.severity.as_str(),
                        next_status,
                        spec.title,
                        spec.rule_code,
                        anchor_json,
                        intent_json,
                        spec.suggested_fix_label,
                        ts,
                        thread_id
                    ],
                )?;
                if let Some((cid, prev_body)) = first_comment {
                    if prev_body != spec.body
                        || (next_status == "open" && prev_status == "resolved")
                    {
                        tx.execute(
                            "UPDATE review_comment SET body = ?1 WHERE id = ?2",
                            params![spec.body, cid],
                        )?;
                    }
                }
            } else {
                let thread_id = format!("thread:{}", Uuid::new_v4());
                let comment_id = format!("cmt:{}", Uuid::new_v4());
                tx.execute(
                    "INSERT INTO review_thread (
                       id, mr_id, source, severity, status, title, rule_code, bot_key,
                       anchor_json, suggested_intent_json, suggested_fix_label, applied_commit,
                       created_at_ms, updated_at_ms
                     ) VALUES (?1, ?2, ?3, ?4, 'open', ?5, ?6, ?7, ?8, ?9, ?10, NULL, ?11, ?12)",
                    params![
                        thread_id,
                        mr_id,
                        spec.source.as_str(),
                        spec.severity.as_str(),
                        spec.title,
                        spec.rule_code,
                        spec.bot_key,
                        anchor_json,
                        intent_json,
                        spec.suggested_fix_label,
                        ts,
                        ts
                    ],
                )?;
                tx.execute(
                    "INSERT INTO review_comment (id, thread_id, author, actor_type, body, created_at_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        comment_id,
                        thread_id,
                        normalize_author(&spec.author),
                        spec.actor_type.as_str(),
                        spec.body,
                        ts
                    ],
                )?;
            }
        }

        for (key, (thread_id, prev_status)) in existing_by_key {
            if !active_keys.contains(&key) && prev_status != "resolved" {
                tx.execute(
                    "UPDATE review_thread SET status = 'resolved', updated_at_ms = ?1 WHERE id = ?2",
                    params![ts, thread_id],
                )?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    pub fn list_opening_tasks(
        &self,
        repo_id: &str,
        mr_number: u64,
    ) -> Result<Vec<OpeningTaskRecord>, VcsError> {
        let mr_i = i64::try_from(mr_number)
            .map_err(|_| VcsError::InvalidArgument("invalid MR number".to_owned()))?;
        let mut stmt = self.conn.prepare(
            "SELECT id, repo_id, mr_number, mep_entity_id, host_entity_id, host_kind, storey_id,
                    point_x, point_y, point_z, width_m, height_m, margin_m, status,
                    created_by, decided_by, comment, applied_opening_id, created_at_ms, updated_at_ms
             FROM opening_task
             WHERE repo_id = ?1 AND mr_number = ?2
             ORDER BY created_at_ms ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![repo_id, mr_i], row_to_opening_task)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_opening_task(&self, id: &str) -> Result<OpeningTaskRecord, VcsError> {
        let rec: Option<OpeningTaskRecord> = self
            .conn
            .query_row(
                "SELECT id, repo_id, mr_number, mep_entity_id, host_entity_id, host_kind, storey_id,
                        point_x, point_y, point_z, width_m, height_m, margin_m, status,
                        created_by, decided_by, comment, applied_opening_id, created_at_ms, updated_at_ms
                 FROM opening_task WHERE id = ?1",
                params![id],
                row_to_opening_task,
            )
            .optional()?;
        rec.ok_or_else(|| VcsError::NotFound(format!("opening task '{id}' not found")))
    }

    /// Reconcile the entire set in one transaction. A changed proposal gets
    /// a fresh ID so a decision from an old browser tab cannot approve it.
    pub fn reconcile_opening_tasks(
        &mut self,
        repo_id: &str,
        number: u64,
        proposals: &[crate::model::OpeningProposal],
        actor: &str,
    ) -> Result<Vec<OpeningTaskRecord>, VcsError> {
        let prior = self.list_opening_tasks(repo_id, number)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_ms();
        let mut unchanged = BTreeSet::new();
        for task in &prior {
            if task.status != OpeningTaskStatus::Obsolete
                && proposals.iter().any(|p| p.matches(task))
                && task.status != OpeningTaskStatus::Applied
            {
                unchanged.insert((&task.mep_entity_id, &task.host_entity_id));
            } else if !matches!(
                task.status,
                OpeningTaskStatus::Applied | OpeningTaskStatus::Obsolete
            ) {
                tx.execute(
                    "UPDATE opening_task SET status='obsolete',updated_at_ms=?2 WHERE id=?1",
                    params![task.id, now],
                )?;
            }
        }
        for p in proposals {
            if unchanged.contains(&(&p.mep_entity_id, &p.host_entity_id)) {
                continue;
            }
            if !p
                .point
                .iter()
                .chain([&p.margin_m, &p.width_m, &p.height_m])
                .all(|n| n.is_finite())
            {
                return Err(VcsError::InvalidArgument("Invalid opening geometry".into()));
            }
            tx.execute("INSERT INTO opening_task (id,repo_id,mr_number,mep_entity_id,host_entity_id,host_kind,storey_id,
                point_x,point_y,point_z,width_m,height_m,margin_m,status,created_by,created_at_ms,updated_at_ms)
                VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,'pending',?14,?15,?15)
                ON CONFLICT(repo_id,mr_number,mep_entity_id,host_entity_id) DO UPDATE SET
                 id=excluded.id,host_kind=excluded.host_kind,storey_id=excluded.storey_id,
                 point_x=excluded.point_x,point_y=excluded.point_y,point_z=excluded.point_z,
                 width_m=excluded.width_m,height_m=excluded.height_m,margin_m=excluded.margin_m,
                 status='pending',decided_by=NULL,comment=NULL,applied_opening_id=NULL,
                 created_by=excluded.created_by,created_at_ms=excluded.created_at_ms,updated_at_ms=excluded.updated_at_ms",
               params![format!("otask:{}",Uuid::new_v4()),repo_id,number,p.mep_entity_id,p.host_entity_id,p.host_kind,p.storey_id,
               p.point[0],p.point[1],p.point[2],p.width_m,p.height_m,p.margin_m,normalize_author(actor),now])?;
        }
        tx.commit()?;
        self.list_opening_tasks(repo_id, number)
    }

    pub fn decide_opening_task(
        &mut self,
        repo_id: &str,
        mr_number: u64,
        id: &str,
        status: OpeningTaskStatus,
        decided_by: &str,
        comment: Option<&str>,
    ) -> Result<OpeningTaskRecord, VcsError> {
        if !matches!(
            status,
            OpeningTaskStatus::Approved | OpeningTaskStatus::Rejected | OpeningTaskStatus::Pending
        ) {
            return Err(VcsError::InvalidArgument(
                "decision status must be approved, rejected, or pending".to_owned(),
            ));
        }
        let mr_i = i64::try_from(mr_number)
            .map_err(|_| VcsError::InvalidArgument("invalid MR number".to_owned()))?;
        let now = now_ms();
        let changed = self.conn.execute(
            "UPDATE opening_task
             SET status = ?1, decided_by = ?2, comment = COALESCE(?3, comment), updated_at_ms = ?4
             WHERE id = ?5 AND repo_id = ?6 AND mr_number = ?7 AND status NOT IN ('applied','obsolete')",
            params![
                status.as_str(),
                normalize_author(decided_by),
                comment,
                now,
                id,
                repo_id,
                mr_i
            ],
        )?;
        if changed == 0 {
            return Err(VcsError::NotFound(format!(
                "opening task '{id}' not found or already applied"
            )));
        }
        self.get_opening_task(id)
    }

    pub fn mark_openings_applied(&mut self, pairs: &[(String, String)]) -> Result<(), VcsError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::apply_task_statuses(&tx, pairs)?;
        tx.commit()?;
        Ok(())
    }

    fn apply_task_statuses(
        tx: &rusqlite::Transaction<'_>,
        pairs: &[(String, String)],
    ) -> Result<(), VcsError> {
        for (task, opening) in pairs {
            if tx.execute(
                "UPDATE opening_task SET status='applied', applied_opening_id=?1, updated_at_ms=?2
                WHERE id=?3 AND status='approved'",
                params![opening, now_ms(), task],
            )? != 1
            {
                return Err(VcsError::MergeBlocked(
                    "The opening approval has changed.".into(),
                ));
            }
        }
        Ok(())
    }
}

fn row_to_opening_task(row: &rusqlite::Row<'_>) -> rusqlite::Result<OpeningTaskRecord> {
    let mr_raw: i64 = row.get(2)?;
    let status_raw: String = row.get(13)?;
    let status = OpeningTaskStatus::parse(&status_raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            13,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid opening task status '{status_raw}'"),
            )),
        )
    })?;
    Ok(OpeningTaskRecord {
        id: row.get(0)?,
        repo_id: row.get(1)?,
        mr_number: u64::try_from(mr_raw).unwrap_or(0),
        mep_entity_id: row.get(3)?,
        host_entity_id: row.get(4)?,
        host_kind: row.get(5)?,
        storey_id: row.get(6)?,
        point: [row.get(7)?, row.get(8)?, row.get(9)?],
        width_m: row.get(10)?,
        height_m: row.get(11)?,
        margin_m: row.get(12)?,
        status,
        created_by: row.get(14)?,
        decided_by: row.get(15)?,
        comment: row.get(16)?,
        applied_opening_id: row.get(17)?,
        created_at_ms: row.get(18)?,
        updated_at_ms: row.get(19)?,
    })
}

fn normalize_author(author: &str) -> String {
    let trimmed = author.trim();
    if trimmed.is_empty() {
        "engineer".to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[allow(clippy::too_many_arguments)]
fn write_commit_in_tx(
    tx: &Transaction<'_>,
    repo_id: &str,
    parents: Vec<String>,
    model: &BimboModel,
    author: &str,
    actor_type: ActorType,
    message: &str,
    intent_summary: Option<&str>,
    created_at_ms: i64,
) -> Result<CommitRecord, VcsError> {
    let mut tree = BTreeMap::new();
    let mut insert_blob = tx.prepare_cached(
        "INSERT OR IGNORE INTO entity_blob (sha256, entity_type, data_json, created_at_ms)
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (id, entity) in &model.entities {
        let (blob_hash, json_str) = canonical_entity_hash(entity)?;
        let type_str = serde_json::to_value(entity.entity_type())?
            .as_str()
            .unwrap_or("Entity")
            .to_owned();
        insert_blob.execute(params![blob_hash, type_str, json_str, created_at_ms])?;
        tree.insert(id.clone(), blob_hash);
    }
    drop(insert_blob);

    let tree_hash = canonical_tree_hash(&tree, &model.roots, &model.format, &model.version);
    let clean_author = normalize_author(author);

    let mut attempt = 0u64;
    let hash = loop {
        let preimage = json!({
            "repoId": repo_id,
            "parents": parents,
            "treeHash": tree_hash,
            "author": clean_author,
            "actorType": actor_type.as_str(),
            "message": message,
            "createdAtMs": created_at_ms,
            "nonce": attempt,
        });
        let candidate = sha256_hex(&canonical_json_bytes(&preimage));
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM commit_obj WHERE hash = ?1",
                params![candidate],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            break candidate;
        }
        attempt = attempt.saturating_add(1);
    };

    let parents_json = serde_json::to_string(&parents)?;
    let tree_json = serde_json::to_string(&tree)?;
    let roots_json = serde_json::to_string(&model.roots)?;
    let entity_count = model.entities.len();

    tx.execute(
        "INSERT INTO commit_obj (
           hash, repo_id, parents_json, tree_hash, tree_json, roots_json, format, version,
           author, actor_type, message, intent_summary, entity_count, created_at_ms
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            hash,
            repo_id,
            parents_json,
            tree_hash,
            tree_json,
            roots_json,
            model.format,
            model.version,
            clean_author,
            actor_type.as_str(),
            message,
            intent_summary,
            i64::try_from(entity_count).unwrap_or(0),
            created_at_ms
        ],
    )?;

    Ok(CommitRecord {
        hash,
        repo_id: repo_id.to_owned(),
        parents,
        tree_hash,
        tree,
        roots: model.roots.clone(),
        format: model.format.clone(),
        version: model.version.clone(),
        author: clean_author,
        actor_type,
        message: message.to_owned(),
        intent_summary: intent_summary.map(ToOwned::to_owned),
        entity_count,
        created_at_ms,
    })
}

fn row_to_commit(row: &rusqlite::Row<'_>) -> rusqlite::Result<CommitRecord> {
    let parents_raw: String = row.get(2)?;
    let tree_raw: String = row.get(4)?;
    let roots_raw: String = row.get(5)?;
    let actor_raw: String = row.get(9)?;
    let entity_count_raw: i64 = row.get(12)?;

    let parents: Vec<String> = serde_json::from_str(&parents_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let tree: BTreeMap<EntityId, String> = serde_json::from_str(&tree_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let roots: Vec<EntityId> = serde_json::from_str(&roots_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    })?;

    Ok(CommitRecord {
        hash: row.get(0)?,
        repo_id: row.get(1)?,
        parents,
        tree_hash: row.get(3)?,
        tree,
        roots,
        format: row.get(6)?,
        version: row.get(7)?,
        author: row.get(8)?,
        actor_type: ActorType::parse(&actor_raw).unwrap_or(ActorType::Human),
        message: row.get(10)?,
        intent_summary: row.get(11)?,
        entity_count: usize::try_from(entity_count_raw).unwrap_or(0),
        created_at_ms: row.get(13)?,
    })
}

fn row_to_branch(row: &rusqlite::Row<'_>) -> rusqlite::Result<BranchRecord> {
    let prot: i64 = row.get(4)?;
    Ok(BranchRecord {
        repo_id: row.get(0)?,
        name: row.get(1)?,
        head_commit: row.get(2)?,
        workspace_doc_id: row.get(3)?,
        protected: prot != 0,
        created_at_ms: row.get(5)?,
        updated_at_ms: row.get(6)?,
    })
}

fn row_to_mr(row: &rusqlite::Row<'_>) -> rusqlite::Result<MergeRequestRecord> {
    let number_raw: i64 = row.get(2)?;
    let status_raw: String = row.get(9)?;
    let status = MergeRequestStatus::parse(&status_raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            9,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid MR status '{status_raw}'"),
            )),
        )
    })?;
    Ok(MergeRequestRecord {
        id: row.get(0)?,
        repo_id: row.get(1)?,
        number: u64::try_from(number_raw).unwrap_or(0),
        title: row.get(3)?,
        description: row.get(4)?,
        source_branch: row.get(5)?,
        target_branch: row.get(6)?,
        base_commit: row.get(7)?,
        head_commit: row.get(8)?,
        status,
        author: row.get(10)?,
        merge_commit: row.get(11)?,
        created_at_ms: row.get(12)?,
        updated_at_ms: row.get(13)?,
    })
}

fn row_to_gate_run(row: &rusqlite::Row<'_>) -> rusqlite::Result<GateRunRecord> {
    let status_raw: String = row.get(4)?;
    let gates_raw: String = row.get(5)?;
    let tep_raw: String = row.get(6)?;
    let clashes_raw: String = row.get(7)?;
    let overall_status = GateStatus::parse(&status_raw).unwrap_or(GateStatus::Fail);
    let gates: Vec<GateResult> = serde_json::from_str(&gates_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let tep_diff: Value = serde_json::from_str(&tep_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let delta_clashes: Value = serde_json::from_str(&clashes_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, Box::new(e))
    })?;

    Ok(GateRunRecord {
        id: row.get(0)?,
        mr_id: row.get(1)?,
        base_commit: row.get(2)?,
        head_commit: row.get(3)?,
        overall_status,
        gates,
        tep_diff,
        delta_clashes,
        created_at_ms: row.get(8)?,
    })
}

fn row_to_build_artifact(row: &rusqlite::Row<'_>) -> rusqlite::Result<BuildArtifactRecord> {
    let mr_raw: Option<i64> = row.get(4)?;
    let kind_raw: String = row.get(6)?;
    let kind = ArtifactKind::parse(&kind_raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            6,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid artifact kind '{kind_raw}'"),
            )),
        )
    })?;
    let size_raw: i64 = row.get(11)?;
    Ok(BuildArtifactRecord {
        id: row.get(0)?,
        repo_id: row.get(1)?,
        commit_hash: row.get(2)?,
        branch_name: row.get(3)?,
        mr_number: mr_raw.and_then(|n| u64::try_from(n).ok()),
        gate_run_id: row.get(5)?,
        kind,
        label: row.get(7)?,
        filename: row.get(8)?,
        content_type: row.get(9)?,
        sha256: row.get(10)?,
        size_bytes: usize::try_from(size_raw).unwrap_or(0),
        created_by: row.get(12)?,
        created_at_ms: row.get(13)?,
    })
}

fn row_to_asset_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<AssetRecord> {
    let size_raw: i64 = row.get(5)?;
    let tags_raw: String = row.get(6)?;
    let tags: Vec<String> = serde_json::from_str(&tags_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(AssetRecord {
        sha256: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        format: row.get(3)?,
        content_type: row.get(4)?,
        size_bytes: usize::try_from(size_raw).unwrap_or(0),
        tags,
        created_by: row.get(7)?,
        created_at_ms: row.get(8)?,
    })
}

fn row_to_family_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<FamilyRecord> {
    let cat_raw: String = row.get(4)?;
    let host_raw: String = row.get(5)?;
    let kind_raw: String = row.get(6)?;
    let tags_raw: String = row.get(9)?;
    let schema_raw: String = row.get(11)?;
    let def_raw: String = row.get(12)?;

    let category: ComponentCategory = serde_json::from_str(&cat_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let hosting: HostingMode = serde_json::from_str(&host_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let kind = FamilyKind::parse(&kind_raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            6,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid family kind '{kind_raw}'"),
            )),
        )
    })?;
    let tags: Vec<String> = serde_json::from_str(&tags_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(9, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let params_schema: Vec<FamilyParamDef> = serde_json::from_str(&schema_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(11, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let definition: Value = serde_json::from_str(&def_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(12, rusqlite::types::Type::Text, Box::new(e))
    })?;

    Ok(FamilyRecord {
        id: row.get(0)?,
        slug: row.get(1)?,
        name: row.get(2)?,
        description: row.get(3)?,
        category,
        hosting,
        kind,
        version: row.get(7)?,
        ifc_class_hint: row.get(8)?,
        tags,
        asset_sha256: row.get(10)?,
        params_schema,
        definition,
        created_by: row.get(13)?,
        created_at_ms: row.get(14)?,
        updated_at_ms: row.get(15)?,
    })
}
