from pathlib import Path
import shutil
root=Path('F:/AI/Wenlan/fork/crates/wenlan-cli/src')
shutil.copyfile('kb-audit-1216/sse.rs',root/'commands/sse.rs')
shutil.copyfile('kb-audit-1216/review.rs',root/'commands/review.rs')
shutil.copyfile('kb-audit-1216/pages_local.rs',root/'commands/pages_local.rs')
shutil.copyfile('kb-audit-1216/answers.rs',root/'commands/answers.rs')
shutil.copyfile('kb-audit-1216/timeline.rs',root/'commands/timeline.rs')
shutil.copyfile('kb-audit-1216/topics.rs',root/'commands/topics.rs')
shutil.copyfile('kb-audit-1216/digest.rs',root/'commands/digest.rs')
shutil.copyfile('kb-audit-1216/corpus.rs',root/'commands/corpus.rs')
shutil.copyfile('kb-audit-1216/worker.rs',root/'commands/worker.rs')
shutil.copyfile('kb-audit-1216/wiki_steep.rs',root/'commands/wiki_steep.rs')
shutil.copyfile('kb-audit-1216/wiki_local.rs',root/'commands/wiki_local.rs')
def edit(file,a,b,n=1):
 p=root/file;t=p.read_text('utf8')
 if b in t:return
 assert t.count(a)==n
 p.write_text(t.replace(a,b),'utf8')
edit('commands/mod.rs','pub mod wiki_refresh;','pub mod wiki_refresh;\npub mod wiki_local;')
edit('commands/wiki.rs','pub enum WikiCommand {','''pub enum WikiCommand {
    /// Generate evidence-checked Russian Markdown with local Seppia; no daemon or publishing.
    Synthesize(super::wiki_local::LocalWiki),''')
edit('commands/wiki.rs','WikiCommand::Refresh(_) | WikiCommand::Workflow(_)', 'WikiCommand::Synthesize(_) | WikiCommand::Refresh(_) | WikiCommand::Workflow(_)',2)
edit('main.rs','        return match cli.command {\n            Commands::Wiki {','''        return match cli.command {
            Commands::Wiki { command: commands::wiki::WikiCommand::Synthesize(args) } => {
                commands::wiki_local::run(args).await?;
                Ok(ExitCode::SUCCESS)
            }
            Commands::Wiki {''')
