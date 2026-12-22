from base import *
import struct,subprocess
def roots():
    for root in [M,T,HOME/'.codex/worktrees']:
        if not root.is_dir():continue
        for p in root.iterdir():
            if not p.is_dir():continue
            name=p.name.lower()
            if UM.search(name):yield p,'current' if p==PRIMARY else 'reference' if 'refs' in name else 'worktree'
            elif root==M and name in 'hot-step-cpp audio.cpp music-studio-core acemusic-cpp-1220 signal acestep.cpp transcribe.cpp bsroformer.cpp minimaxmusic.cpp ace-flash-official-1220'.split():
                yield p,'component'
            elif root.name=='worktrees':
                for x in p.iterdir():
                    if UM.search(x.name) and x.is_dir():yield x,'worktree'
class Native:
    def __init__(self):
        p=P(__file__).parent/'target/release/ums-sections.exe'
        self.proc=subprocess.Popen([str(p)],stdin=subprocess.PIPE,stdout=subprocess.PIPE)
    def call(self,data,cmd):
        a=self.proc
        a.stdin.write(struct.pack('<BI',cmd,len(data))+data);a.stdin.flush()
        n,=struct.unpack('<I',a.stdout.read(4))
        r=a.stdout.read(n);assert len(r)==n
        return r
    def close(self):
        self.proc.stdin.close()
        assert not self.proc.wait()
def git(p,*args):
    return subprocess.check_output(['git','--no-optional-locks','-c','core.fsmonitor=false','-C',str(p),*args],stderr=subprocess.PIPE,env={**os.environ,'GIT_NO_LAZY_FETCH':'1','GIT_ALLOW_PROTOCOL':'file','GIT_TERMINAL_PROMPT':'0'})
