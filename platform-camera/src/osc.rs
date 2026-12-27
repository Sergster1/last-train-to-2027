//! The little of OSC 1.0 that VRChat needs: messages with int, float, bool and string, and bundles when reading.
#[derive(Clone, Debug, PartialEq)]
pub enum Val { I(i32), F(f32), B(bool), S(String) }

impl Val {
    pub fn f(&self) -> Option<f32> {
        match self { Val::F(v) => Some(*v), Val::I(v) => Some(*v as f32), _ => None }.filter(|v| v.is_finite())
    }
}

fn pad(v: &mut Vec<u8>) { v.push(0); while v.len() % 4 != 0 { v.push(0); } }

pub fn encode(addr: &str, vals: &[Val]) -> Vec<u8> {
    let mut o = addr.as_bytes().to_vec();
    pad(&mut o);
    o.push(b',');
    for v in vals { o.push(match v { Val::I(_) => b'i', Val::F(_) => b'f', Val::B(true) => b'T', Val::B(false) => b'F', Val::S(_) => b's' }); }
    pad(&mut o);
    for v in vals {
        match v {
            Val::I(x) => o.extend(x.to_be_bytes()),
            Val::F(x) => o.extend(x.to_be_bytes()),
            Val::B(_) => {}
            Val::S(s) => { o.extend(s.as_bytes()); pad(&mut o); }
        }
    }
    o
}

fn string(b: &[u8], p: &mut usize) -> Option<String> {
    let end = *p + b.get(*p..)?.iter().position(|&c| c == 0)?;
    let s = String::from_utf8_lossy(&b[*p..end]).into_owned();
    *p = (end / 4 + 1) * 4;
    Some(s)
}

/// Never panics; returns whatever complete messages the packet holds.
pub fn decode(b: &[u8]) -> Vec<(String, Vec<Val>)> {
    let mut out = Vec::new();
    decode_into(b, &mut out, 0);
    out
}

fn decode_into(b: &[u8], out: &mut Vec<(String, Vec<Val>)>, depth: u32) {
    if b.starts_with(b"#bundle\0") {
        let mut p = 16;
        while depth < 4 && p + 4 <= b.len() {
            let n = u32::from_be_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]) as usize;
            p += 4;
            let Some(part) = p.checked_add(n).and_then(|e| b.get(p..e)) else { return };
            decode_into(part, out, depth + 1);
            p += n;
        }
        return;
    }
    if let Some(m) = message(b) { out.push(m); }
}

fn message(b: &[u8]) -> Option<(String, Vec<Val>)> {
    let mut p = 0;
    let addr = string(b, &mut p)?;
    if !addr.starts_with('/') { return None; }
    let tags = string(b, &mut p).unwrap_or_default();
    let mut vals = Vec::new();
    for t in tags.chars().skip(1) {
        let mut four = || { let r = b.get(p..p + 4).map(|x| [x[0], x[1], x[2], x[3]]); p += 4; r };
        vals.push(match t {
            'i' => Val::I(i32::from_be_bytes(four()?)),
            'f' => Val::F(f32::from_be_bytes(four()?)),
            'T' => Val::B(true),
            'F' => Val::B(false),
            's' => Val::S(string(b, &mut p)?),
            _ => return None,
        });
    }
    Some((addr, vals))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let v = vec![Val::F(1.5), Val::I(-3), Val::B(true), Val::S("abcd".into()), Val::F(-0.25)];
        assert_eq!(decode(&encode("/usercamera/Pose", &v)), vec![("/usercamera/Pose".to_string(), v)]);
        assert_eq!(encode("/ab", &[Val::I(1)]), b"/ab\0,i\0\0\0\0\0\x01");
    }
    #[test]
    fn bundles_and_rubbish() {
        let m = encode("/a", &[Val::F(2.0)]);
        let mut b = b"#bundle\0\0\0\0\0\0\0\0\x01".to_vec();
        for _ in 0..2 { b.extend((m.len() as u32).to_be_bytes()); b.extend(&m); }
        assert_eq!(decode(&b).len(), 2);
        let mut x = 12345u32;
        for n in 0..3000 {
            let r: Vec<u8> = (0..n % 64).map(|_| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); (x >> 24) as u8 }).collect();
            decode(&r);
            let mut c = b.clone(); let l = c.len(); c[n % l] ^= (x >> 16) as u8; c.truncate(l - n % 7);
            decode(&c);
        }
    }
}
