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
    /// Prepare content-addressed JSONL and a reversible source map locally.
    Prepare,
    /// Reread and verify the complete ledger and planned provider inputs.
    Verify,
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
        Action::Prepare => project_batch::prepare(&root, false).await?,
        Action::Verify => project_batch::verify(&root).await?,
        Action::Advance {
            key_file,
            collect_only,
        } => project_batch::advance(&root, &key_file, collect_only).await?,
    };
    println!("{}", serde_json::to_string_pretty(&stats)?);
    Ok(())
}
