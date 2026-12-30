//! Keep one normalized lookup key per path. A query allocates only its best
//! results, not another project-sized vector or a sorted copy of the index.
use std::collections::BinaryHeap;

pub struct Index(Vec<(String,String)>);

impl Index {
    pub fn new(paths: Vec<String>) -> Self {
        Self(paths.into_iter().map(|p| {
            let lower = p.replace('\\', "/").to_lowercase();
            (p,lower)
        }).collect())
    }

    pub fn search(&self, query: &str) -> Vec<String> {
        let q = query.trim().replace('\\', "/").to_lowercase();
        if q.is_empty() { return vec![]; }
        let mut best = BinaryHeap::with_capacity(51);
        for (i,(_,path)) in self.0.iter().enumerate() {
            let Some(score) = rank(path,&q) else { continue; };
            let entry = (score,path.len(),i);
            if best.len() < 50 { best.push(entry); }
            else if let Some(mut last) = best.peek_mut() {
                if entry < *last { *last = entry; }
            }
        }
        best.into_sorted_vec().into_iter().map(|(_,_,i)|self.0[i].0.clone()).collect()
    }
}

fn rank(path:&str,q:&str) -> Option<(u8,usize)> {
    let (folder,name) = path.rsplit_once('/').unwrap_or(("",path));
    if name == q {return Some((0,0));}
    if name.starts_with(q) {return Some((1,0));}
    if let Some(i) = name.find(q) {return Some((2,i));}
    if folder.split('/').any(|f| f.starts_with(q)) {return Some((3,0));}
    if let Some(i) = path.find(q) {return Some((4,i));}
    fn spread(text:&str,query:&str)->Option<usize>{
        let mut rest=text;
        let mut gaps=0;
        for ch in query.chars(){
            let pos=rest.find(ch)?;
            gaps+=pos;
            rest=&rest[pos+ch.len_utf8()..];
        }
        Some(gaps)
    }
    if let Some(gap)=spread(name,q){return Some((5,gap));}
    spread(path,q).filter(|gap| *gap<=q.len()*3).map(|gap|(6,gap))
}

#[cfg(test)]
mod tests {
    #[test]
    fn ranking(){
        let index=super::Index::new(vec!["tree/test.rs".into(),"tests/data".into(),"test".into(),"notes/Café.md".into()]);
        assert_eq!(index.search("TEST"),["test","tree/test.rs","tests/data"]);
        assert_eq!(index.search("cfé"),["notes/Café.md"]);
        assert_eq!(index.search("tree\\test"),["tree/test.rs"]);
    }
}
