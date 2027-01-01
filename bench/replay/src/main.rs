//! replay FILE PORT [--ws]: serve one recorded RFB stream to every client. See ../CONTRACT.md.
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;

const CHUNK: usize = 64 * 1024;

struct Rec {
    init: Vec<u8>,
    /// recorded bytes followed by one Bell
    stream: Vec<u8>,
}

fn bad(m: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m)
}

fn json_num(j: &str, key: &str) -> Option<usize> {
    let k = format!("\"{key}\"");
    let rest = j[j.find(&k)? + k.len()..].trim_start().strip_prefix(':')?.trim_start();
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn load(path: &str) -> io::Result<Rec> {
    let data = std::fs::read(path)?;
    let body = data.strip_prefix(b"BVREC1\n").ok_or_else(|| bad("not a BVREC1 file"))?;
    let nl = body.iter().position(|&b| b == b'\n').ok_or_else(|| bad("no header"))?;
    let head = std::str::from_utf8(&body[..nl]).map_err(|_| bad("header is not UTF-8"))?;
    let w = json_num(head, "width").ok_or_else(|| bad("no width"))?;
    let h = json_num(head, "height").ok_or_else(|| bad("no height"))?;
    let bytes = json_num(head, "bytes").ok_or_else(|| bad("no bytes"))?;
    let payload = &body[nl + 1..];
    if payload.len() != bytes {
        return Err(bad("payload length differs from the header"));
    }
    let mut init = Vec::new();
    init.extend_from_slice(&(w as u16).to_be_bytes());
    init.extend_from_slice(&(h as u16).to_be_bytes());
    // 32 bpp, depth 24, little-endian, true colour, max 255, shifts R0 G8 B16
    init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 0, 8, 16, 0, 0, 0]);
    init.extend_from_slice(&6u32.to_be_bytes());
    init.extend_from_slice(b"replay");
    let mut stream = payload.to_vec();
    stream.push(2);
    Ok(Rec { init, stream })
}

// ---- WebSocket ----

fn sha1(msg: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut m = msg.to_vec();
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend_from_slice(&((msg.len() as u64) * 8).to_be_bytes());
    for b in m.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut bb, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((bb & c) | (!bb & d), 0x5A827999),
                20..=39 => (bb ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((bb & c) | (bb & d) | (c & d), 0x8F1BBCDC),
                _ => (bb ^ c ^ d, 0xCA62C1D6u32),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(wi);
            e = d;
            d = c;
            c = bb.rotate_left(30);
            bb = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, bb, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0; 20];
    for (o, x) in out.chunks_mut(4).zip(h) {
        o.copy_from_slice(&x.to_be_bytes());
    }
    out
}

fn base64(d: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in d.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { T[(v >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    s
}

fn ws_accept(s: &mut TcpStream) -> io::Result<()> {
    let mut req = Vec::new();
    let mut b = [0u8; 1];
    while !req.ends_with(b"\r\n\r\n") {
        s.read_exact(&mut b)?;
        req.push(b[0]);
        if req.len() > 65536 {
            return Err(bad("request too long"));
        }
    }
    let req = String::from_utf8_lossy(&req).into_owned();
    let header = |name: &str| {
        req.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
        })
    };
    let Some(key) = header("Sec-WebSocket-Key") else {
        s.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
        return Err(bad("not a WebSocket request"));
    };
    let accept = base64(&sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()));
    let proto = header("Sec-WebSocket-Protocol")
        .filter(|p| p.split(',').any(|x| x.trim() == "binary"))
        .map_or("", |_| "Sec-WebSocket-Protocol: binary\r\n");
    s.write_all(
        format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n{proto}\r\n")
            .as_bytes(),
    )
}

/// Client bytes, with WebSocket framing removed when needed.
struct Input {
    s: TcpStream,
    ws: bool,
    left: usize,
    mask: [u8; 4],
    pos: usize,
}

impl Read for Input {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if !self.ws {
            return self.s.read(out);
        }
        while self.left == 0 {
            let mut h = [0u8; 2];
            self.s.read_exact(&mut h)?;
            let mut n = (h[1] & 127) as usize;
            if n == 126 {
                let mut e = [0; 2];
                self.s.read_exact(&mut e)?;
                n = u16::from_be_bytes(e) as usize;
            } else if n == 127 {
                let mut e = [0; 8];
                self.s.read_exact(&mut e)?;
                n = u64::from_be_bytes(e) as usize;
            }
            self.mask = [0; 4];
            if h[1] & 128 != 0 {
                self.s.read_exact(&mut self.mask)?;
            }
            self.pos = 0;
            match h[0] & 15 {
                0..=2 => self.left = n,
                8 => return Ok(0),
                _ => {
                    io::copy(&mut (&mut self.s).take(n as u64), &mut io::sink())?;
                }
            }
        }
        let n = out.len().min(self.left);
        let n = self.s.read(&mut out[..n])?;
        for b in &mut out[..n] {
            *b ^= self.mask[self.pos & 3];
            self.pos += 1;
        }
        self.left -= n;
        Ok(n)
    }
}

fn send(s: &mut TcpStream, ws: bool, data: &[u8]) -> io::Result<()> {
    if !ws {
        return s.write_all(data);
    }
    let mut buf = Vec::with_capacity(CHUNK + 10);
    for c in data.chunks(CHUNK) {
        buf.clear();
        buf.push(0x82);
        if c.len() < 126 {
            buf.push(c.len() as u8);
        } else if c.len() < 65536 {
            buf.push(126);
            buf.extend_from_slice(&(c.len() as u16).to_be_bytes());
        } else {
            buf.push(127);
            buf.extend_from_slice(&(c.len() as u64).to_be_bytes());
        }
        buf.extend_from_slice(c);
        s.write_all(&buf)?;
    }
    Ok(())
}

fn serve(mut s: TcpStream, rec: &Rec, ws: bool) -> io::Result<()> {
    s.set_nodelay(true)?;
    if ws {
        ws_accept(&mut s)?;
    }
    let mut input = Input { s: s.try_clone()?, ws, left: 0, mask: [0; 4], pos: 0 };
    let mut b = [0u8; 12];
    send(&mut s, ws, b"RFB 003.008\n")?;
    input.read_exact(&mut b)?;
    if &b[..4] != b"RFB " {
        return Err(bad("client is not RFB"));
    }
    send(&mut s, ws, &[1, 1])?;
    input.read_exact(&mut b[..1])?;
    if b[0] != 1 {
        return Err(bad("client refused security type None"));
    }
    send(&mut s, ws, &[0; 4])?;
    input.read_exact(&mut b[..1])?; // ClientInit
    let drain = thread::spawn(move || io::copy(&mut input, &mut io::sink()));
    send(&mut s, ws, &rec.init)?;
    let r = send(&mut s, ws, &rec.stream);
    let _ = drain.join(); // the client closes
    r
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ws = args.iter().any(|a| a == "--ws");
    let pos: Vec<&String> = args.iter().filter(|a| *a != "--ws").collect();
    let (Some(file), Some(port)) = (pos.first(), pos.get(1).and_then(|p| p.parse::<u16>().ok())) else {
        eprintln!("usage: replay FILE PORT [--ws]");
        std::process::exit(2);
    };
    let rec = Arc::new(load(file).unwrap_or_else(|e| {
        eprintln!("replay: {file}: {e}");
        std::process::exit(1);
    }));
    let l = TcpListener::bind(("127.0.0.1", port)).unwrap_or_else(|e| {
        eprintln!("replay: port {port}: {e}");
        std::process::exit(1);
    });
    eprintln!("replay: {file} ({} bytes) on 127.0.0.1:{}{}", rec.stream.len() - 1, l.local_addr().unwrap().port(), if ws { " (ws)" } else { "" });
    for c in l.incoming() {
        let Ok(c) = c else { continue };
        let rec = rec.clone();
        thread::spawn(move || {
            if let Err(e) = serve(c, &rec, ws) {
                if !matches!(e.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset) {
                    eprintln!("replay: connection: {e}");
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn accept_key() {
        // RFC 6455, section 1.3
        assert_eq!(super::base64(&super::sha1(b"dGhlIHNhbXBsZSBub25jZQ==258EAFA5-E914-47DA-95CA-C5AB0DC85B11")), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }
}
