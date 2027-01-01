use blood_vnc::{Client, Event, Kitty, Options, Rect};

fn hello(w: u16, h: u16) -> Vec<u8> {
    let mut b = b"RFB 003.008\n\x01\x01\0\0\0\0".to_vec();
    b.extend(w.to_be_bytes());
    b.extend(h.to_be_bytes());
    b.extend([32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 0, 8, 16, 0, 0, 0, 0, 0, 0, 2, b'h', b'i']);
    b
}

#[test]
fn connects_paints_and_resizes() {
    let mut c = Client::new(&Options::default());
    assert_eq!(c.feed(&hello(2, 1)), [Event::Connected { width: 2, height: 1, name: "hi".into() }]);
    assert!(c.take_out().starts_with(b"RFB 003.008\n"));
    let events = c.feed(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 2, 0, 1, 0, 0, 0, 0, 1, 2, 3, 0, 4, 5, 6, 0]);
    assert_eq!(events, [Event::Frame]);
    assert_eq!(c.pixels(), [1, 2, 3, 255, 4, 5, 6, 255]);
    assert_eq!(c.take_damage(), [Rect { x: 0, y: 0, width: 2, height: 1 }]);
    // DesktopSize, then a raw rectangle in the same bytes.
    let mut b = vec![0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 1, 0xff, 0xff, 0xff, 0x21];
    b.extend([0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 9, 9, 9, 0]);
    let events = c.feed(&b);
    assert_eq!(events, [Event::Resize { width: 1, height: 1 }, Event::Frame]);
    assert_eq!(c.pixels(), [9, 9, 9, 255]);
}

#[test]
fn draws_for_a_terminal() {
    let mut k = Kitty::new(7, false, false);
    k.place(2, 1, 10, 10, (2, 2));
    let out = String::from_utf8(k.draw(&[1, 2, 3, 255, 4, 5, 6, 255], &[])).unwrap();
    assert!(out.contains("a=T,i=7") && out.contains("AQIDBAUG"), "{out:?}");
    assert_eq!(k.locate(0, 0), (0, 0));
}

#[test]
fn moves_between_threads() {
    let mut c = Client::new(&Options::default());
    let c = std::thread::spawn(move || {
        assert_eq!(c.feed(&hello(2, 1)).len(), 1);
        c
    })
    .join()
    .unwrap();
    assert_eq!(c.size(), (2, 1));
    std::thread::spawn(move || drop(c)).join().unwrap();
}
