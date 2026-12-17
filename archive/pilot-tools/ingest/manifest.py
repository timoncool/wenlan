from pathlib import Path
import json,sys
root=Path("F:/AI/Wenlan")
c=Path.home()/".codex"
out=Path(sys.argv[1])
items=[]
for line in (root/'audit/history.jsonl').open('rb'):
 r=json.loads(line)
 if r['files']:items.append(dict(kind='claude',path=r['path'],id=r['sid'],agent=r['child'],topics=list(r['topics']),expected=r['messages']))
paths={f.stem[-36:]:str(f) for f in (c/'sessions').rglob('rollout-*.jsonl')}
for r in json.loads((root/'expanded/metadata/codex-selected.json').read_bytes()):
 items.append(dict(kind='codex',path=paths.get(r['id']),id=r['id'],agent=r['agent'],topics=r['topics'],expected=r['messages']))
out.write_text(json.dumps(dict(db=str(c/'thread_history_1.sqlite'),sources=items),ensure_ascii=False),'utf8')
print(len(items))
