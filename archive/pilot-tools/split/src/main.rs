use rayon::prelude::*;
use std::{fs,path::PathBuf,time::Instant};
use sha2::{Sha256,Digest};
fn digest<'a>(texts:impl Iterator<Item=&'a str>)->(usize,usize,usize,[u8;32]){
 let mut h=Sha256::new();let(mut n,mut size,mut maximum)=(0,0,0);
 for s in texts{n+=1;size+=s.len();maximum=maximum.max(s.chars().count());h.update(s.len().to_le_bytes());h.update(s.as_bytes());}
 (n,size,maximum,h.finalize().into())
}
fn main(){
 let mut files=vec![];
 for d in std::env::args().skip(1){
 let mut v:Vec<PathBuf>=fs::read_dir(d).unwrap().flatten().map(|f|f.path()).filter(|p|p.extension().is_some_and(|x|x=="md")).collect();v.sort();files.extend(v.into_iter().step_by(5).take(140));
 }
 let tm=Instant::now();let docs:Vec<_>=files.iter().map(|p|fs::read_to_string(p).unwrap()).collect();
 println!("docs {} bytes {} read {:?} threads {}",docs.len(),docs.iter().map(|s|s.len()).sum::<usize>(),tm.elapsed(),rayon::current_num_threads());
 let old=base::MarkdownSplitter::new(base::ChunkConfig::new(800..1500));let new=next::MarkdownSplitter::new(next::ChunkConfig::new(800..1500));
 let small=base::TextSplitter::new(512);let small2=next::TextSplitter::new(512);
 for r in 0..4 {
 let now=Instant::now();for s in &docs{std::hint::black_box(Sha256::digest(s.as_bytes()));}let sha=now.elapsed();
 let now=Instant::now();for s in &docs{std::hint::black_box(blake3::hash(s.as_bytes()));}let b3=now.elapsed();
 let now=Instant::now();let a:Vec<_>=docs.iter().map(|s|digest(old.chunks(s).flat_map(|x|small.chunks(x)))).collect();let one=now.elapsed();
 let now=Instant::now();let b:Vec<_>=docs.par_iter().map(|s|digest(old.chunks(s).flat_map(|x|small.chunks(x)))).collect();let multi=now.elapsed();assert_eq!(a,b);
 let now=Instant::now();let c:Vec<_>=docs.par_iter().map(|s|digest(new.chunks(s).flat_map(|x|small2.chunks(x)))).collect();let upgrade=now.elapsed();
 let now=Instant::now();let direct=next::MarkdownSplitter::new(512);let d:Vec<_>=docs.par_iter().map(|s|digest(direct.chunks(s))).collect();let flat=now.elapsed();
 println!("{r} sha={sha:?} blake3={b3:?} old1={one:?} oldN={multi:?} newN={upgrade:?} directN={flat:?} changed={} direct_changed={} chunks={:?} max={:?}",a.iter().zip(&c).filter(|(x,y)|x!=y).count(),a.iter().zip(&d).filter(|(x,y)|x!=y).count(),[&a,&c,&d].map(|w|w.iter().map(|t|t.0).sum::<usize>()),[&a,&c,&d].map(|w|w.iter().map(|t|t.2).max()));
 }
}
