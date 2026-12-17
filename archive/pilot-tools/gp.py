from pathlib import Path
root=Path('F:/AI/Wenlan/fork/crates/wenlan-core/src')
p=root/'db.rs'
s=p.read_text('utf8').replace("use fastembed::{EmbeddingModel, InitOptions, TextEmbedding};","use fastembed::{EmbeddingModel, InitOptions};\nmod giga;\npub use giga::TextEmbedding;")
a=s.index('    #[cfg(windows)]\n    if let Some(dir) = std::env::var_os("WENLAN_KASYA_DIR")')
z=s.index('    #[cfg(windows)]\n    log::info!',a)
s=s[:a]+'    let model = TextEmbedding::Standard(Box::new(fastembed::TextEmbedding::try_new(options)?));\n'+s[z:]
s=s.replace('    // fastembed 5.13.1 gives HF_HOME','    #[cfg(windows)]\n    if std::env::var_os("WENLAN_GIGA").is_some() { return TextEmbedding::giga(); }\n    // fastembed 5.13.1 gives HF_HOME',1)
s=s.replace('WENLAN_KASYA_DIR','WENLAN_GIGA').replace('kasya-150m-v1','giga-480m-v1').replace('kasya','giga')
s=s.replace('if giga != marker.is_file() || (giga && !flat_enabled()) {','''if db_path.join("kasya-150m-v1").exists() || giga != marker.is_file() || (giga && (!flat_enabled() ||
                std::fs::read_to_string(&marker).unwrap_or_default().trim() != std::env::var("WENLAN_GIGA").unwrap_or_default())) {''')
s=s.replace('.with_file_name("wenlan_flat.dll")','.with_file_name(if std::env::var_os("WENLAN_GIGA").is_some() {"wenlan_giga.dll"} else {"wenlan_flat.dll"})')
p.write_text(s,'utf8')
p=root/'eval/shared.rs'
p.write_text(p.read_text('utf8').replace('fastembed::TextEmbedding','crate::db::TextEmbedding'),'utf8')
p=root/'wenlan_flat.cu'
p.write_text(p.read_text('utf8').replace('constexpr int D=768, TILE=1024;', '''#ifndef WENLAN_DIM
#define WENLAN_DIM 768
#endif
constexpr int D=WENLAN_DIM, TILE=1024;''').replace('expected a 768-float vector','unexpected vector dimension'),'utf8')
