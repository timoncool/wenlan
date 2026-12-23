// SPDX-License-Identifier: Apache-2.0
//! A continuation of the *last successful* native OKF walk, never a source
//! of truth. The queue and sync receipts remain the crash recovery boundary.
//! Only one dedicated projection is retained. A miss always does a full sync.
use super::*;
use std::collections::VecDeque;
use std::sync::{Mutex, Weak};
use std::time::SystemTime;

static INVENTORY: Mutex<Option<Inventory>> = Mutex::new(None);

pub(super) struct Inventory {
    owner: Weak<MemoryDB>,
    source: String,
    space: Option<String>,
    root: std::path::PathBuf,
    root_stamp: SystemTime,
    digest: String,
    files: usize,
    waiting: usize,
    candidates: VecDeque<(String, String)>,
}

impl Inventory {
    pub(super) fn start(
        db: &Arc<MemoryDB>,
        source: &Source,
        stamp: Option<SystemTime>,
        digest: Option<String>,
        files: usize,
    ) -> Option<Self> {
        Some(Self {
            owner: Arc::downgrade(db),
            source: source.id.clone(),
            space: source.space.clone(),
            root: source.path.clone(),
            root_stamp: stamp?,
            digest: digest?,
            files,
            waiting: 0,
            candidates: VecDeque::new(),
        })
    }

    pub(super) fn remember(&mut self, file: String, hash: &str) {
        let path = Path::new(&file);
        if path.parent() == Some(self.root.as_path()) && path.extension().is_some_and(|s| s == "md")
        {
            self.candidates.push_back((file, hash.to_owned()));
        }
    }

    pub(super) fn save(mut self, waiting: usize) {
        // Never report completion from a cached walk. Leave the final
        // window for a full reconciliation including removals and edits.
        if self.candidates.is_empty() || waiting == 0 {
            return;
        }
        self.waiting = waiting;
        if let Ok(mut slot) = INVENTORY.lock() {
            *slot = Some(self);
        }
    }

    fn validate(&self, batch: &[(String, String)]) -> bool {
        let root = &self.root;
        let Some(parent) = root.parent() else {
            return false;
        };
        let stamp = || std::fs::metadata(root).and_then(|m| m.modified()).ok();
        if stamp() != Some(self.root_stamp)
            || !directory_root_is_live(root)
            || okf::is_wenlan_export(root)
        {
            return false;
        }
        let workers = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1);
        let width = batch.len().div_ceil(workers);
        let valid = std::thread::scope(|scope| {
            let tasks: Vec<_> = batch
                .chunks(width)
                .map(|group| {
                    scope.spawn(move || {
                        group.iter().all(|(file, hash)| {
                            let path = Path::new(file);
                            path.symlink_metadata().is_ok_and(|m| m.is_file())
                                && std::fs::read(path).is_ok_and(|bytes| {
                                    content_hash_bytes(&bytes) == *hash
                                        && !okf::bytes_are_deprecated_concept(root, path, &bytes)
                                })
                        })
                    })
                })
                .collect();
            tasks
                .into_iter()
                .map(|t| t.join().unwrap_or(false))
                .fold(true, |a, b| a & b)
        });
        valid
            && stamp() == Some(self.root_stamp)
            && std::fs::read(parent.join("knowledge-map.json"))
                .is_ok_and(|bytes| content_hash_bytes(&bytes) == self.digest)
    }
}

pub(in crate::source_routes) async fn resume(
    db: &Arc<MemoryDB>,
    source: &Source,
    limit: usize,
) -> Result<Option<DirectorySyncOutcome>, ServerError> {
    let Some(mut cursor) = INVENTORY.lock().ok().and_then(|mut slot| {
        let i = slot.as_ref()?;
        if i.owner.as_ptr() != Arc::as_ptr(db) || i.source != source.id {
            return None;
        }
        slot.take()
    }) else {
        return Ok(None);
    };
    if limit == 0
        || source.path != cursor.root
        || source.space != cursor.space
        || source.waiting_files != cursor.waiting as u64
        || source.file_count as usize != cursor.files
        || cursor.waiting <= limit
        || cursor.candidates.len() < limit
        // A newer page is on disk but its matching map has not swapped in.
        // It remains outstanding; it is not a runnable worker. Do not lose
        // the validated cursor and walk the entire tree on every refill.
        || db.count_unprepared_documents_for_source(&source.id).await?
            != db.awaiting_project_manifest(&source.id).await?
        || db.project_sync_pause(&source.id, true).await?.is_some()
        || db.count_exhausted_documents_for_source(&source.id).await? != 0
    {
        return Ok(None);
    }
    if let Some(space) = &source.space {
        if db.get_space(space).await?.is_none() {
            return Ok(None);
        }
    }
    let checked = tokio::task::spawn_blocking(move || {
        let batch: Vec<_> = cursor.candidates.drain(..limit).collect();
        cursor.validate(&batch).then_some((cursor, batch))
    })
    .await;
    let Ok(Some((cursor, batch))) = checked else {
        return Ok(None);
    };
    let changed = db.enqueue_project_documents(&source.id, &batch).await?;
    let queued = db.count_unprepared_documents_for_source(&source.id).await?;
    let waiting = cursor.waiting - changed;
    let stats = finalize_sync(
        db.clone(),
        &source.id,
        cursor.files,
        changed,
        0,
        0,
        0,
        0,
        Some(BatchCounts {
            queued_files: queued,
            waiting_files: waiting as u64,
            exhausted_files: db.count_exhausted_documents_for_source(&source.id).await?,
        }),
    )
    .await?;
    if changed == limit && stats.errors == 0 {
        cursor.save(waiting);
    }
    if std::env::var_os("WENLAN_INGEST_PROFILE").is_some() {
        tracing::warn!(
            "[project-refill] verified={} queued={} waiting={}",
            limit,
            changed,
            waiting
        );
    }
    Ok(Some(DirectorySyncOutcome {
        stats,
        newly_queued: changed,
        queued_paths: batch.into_iter().map(|(file, _)| file).collect(),
    }))
}
