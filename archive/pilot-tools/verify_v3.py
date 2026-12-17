from pathlib import Path as P
import sqlite3,hashlib,json,time,collections,shutil,sys
b=P('F:/AI/Wenlan');s=b/'studios';x=b/'expanded';m=x/'metadata';dbpath=b/'studios-giga/memorydb/origin_memory.db'
def read(file):return json.loads(file.read_bytes())
def connect():return sqlite3.connect(dbpath.as_uri()+'?mode=ro',uri=True,timeout=25)
def status():
 con=connect()
 try:
  n=con.execute("select count(*) from source_sync_state where source_id='obsidian-studios'").fetchone()[0]
  count=con.execute('select count(*) from memories').fetchone()[0]
  null=con.execute("select count(*) from memories where embedding is null").fetchone()[0]
  return dict(time=time.strftime('%Y-%m-%d %H:%M:%S'),files=n,total=count,embedded=count-null,queue=null,freeGB=round(shutil.disk_usage(b).free/1e9,2),walGB=round(P(str(dbpath)+'-wal').stat().st_size/1e9,2) if P(str(dbpath)+'-wal').exists() else 0)
 finally:con.close()
def verify():
 published=read(m/'published-v3.json');expected={s/'knowledge-v3'/path:h for path,h,_ in published}
 original={f for f in s.rglob('*.md') if 'knowledge-v3' not in f.parts}
 con=connect()
 mapped={P(p):h for p,h in con.execute("select file_path,content_hash from source_sync_state where source_id='obsidian-studios'")}
 present=collections.Counter()
 counts=collections.Counter()
 for k,n in con.execute("select source_id,count(*) from memories where source_id like 'obsidian-studios::%' group by source_id"):
  p=P(k.split('::')[1]);present[p]+=n;counts[p.parent.name]+=n
 dims=con.execute("select length(embedding),count(*) from memories group by length(embedding)").fetchall()
 con.close()
 wrong=[];missing=[];empty=[];changed=[]
 for p in sorted(original|set(expected)):
  if not p.exists():missing.append(str(p));continue
  h=hashlib.sha256(p.read_bytes()).hexdigest()
  if expected.get(p,h)!=h:changed.append(str(p))
  if mapped.get(p)!=h:wrong.append(str(p))
  if not present[p]:empty.append(str(p))
 lost=read(m/'codex-unresolved.json');rec={r['id']:r for r in read(m/'recovered.json')}
 unrepresented=[r['id'] for r in lost if rec[r['id']]['count'] and not any(f in present for f in (s/'knowledge-v3/codex').glob(r['id']+'-*'))]
 result=dict(status=status(),original=len(original),new=len(expected),registered=len(mapped),indexed_docs=len(present),missing=missing,changed=changed,hash_mismatch=wrong,not_indexed=empty,dimensions=dims,chunks_per_group=counts,missing_recovered_sessions=unrepresented)
 (m/'verified-v3.json').write_text(json.dumps(result,ensure_ascii=False,indent=2),'utf8')
 print({k:(len(v) if isinstance(v,list) and k!='dimensions' else v) for k,v in result.items()},flush=True)
if __name__=='__main__':
 if 'watch' in sys.argv:
  while True:
   d=status();print(json.dumps(d),flush=True)
   if d['freeGB']<8 or (b/'audit/sync-v3.json').exists() and not d['queue']:break
   time.sleep(60)
  if not d['queue']:verify()
 elif 'status' in sys.argv:print(status())
 else:verify()
