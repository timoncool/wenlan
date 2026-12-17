from pathlib import Path as P
import subprocess,json,os,sys
b=P('F:/AI/Wenlan')
root=P('music-studios').resolve()
files=['bulka/desktop/src-tauri/src/webview2.rs','dub-studio/crates/acpp-server/src/higgs.rs','dub-studio/crates/dub-asr/src/denoise.rs','dungeon-ultimate/crates/du-rpg/src/dice.rs','MiniMax-Music3-Studio/crates/music-server/src/auto_title.rs','videosos/crates/vs-server/src/checkpoints.rs','YuE2-Studio/crates/music-server/src/score/smf.rs','art-studio/crates/art-server/src/catalog/net.rs','speech-studio/crates/speech-text/src/stress.rs','ACE-Step-cpp-Studio/crates/music-server/src/chunked.rs']
rc=0
for name in files:
 project,rel=name.split('/',1)
 if len(sys.argv)>1 and project not in sys.argv[1:]:continue
 cmd=[str(b/'target/release/wenlan.exe'),'repo','synthesize','--project',project.replace('-',' '),'--root',str(root/project),'--file',rel,'--out',str(b/'wiki-stage'/project),'--profile','iq4']
 print(project,flush=True)
 rc=max(rc,int(subprocess.run(cmd).returncode!=0))
sys.exit(rc)
