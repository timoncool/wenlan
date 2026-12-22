from support import *
import concurrent.futures as cf,itertools,time
from functools import lru_cache
DOC=set('md mdx rst adoc markdown txt tex org pdf docx rtf htm html'.split())
EXT=DOC|set('rs py pyw c cpp cxx cc cu cuh h hpp hxx hh swift m mm js mjs cjs jsx ts tsx vue svelte go kt java css scss sass json jsonc json5 jsonl toml yaml yml sql cmd ps1 bat sh cmake rb lua zig dart glsl wgsl xml proto bash zsh cs csv tsv asm metal cl ini cfg conf example patch diff nsh nsi plist gitattributes gitignore resume lock appcache ipynb sh psd1 psm1 fish in hip rc frag vert wsl gradle r cppm manifest po properties'.split())
IGNORE=set('.git node_modules .venv venv .next target .cache .turbo __pycache__ .nuxt .svelte-kit .vite .gradle .yarn .pnpm site-packages cmakefiles .cargo .vs .terraform .sass-cache webview-data .wrangler .vsix tool-results .pytest_cache .ruff_cache .mypy_cache _deps _worker-temp .tox .uv snapshots.cache .angular'.split())
EXCLUDE=re.compile(r'(?:^|/)(?:stdout|stderr|access.log|user-words-session-|_prevchat|(?:build|cargo|cmake|session|command|console|execution|debug)[-_]?(?:output|log)[.-]|(?:wiz-[a-z]\.csv)|(?:vocab|tokenizer|merges|special_tokens_map)\.(?:txt|json)$|.*\.min\.(css|js)$|.*\.log[.-]|.*\.d\.ts\.map$|.*\.trace\.|.*\.pyc$|.*\.output\.|.*\.bundle\.js$)|/(?:wiz|logs?|traces?|browsermetrics|cache|dist/assets|sessions-dump)/')
PRIVATE=re.compile(r'(?:^|/)(?:\.env(?:\.|$)|credentials?(?:\.|$)|auth\.json|.*\.(?:pfx|key|pem|kdbx)|id_rsa|\.npmrc|\.netrc|secrets?(?:[./]|$)|cookies\.|passwords\.)')
REF=re.compile(r'/(?:third[-_]?party|external|vendor|vendored|deps|ggml|repo-audit|master-audit|yue2-refs|references?|node-qa-[^/]+|multi\d+-qa-[^/]+|signal-qa-[^/]+|rust-audit|examples/data|rvc-voice-catalog-[^/]+|fixtures|snapshots|models|bundled|\.venv[^/]*)/')
RULE=re.compile(r'/(?:studio-iteration|studio-cluster|studio-iterations)(?:/|\.|$)|/(?:code[x]-system(?:\.legacy[^/]*)?|contract|studio-iteration|studio-cluster|lessons)\.md$|/(?:agents|claude)\.md$')
MECH=re.compile(r'(?m)^(?:\[\d+/\d+\] (?:Building|Linking)|\s*\d+>\w+\.cpp|[^\n]{0,24}\b(?:INFO|ERROR|DEBUG|WARN)\s*[:\[]|\d{4}-\d\d-\d\d[T ][0-9:.+Z-]+ (?:INFO|WARN|DEBUG|ERROR)| *\[?\d+:\d+:\d+\]?\s+(?:INFO|WARN|DEBUG|ERROR)|\s*Finished (?:release|\x60dev|\x60release)|\s*Downloading \w+ v\d)')
def ext(p):return p.name.lower().split('.')[-1]
def walk(root,mode,idx):
    if not root.is_dir():
        idx.inv(root,'absent-root');return
    idx.inv(root,'root',d=mode)
    def onerr(e):idx.alert(e.filename,'directory',type(e).__name__)
    for d,ds,fs in os.walk(root,onerror=onerr):
        for name in ds[:]:
            sub=P(d)/name
            if name.lower() in IGNORE or name.lower().startswith(('build-cuda','cmake-build-','build-release','build-debug','build-msvc')) or (name.lower() in ('dist','build','out') and mode not in ('current','memory','rules')) or sub.is_symlink() or (sub.stat().st_file_attributes&1024):
                ds.remove(name);idx.inv(sub,'generated/link-dir');continue
            if root==HOME/'.claude/projects' and d!=str(root) and 'memory' not in sub.parts and 'memories' not in sub.parts:ds.remove(name)
        for f in fs:yield P(d)/f,mode
def gather(idx):
    for root,mode in roots():yield from walk(root,mode,idx)
    for p in T.iterdir():
        if p.is_file() and (ext(p) in DOC or UM.search(p.name)) and not p.name.lower().startswith(('start-here-knowledge','transcript-knowledge','handoff-studios-reset','handoff-ums-corpus','handoff-wenlan','wenlan','swarmvault')):yield p,'search'
    for p in M.iterdir():
        if p.is_file() and ext(p) in DOC:yield p,'rules'
    for root in (T/'superpowers').iterdir():
        if root.is_dir():yield from walk(root,'research' if UM.search(root.name) else 'cluster' if root.name=='cluster' else 'search',idx)
        elif ext(root) in DOC:yield root,'search'
    for p in ('claude-memory','memory','docs','.claude','.agents','.codex','D:/Projects/claude-skills','D:/Projects/Codex-skills','E:/studio-qa-evidence'):
        yield from walk(T/p,'search',idx)
    for rel in ('.claude/agent-memory','.claude/skills','.claude/commands','.claude/agents','.claude/plans','.claude/rules','.claude/projects','.claude/plugins','.agents/skills','.agents/agents','.codex/skills','.codex/memories','.codex/rules','.codex/memory/claude-import/memory','.codex/vendor_imports/claude-plugins','.codex/attachments','.codex/visualizations'):
        yield from walk(HOME/rel,'search',idx)
    for base in (HOME/'Desktop',HOME/'Documents',HOME/'Downloads'):
        if not base.is_dir():continue
        for p in base.iterdir():
            if UM.search(p.name):
                if p.is_dir():yield from walk(p,'search',idx)
                else:yield p,'search'
    yield from walk(P('F:/AI/YuE2 Studio/component-channel'),'installed',idx)
    for p in [HOME/'.codex/AGENTS.md',HOME/'.claude/CLAUDE.md',HOME/'.codex/memory/claude-import/CLAUDE.md']:
        if p.is_file():yield p,'rules'
def gh(obj,d):
    if not isinstance(obj,list):obj=[obj]
    for v in obj:
        if isinstance(v,list):yield from gh(v,d);continue
        if not isinstance(v,dict):continue
        title=v.get('title') or v.get('name') or ''
        url=v.get('html_url') or v.get('url') or v.get('issue_url') or ''
        ticket=v.get('number')
        if not ticket and isinstance(url,str):
            m=re.search(r'/(?:pulls?|issues)/(\d+)',url)
            if m:ticket=m[1]
        tag=v.get('tag_name') or v.get('tagName')
        if not(tag or ticket or ('body' in v and 'github.com/' in str(url))):continue
        if not isinstance(title,str):continue
        if 'body' not in v and not title and not v.get('comments'):continue
        other='github.com/' in str(url).lower() and not re.search('(?i)/yue2-studio/',str(url))
        kind='release' if tag else 'pr' if 'pull_request' in v or '/pull/' in str(url) else 'issue'
        identity=str(tag or ticket or v.get('id'))
        for role,a in [('base',v)]+[(k,b) for k in ('comments','reviews') if isinstance(v.get(k),list) for b in v[k] if isinstance(b,dict)]:
            who=a.get('user') or a.get('author') or ''
            if isinstance(who,dict):who=who.get('login') or ''
            ts=a.get('createdAt') or a.get('created_at') or a.get('publishedAt') or a.get('published_at')
            extra={k:a[k] for k in ('state','updatedAt','updated_at','closedAt','closed_at','merged_at','published_at','html_url','url','id','issue_url','repository_url','tag_name') if k in a}
            txt=((title+'\n') if role=='base' else '')+(a.get('body') or '')
            if txt.strip():yield (kind if role=='base' else 'comment',txt,'linked' if other else 'ums',role,identity,ts,who,j.dumps(extra).decode())
def extract(p,mode,b):
    e=ext(p);d=norm(p);name=p.name.lower();context=bool(UM.search(d));rule=bool(RULE.search(d))
    if not b:return ('empty',None)
    if e=='pdf':
        import pymupdf as pdf
        pdf.TOOLS.mupdf_display_errors(False);pdf.TOOLS.mupdf_display_warnings(False)
        with pdf.open(stream=b,filetype='pdf') as f:s='\n\f\n'.join(page.get_text() for page in f)
        if not s.strip():return ('no-text-layer',None)
    elif e=='docx':
        import io,docx
        doc=docx.Document(io.BytesIO(b))
        s='\n'.join([x.text for x in doc.paragraphs]+['\t'.join(c.text for c in r.cells) for t in doc.tables for r in t.rows])
    elif b.startswith((b'\xff\xfe',b'\xfe\xff')):s=b.decode('utf16')
    elif b'\0' in b[:8192]:return ('binary',None)
    else:
        try:s=b.decode('utf-8-sig')
        except UnicodeDecodeError:
            s=b.decode('cp1251',errors='replace')
            if mode!='search':mode='encoding-review'
    if not s.strip():return ('blank',None)
    if mode in ('search','cluster') and not context and not rule and not UM.search(s):return ('not-ums',None)
    if any(q in d for q in OMIT) or re.search(r'(?i)(?:Wenlan-Recovery|F:[/\\]AI[/\\]Wenlan|SwarmVault-Vault)',s) and mode=='search':return ('self-review',None)
    scope='current' if mode=='current' else 'linked' if mode in ('component','installed') else 'ums'
    if mode=='worktree' and re.search(r'/(?:ums-(?:am|yue|hot|audio|signal)-|yue2\.cpp/)',d):scope='linked'
    if mode=='reference' or REF.search(d):scope='reference'
    if mode in ('search','cluster') and OTHER.search(s):scope='review'
    if mode=='encoding-review':scope='review'
    kind='code'
    if e in DOC:kind='research' if mode=='research' else 'docs'
    if re.search(r'/tests?/|/bench(?:mark)?s?/|[._-](?:test|spec)\.',d):kind='test'
    if re.search(r'/memory/|/memories/|/agent-memory/|/claude-memory/',d):kind='memory'
    if rule or mode=='rules':
        kind='rules'
        if scope!='reference' and (context or mode=='rules' or mode=='cluster' or 'studio-iteration' in d or 'studio-cluster' in d):scope='shared'
    if 'changelog' in name or 'release-notes' in name:kind='changelog'
    if 'openai codex v' in s.lower() and 'workdir: ' in s and 'session id: ' in s:return ('report',s)
    if e in ('json','jsonl','csv','tsv','xml','jsonc','lock'):
        kind='data'
        if e=='json':
            try:obj=j.loads(s)
            except Exception:obj=None
            if obj is not None:
                events=list(gh(obj,d))
                if events:return ('structured',events)
                if isinstance(obj,dict) and any(k in obj for k in ('task_id','worker_profile','runner','exit_code','preflight_id','contract_hash')):
                    # Preserve the original structure; fields.py audits every key including nested ones.
                    kind='qa-source';scope='review'
                elif mode=='research' and scope!='reference':scope='review'
        elif e=='jsonl' and name!='engine-verdicts.jsonl':scope='review'
    if MECH.search(s) or 'tools.exec_command(' in s or re.search(r'(?m)^(\[\d+\] (?:user:|assistant:)|diff --git .+|[+][+][+] b/)',s):scope='review'
    if mode=='search' and not context and not rule and kind not in ('memory','docs','research','rules'):scope='review'
    if mode=='search' and ('/.codex/attachments/' in d or '/.codex/visualizations/' in d):scope='review'
    if name in ('cargo.lock','pnpm-lock.yaml','package-lock.json','yarn.lock') or '/licenses/' in d:scope='reference'
    if name.startswith(('codex-review','_conversation_')):scope='review'
    return ('text',(kind,s,scope))

def scan(pair):
    p,mode=pair;d=norm(p);e=ext(p)
    if (PRIVATE.search(d) and not (name_is_source(p))) or any(q in d for q in OMIT):return (str(p),'protected','','',None)
    if EXCLUDE.search(d) or e=='log':return (str(p),'log/generated','','',None)
    if e not in EXT and p.name.lower() not in ('makefile','license','changelog','dockerfile','claude.md.bak','.todo-before-mark.bak') and not re.search(r'\.md\.(?:bak|before-|old)',d):return (str(p),'non-text/extension','','',None)
    if mode=='search' and e not in DOC and not UM.search(d) and not RULE.search(d) and e not in ('json','yaml','yml','toml','csv','tsv','patch','diff'):return (str(p),'other-code','','',None)
    try:
        stat=p.stat();b=p.read_bytes()
        status,r=extract(p,mode,b)
        return str(p),status,sha(b),utc(stat.st_mtime),r
    except Exception as e:return str(p),'error','','',type(e).__name__
def name_is_source(p):
    return (ext(p) in ('rs','ts','tsx','mjs','py','md','cpp','h','js') or p.name.lower()=='.env.example') and '/.claude/secrets/' not in norm(p)
def batch(batch):
    # Return compressed, redacted rows instead of transferring all source text
    # to the process that owns the SQLite transaction.
    enc=zs.ZstdCompressor(level=2)
    packed=[]
    for path,mode in batch:
        p,status,h,stamp,r=scan((path,mode))
        if status=='text':
            kind,s,scope=r
            r=(kind,prepare(s,scope,mode,h,enc))
        elif status=='structured':
            r=[(kind,prepare(s,scope,role,h,enc),num,ts,who,meta) for kind,s,scope,role,num,ts,who,meta in r]
        packed.append((p,status,h,stamp,r))
    return packed
def write_batch(idx,pack,modes,helper):
    for p,status,h,stamp,r in pack:
        if status not in ('text','structured'):
            save(idx,(p,status,h,stamp,r),helper,modes[p])
            continue
        idx.inv(p,status,h,modes[p])
        if status=='text':
            idx.insert(r[0],p,r[1],stamp=stamp)
        else:
            for kind,prepared,num,ts,who,meta in r:idx.insert(kind,p,prepared,num,ts,who,meta)
def save(idx,row,helper,mode):
    p,status,h,stamp,r=row
    idx.inv(p,status,h,mode)
    if status=='error':idx.alert(p,'file',r)
    if status=='text':
        kind,s,scope=r
        idx.add(kind,p,s,scope,mode,stamp=stamp,raw=h)
    if status=='report':
        b=canon(r).encode()
        cleaned=helper.call(b,1).decode()
        if not cleaned.strip():idx.alert(p,'empty-report')
        else:idx.add('review-report',p,cleaned,'ums',mode,stamp=stamp,raw=h,meta=j.dumps([len(b),len(cleaned.encode()),r.count('\nexec\n')]).decode())
    if status=='structured':
        for kind,s,scope,role,num,ts,who,meta in r:idx.add(kind,p,s,scope,role,num,ts,who,h,meta)
def main():
    start=time.time();idx=Index('files');helper=Native();modes={};todo=[]
    for p,mode in gather(idx):
        if str(p) in modes:continue
        if mode=='search' and ext(p) not in EXT and not UM.search(str(p)):continue
        modes[str(p)]=mode;todo.append((p,mode))
    print('candidates',len(todo),os.cpu_count(),round(time.time()-start,2),flush=True)
    with cf.ProcessPoolExecutor(max_workers=min(os.cpu_count() or 1,61)) as pool:
        for i,pack in enumerate(pool.map(batch,(todo[i:i+64] for i in range(0,len(todo),64)))):
            write_batch(idx,pack,modes,helper)
            if i%400==0:idx.db.commit();print(i*64,round(time.time()-start,2),flush=True)
    for f in (HOME/'.codex/visualizations').glob('2026/12/01/*/studio-handoff-20261202/yue2/worktrees/*.zip'):
        with zipfile.ZipFile(f) as z:
            idx.inv(f,'archive',sha(f.read_bytes()))
            for member in z.infolist():
                p=P(str(f)+'!'+member.filename)
                if member.is_dir() or PRIVATE.search(norm(p)) or ext(p) not in EXT:idx.inv(p,'archive-other');continue
                b=z.read(member)
                status,r=extract(p,'worktree',b)
                save(idx,(str(p),status,sha(b),str(member.date_time),r),helper,'archive')
    helper.close();idx.finish()
    print('seconds',round(time.time()-start,2))
