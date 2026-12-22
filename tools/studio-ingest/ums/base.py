from pathlib import Path as P
import re, sys, os, hashlib, collections, sqlite3, json, zipfile, datetime
import orjson as j
import zstandard as zs

OUT=P(sys.argv[1]).absolute()
T=P.cwd()
HOME=P.home()
M=T/'music-studios'
PRIMARY=M/'yue2-1220'
OMIT={'01a26803-54c7-7d50-ae9d-35485f8a6143','01a28178-29af-74a2-8d36-f8668c565ace'}
UM=re.compile(r'(?<![a-zа-я0-9])(?:yue[\s_.-]*2|ю[эеи]й?[\s_.-]*2|yue[-_ ]?studio|ums(?![a-z0-9])|юмс(?![а-я])|(?:ultimate|unified)[- _]?music[- _]?studio|ультимейт мьюзик студи)',re.I)
OTHER=re.compile(r'(?<![a-z])(?:ace[-_. ]?step(?:-cpp)?|minimax[-_ ]?music3?|dub|art|speech|dungeon|higgs|studio[- ]?hub|pixel|dots|pixo)[- _.]?(?:studio|студи)|dungeon[-_ ]?ultimate|(?:арт|спич|даб|эйс|пиксо)[- ]?студи|bulka[-_ ]|булка\b',re.I)
MASK=re.compile(r'-----BEGIN [^-\n]*PRIVATE KEY-----[\s\S]*?-----END [^-\n]*PRIVATE KEY-----|(?:sk-|gh[pousr]_|github_pat_|hf_|xox[baprs]-|AKIA|AIzaSy)[a-z0-9_\-]{16,}|(?:https?://)[^/\s:@]+:[^/\s@]+@|(?:\b(?:password|secret_key|client_secret|api[_-]?key|access[_-]?token|refresh[_-]?token|bot_token|private_key|auth_token)["\x27]?\s*[:=]\s*["\x27]?|bearer\s+)[a-z0-9_\-./+~]{12,}|(?<!\d)\d{8,12}:[a-z0-9_-]{32,}|data:(?:image|audio|video)/[\w+.-]+;base64,[a-z0-9+/=]+',re.I)
NOISE=re.compile(r'(?m)^(?:PS [a-zA-Z]:\\| *Compiling \S+ v\d|OpenAI Codex v|>>> SENDER USER MESSAGES|Retained source order:|(?:\[\d+\] )?tool exec result:|cargo:rerun-if-|<environment_context>|<guardian_|<tool_result|<tool_use|<command-name>|<local-command|<system-reminder>|<subagent_notification>|<permissions instructions>|# AGENTS\.md instructions|tokens used\r?$|exec\r?$|Chunk ID: \w+|Process exited with code \d)')
def sha(b):return hashlib.sha256(b).hexdigest()
def utc(ts):return datetime.datetime.fromtimestamp(ts,datetime.timezone.utc).isoformat()
def ro(f):return sqlite3.connect(f.absolute().as_uri()+'?mode=ro',uri=True,timeout=20)
def canon(s):
    return s.replace('\r\n','\n').replace('\r','\n').encode('utf8','replace').decode()
def report(name,d):
    (OUT/(name+'.json')).write_bytes(j.dumps(d,option=j.OPT_INDENT_2|j.OPT_NON_STR_KEYS))
def norm(s):return str(s).replace('\\','/').lower()
def prepare(s,scope,reason,raw,compressor):
    if not s or not s.strip():return
    s=canon(s)
    raw=raw or sha(s.encode())
    s,n=MASK.subn('[REDACTED]',s)
    if NOISE.search(s) or '\x00' in s or '\ufffd' in s:
        scope='review';reason+=':inspect'
    b=s.encode()
    return (scope,reason,raw,sha(b),n,len(b),compressor.compress(b))
class Index:
    def __init__(self,name):
        p=OUT/(name+'.sqlite')
        if p.exists():raise FileExistsError(p)
        db=self.db=sqlite3.connect(p,uri=True)
        db.executescript('''
        pragma journal_mode=delete; pragma temp_store=memory; pragma cache_size=-65536;
        create table inventory(path text primary key, verdict text, checksum text, detail text) without rowid;
        create table evidence(id integer primary key, kind text,path text,pos text,stamp text,actor text,scope text,reason text,raw text,digest text,redactions int,meta text);
        create table bodies(digest text primary key, size int, body blob) without rowid;
        create table alerts(path text,reason text,detail text);
        ''')
        self.z=zs.ZstdCompressor(level=2)
        self.seen=set()
    def inv(self,p,verdict,h='',d=''):
        self.db.execute('insert or replace into inventory values(?,?,?,?)',(str(p),verdict,h,str(d)))
    def alert(self,p,reason,detail=''):
        self.db.execute('insert into alerts values(?,?,?)',(str(p),reason,str(detail)))
    def add(self,kind,path,s,scope,reason='',pos='',stamp='',actor='',raw='',meta=''):
        return self.insert(kind,path,prepare(s,scope,reason,raw,self.z),pos,stamp,actor,meta)
    def insert(self,kind,path,prepared,pos='',stamp='',actor='',meta=''):
        if not prepared:return
        scope,reason,raw,h,n,length,compressed=prepared
        if h not in self.seen:
            self.db.execute('insert into bodies values(?,?,?)',(h,length,compressed))
            self.seen.add(h)
        self.db.execute('insert into evidence values(null,?,?,?,?,?,?,?,?,?,?,?)',(kind,str(path),str(pos),str(stamp or ''),str(actor or ''),scope,reason,raw,h,n,str(meta)))
        return h
    def finish(self):
        c=self.db
        c.executescript('create index lookup on evidence(path);create index dig on evidence(digest);')
        print('evidence',c.execute('select scope,count(*),count(distinct digest) from evidence group by 1').fetchall(),'alerts',c.execute('select reason,count(*) from alerts group by 1').fetchall(),flush=True)
        c.commit();c.close()
