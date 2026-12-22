from lineage import *
from audit import native_parse
from chats import sid,clean,content,dbmeta
import history,drafts,chats
MUSIC=re.compile(ACE+'|'+MM+r'|(?<![a-z])bulka\b|булк[ауиеой].{0,35}(?:музык|трек|студи)|foundation[- _]music[- _]lab|studio[- _]?iterations?|музыкал[ь]?н\w*.{0,16}студи|music[-_ ]studios\b|music-studio-core|acestep|(?<!\w)ace[-_ ]?studio\b|music[-_ ]?3[-_ ]?studio|(?<!\w)эйс(?:\b|[-_ ])|(?<!\w)ace\b.{0,20}(?:music|студи)|(?<!\w)мин[иы]макс',re.I)
def init_worker():
    drafts.UM=MUSIC;drafts.words=MUSIC
def process(task):
    p,ctx=task
    path,h,rows,cnt,bad=native_parse(p)
    found=ctx or any(MUSIC.search(x[3]) for x in rows)
    z=zs.ZstdCompressor(level=2);packed=[];seen=set()
    if found:
        for no,ts,role,s,raw,via,uid in rows:
            content_hash=sha(s.encode())
            scope='linked' if (ctx or MUSIC.search(s)) and not OTHER.search(s) else 'review'
            if via=='completed' and (role,content_hash) in seen:scope='review'
            seen.add((role,content_hash))
            packed.append((no,ts,role,uid,prepare(s,scope,via,raw,z)))
    return path,h,cnt,bad,found,packed
def main():
    idx=Index('music-history');c=connect('corpus')
    parents,ctx,omit=dbmeta()
    db=ro(HOME/'.codex/state_5.sqlite')
    contexts={id for id,cwd,title,first,origin in db.execute('select id,cwd,title,first_user_message,git_origin_url from threads') if MUSIC.search(' '.join(str(x or '') for x in (cwd,first,title,origin))) and id not in omit}
    seen={p for p, in c.execute("select distinct path from records where kind in ('claude','codex')")}
    inventory=connect('rust');paths=[p for p, in inventory.execute('select path from inventory') if p not in seen]
    total=collections.Counter();ids=set();selected=set()
    def accept(result):
        path,h,cnt,bad,found,packed=result
        if bad:idx.alert(path,'repair',bad)
        idx.inv(path,'related' if found else 'other',h,d=len(packed))
        total.update(cnt)
        if not found:return
        selected.add(path);ids.add(sid(P(path)))
        for no,ts,role,uid,body in packed:idx.insert('legacy-chat',path,body,no,ts,role,uid)
    with cf.ProcessPoolExecutor(max_workers=min(os.cpu_count() or 1,61),initializer=init_worker) as pool:
        for i,r in enumerate(pool.map(process,((p,sid(P(p)) in contexts or bool(MUSIC.search(str(P(p).parent)))) for p in paths),chunksize=2)):
            accept(r)
            if i%1000==0:idx.db.commit()
        for _ in range(len(parents)+1):
            extra={child for child,parent in parents.items() if parent in ids}-ids
            if not extra:break
            ids.update(extra)
        related=[p for p in paths if p not in selected and sid(P(p)) in ids]
        for r in pool.map(process,((p,True) for p in related),chunksize=2):accept(r)
        print('additional sessions',len(selected),'including related',len(related),flush=True)
        jobs=[(p,'related') for p in paths+list(seen) if '.claude' in p]
        for path,rows,errors in pool.map(drafts.examine,jobs,chunksize=4):
            if errors:idx.alert(path,'draft-parse',errors)
            for no,seq,meta,ts,body in rows:idx.insert('legacy-draft',path,body,f'{no}:{seq}',ts,'assistant',meta)
    history.UM=MUSIC;chats.UM=MUSIC
    history.exports(idx)
    idx.db.execute("update evidence set scope='linked' where scope='ums'")
    idx.finish()
