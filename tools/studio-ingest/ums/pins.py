"""Verify actual UMS catalogue bytes and attach the local Git trees for pinned engines."""
from check import git_blobs, merge
from verify import connect
from files import *
from urllib.parse import urlsplit

CAT=PRIMARY/'docs/components/1/components.json'
DEST=PRIMARY/'docs/component-channel/targets'
ENGINES={'acestep-cpp':'acestep.cpp','minimaxmusic-cpp':'minimaxmusic.cpp','yue2-cpp':'yue2.cpp','hotstep':'HOT-Step-CPP','audio.cpp':'audio.cpp','acemusic-cpp':'acemusic-cpp-1220','signal':'ums-signal-1220'}
DATA=P('F:/AI/YuE2 Studio/data')
def targets():
    x=j.loads(CAT.read_bytes())
    manifest=sorted((PRIMARY/'distribution/components-src').glob('*.json'))+sorted((PRIMARY/'engines').glob('*.json'))+sorted(DEST.glob('*.json'))+[CAT,PRIMARY/'config/adapter-catalog.json']
    pins=collections.defaultdict(set)
    for e in x['engines']:pins[(e['engine'],e['revision'])].add(e['platform'])
    for p in (PRIMARY/'engines').glob('*.json'):
        e=j.loads(p.read_bytes())
        name={'signal':'signal','HOT-Step-CPP':'hotstep','yue2.cpp':'yue2-cpp'}[P(e['repository']).stem]
        pins[(name,e['commit'])].add(p.name)
    for k in x['files']:
        mt=re.match(r'recipe-(hotstep|acpp|acemusic-cpp)-([0-9a-f]{8})-',k)
        if mt:pins[('audio.cpp' if mt[1]=='acpp' else mt[1],mt[2])].add(k)
    for p in DEST.glob('*.music-engine-catalog.json'):
        for e in j.loads(p.read_bytes())['engines']:pins[e['id'],e['version']].add(p.name)
    for p in (DATA/'native-music-runtimes/runtime').glob('*'):
        mt=re.match(r'(?:recipe-)?(acestep-cpp|minimaxmusic-cpp|acemusic-cpp|hotstep|acpp)-([0-9a-f]+)',p.name)
        if mt:pins[('audio.cpp' if mt[1]=='acpp' else mt[1],mt[2])].add('installed:'+p.name)
    resolved=collections.defaultdict(set);missing=[]
    for (name,rev),why in pins.items():
        try:
            assert re.fullmatch('[a-f0-9]{7,40}',rev)
            commit=git(M/ENGINES[name],'rev-parse','--verify',rev+'^{commit}').decode().strip()
            resolved[(name,commit)].update(why)
        except (KeyError,subprocess.CalledProcessError):missing.append((name,rev))
    return x,manifest,resolved,missing

def tree(pair):
    name,commit=pair[:2];repo=P(pair[2]) if len(pair)>2 else M/ENGINES[name];rows=[];files=[]
    raw=git(repo,'ls-tree','-rz',commit)
    for line in raw.split(b'\0'):
        if not line:continue
        header,path=line.split(b'\t',1);mode,kind,oid=header.split()
        rel=path.decode('utf8','strict');p=P(rel)
        origin=str(repo)+'@'+commit+'!'+rel
        if kind!=b'blob':status='submodule'
        elif PRIVATE.search(norm(p)) and not name_is_source(p):status='protected'
        elif EXCLUDE.search(norm(p)) or ext(p)=='log':status='technical'
        elif ext(p) in ('png','gif','jpg','webp','mp3','wav','ttf','woff2','gguf','dll','exe','zip','onnx','bin','mp4','ogg','safetensors','ico','icns','pdf'):status='asset'
        else:
            files.append((origin,oid));continue
        rows.append((origin,status,'',oid.decode(),None))
    z=zs.ZstdCompressor(level=2)
    for (origin,oid),blob in zip(files,git_blobs(str(repo),(v for _,v in files)),strict=True):
        body=None;h=''
        if blob is None:status='no-blob'
        else:
            h=sha(blob)
            if not blob.strip():status='empty'
            elif b'\0' in blob[:8192] and not blob.startswith((b'\xff\xfe',b'\xfe\xff')):status='binary'
            else:
                try:s=blob.decode('utf16' if blob.startswith((b'\xff\xfe',b'\xfe\xff')) else 'utf-8-sig')
                except UnicodeDecodeError:
                    if ext(P(origin)) not in EXT:rows.append((origin,'non-utf8',h,oid.decode(),None));continue
                    s=blob.decode('cp1251','replace')
                body=prepare(s,'reference','pinned-source',h,z)
                status='pin-text' if body else 'blank'
        rows.append((origin,status,h,oid.decode(),body))
    return rows

def main():
    x,paths,refs,missing=targets()
    if not (OUT/'pins.sqlite').exists():
        ix=Index('pins')
        with cf.ProcessPoolExecutor(max_workers=min(os.cpu_count() or 1,len(refs))) as pool:
            for (name,rev),rows in zip(refs,pool.map(tree,refs)):
                for p,reason,h,oid,b in rows:
                    ix.inv(p,reason,h,oid)
                    if b:ix.insert('pinned-source',p,b,rev,meta=name+':'+oid)
                    if reason=='no-blob':ix.alert(p,reason)
                print(name,rev[:10],len(rows),flush=True)
        ix.finish()
    db=connect('pins')
    assert db.execute("select 1 from sqlite_master where name='dig'").fetchone()
    merge('pins')
    verify()

def verify():
    x,paths,refs,missing=targets();db=connect('corpus');status={}
    for path in paths:
        b=path.read_bytes()
        status[str(path)]={'sha256':sha(b),'match':bool(db.execute('select 1 from records where path=? and raw=? and digest=?',(str(path),sha(b),sha(canon(b.decode('utf-8-sig')).encode()))).fetchone())}
    trees=[]
    for (n,rev),why in refs.items():
        root=M/ENGINES[n];tree_entries={}
        for row in git(root,'ls-tree','-rz',rev).split(b'\0'):
            if row:
                hdr,rel=row.split(b'\t',1)
                tree_entries[str(root)+'@'+rev+'!'+rel.decode()]=hdr.split()[-1].decode()
        actual={p:oid for p,oid in db.execute("select path,detail from inventory where stage='pins' and path like ?",(str(root)+'@'+rev+'!%',))}
        counts=dict(db.execute("select verdict,count(*) from inventory where stage='pins' and path like ? group by 1",(str(root)+'@'+rev+'!%',)))
        trees.append(dict(engine=n,commit=rev,why=sorted(why),entries=len(tree_entries),same_manifest=tree_entries==actual,states=counts))
    unlinked=db.execute("""select count(*) from inventory i where stage='pins' and verdict='pin-text' and not exists(select 1 from records r where r.path=i.path and r.raw=i.checksum)""").fetchone()[0]
    out=dict(manifests=status,missing_pins=missing,trees=trees,unlinked=unlinked,profiles={k:[i['id'] for i in v] for k,v in x['sets'].items()},
        components={k:{'kind':v['kind'],'source':urlsplit(v.get('url','')).hostname,'sha256':v.get('sha256')} for k,v in x['files'].items()},
        runtime_entries=len(x['engines']),voices=len(x['voices']['voices']),adapters=len(x['adapter_catalog']['adapters']),community=len(x['community_models']['models']))
    out['checked']=not(missing or unlinked) and all(z['match'] for z in status.values()) and all(t['same_manifest'] and not t['states'].get('no-blob') for t in trees)
    report('component-check',out)
    print('manifest match',sum(t['match'] for t in status.values()),len(paths),'trees',len(trees),'missing',missing,'unlinked',unlinked,'checked',out['checked'],flush=True)
