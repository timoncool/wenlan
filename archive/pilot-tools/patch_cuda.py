from pathlib import Path
path=Path('F:/AI/Wenlan/fork/crates/wenlan-core/src/db.rs')
s=path.read_text(encoding='utf8')
def change(old,new):
 global s
 assert s.count(old)==1,(old,s.count(old))
 s=s.replace(old,new)
change('    TextEmbedding::try_new(options)\n}', '''    #[cfg(windows)]
    let options = {
        // Registration failures must surface instead of silently rebuilding on CPU.
        let cuda = ort::ep::CUDA::default()
            .with_device_id(0)
            .with_tf32(true)
            .build()
            .error_on_failure();
        options.with_execution_providers(vec![cuda])
    };
    let model = TextEmbedding::try_new(options)?;
    #[cfg(windows)]
    log::info!("[embed] CUDA EP registered; device=0, batch={}", embed_pass_size());
    Ok(model)
}''')
change('const EMBED_PASS: usize = 32;', '''const EMBED_PASS: usize = 32;

fn embed_pass_size() -> usize {
    if !cfg!(windows) {
        return EMBED_PASS;
    }
    static SIZE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *SIZE.get_or_init(|| {
        std::env::var("WENLAN_CUDA_BATCH")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|n| (1..=128).contains(n))
            .unwrap_or(EMBED_PASS)
    })
}''')
change('let long = texts.len() > EMBED_PASS;', 'let pass_size = embed_pass_size();\n    let long = texts.len() > pass_size;')
change('for pass in texts.chunks(EMBED_PASS) {','for pass in texts.chunks(pass_size) {')
change('for pass in order.chunks(RECOVERY_EMBED_PASS) {','let pass_size = if cfg!(windows) { embed_pass_size() } else { RECOVERY_EMBED_PASS };\n        for pass in order.chunks(pass_size) {')
change('WHERE embedding IS NULL AND (?1 IS NULL OR id > ?1)',"WHERE id >= COALESCE(?1, '') AND (?1 IS NULL OR id > ?1) AND embedding IS NULL")
path.write_bytes(s.encode())
