//! Connects, waits for the first full frame and writes it as a PPM picture.
//! cargo run --example snapshot -- 127.0.0.1:5900 out.ppm [password]
use blood_vnc::{Connection, Event, Options};
use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let address = args.next().ok_or("give an address")?;
    let path = args.next().ok_or("give a file")?;
    let mut vnc = Connection::open(address, Options { quality: None, password: args.next(), ..Options::default() })?;
    loop {
        for event in vnc.wait()? {
            match event {
                Event::Connected { width, height, name } => eprintln!("{name}: {width}x{height}"),
                Event::Refused { reason, .. } | Event::Failed(reason) => return Err(reason.into()),
                Event::Frame => {
                    let (w, h) = vnc.client.size();
                    let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
                    write!(file, "P6\n{w} {h}\n255\n")?;
                    for p in vnc.client.pixels().chunks_exact(4) {
                        file.write_all(&p[..3])?;
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
    }
}
