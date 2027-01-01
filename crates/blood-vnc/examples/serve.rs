//! A screen to paint on: hold the left button. The right button clears it, and each key changes the colour.
//! cargo run --example serve -- 127.0.0.1:5900 [password]
use blood_vnc::{Guest, Request, Server};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

const W: usize = 800;
const H: usize = 600;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let listener = TcpListener::bind(args.next().ok_or("give an address")?)?;
    let password = args.next();
    println!("listening on {}", listener.local_addr()?);
    for stream in listener.incoming() {
        let (stream, password) = (stream?, password.clone());
        std::thread::spawn(move || println!("{:?}", paint(stream, password.as_deref())));
    }
    Ok(())
}

fn paint(stream: TcpStream, password: Option<&str>) -> std::io::Result<()> {
    let mut guest = Guest::new(stream, Server::new(W as u16, H as u16, "blood-vnc", password), Duration::from_millis(16))?;
    let mut screen = vec![0xff; W * H * 4];
    let mut colour = [200, 30, 30, 255];
    loop {
        for request in guest.wait()? {
            match request {
                Request::Pointer { x, y, buttons: 1 } => {
                    for (i, j) in (0..64).map(|k| (k % 8, k / 8)) {
                        let (x, y) = ((x as usize + i).min(W - 1), (y as usize + j).min(H - 1));
                        screen[(y * W + x) * 4..][..4].copy_from_slice(&colour);
                    }
                }
                Request::Pointer { buttons: 4, .. } => screen.fill(0xff),
                Request::Key { keysym, down: true, .. } => colour = [(keysym * 37) as u8, (keysym * 91) as u8, (keysym * 7) as u8, 255],
                other => println!("{other:?}"),
            }
        }
        guest.show(&screen)?;
    }
}
