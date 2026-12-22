"""Session::parse over primary files. Compare by role, message bytes and position."""
from chats import *
from support import Native
import threading,subprocess
EXE=P(__file__).parent.parent/'target/release/ums.exe'
local=threading.local();helpers=[]
def native_parse(path):
    if not hasattr(local,'helper'):
        h=Native.__new__(Native)
        h.proc=subprocess.Popen([str(EXE)],stdin=subprocess.PIPE,stdout=subprocess.PIPE)
        local.helper=h;helpers.append(h)
    p=P(path);is_codex='.codex' in p.parts
    data=[];fixes=0;hh=hashlib.sha256();lines=[];size=0;offset=0
    def send():
        nonlocal size,offset
        for a in j.loads(local.helper.call(b''.join(lines),2 if is_codex else 1)):
            a[0]+=offset
            data.append(a)
        offset+=len(lines);lines.clear();size=0
    with p.open('rb') as f:
        source=io.BufferedReader(zs.ZstdDecompressor().stream_reader(f),1048576) if p.suffix=='.zst' else f
        it=enumerate(source,1)
        for no,b in it:
            hh.update(b)
            if p.name.startswith('84fa82a5-') and no==97116:
                rest=[r for _,r in itertools.islice(it,15)]
                for r in rest:hh.update(r)
                b=b' '.join([b.rstrip(b'\r\n')]+[r.rstrip(b'\r\n') for r in rest])+b'\n'*16
                fixes+=1
            if is_codex and not any(k in b[:320] for k in (b'"message"',b'"user_message"',b'"agent_message"',b'"item_completed"')):
                b=b'\n'
            if b'\x00' in b or p.name.startswith('84fa82a5-') and no==97116:
                if not b.strip(b'\0 \n\r\t'):b=b'\n'
                else:
                    try:b=json.dumps(json.loads(b,strict=False),ensure_ascii=False).encode('utf8','replace')+b'\n'*max(1,b.count(b'\n'))
                    except Exception:pass
            lines.append(b);size+=len(b)
            if size>=16777216:send()
        if lines:send()
    h=hh.hexdigest()
    counts=collections.Counter();rows=[];bad=[]
    for no,via,role,text,ts,uid in data:
        if via=='bad':
            bad.append(no);continue
        counts[via]+=1
        s=clean(text)
        if s:rows.append((no,ts,role,s,sha(text.encode()),via,uid or ''))
    if bad:
        with (zs.open(p,'rb') if p.suffix=='.zst' else p.open('rb')) as src:
            lines={n-1:x for n,x in enumerate(src,1) if n in bad}
        for no in bad[:]:
            t=lines[no-1]
            if not t.strip(b'\0\r\t '):bad.remove(no);counts['padding']+=1;continue
            try:v=json.loads(t,strict=False)
            except Exception:continue
            try:bb=j.dumps(v)
            except Exception:bb=json.dumps(v,ensure_ascii=False).encode('utf8','replace')
            for _,via,role,text,ts,uid in j.loads(local.helper.call(bb,2 if is_codex else 1)):
                if via!='bad' and clean(text):rows.append((no,ts,role,clean(text),sha(text.encode()),via,uid or ''))
            bad.remove(no);fixes+=1
    counts['repair']=fixes
    return path,h,rows,counts,bad
def main():
    idx=Index('rust')
    c=ro(OUT/'chats.sqlite')
    existing=collections.defaultdict(lambda:collections.defaultdict(set))
    for p,pos,role,h,digest in c.execute('select path,pos,actor,raw,digest from evidence'):
        existing[p][role,h].add(pos);existing[p][role,digest].add(pos)
    parents,ctx,omit=dbmeta()
    scan={p:(verdict,h) for p,verdict,h in c.execute('select path,verdict,checksum from inventory') if not verdict.startswith('guardian')}
    for root in (HOME/'.claude/projects',HOME/'.codex/sessions',HOME/'.codex/archived_sessions'):
        for p in root.rglob('*.jsonl*'):
            if p.name.endswith(('.jsonl','.jsonl.bak','.jsonl.zst')) and sid(p) not in omit:scan.setdefault(str(p),('new',''))
    stats=collections.Counter()
    idx.db.execute('create table aligned(path text,pos integer,via text,actor text,stamp text,uid text,digest text,alignment text)')
    with cf.ThreadPoolExecutor(max_workers=os.cpu_count()) as pool:
        for i,(path,h,rows,cnt,bad) in enumerate(pool.map(native_parse,scan)):
            stats.update(cnt)
            if bad:idx.alert(path,'malformed',bad)
            verdict,old=scan[path]
            if old!=h:stats['changes']+=1
            hit=path in existing or ctx.get(sid(P(path))) or any(UM.search(r[3]) for r in rows)
            idx.inv(path,'related' if hit else 'other',h,j.dumps(dict(cnt)).decode())
            if not hit:continue
            lookup=existing[path]
            extra=[];represented=set()
            for r in rows:
                no,ts,role,s,raw,via,uid=r
                dig=sha(MASK.sub('[REDACTED]',s).encode())
                pos=lookup.get((role,raw)) or lookup.get((role,dig))
                key=(role,dig)
                if pos and str(no) in pos:why='same-position'
                elif pos:why='mirrored'
                elif key in represented:why='same-text'
                else:why='supplement';extra.append(r)
                represented.add(key)
                stats[why]+=1
                idx.db.execute('insert into aligned values(?,?,?,?,?,?,?,?)',(path,no,via,role,ts,uid,dig,why))
            if extra:
                # Remain explicit about mirror positions and the source of each supplement.
                place(idx,'rust-supplement',path,extra,bool(ctx.get(sid(P(path)))))
            if i%1000==0:idx.db.commit()
    for h in helpers:h.close()
    idx.db.execute('create index match on aligned(path,pos)')
    stats['sources']=len(scan)
    report('rust-pass',dict(stats))
    print(dict(stats))
    idx.finish()
