import { useEffect, useState } from "react";
import { useIsFetching, useIsMutating, useQueryClient } from "@tanstack/react-query";

export function WorkProgress() {
  const client = useQueryClient();
  const reads = useIsFetching();
  const writes = useIsMutating();
  const active = reads + writes;
  const [started, setStarted] = useState(0);
  const [elapsed, setElapsed] = useState(0);
  const busy = active > 0;
  useEffect(() => {
    if (!busy) { setStarted(0); setElapsed(0); return; }
    const start = performance.now();
    const timer = setInterval(() => {
      setStarted(start);
      setElapsed(Math.floor((performance.now() - start) / 1000));
    }, 500);
    return () => clearInterval(timer);
  }, [busy]);
  if (!started || !busy) return null;
  const keys = client.getQueryCache().findAll({fetchStatus:"fetching"}).map(q => String(q.queryKey[0]));
  const names = new Set(keys.map(k => /graph|atlas/i.test(k) ? "Граф" : /search/i.test(k) ? "Поиск" :
    /page|doc/i.test(k) ? "Страницы" : /source|sync/i.test(k) ? "Источники" :
    /space/i.test(k) ? "Пространства" : /rule|skill/i.test(k) ? "Правила" :
    /memori|memory/i.test(k) ? "Память" : /entit/i.test(k) ? "Сущности" : "Данные"));
  return <div role="status" style={{position:"fixed",bottom:8,right:12,zIndex:9999,pointerEvents:"none",background:"var(--mem-bg, #202532)",color:"var(--mem-text-primary, #eee)",padding:"7px 12px",borderRadius:7,boxShadow:"0 1px 8px #0003",fontSize:12}}>
    {[...names].join(" · ")} {reads ? " · запросов: " + reads : ""}{writes ? " · изменений: " + writes : ""} · {elapsed} с
    <progress aria-label="Запросы Wenlan" style={{display:"block",width:"100%",marginTop:4,height:6,accentColor:"#50ba9b"}} />
  </div>;
}
