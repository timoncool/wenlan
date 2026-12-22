use anyhow::Result;
use clap::{Args, Subcommand};
use std::path::PathBuf;
use wenlan_core::project_batch;

#[derive(Args)]
pub struct Batch {
    /// Local project workspace containing project.json. Not the source repository.
    #[arg(long)]
    workspace: PathBuf,
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Reconstruct and check every document. No provider access.
    Audit,
    /// Offline: calculate source changes and missing edit targets, preserving the entire active queue.
    Delta,
    /// Rebuild unsubmitted requests plus new documents locally. Keeps all paid work.
    Stage,
    /// Adopt an independently reproduced projection in the existing queue, offline.
    Adopt {
        #[arg(long)]
        projection: String,
    },
    /// Prepare content-addressed JSONL and a reversible source map locally.
    Prepare,
    /// Reread and verify the complete ledger and planned provider inputs.
    Verify,
    /// Account for every returned claim, relation and fragment, locally. Does not authorize new charges.
    Review,
    /// Last persisted counts and reservations (local, never polls or submits).
    Status,
    /// Inspect the native linked pages offline without a daemon or an API call.
    Preview,
    /// Wait for in-flight batches, download and check each as it finishes. No new jobs.
    Wait {
        #[arg(long)]
        key_file: PathBuf,
    },
    /// Materialize verified knowledge and synchronize it with a local Wenlan Space.
    Apply {
        #[arg(long)]
        target_space: String,
    },
    /// Reconcile previously submitted work, then fill at most three slots.
    Advance {
        #[arg(long)]
        key_file: PathBuf,
        /// Only collect/check returning packets; never submit new work.
        #[arg(long)]
        collect_only: bool,
    },
}
pub async fn run(args: Batch) -> Result<()> {
    let root = args.workspace.canonicalize()?;
    let stats = match args.action {
        Action::Audit => project_batch::prepare(&root, true).await?,
        Action::Delta => project_batch::delta(&root).await?,
        Action::Stage => project_batch::stage(&root).await?,
        Action::Adopt { projection } => project_batch::adopt(&root, &projection)?,
        Action::Prepare => project_batch::prepare(&root, false).await?,
        Action::Verify => project_batch::verify(&root).await?,
        Action::Review => project_batch::review(&root)?,
        Action::Status => project_batch::status(&root)?,
        Action::Preview => project_batch::materialize(&root)?,
        Action::Wait { key_file } => project_batch::wait_for_wave(&root, &key_file).await?,
        Action::Apply {
            target_space: space,
        } => {
            anyhow::ensure!(!space.trim().is_empty(), "empty Space");
            let client = crate::client::WenlanClient::for_project_import(&space)?;
            let mut result = project_batch::materialize(&root)?;
            let dir = root.join("knowledge").canonicalize()?;
            let source = super::ingest::register_source(
                &client,
                super::ingest::SourceKind::Okf,
                &dir.to_string_lossy(),
            )
            .await?;
            anyhow::ensure!(
                source.space.as_deref() == Some(&space),
                "source registered in a different Space"
            );
            let mut sync = client.sync_source(&source.id).await?;
            let mut ingested = sync.ingested;
            let mut rounds = 1;
            while std::env::var("WENLAN_BATCH_ONLY").as_deref() == Ok("1") {
                anyhow::ensure!(
                    sync.errors == 0 && sync.paused.is_none(),
                    "OKF import paused or failed"
                );
                let remaining = sync.queued_files.unwrap_or(0) + sync.waiting_files.unwrap_or(0);
                if remaining == 0 {
                    break;
                }
                let next = client.sync_source(&source.id).await?;
                let after = next.queued_files.unwrap_or(0) + next.waiting_files.unwrap_or(0);
                anyhow::ensure!(
                    after < remaining,
                    "no import progress: {after} remaining; check daemon and source"
                );
                ingested += next.ingested;
                rounds += 1;
                sync = next;
            }
            result["sync_rounds"] = serde_json::json!(rounds);
            result["ingested_total"] = serde_json::json!(ingested);
            anyhow::ensure!(sync.errors == 0, "knowledge sync reported errors");
            result["sync"] = serde_json::json!({"files":sync.files_found,"ingested":sync.ingested,"skipped":sync.skipped,"queued":sync.queued_files,"waiting":sync.waiting_files,"paused":sync.paused});
            result
        }
        Action::Advance {
            key_file,
            collect_only,
        } => project_batch::advance(&root, &key_file, collect_only).await?,
    };
    println!("{}", serde_json::to_string_pretty(&stats)?);
    Ok(())
}
