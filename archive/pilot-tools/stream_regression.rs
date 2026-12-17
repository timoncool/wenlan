#[path="sse.rs"] mod sse;
#[test]
fn replay_complete_packets(){
    use serde_json::{Value,json};
    let root=std::path::Path::new("F:/AI/Wenlan/wiki-stage/digest-v4");
    let data:Value=serde_json::from_slice(&std::fs::read(root.join("digest-jobs.json")).unwrap()).unwrap();
    let mut n=0;
    for pair in data.as_array().unwrap(){
        let job=&pair[1];
        let key=job["key"].as_str().unwrap();
        let payload:Value=serde_json::from_slice(&std::fs::read(root.join(format!("briefs/{key}.json"))).unwrap()).unwrap();
        let mut decoder=sse::Stream::digest(job["clips"].as_array().unwrap().len());
        let raw=payload["result"].to_string();
        let chars=raw.chars().collect::<Vec<_>>();
        for part in chars.chunks(13){
            let delta=json!({"choices":[{"delta":{"content":part.iter().collect::<String>()}}]});
            if !decoder.push(format!("data: {delta}\n\n").as_bytes()).unwrap(){
                assert_eq!(decoder.result()["choices"][0]["finish_reason"],"invalid_reference","{key}");
                n+=1;
                break
            }
        }
    }
    println!("{} receipts; {n} with out-of-range references",data.as_array().unwrap().len());
}
