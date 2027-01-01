//! The client and the server of this library, over TCP.
use blood_vnc::{Connection, Encoding, Event, Guest, Options, Request, Server};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

const W: usize = 640;
const H: usize = 360;

fn screen(step: u32) -> Vec<u8> {
    let mut x = 77 + step;
    (0..W * H)
        .flat_map(|i| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let n = if i % W < 300 { 0x40 + step } else { x };
            [n as u8, (n >> 8) as u8, (n >> 16) as u8, 255]
        })
        .collect()
}

fn pair(password: Option<&'static str>, options: Options) -> (Connection, Guest) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let c = Connection::open(l.local_addr().unwrap(), options).unwrap();
    let s: TcpStream = l.accept().unwrap().0;
    (c, Guest::new(s, Server::new(W as u16, H as u16, "desk", password), Duration::from_millis(5)).unwrap())
}

#[test]
fn a_screen_and_its_changes() {
    for encoding in [Encoding::Tight, Encoding::Hextile] {
        let (mut c, mut g) = pair(Some("secret"), Options { encoding, password: Some("secret".into()), ..Options::default() });
        let host = std::thread::spawn(move || {
            let (mut step, mut seen) = (0, vec![]);
            while let Ok(all) = g.wait() {
                step += all.iter().filter(|r| matches!(r, Request::Key { down: true, .. })).count() as u32;
                seen.extend(all);
                let _ = g.show(&screen(step));
            }
            seen
        });
        for step in 0..4 {
            while c.client.pixels() != screen(step) {
                let _ = c.wait().unwrap();
            }
            c.client.key(0x61, 30, true);
        }
        c.client.pointer(5, 6, 1);
        c.client.set_clipboard("fünf €");
        // The text is fetched: wait until the server has asked and got it.
        c.stream().set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        while c.wait().is_ok() {}
        drop(c);
        let seen = host.join().unwrap();
        assert_eq!(seen[0], Request::Joined { shared: true });
        assert!(seen.contains(&Request::Key { keysym: 0x61, code: 30, down: true }), "{seen:?}");
        assert!(seen.contains(&Request::Pointer { x: 5, y: 6, buttons: 1 }));
        assert!(seen.contains(&Request::Clipboard("fünf €".into())));
    }
}

#[test]
fn a_wrong_password_is_told_so() {
    let (mut c, mut g) = pair(Some("secret"), Options { password: Some("wrong".into()), ..Options::default() });
    let host = std::thread::spawn(move || {
        let mut seen = vec![];
        while let Ok(all) = g.wait() {
            seen.extend(all);
        }
        seen
    });
    let refused = loop {
        if let Some(e) = c.wait().unwrap().pop() {
            break e;
        }
    };
    assert_eq!(refused, Event::Refused { status: 1, reason: "The password is wrong".into() });
    assert_eq!(host.join().unwrap(), [Request::Denied]);
}

#[test]
fn every_connection_has_its_own_challenge() {
    let challenge = || {
        let mut s = Server::new(8, 8, "", Some("x"));
        s.take_out();
        s.feed(b"RFB 003.008\n\x02");
        s.take_out()[2..].to_vec()
    };
    let (a, b) = (challenge(), challenge());
    assert_eq!(a.len(), 16);
    assert_ne!(a, b);
}
