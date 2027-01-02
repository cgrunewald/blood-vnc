//! A Wayland desktop of its own (sway without a screen), found, seen and used through VNC. Needs sway, and Python with GTK 3.
#![cfg(target_os = "linux")]
use blood_vnc::{Connection, Event, Options, keysym};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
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

/// sway with these outputs and a red window, in a folder of its own.
fn desktop(name: &str, outputs: u32) -> (Ends, PathBuf) {
    // Sockets have short names.
    let dir = PathBuf::from(format!("/tmp/bvw-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(dir.join("conf"), "output HEADLESS-1 mode 800x600 position 0 0\noutput HEADLESS-2 mode 640x480 position 800 0\ndefault_border none\nxwayland disable\n").unwrap();
    let sway = Command::new("sway").arg("-c").arg(dir.join("conf")).env("XDG_RUNTIME_DIR", &dir).env("WLR_BACKENDS", "headless").env("WLR_RENDERER", "pixman").env("WLR_LIBINPUT_NO_DEVICES", "1").env("WLR_HEADLESS_OUTPUTS", outputs.to_string()).env_remove("WAYLAND_DISPLAY").env_remove("DISPLAY").stderr(Stdio::null()).spawn().expect("sway");
    let mut all = Ends(vec![sway]);
    until("sway is up", || UnixStream::connect(dir.join("wayland-1")).ok());
    let window = Command::new("python3").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/window.py")).args(["Field", "A field", "#ff0000", "0", "0", "400", "300"]).arg(dir.join("log")).env("XDG_RUNTIME_DIR", &dir).env("WAYLAND_DISPLAY", "wayland-1").env("GDK_BACKEND", "wayland").env("NO_AT_BRIDGE", "1").env_remove("DISPLAY").spawn().unwrap();
    all.0.push(window);
    until("a window is up", || log(&dir).contains("up\n").then_some(()));
    (all, dir)
}

fn log(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("log")).unwrap_or_default()
}

fn last(dir: &Path, kind: &str) -> String {
    log(dir).lines().rev().find_map(|l| l.strip_prefix(kind).map(|l| l.trim_start().to_owned())).unwrap_or_default()
}

/// Started as a daemon would: nothing tells it which desktop there is.
fn serve(dir: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_bvnc-serve"));
    c.args(args).env("XDG_RUNTIME_DIR", dir).env_remove("WAYLAND_DISPLAY").env_remove("DISPLAY");
    c
}

fn connect(all: &mut Ends, dir: &Path, on: &str) -> Connection {
    let mut c = serve(dir, &["--on", on, "--listen", "127.0.0.1:0"]).stdout(Stdio::piped()).spawn().unwrap();
    let line = BufReader::new(c.stdout.take().unwrap()).lines().next().unwrap().unwrap();
    all.0.push(c);
    let v = Connection::open(line.split_whitespace().nth(2).unwrap(), Options::default()).unwrap();
    v.stream().set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    v
}

fn sees(v: &mut Connection, x: u32, y: u32, colour: [u8; 3]) {
    until(&format!("{colour:?} at {x}, {y}"), || {
        _ = v.wait();
        let at = (y * v.client.size().0 + x) as usize * 4;
        v.client.pixels().get(at..at + 3).is_some_and(|p| *p == colour).then_some(())
    });
}

fn types(v: &mut Connection, text: &str) {
    for k in text.chars().map(keysym) {
        v.client.key(k, 0, true);
        v.client.key(k, 0, false);
    }
    v.flush().unwrap();
}

#[test]
fn a_wayland_desktop() {
    let (mut all, dir) = desktop("one", 1);
    let found = String::from_utf8(serve(&dir, &["--desktops"]).output().unwrap().stdout).unwrap();
    assert!(found.starts_with("wayland-1\tDesktop\n"), "{found}");
    let mut v = connect(&mut all, &dir, "wayland-1");
    sees(&mut v, 400, 300, [255, 0, 0]);
    assert_eq!(v.client.size(), (800, 600));
    for b in [0, 1, 0, 8, 0] {
        v.client.pointer(300, 200, b);
    }
    v.flush().unwrap();
    until("the click", || (last(&dir, "press") == "1 300 200").then_some(()));
    types(&mut v, "Hi, 42€ (ü) Ω");
    until("the text", || (last(&dir, "text") == "Hi, 42€ (ü) Ω").then_some(()));

    v.client.set_clipboard("from here €");
    v.flush().unwrap();
    // The server asks for text that isn't Latin-1 first.
    for _ in 0..10 {
        _ = v.wait();
    }
    v.client.key(0xffe3, 0, true);
    types(&mut v, "av");
    v.client.key(0xffe3, 0, false);
    v.flush().unwrap();
    until("the paste", || (last(&dir, "text") == "from here €").then_some(()));
    // What another program copies arrives, and not what came from here.
    for b in [4, 0] {
        v.client.pointer(300, 200, b);
    }
    v.flush().unwrap();
    let copied = until("the clipboard", || v.wait().unwrap_or_default().into_iter().find_map(|e| if let Event::Clipboard(t) = e { Some(t) } else { None }));
    assert_eq!(copied, "copied from Field");
}

#[test]
fn two_displays_are_two_desktops() {
    let (mut all, dir) = desktop("two", 2);
    let found = String::from_utf8(serve(&dir, &["--desktops"]).output().unwrap().stdout).unwrap();
    let mut names: Vec<&str> = found.lines().filter(|l| l.starts_with("wayland")).collect();
    assert_eq!(names.len(), 2, "{found}");
    let second = names.remove(1).split('\t').next().unwrap();
    let size = if second.ends_with("HEADLESS-2") { (640, 480) } else { (800, 600) };
    let mut v = connect(&mut all, &dir, second);
    until("a picture", || {
        _ = v.wait();
        (v.client.size() == size).then_some(())
    });
}

/// One client on a socket that only it has: no port and no password.
#[test]
fn one_client_on_the_standard_input() {
    let (_all, dir) = desktop("in", 1);
    let (ours, theirs) = UnixStream::pair().unwrap();
    let mut c = serve(&dir, &["--on", "wayland-1", "--inetd"]).stdin(std::os::fd::OwnedFd::from(theirs)).stdout(Stdio::piped()).spawn().unwrap();
    let line = BufReader::new(c.stdout.take().unwrap()).lines().next().unwrap().unwrap();
    assert_eq!(line, "ready");
    let mut hello = [0; 12];
    std::io::Read::read_exact(&mut &ours, &mut hello).unwrap();
    assert_eq!(&hello, b"RFB 003.008\n");
    drop(ours);
    let end = until("it ends with its client", || c.try_wait().unwrap());
    assert!(end.success(), "{end}");

    let (_ours, theirs) = UnixStream::pair().unwrap();
    let out = serve(&dir, &["--on", "wayland-7", "--inetd"]).stdin(std::os::fd::OwnedFd::from(theirs)).output().unwrap();
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("no desktop wayland-7"), "{out:?}");
}
