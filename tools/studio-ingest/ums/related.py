import lineage
from base import *
def main():
    roots=[M/p for p in ('bulka','_site-wt/bulka','Foundation-Music-Lab','studio-hub-client')]
    lab=[T/'superpowers/bulka',T/'bulka-tracks',T/'osmo-music',M/'_ab/_archive-2026-11-17']
    lineage.main('related',roots,lab)
