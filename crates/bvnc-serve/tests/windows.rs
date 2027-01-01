//! Windows of two apps, seen and used through VNC. On Linux they get an X server of their own: that needs Xvfb, and Python
//! with GTK 3. On a Mac they come up on its screen and take the keyboard, so there it only runs when asked to, with
//! BVNC_TEST_SCREEN=1, and one test at a time. BVNC_TEST_BIN is a folder with `bvnc-serve` and `window` in it, for a Mac
//! without a compiler.
#![cfg(any(target_os = "linux", target_os = "macos"))]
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

/// The key for shortcuts.
const COMMAND: u32 = if cfg!(target_os = "macos") { 0xffeb } else { 0xffe3 };
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];

impl Screen {
    fn new(name: &str) -> Option<Screen> {
        if cfg!(target_os = "macos") && std::env::var_os("BVNC_TEST_SCREEN").is_none() {
            eprintln!("skipped: BVNC_TEST_SCREEN=1 lets it use this Mac's screen");
            return None;
        }
        let dir = std::env::temp_dir().join(format!("bvnc-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut programs, mut line) = (Ends(vec![]), String::new());
        #[cfg(target_os = "linux")]
        let mut x = Command::new("Xvfb").args(["-displayfd", "1", "-screen", "0", "1000x700x24", "-nolisten", "tcp"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("Xvfb");
        #[cfg(target_os = "linux")]
        {
            BufReader::new(x.stdout.take().unwrap()).read_line(&mut line).unwrap();
            programs.0.push(x);
        }
        _ = (&mut programs, &mut line);
        let mut s = Screen { programs, display: format!(":{}", line.trim()), dir };
        s.window("Field", "A field", "#ff0000", [100, 50, 400, 300]);
        s.window("Cover", "Something else", "#00ff00", [300, 20, 400, 400]);
        Some(s)
    }

    fn window(&mut self, name: &str, title: &str, colour: &str, at: [u32; 4]) {
        let before = self.log(name).matches("up\n").count();
        let c = program(&self.dir, name)
            .args([name, title, colour])
            .args(at.map(|n| n.to_string()))
            .arg(self.dir.join(name))
            .env("DISPLAY", &self.display)
            .env("GDK_BACKEND", "x11")
            .env("NO_AT_BRIDGE", "1")
            .spawn()
            .expect("the window's program");
        self.programs.0.push(c);
        until("a window is up", || (self.log(name).matches("up\n").count() > before).then_some(()));
    }

    fn log(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name)).unwrap_or_default()
    }

    /// The last thing of a kind that a window noted.
    fn last(&self, name: &str, kind: &str) -> String {
        self.log(name).lines().rev().find_map(|l| l.strip_prefix(kind).map(|l| l.trim_start().to_owned())).unwrap_or_default()
    }

    fn serve(&mut self, args: &[&str]) -> Connection {
        self.serve_all(args, 1).remove(0)
    }

    fn serve_all(&mut self, args: &[&str], n: usize) -> Vec<Connection> {
        let mut c = Command::new(there("bvnc-serve").unwrap_or(env!("CARGO_BIN_EXE_bvnc-serve").into())).args(args).args(["--listen", "127.0.0.1:0"]).env("DISPLAY", &self.display).env("BVNC_PASSWORD", "secret").stdout(Stdio::piped()).spawn().unwrap();
        let lines: Vec<String> = BufReader::new(c.stdout.take().unwrap()).lines().take(n).map(|l| l.unwrap()).collect();
        self.programs.0.push(c);
        let open = |line: &String| {
            let v = Connection::open(line.split_whitespace().nth(2).unwrap(), Options { password: Some("secret".into()), ..Options::default() }).unwrap();
            v.stream().set_read_timeout(Some(Duration::from_millis(50))).unwrap();
            v
        };
        lines.iter().map(open).collect()
    }
}

fn there(name: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("BVNC_TEST_BIN")?).join(name))
}

#[cfg(target_os = "linux")]
fn program(_: &std::path::Path, _: &str) -> Command {
    let mut c = Command::new("python3");
    c.arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/window.py"));
    c
}

#[cfg(target_os = "macos")]
fn program(dir: &std::path::Path, name: &str) -> Command {
    let bin = dir.join("bin").join(name);
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    if bin.exists() {
    } else if let Some(w) = there("window") {
        std::fs::copy(w, &bin).unwrap();
    } else {
        let ok = Command::new("swiftc").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/window.swift")).arg("-o").arg(&bin).status().unwrap();
        assert!(ok.success());
    }
    Command::new(bin)
}

/// One test at a time: on a Mac they share the screen.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// How many pixels a point has.
fn scale(v: &mut Connection, width: u32) -> u32 {
    until("a picture", || {
        turn(v);
        (v.client.size().0 > 0).then_some(())
    });
    v.client.size().0 / width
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
        near(pixel(v, x, y), colour).then_some(())
    });
}

fn has(v: &Connection, colour: [u8; 3]) -> bool {
    v.client.pixels().chunks(4).any(|p| near([p[0], p[1], p[2]], colour))
}

/// A Mac's display may change colours a little.
fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 12)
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
    let _one = alone();
    let Some(mut s) = Screen::new("window") else { return };
    let mut v = s.serve(&["--window", "a field"]);
    let k = scale(&mut v, 400);
    sees(&mut v, 300 * k, 200 * k, RED);
    assert_eq!(v.client.size(), (400 * k, 300 * k));
    assert!(!has(&v, GREEN), "what covers it doesn't show");

    // What another app copies is not for the client.
    let cover = s.programs.0[s.programs.0.len() - 2].id().to_string();
    assert!(Command::new("kill").args(["-USR1", &cover]).status().unwrap().success());
    until("the other app's copy", || s.log("Cover").contains("copied").then_some(()));
    for _ in 0..20 {
        assert!(!turn(&mut v).iter().any(|e| matches!(e, Event::Clipboard(_))), "the client got it");
    }

    // The place is under Cover, which has to give way.
    click(&mut v, 300 * k, 200 * k, 1);
    until("the click", || (s.last("Field", "press") == "1 300 200").then_some(()));
    types(&mut v, &text("Hi, 42€ (ü)"));
    until("the text", || (s.last("Field", "text") == "Hi, 42€ (ü)").then_some(()));
    types(&mut v, &[0xff08]);
    until("Backspace", || (s.last("Field", "text") == "Hi, 42€ (ü").then_some(()));
    click(&mut v, 300 * k, 200 * k, 8);
    until("the wheel", || (s.last("Field", "scroll") == "up").then_some(()));

    // A menu is a window of its own and belongs to it; so does what was copied.
    click(&mut v, 200 * k, 150 * k, 4);
    let mut copied = None;
    until("the clipboard", || {
        copied = turn(&mut v).into_iter().find_map(|e| if let Event::Clipboard(t) = e { Some(t) } else { None }).or(copied.take());
        copied.clone()
    });
    assert_eq!(copied.unwrap(), "copied from Field");
    sees(&mut v, 230 * k, 180 * k, BLUE);
    click(&mut v, 20 * k, 100 * k, 1);
    sees(&mut v, 230 * k, 180 * k, RED);

    v.client.set_clipboard("from here");
    v.flush().unwrap();
    for _ in 0..10 {
        turn(&mut v);
    }
    v.client.key(COMMAND, 0, true);
    types(&mut v, &text("av"));
    v.client.key(COMMAND, 0, false);
    v.flush().unwrap();
    until("the paste", || (s.last("Field", "text") == "from here").then_some(()));
    assert_eq!(s.log("Cover"), "up\ncopied\n", "nothing reached the other app");
}

#[test]
fn all_windows_of_an_app() {
    let _one = alone();
    let Some(mut s) = Screen::new("app") else { return };
    s.window("Field", "Another", "#ffff00", [700, 400, 200, 200]);
    let mut v = s.serve(&["--app", "field"]);
    let k = scale(&mut v, 800);
    sees(&mut v, 300 * k, 200 * k, RED);
    sees(&mut v, 700 * k, 500 * k, [255, 255, 0]);
    assert_eq!(v.client.size(), (800 * k, 550 * k), "as large as both with what lies between");
    assert!(!has(&v, GREEN), "no window of another app");
    assert_eq!(pixel(&v, 500 * k, 100 * k), [0, 0, 0]);
    // Between the app's windows is Cover, which gets nothing.
    click(&mut v, 500 * k, 100 * k, 1);
    click(&mut v, 700 * k, 500 * k, 1);
    until("the click", || (s.last("Field", "press") == "1 100 150").then_some(()));
    assert_eq!(s.log("Cover"), "up\n");
}

#[test]
fn the_display_and_the_end() {
    let _one = alone();
    let Some(mut s) = Screen::new("display") else { return };
    let mut both = s.serve_all(&["--display", "--window", "Something"], 2);
    let (mut w, mut v) = (both.pop().unwrap(), both.pop().unwrap());
    let k = scale(&mut w, 400);
    sees(&mut v, 110 * k, 200 * k, RED);
    sees(&mut v, 600 * k, 300 * k, GREEN);
    if cfg!(target_os = "linux") {
        assert_eq!(v.client.size(), (1000, 700));
    }
    sees(&mut w, 200 * k, 300 * k, GREEN);
    let n = s.programs.0.len() - 2;
    s.programs.0[n].kill().unwrap();
    s.programs.0[n].wait().unwrap();
    until("its end", || matches!(w.wait(), Err(e) if !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)).then_some(()));
    sees(&mut v, 450 * k, 200 * k, RED);
}
