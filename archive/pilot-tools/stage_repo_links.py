"""Stage only derived release summaries. No edits to indexed Markdown or database."""
import json,re,hashlib
from pathlib import Path
from repo_refs import references
base=Path("F:/AI/Wenlan")
docs=json.loads((base/"wiki-stage/corpus-v2/inventory.json").read_bytes())["docs"]
out=Path(__file__).parent/"link-corrections"
out.mkdir(exist_ok=True)
results=[]
for doc in docs:
    if doc["group"] not in {"issues","pull-requests"}:continue
    path=Path(doc["path"])
    repo,num=re.search(r"([\w.-]+) #(\d+)\b",doc["heading"]).groups()
    data=(base/"studios"/path).read_bytes()
    assert hashlib.sha256(data).hexdigest()==doc["sha"]
    lines=data.decode().splitlines(keepends=True)
    start=next((i for i,l in enumerate(lines) if l.startswith("## Релизы и ссылки (упоминание само по себе")),None)
    if start is None:continue
    i=start+1
    keep=[];removed=[]
    while i+1<len(lines):
        m=re.match(r"\d{4}-\d\d-\d\d .+? — (?:Исправления|Упоминание), ссылка #(\d+) • https://github\.com/timoncool/"+re.escape(repo)+"/releases/tag/",lines[i])
        if not m:break
        targets=references(lines[i+1],repo)
        n=int(m[1])
        if (repo.casefold(),n) not in targets and any(name!=repo.casefold() and ref==n for name,ref in targets):
            removed.append([i+1,i+2])
        else:keep.extend(lines[i:i+2])
        i+=2
    if not removed:continue
    if not keep and i<len(lines) and lines[i].strip() and not lines[i].startswith("## "):raise ValueError(path)
    corrected="".join(lines[:start]+([lines[start]]+keep if keep else [])+lines[i:]).encode()
    dest=out/path;dest.parent.mkdir(exist_ok=True,parents=True);dest.write_bytes(corrected)
    results.append(dict(path=doc["path"],original=doc["sha"],updated=hashlib.sha256(corrected).hexdigest(),removed=removed))
(out/"manifest.json").write_text(json.dumps(results,indent=1),"utf8")
print(len(results),"documents",sum(len(x["removed"]) for x in results),"foreign mentions",[(x["path"],len(x["removed"])) for x in results][:12])
