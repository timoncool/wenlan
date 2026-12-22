const MIN: usize = 96;
type Span = [usize; 3]; // absolute byte offsets within the original Markdown
#[derive(Default)]
struct Dict<'a> {
    by_prefix: HashMap<&'a [u8], (usize, usize, usize)>,
}
fn lines(t: &str) -> Vec<usize> {
    let mut v = vec![0];
    v.extend(
        t.match_indices('\n')
            .map(|(i, _)| i + 1)
            .filter(|i| *i < t.len()),
    );
    v.push(t.len());
    v
}
impl<'a> Dict<'a> {
    fn index(&mut self, docs: &'a [String], id: usize) -> Vec<Span> {
        let t = &docs[id];
        let b = t.as_bytes();
        let pos = lines(t);
        let mut v = Vec::new();
        let mut start = 0;
        let mut i = 0;
        while i + 1 < pos.len() {
            let a = pos[i];
            if b.len() - a < MIN {
                break;
            }
            let mut found = None;
            if let Some(&(d, l, h)) = self.by_prefix.get(&b[a..a + MIN]) {
                let limit = h - l;
                let mut k = i;
                while k + 1 < pos.len() && pos[k + 1] - a <= limit {
                    let lo = pos[k] - a;
                    let hi = pos[k + 1] - a;
                    if b[a + lo..a + hi] != docs[d].as_bytes()[l + lo..l + hi] {
                        break;
                    }
                    k += 1
                }
                if pos[k] - a >= MIN && (l + pos[k] - a == docs[d].len() || b[pos[k] - 1] == b'\n')
                {
                    found = Some((k, d, l))
                }
            }
            if let Some((k, d, l)) = found {
                self.keep(&mut v, id, b, &pos, start, i);
                v.push([d, l, l + pos[k] - a]);
                start = k;
                i = k;
            } else {
                i += 1
            }
        }
        self.keep(&mut v, id, b, &pos, start, pos.len() - 1);
        v
    }
    fn keep(
        &mut self,
        v: &mut Vec<Span>,
        id: usize,
        b: &'a [u8],
        pos: &[usize],
        start: usize,
        end: usize,
    ) {
        if start == end {
            return;
        }
        let h = pos[end];
        v.push([id, pos[start], h]);
        for &l in &pos[start..end] {
            if h - l < MIN {
                break;
            }
            let rec = self.by_prefix.entry(&b[l..l + MIN]).or_insert((id, l, h));
            if h - l > rec.2 - rec.1 {
                *rec = (id, l, h)
            }
        }
    }
}
fn hash(s: &[u8]) -> String {
    format!("{:x}", Sha256::digest(s))
}
fn chunk<'a>(
    t: &'a str,
    id: usize,
    seen: &mut HashMap<&'a str, Span>,
    spans: Vec<Span>,
    avg: usize,
) -> Vec<Span> {
    let mut ret = vec![];
    for [d, l, h] in spans {
        if d != id {
            ret.push([d, l, h]);
            continue;
        }
        let mut a = l;
        for c in fastcdc::v2020::FastCDC::new(&t.as_bytes()[l..h], 64, avg, avg * 4) {
            let mut b = l + c.offset + c.length;
            while !t.is_char_boundary(b) {
                b += 1
            }
            let seg = [id, a, b];
            if b - a >= MIN {
                ret.push(*seen.entry(&t[a..b]).or_insert(seg))
            } else {
                ret.push(seg)
            }
            a = b;
        }
    }
    ret
}
