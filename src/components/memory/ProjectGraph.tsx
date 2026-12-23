// SPDX-License-Identifier: Apache-2.0
import { useMemo, useState, type ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { getDocumentedGraph } from "../../lib/tauri";
import "./ProjectGraph.css";
import AtlasView from "./AtlasView";
import { GraphProgress } from "./GraphProgress";

const labels: Record<string, string> = {
  integrates: "интегрирует", supports: "поддерживает", offers: "предлагает",
  trains: "обучает", provides: "предоставляет", includes: "включает",
  uses: "использует", produces: "создаёт", replaced_by: "заменён на",
  implements: "реализует", is_finetuned_version_of: "дообучен на базе",
  controls: "управляет", exports: "экспортирует", loads: "загружает",
  downloads: "скачивает", determines: "определяет", saves: "сохраняет",
  reads: "читает", writes: "записывает", sends: "отправляет",
};
export default function ProjectGraph({enabled, scope, openPage, children}: {
  enabled: boolean; scope?: string; openPage: (id: string) => void; children: ReactNode;
}) {
  const [request] = useState(() => crypto.randomUUID());
  const [cloud, showCloud] = useState(true);
  const [atlas, setAtlas] = useState(false);
  const [focus, select] = useState("");
  const [filter, search] = useState("");
  const { data, error, refetch, isFetching } = useQuery({
    queryKey: ["knowledge-graph", "documented", scope], queryFn: () => getDocumentedGraph(request),
    enabled: enabled && !atlas, refetchInterval: 120000,
  });
  const documented = useMemo(() => data && ({ ...data, pages: [], page_links: [] }), [data]);
  if (!enabled) return <>{children}</>;
  if (atlas) return <div className="kg-atlas"><button onClick={() => setAtlas(false)}>← Граф знаний</button><div>{children}</div></div>;
  const pages = new Map(data?.pages.map(p => [p.id, p.title]));
  const links = data?.relations.filter(r => r.evidence_page_id && pages.has(r.evidence_page_id)) ?? [];
  const score = new Map<string, number>();
  for (const r of links) {
    const weight = r.relation_type === "integrates" ? 10 : labels[r.relation_type] ? 3 : 1;
    score.set(r.from_entity, (score.get(r.from_entity) ?? 0) + weight);
    score.set(r.to_entity, (score.get(r.to_entity) ?? 0) + 1);
  }
  const nodes = (data?.entities ?? []).filter(n => score.has(n.id))
    .sort((a,b) => score.get(b.id)! - score.get(a.id)! || a.name.localeCompare(b.name));
  const byId = new Map(nodes.map(n => [n.id, n]));
  const matches = nodes.filter(n => n.name.toLowerCase().includes(filter.trim().toLowerCase()));
  const root = matches.find(n => n.id === focus) ?? matches[0];
  const connected = links.filter(r => r.from_entity === root?.id || r.to_entity === root?.id);
  const choose = (id: string) => { select(id); search(""); };
  return <section className="project-kg">
    <header><strong>Граф знаний</strong><span>{scope && scope + " · "}{data ? nodes.length + " сущностей · " + links.length + " связей" : "Запрос графа"}</span>
      <button onClick={() => showCloud(!cloud)}>{cloud ? "Связи и источники" : "Облако"}</button>
      <button disabled={isFetching} onClick={() => void refetch()}>{isFetching ? "Загрузка…" : "Обновить"}</button>
      <button onClick={() => setAtlas(true)}>Все слои Atlas</button>
    </header>
    {isFetching && <GraphProgress id={request} compact />}
    {error && !isFetching && <p role="alert">Не удалось обновить граф: {String(error)}. Нажмите «Обновить».</p>}
    {!data ? null :
    !nodes.length ? <p>Нет связей с доступными документальными источниками. В Atlas доступны остальные слои.</p> :
    cloud && documented ? <div style={{position:"relative",flex:1,minHeight:0}}>
      <AtlasView documented={documented} topicsFirst onPickKnowledge={id => { choose(id); showCloud(false); }} />
    </div> : <main>
      <aside>
        <input aria-label="Поиск сущностей" placeholder="Найти сущность…" value={filter} onChange={e => search(e.target.value)} />
        {matches.map(n => <button key={n.id} aria-pressed={root?.id === n.id} onClick={() => choose(n.id)}>{n.name}</button>)}
      </aside>
      {!root ? <p>Совпадений нет</p> : <div className="kg-scroll" key={root.id}>
        <div className="kg-tree">
          <div className="kg-root"><small>{root.space}</small><strong>{root.name}</strong></div>
          <div className="kg-branches">
            {connected.map(r => {
              const out = r.from_entity === root.id;
              const other = byId.get(out ? r.to_entity : r.from_entity);
              if (!other) return null;
              const verb = labels[r.relation_type] ?? r.relation_type.replaceAll("_", " ");
              return <div className="kg-edge" key={r.id}>
                <span>{out ? verb + " →" : "← " + verb}</span>
                <div>
                  <button className="kg-node" onClick={() => choose(other.id)}>{other.name}</button>
                  <button className="kg-proof" onClick={() => openPage(r.evidence_page_id!)}>↗ {pages.get(r.evidence_page_id!)}</button>
                </div>
              </div>;
            })}
          </div>
        </div>
      </div>}
    </main>}
  </section>;
}
