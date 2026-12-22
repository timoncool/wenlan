from files import *
from verify import connect
from check import merge
EXEC={'stdout','stderr','raw_log','raw_logs','execution_log','command_output','terminal_output','tool_result','tool_output','run_log','log'}
def clean_json(obj,stats):
    if isinstance(obj,list):return [clean_json(v,stats) for v in obj]
    if not isinstance(obj,dict):return obj
    out={}
    for k,v in obj.items():
        if k.lower() in EXEC and isinstance(v,str) and ('\n' in v or '\r' in v):
            stats[k]+=1;out[k]={'execution_output_sha256':sha(v.encode())}
        else:out[k]=clean_json(v,stats)
    return out
def field_doc(row):
    p,why,raw=row;path=P(p)
    b=path.read_bytes();h=sha(b)
    assert not raw or raw==h,p
    s=b.decode('utf-8-sig');stats=collections.Counter()
    try:
        v=j.loads(s);obj=clean_json(v,stats)
        assert not isinstance(v,dict) or set(v)==set(obj)
        if stats:s=j.dumps(obj,option=j.OPT_INDENT_2).decode()
    except j.JSONDecodeError:stats['non-standard-json']+=1
    kind='qa-source' if why=='text' else 'archive-structure'
    return (p,why,h,kind,utc(path.stat().st_mtime),prepare(s,'review','full-structure',h,zs.ZstdCompressor(level=2)),stats)
def check_primary(group):
    pack=batch(group)
    result=[]
    for path,verdict,h,stamp,data in pack:
        if verdict=='text' and data[1]:result.append((path,h,data[1][3]))
    return result
def main():
    if (OUT/'fields.sqlite').exists():merge('fields');return
    idx=Index('fields');db=connect('corpus')
    idx.db.execute('create table credential_refs(name text,source text,line int,origin text)')
    stats=collections.Counter()
    data=db.execute("""select distinct path,verdict,checksum from inventory where stage in ('files','extra') and
      (verdict in ('structured','run-metadata') or path in (select path from records where kind='qa-task'))
      and path not like '%hf-vocab.json'""").fetchall()
    files=[(PRIMARY/name,'current') for name in j.loads((OUT/'worktrees.json').read_bytes())[str(PRIMARY)]['files']]
    missing=[];total=0
    with cf.ProcessPoolExecutor(max_workers=min(os.cpu_count() or 1,61)) as pool:
        for p,why,h,kind,ts,body,marks in pool.map(field_doc,data,chunksize=8):
            idx.inv(p,'full-structure',h,j.dumps(dict(marks)).decode())
            idx.insert(kind,p,body,stamp=ts,meta=j.dumps(dict(marks)).decode())
            stats.update(marks)
        for group in pool.map(check_primary,(files[i:i+8] for i in range(0,len(files),8))):
            for p,h,digest in group:
                total+=1
                if not db.execute('select 1 from records where path=? and raw=? and digest=?',(p,h,digest)).fetchone():missing.append(p)
    for p, in db.execute("select path from inventory where verdict='protected' and path like '%.env.docker'"):
        for n,line in enumerate(P(p).read_text('utf-8-sig',errors='replace').splitlines(),1):
            m=re.match(r'\s*(?:export\s+)?([a-zA-Z_][a-zA-Z0-9_]*)\s*=',line)
            if m:
                idx.db.execute('insert into credential_refs values(?,?,?,?)',(m[1],p,n,'config-reference'))
                idx.add('credential-ref',p,m[1],'linked','config-reference',n)
        idx.inv(p,'config-reference')
    idx.finish()
    report('field-audit',dict(full_structures=len(data),removed_execution_fields=stats,parallel_primary_count=total,parallel_primary_mismatch=missing))
    print('structures',len(data),dict(stats),'parallel parity',total,len(missing),flush=True)
    merge('fields')
