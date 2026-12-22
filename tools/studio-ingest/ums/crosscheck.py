from archives import *
def match_group(paths):
    enc=zs.ZstdCompressor(level=2);out=[]
    for p,mode in paths:
        d=norm(p)
        if ext(p)=='jsonl' or '/.claude/projects/' in d and 'memory' not in d or '/.codex/sessions/' in d:
            out.append((str(p),'typed-history-only','',None));continue
        if any(x in d for x in OMIT) or PRIVATE.search(d) or EXCLUDE.search(d):
            out.append((str(p),'private/system','',None));continue
        try:
            b=p.read_bytes();h=sha(b)
            if b'\0' in b[:4096]:out.append((str(p),'binary',h,None));continue
            s=b.decode('utf-8-sig','replace')
            if not (UM.search(s) or UM.search(d) or mode=='linked-research'):
                out.append((str(p),'not-ums',h,None));continue
            data=prepare(s,'review',mode,h,enc)
            out.append((str(p),'review' if data else 'empty',h,data))
        except OSError as e:out.append((str(p),type(e).__name__,'',None))
    return out
def main():
    if (OUT/'paths.sqlite').exists():merge('paths');return
    idx=Index('paths');db=connect('files')
    fix=connect('archives')
    for path, in fix.execute("select path from alerts where reason='archive-error'"):
        for p,why,h,stamp,body in inspect_archive((path,'worktree')):
            idx.inv(p,why,h,stamp)
            if why=='archive-error':idx.alert(p,why,stamp)
            if body:idx.insert('archive-version',p,body,stamp=stamp)
    paths=[(P(p),'content-check') for p, in db.execute("select path from inventory where verdict='other-code'")]
    for root in [T/'ACE-Music-Flash-Benchmark',M/'_refs/YuE2-ComfyUI']:
        paths.extend((p,'linked-research') for p,_ in walk(root,'research',idx) if ext(p) in EXT)
    for p in T.iterdir():
        if p.is_file() and ext(p) in EXT-DOC and not p.name.lower().startswith(('wenlan','swarmvault','kb-audit','recovery-wenlan')) and not db.execute('select 1 from inventory where path=?',(str(p),)).fetchone():
            paths.append((p,'loose-file'))
    stats=collections.Counter()
    with cf.ProcessPoolExecutor(max_workers=min(os.cpu_count() or 1,61)) as pool:
        for group in pool.map(match_group,(paths[i:i+64] for i in range(0,len(paths),64))):
            for p,why,h,body in group:
                stats[why]+=1
                idx.inv(p,why,h)
                if body:idx.insert('cross-check',p,body,stamp=utc(P(p).stat().st_mtime))
                if why.endswith('Error'):idx.alert(p,why)
    idx.finish();print(dict(stats),flush=True)
    merge('paths')
