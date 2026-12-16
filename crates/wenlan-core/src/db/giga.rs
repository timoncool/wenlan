//! Blocking facade for a persistent local llama.cpp encoder. No outbound proxy or redirects.
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;
type Batch = anyhow::Result<Vec<Vec<f32>>>;
type Job = (Vec<String>, Sender<Batch>);
pub enum TextEmbedding {
    Standard(Box<fastembed::TextEmbedding>),
    Local(Sender<Job>),
}
#[derive(serde::Deserialize)]
struct Item {
    index: usize,
    embedding: Vec<f32>,
}
#[derive(serde::Deserialize)]
struct Response {
    data: Vec<Item>,
    model: String,
}
impl TextEmbedding {
    pub(super) fn giga() -> anyhow::Result<Self> {
        let alias = std::env::var("WENLAN_GIGA")?;
        let token = std::env::var("WENLAN_GIGA_TOKEN")?;
        anyhow::ensure!(
            !token.is_empty() && alias.len() == 64 && alias.bytes().all(|x| x.is_ascii_hexdigit()),
            "Missing local Giga model fingerprint or key"
        );
        let (tx, rx) = channel::<Job>();
        std::thread::Builder::new().name("giga-local".into()).spawn(move || {
            let Ok(client)=reqwest::blocking::Client::builder().no_proxy()
                .redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(90)).build() else {return};
            while let Ok((items,reply))=rx.recv(){
                let result=(|| -> Batch {
                    let mut out=Vec::with_capacity(items.len());
                    for chunk in items.chunks(32) {
                        let mut response:Response=client.post("http://127.0.0.1:18547/v1/embeddings")
                            .bearer_auth(&token).json(&serde_json::json!({"model":alias,"input":chunk,"encoding_format":"float"}))
                            .send()?.error_for_status()?.json()?;
                        anyhow::ensure!(response.model==alias && response.data.len()==chunk.len(),"Giga response model or batch mismatch");
                        response.data.sort_unstable_by_key(|v|v.index);
                        for (i,mut row) in response.data.into_iter().enumerate(){
                            anyhow::ensure!(row.index==i && row.embedding.len()==1024,"Invalid local embedding");
                            let norm=row.embedding.iter().map(|x|x*x).sum::<f32>().sqrt();
                            anyhow::ensure!(norm.is_finite() && norm>0.0,"Invalid vector norm");
                            for x in &mut row.embedding {*x/=norm;}
                            out.push(row.embedding);
                        }
                    }
                    Ok(out)
                })();
                let _=reply.send(result);
            }
        })?;
        let mut model = Self::Local(tx);
        model.embed(vec!["ready"], None)?;
        Ok(model)
    }
    pub(super) fn embed(&mut self, items: Vec<&str>, size: Option<usize>) -> Batch {
        match self {
            Self::Standard(m) => m.embed(items, size),
            Self::Local(tx) => {
                let (reply, rx) = channel();
                tx.send((items.into_iter().map(str::to_owned).collect(), reply))
                    .map_err(|_| anyhow::anyhow!("Giga encoder stopped"))?;
                rx.recv()?
            }
        }
    }
}
