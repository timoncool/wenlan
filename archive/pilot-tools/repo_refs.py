"""Normalize explicit issue targets before considering unqualified #numbers."""
import re

def references(text, repo):
    out=set()
    def record(match):
        owner,name,num=match.group("owner","repo","number")
        if not owner or owner.casefold()=="timoncool":
            out.add((name.replace(" ","-").casefold(),int(num)))
        return " "
    text=re.sub(r"(?i)\[[^\]]*\]\((https?://[^)]+)\)",r" \1 ",text)
    text=re.sub(r"(?i)https?://github\.com/(?P<owner>[\w.-]+)/(?P<repo>[\w.-]+)/(?:issues|pull)/(?P<number>\d+)\b",record,text)
    text=re.sub(r"(?i)https?://\S+"," ",text)
    text=re.sub(r"(?i)(?<![\w./-])(?P<owner>[\w.-]+)/(?P<repo>[\w.-]+)\s*#(?P<number>\d+)\b",record,text)
    text=re.sub(r"(?i)(?<![\w./-])(?P<owner>)(?P<repo>[\w.-]+[ -]Studio)\s*#(?P<number>\d+)\b",record,text)
    out.update((repo.casefold(),int(n)) for n in re.findall(r"(?<![\w./#-])#(\d+)\b",text))
    return out

if __name__=="__main__":
    assert references("YuE2 Studio #34, #35; YuE2-Studio #36","MiniMax-Music3-Studio")=={("yue2-studio",34),("yue2-studio",36),("minimax-music3-studio",35)}
    assert references("[#8](https://github.com/timoncool/dub-studio/issues/7) other/repo#4","speech-studio")=={("dub-studio",7)}
    assert references("timoncool/Repository#15, fix #17","Repo")=={("repository",15),("repo",17)}
