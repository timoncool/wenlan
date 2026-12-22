"""Offline UMS evidence builder. No network clients or model calls."""
import sys, os, pathlib
sys.path.insert(0,str(pathlib.Path(__file__).resolve().parent))

if __name__=='__main__':
    import multiprocessing
    multiprocessing.freeze_support()
    if len(sys.argv)!=3 or sys.argv[2] not in ('chats','files','more','verify','audit','history','check','extra','finish','fields','archives','results','crosscheck','drafts','lineage','legacy_chats','combine','related','music_sources','pins','modules','pack','preflight','send','receive'):
        raise SystemExit('run.py OUTPUT STAGE')
    from base import OUT
    OUT.mkdir(parents=True,exist_ok=True)
    __import__(sys.argv[2]).main()
