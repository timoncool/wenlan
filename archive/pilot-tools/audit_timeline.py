"""Read-only provenance audit; do not interpret a release mention as a fix."""
from pathlib import Path
from collections import Counter,defaultdict
import json,re,hashlib
from repo_refs import references
from ticket_topics import classify
base=Path("F:/AI/Wenlan")
docs=json.loads((base/"wiki-stage/corpus-v2/inventory.json").read_bytes())["docs"]
cards=json.loads((base/"expanded/metadata/issue-cards.json").read_text("utf-8-sig"))
for card in cards:card["topic"]=classify(card)
tickets=defaultdict(list)
releases=defaultdict(list)
for doc in docs:
    kind=doc["group"]
    if kind not in {"issues","pull-requests","releases"}:continue
    raw=(base/"studios"/doc["path"]).read_bytes()
    assert hashlib.sha256(raw).hexdigest()==doc["sha"]
    if kind=="releases":
        repo,tag,date=doc["heading"].removeprefix("# Релиз · ").split(" • ")
        releases[repo,tag].append((doc["path"],date,raw.decode()))
    else:
        repo,num=re.search(r"([\w.-]+) #(\d+)\b",doc["heading"]).groups()
        tickets[kind,repo,int(num)].append(doc["path"])
assert len(cards)==len({(c["repo"],c["id"]) for c in cards})==sum(k[0]=="issues" for k in tickets)
lookup={(repo.casefold(),num):(kind,repo,num) for kind,repo,num in tickets}
assert len(lookup)==len(tickets)
cross={}
for (repo,tag),parts in releases.items():
    for path,date,body in parts:
        for number,line in enumerate(body.splitlines(),1):
            for name,num in references(line,repo):
                if name==repo.casefold():continue
                kind,other,n=lookup.get((name,num),("unknown",name,num))
                entry=cross.setdefault((repo,tag,other,n),dict(repo=repo,tag=tag,date=date,target=other,number=n,kind=kind,
                    paths=tickets.get((kind,other,n),[]),mentions=[]))
                entry["mentions"].append((path,number))
print("cross-repo release references:",Counter(x["kind"] for x in cross.values()))
Path(__file__).with_name("cross-release-audit.json").write_text(json.dumps(list(cross.values()),ensure_ascii=False,indent=1),"utf-8")
rows=[]
methods=Counter()
for c in cards:
    repo,num=c["repo"],c["id"]
    paths=tickets["issues",repo,num]
    assert paths
    prs={n:tickets["pull-requests",repo,n] for n in c["fix_prs"]}
    assert all(prs.values())
    events=[]
    for rel in c["releases"]:
        sources=releases[repo,rel["tag"]]
        assert sources
        matches=[]
        for path,date,body in sources:
            if date!=rel["date"]: continue
            for pos,line in enumerate(body.splitlines(),1):
                if not line.strip().startswith(rel["text"].strip()):continue
                targets=references(line,repo)
                if (repo.casefold(),num) in targets: matches.append(("issue",path,pos,num))
                elif any((repo.casefold(),n) in targets for n in prs):matches.append(("pr",path,pos,next(n for n in prs if (repo.casefold(),n) in targets)))
                elif any(name!=repo.casefold() and n==num for name,n in targets):matches.append(("foreign",path,pos,num))
        method=matches[0][0] if len(matches)==1 else "review"
        methods[method]+=1
        if method in {"issue","pr"}:
            events.append(dict(tag=rel["tag"],date=rel["date"],via=method,path=matches[0][1],line=matches[0][2],target=matches[0][3]))
    rows.append(dict(repo=repo,id=num,topic=c["topic"],opened=c["date"],state=c["state"],reopened=c["reopens"],paths=sorted(paths),prs=prs,mentions=events,followups=c["followups"]))
print(len(rows),"issues",sum(k[0]=="pull-requests" for k in tickets),"PRs",len(releases),"releases",methods)
Path(__file__).with_name("timeline-audit.json").write_text(json.dumps(rows,ensure_ascii=False,indent=1),"utf-8")
