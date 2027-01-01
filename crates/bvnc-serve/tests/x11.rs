//! Windows of two apps on an X server of their own, seen and used through VNC. Needs Xvfb, and Python with GTK 3.
#![cfg(target_os = "linux")]
use blood_vnc::{Connection, Event, Options};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Ends(Vec<Child>);

impl Drop for Ends {
    fn drop(&mut self) {
        for c in self.0.iter_mut().rev() {
            _ = c.kill();
            _ = c.wait();
        }
    }
}

/// An X server with Field at 100, 50 (400x300, red), and Cover (green) over its right half, at 300, 20 (400x400).
struct Screen {
    programs: Ends,
    display: String,
    dir: PathBuf,
}

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];

impl Screen {
    fn new(name: &str) -> Screen {
        let dir = std::env::temp_dir().join(format!("bvnc-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut x = Command::new("Xvfb").args(["-displayfd", "1", "-screen", "0", "1000x700x24", "-nolisten", "tcp"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("Xvfb");
        let mut line = String::new();
        BufReader::new(x.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let mut s = Screen { programs: Ends(vec![x]), display: format!(":{}", line.trim()), dir };
        s.window("Field", "A field", "#ff0000", [100, 50, 400, 300]);
        s.window("Cover", "Something else", "#00ff00", [300, 20, 400, 400]);
        s
    }

    fn window(&mut self, name: &str, title: &str, colour: &str, at: [u32; 4]) {
        let c = Command::new("python3")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/window.py"))
            .args([name, title, colour])
            .args(at.map(|n| n.to_string()))
            .arg(self.dir.join(name))
            .env("DISPLAY", &self.display)
            .env("GDK_BACKEND", "x11")
            .env("NO_AT_BRIDGE", "1")
            .spawn()
            .expect("python3");
        self.programs.0.push(c);
        until("a window is up", || self.log(name).contains("up").then_some(()));
    }

    fn log(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name)).unwrap_or_default()
    }

    /// The last thing of a kind that a window noted.
    fn last(&self, name: &str, kind: &str) -> String {
        self.log(name).lines().rev().find_map(|l| l.strip_prefix(kind).map(|l| l.trim_start().to_owned())).unwrap_or_default()
    }

    fn serve(&mut self, args: &[&str]) -> Connection {
        let mut c = Command::new(env!("CARGO_BIN_EXE_bvnc-serve")).args(args).args(["--listen", "127.0.0.1:0"]).env("DISPLAY", &self.display).env("BVNC_PASSWORD", "secret").stdout(Stdio::piped()).spawn().unwrap();
        let mut line = String::new();
        BufReader::new(c.stdout.take().unwrap()).read_line(&mut line).unwrap();
        self.programs.0.push(c);
        let v = Connection::open(line.trim().strip_prefix("listening on ").unwrap(), Options { password: Some("secret".into()), ..Options::default() }).unwrap();
        v.stream().set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        v
    }
}

fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn turn(v: &mut Connection) -> Vec<Event> {
    v.wait().unwrap_or_default()
}

fn pixel(v: &Connection, x: u32, y: u32) -> [u8; 3] {
    let at = (y * v.client.size().0 + x) as usize * 4;
    v.client.pixels().get(at..at + 3).map_or([1; 3], |p| p.try_into().unwrap())
}

fn sees(v: &mut Connection, x: u32, y: u32, colour: [u8; 3]) {
    until(&format!("{colour:?} at {x}, {y}"), || {
        turn(v);
        (pixel(v, x, y) == colour).then_some(())
    });
}

fn has(v: &Connection, colour: [u8; 3]) -> bool {
    v.client.pixels().chunks(4).any(|p| p[..3] == colour)
}

fn click(v: &mut Connection, x: u32, y: u32, buttons: u32) {
    for b in [0, buttons, 0] {
        v.client.pointer(x, y, b);
    }
    v.flush().unwrap();
}

fn types(v: &mut Connection, keys: &[u32]) {
    for k in keys {
        v.client.key(*k, 0, true);
        v.client.key(*k, 0, false);
    }
    v.flush().unwrap();
}

fn text(t: &str) -> Vec<u32> {
    t.chars().map(blood_vnc::keysym).collect()
}

#[test]
fn one_window_and_nothing_else() {
    let mut s = Screen::new("window");
    let mut v = s.serve(&["--window", "a field"]);
    sees(&mut v, 300, 200, RED);
    assert_eq!(v.client.size(), (400, 300));
    assert!(!has(&v, GREEN), "what covers it doesn't show");

    // The place is under Cover, which has to give way.
    click(&mut v, 300, 200, 1);
    until("the click", || (s.last("Field", "press") == "1 300 200").then_some(()));
    types(&mut v, &text("Hi, 42€ (ü)"));
    until("the text", || (s.last("Field", "text") == "Hi, 42€ (ü)").then_some(()));
    types(&mut v, &[0xff08]);
    until("Backspace", || (s.last("Field", "text") == "Hi, 42€ (ü").then_some(()));
    click(&mut v, 300, 200, 8);
    until("the wheel", || (s.last("Field", "scroll") == "up").then_some(()));

    // A menu is a window of its own and belongs to it; so does what was copied.
    click(&mut v, 200, 150, 4);
    let mut copied = None;
    until("the clipboard", || {
        copied = turn(&mut v).into_iter().find_map(|e| if let Event::Clipboard(t) = e { Some(t) } else { None }).or(copied.take());
        copied.clone()
    });
    assert_eq!(copied.unwrap(), "copied from Field");
    sees(&mut v, 230, 180, BLUE);
    click(&mut v, 20, 100, 1);
    sees(&mut v, 230, 180, RED);

    v.client.set_clipboard("from here");
    v.flush().unwrap();
    for _ in 0..10 {
        turn(&mut v);
    }
    v.client.key(0xffe3, 0, true);
    types(&mut v, &text("av"));
    v.client.key(0xffe3, 0, false);
    v.flush().unwrap();
    until("the paste", || (s.last("Field", "text") == "from here").then_some(()));
    assert_eq!(s.log("Cover"), "up\n", "nothing reached the other app");
}

#[test]
fn all_windows_of_an_app() {
    let mut s = Screen::new("app");
    s.window("Field", "Another", "#ffff00", [700, 400, 200, 200]);
    let mut v = s.serve(&["--app", "field"]);
    sees(&mut v, 300, 200, RED);
    sees(&mut v, 700, 500, [255, 255, 0]);
    assert_eq!(v.client.size(), (800, 550), "as large as both with what lies between");
    assert!(!has(&v, GREEN), "no window of another app");
    assert_eq!(pixel(&v, 500, 100), [0, 0, 0]);
    // Between the app's windows is Cover, which gets nothing.
    click(&mut v, 500, 100, 1);
    click(&mut v, 700, 500, 1);
    until("the click", || (s.last("Field", "press") == "1 200 150").then_some(()).or((s.last("Field", "press") == "1 100 150").then_some(())));
    assert_eq!(s.log("Cover"), "up\n");
}

#[test]
fn the_display_and_the_end() {
    let mut s = Screen::new("display");
    let mut v = s.serve(&[]);
    sees(&mut v, 110, 200, RED);
    sees(&mut v, 600, 300, GREEN);
    assert_eq!(v.client.size(), (1000, 700));

    let mut w = s.serve(&["--window", "Something"]);
    sees(&mut w, 200, 300, GREEN);
    let cover = s.programs.0.iter_mut().nth(2).unwrap();
    cover.kill().unwrap();
    cover.wait().unwrap();
    until("its end", || matches!(w.wait(), Err(e) if !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)).then_some(()));
    sees(&mut v, 450, 200, RED);
}
