"""Install only source and lockfiles in the fork, never local data or binaries."""
from pathlib import Path
import shutil
root=Path(__file__).parent
dest=Path("F:/AI/Wenlan/fork/tools/studio-ingest")
src=root/"ingest"
for f in [src/"Cargo.toml",src/"Cargo.lock",*sorted((src/"src").rglob("*.rs")),*sorted((src/"tests").rglob("*.rs"))]:
    relative=f.relative_to(src)
    target=dest/relative
    target.parent.mkdir(exist_ok=True,parents=True)
    text=f.read_text("utf8")
    if f.name=="history.rs":
        text=text.replace("../../../timeline.rs","../../../../crates/wenlan-cli/src/commands/timeline.rs")
    elif f.name=="stream.rs":
        text=text.replace("../../sse.rs","../../../crates/wenlan-cli/src/commands/sse.rs")
    if not target.exists() or target.read_text("utf8")!=text:
        if target.exists():raise RuntimeError(f"review existing file {target}")
        target.write_text(text,"utf8")
print(dest)
