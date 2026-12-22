use std::io::{self, Read, Write};
#[allow(dead_code)]
mod reports {
    include!(concat!(env!("OUT_DIR"),"/sections.rs"));
    pub fn extract(t:&str,c:&mut Exclusions){report(&[("report".into(),t.to_owned())],c)}
}
fn main() -> io::Result<()> {
    let mut input=io::stdin().lock();
    let mut output=io::stdout().lock();
    let mut header=[0u8;5];
    while input.read_exact(&mut header).is_ok() {
        let n=u32::from_le_bytes(header[1..].try_into().unwrap()) as usize;
        let mut data=vec![0;n];input.read_exact(&mut data)?;
        let text=std::str::from_utf8(&data).unwrap();
        let mut result=Vec::<u8>::new();
        if header[0]==1 {
            let mut cuts=reports::Exclusions::new();
            reports::extract(text,&mut cuts);
            let mut start=0;
            for &(a,b) in cuts.get("report").into_iter().flatten() {
                result.extend_from_slice(&data[start..a]);start=b;
            }
            result.extend_from_slice(&data[start..]);
        } else {
            // Snap content-defined boundaries to whole lines. Do not split UTF-8.
            let mut p=0;
            for c in fastcdc::v2020::FastCDC::new(&data,128,512,2048) {
                let s=c.offset+c.length;
                if s<=p || s>=n {continue}
                p=s+data[s..].iter().position(|x| *x==b'\n').map_or(n-s, |k| k+1);
                if p<n {result.extend_from_slice(&(p as u32).to_le_bytes());}
            }
        }
        output.write_all(&(result.len() as u32).to_le_bytes())?;
        output.write_all(&result)?;output.flush()?;
    }
    Ok(())
}
