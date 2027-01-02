//! Shows a display, one window or one app to VNC clients.
//!
//! ```text
//!  Desk (one thread) ── picture ──► Stage ──► a thread for each client: blood_vnc::Guest
//!       ▲                                                   │
//!       └──────────── keys, pointer, clipboard ─────────────┘
//! ```
//! In window and app mode a client sees nothing else, and its clicks and keys reach nothing else.
use blood_vnc::{Guest, Request, Server};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub mod cli;
#[cfg(target_os = "linux")]
pub mod desktops;
#[cfg(target_os = "linux")]
mod hypr;
#[cfg(target_os = "linux")]
mod keymap;
mod keys;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// What clients see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Display,
    /// A window by its id from [`list`], or by a part of its title.
    Window(String),
    /// All windows of an app, by its name.
    App(String),
}

#[derive(Clone, Debug)]
pub struct Window {
    pub id: String,
    pub app: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
}

impl What {
    /// Whether this window is meant. An id or a whole name counts for more than a part of one: see [`pick`].
    fn fits(&self, w: &Window) -> u8 {
        let has = |all: &str, part: &str| all.to_lowercase().contains(&part.to_lowercase());
        match self {
            What::Display => 0,
            What::Window(t) => if w.id == *t { 3 } else if w.title == *t { 2 } else { has(&w.title, t) as u8 },
            What::App(a) => if w.app.eq_ignore_ascii_case(a) { 2 } else { has(&w.app, a) as u8 },
        }
    }

    /// The windows that are meant: only those that fit best, and of several windows the first.
    fn pick<'a>(&self, all: &'a [Window]) -> Vec<&'a Window> {
        let best = all.iter().map(|w| self.fits(w)).max().unwrap_or(0);
        let some = all.iter().filter(|w| best > 0 && self.fits(w) == best);
        match self {
            What::Window(_) => some.take(1).collect(),
            _ => some.collect(),
        }
    }
}

/// Rows from the top, each pixel red, green, blue and one that doesn't matter.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Picture {
    pub width: u16,
    pub height: u16,
    pub pixels: Vec<u8>,
}

/// Both systems put blue first.
fn red_first(pixels: &mut [u8]) {
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| *p = [p[2], p[1], p[0], 255]);
}

impl Picture {
    #[cfg(target_os = "linux")]
    fn new(width: u16, height: u16) -> Picture {
        Picture { width, height, pixels: vec![0; width as usize * height as usize * 4] }
    }
}

/// A desktop that can be seen and used. One thread has it.
trait Desk {
    /// What it looks like now, or nothing if that is as before. Fails when the window or the app is gone.
    fn look(&mut self) -> Result<Option<Picture>>;
    /// Whether anyone sees it from now on.
    fn watched(&mut self, _: bool) {}
    /// Does what a client did. Places are those of the last picture.
    fn act(&mut self, r: &Request) -> Result<()>;
    /// Text that was copied there since the last call.
    fn copied(&mut self) -> Option<String>;
}

/// The windows that can be shown.
pub fn list() -> Result<Vec<Window>> {
    #[cfg(target_os = "linux")]
    return if on_wayland() { wayland::list() } else { x11::list() };
    #[cfg(target_os = "macos")]
    return mac::list();
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    Err("not on this system yet".into())
}

/// Whether the environment names a Wayland desktop. Its X11 display has only the windows of old programs.
#[cfg(target_os = "linux")]
fn on_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
}

fn open(o: &Options) -> Result<Box<dyn Desk>> {
    let what = &o.what;
    #[cfg(target_os = "linux")]
    return if on_wayland() { Ok(Box::new(wayland::Wayland::open(what, o.output.as_deref())?)) } else { Ok(Box::new(x11::X11::open(what)?)) };
    #[cfg(target_os = "macos")]
    return Ok(Box::new(mac::Mac::open(what, o.view_only, o.rate.max(1))?));
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = what;
        Err("not on this system yet".into())
    }
}

#[derive(Clone)]
pub struct Options {
    pub what: What,
    /// The display to show, of a Wayland desktop with several.
    pub output: Option<String>,
    pub password: Option<String>,
    /// Clients only look.
    pub view_only: bool,
    /// Pictures per second, at most.
    pub rate: u32,
}

/// What all clients share.
#[derive(Default)]
struct Stage {
    /// The latest picture and its number.
    picture: Mutex<(u64, Arc<Picture>)>,
    copied: Mutex<(u64, String)>,
    guests: AtomicUsize,
    over: Mutex<Option<String>>,
}

/// Serves clients until the window or app is gone, which it returns as an error.
pub fn serve(listener: TcpListener, o: Options) -> Result<()> {
    if o.password.is_none() && !listener.local_addr()?.ip().is_loopback() {
        return Err("without a password, listen on 127.0.0.1 only".into());
    }
    show(&o, |stage, tell, name| {
        let (o, name) = (o.clone(), name.to_owned());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (stage, tell, o, name) = (stage.clone(), tell.clone(), o.clone(), name.clone());
                std::thread::spawn(move || guest(stream, &stage, &tell, &name, &o));
            }
        });
    })
}

/// Serves one client that is connected already, until it goes. `ready` is called when there is a picture. A socket of
/// another kind will do as well: a pair that only two programs have needs no port and no password.
pub fn attend(stream: TcpStream, o: Options, ready: impl FnOnce()) -> Result<()> {
    let left = Arc::new(Mutex::new(false));
    let went = left.clone();
    let r = show(&o, |stage, tell, name| {
        ready();
        let (o, name) = (o.clone(), name.to_owned());
        std::thread::spawn(move || {
            _ = guest(stream, &stage, &tell, &name, &o);
            *went.lock().unwrap() = true;
            stage.over.lock().unwrap().get_or_insert("the client left".into());
        });
    });
    if *left.lock().unwrap() { Ok(()) } else { r }
}

/// Shows it to those whom `door` lets in, once there is a picture.
fn show(o: &Options, door: impl FnOnce(Arc<Stage>, Sender<Request>, &str)) -> Result<()> {
    let mut desk = open(o)?;
    let stage = Arc::new(Stage::default());
    // A window that has just come up may not be ready.
    let end = Instant::now() + Duration::from_secs(12);
    let first = loop {
        if let Some(p) = desk.look()? {
            break p;
        }
        if Instant::now() > end {
            return Err("there is no picture of it".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    *stage.picture.lock().unwrap() = (1, Arc::new(first));
    let (tell, told) = channel();
    door(stage.clone(), tell, match &o.what {
        What::Display => "Display",
        What::Window(n) | What::App(n) => n,
    });
    let pace = pace(o);
    let e = run(desk.as_mut(), &stage, &told, pace).unwrap_err();
    stage.over.lock().unwrap().get_or_insert(e.to_string());
    // The clients' threads see it and hang up.
    std::thread::sleep(pace * 3);
    Err(e)
}

fn pace(o: &Options) -> Duration {
    Duration::from_secs(1) / o.rate.max(1)
}

/// The desk's thread: looks while someone is there, and does what they do as it comes.
fn run(desk: &mut dyn Desk, stage: &Stage, told: &Receiver<Request>, pace: Duration) -> Result<std::convert::Infallible> {
    let mut next = Instant::now();
    loop {
        match told.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(r) => {
                desk.act(&r)?;
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(e) => return Err(e.into()),
        }
        if let Some(why) = stage.over.lock().unwrap().clone() {
            return Err(why.into());
        }
        let watched = stage.guests.load(Ordering::Relaxed) > 0;
        desk.watched(watched);
        next = Instant::now() + if watched { pace } else { Duration::from_millis(250) };
        if let Some(p) = desk.look()? {
            let mut now = stage.picture.lock().unwrap();
            *now = (now.0 + 1, Arc::new(p));
        }
        if let Some(t) = desk.copied() {
            let mut now = stage.copied.lock().unwrap();
            *now = (now.0 + 1, t);
        }
    }
}

struct Seat<'a>(&'a Stage);

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        self.0.guests.fetch_sub(1, Ordering::Relaxed);
    }
}

fn guest(stream: TcpStream, stage: &Stage, tell: &Sender<Request>, name: &str, o: &Options) -> std::io::Result<()> {
    let (password, view_only, pace) = (o.password.as_deref(), o.view_only, pace(o));
    // One that stops reading doesn't keep its thread for ever.
    stream.set_write_timeout(Some(Duration::from_secs(20)))?;
    let (mut shown, mut picture) = stage.picture.lock().unwrap().clone();
    let mut g = Guest::new(stream, Server::new(picture.width, picture.height, name, password), pace.min(Duration::from_millis(10)))?;
    let began = Instant::now();
    let (mut seat, mut copied) = (None, stage.copied.lock().unwrap().0);
    let mut held = Held::default();
    let result = loop {
        let all = match g.wait() {
            Ok(all) => all,
            Err(e) => break Err(e),
        };
        for r in all {
            match r {
                Request::Joined { .. } => {
                    seat = Some(Seat(stage));
                    stage.guests.fetch_add(1, Ordering::Relaxed);
                }
                Request::Denied | Request::Failed(_) => {}
                _ if view_only => {}
                r => {
                    held.note(&r);
                    _ = tell.send(r);
                }
            }
        }
        if stage.over.lock().unwrap().is_some() {
            break Ok(());
        }
        if seat.is_none() {
            // Nobody waits at the door for long.
            if began.elapsed() > Duration::from_secs(60) {
                break Ok(());
            }
            continue;
        }
        let now = stage.picture.lock().unwrap().clone();
        if g.server.waiting() && (now.0 != shown || g.server.owes()) {
            if (now.1.width, now.1.height) != (picture.width, picture.height) {
                g.server.resize(now.1.width, now.1.height);
            }
            (shown, picture) = now;
            if let Err(e) = g.show(&picture.pixels) {
                break Err(e);
            }
        }
        if !view_only {
            let text = stage.copied.lock().unwrap();
            if text.0 != copied {
                copied = text.0;
                g.server.set_clipboard(&text.1);
            }
        }
    };
    // Nothing stays pressed when a client goes.
    held.release().into_iter().for_each(|r| _ = tell.send(r));
    result
}

/// What a client holds down.
#[derive(Default)]
struct Held {
    keys: Vec<(u32, u32)>,
    at: (u32, u32, u32),
}

impl Held {
    fn note(&mut self, r: &Request) {
        match *r {
            Request::Key { keysym, code, down } => {
                self.keys.retain(|k| *k != (keysym, code));
                if down {
                    self.keys.push((keysym, code));
                }
            }
            Request::Pointer { x, y, buttons } => self.at = (x, y, buttons),
            _ => {}
        }
    }

    fn release(self) -> Vec<Request> {
        let mut all: Vec<Request> = self.keys.iter().map(|&(keysym, code)| Request::Key { keysym, code, down: false }).collect();
        if self.at.2 != 0 {
            all.push(Request::Pointer { x: self.at.0, y: self.at.1, buttons: 0 });
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(id: &str, app: &str, title: &str) -> Window {
        Window { id: id.into(), app: app.into(), title: title.into(), width: 1, height: 1 }
    }

    #[test]
    fn picks_what_is_meant() {
        let all = [w("1", "Safari", "Apple"), w("2", "Terminal", "Safari notes"), w("3", "Safari", "News"), w("4", "Mail", "1")];
        let ids = |what: What| what.pick(&all).iter().map(|w| w.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(What::App("safari".into())), ["1", "3"]);
        assert_eq!(ids(What::App("term".into())), ["2"]);
        assert_eq!(ids(What::Window("safari".into())), ["2"]);
        assert_eq!(ids(What::Window("1".into())), ["1"], "an id comes before a title");
        assert_eq!(ids(What::Window("nothing".into())), [""; 0]);
    }

    #[test]
    fn nothing_stays_pressed() {
        let mut h = Held::default();
        let key = |keysym, down| Request::Key { keysym, code: 0, down };
        for r in [key(0xffe1, true), key(0x41, true), key(0x41, false), Request::Pointer { x: 3, y: 4, buttons: 1 }] {
            h.note(&r);
        }
        assert_eq!(h.release(), [key(0xffe1, false), Request::Pointer { x: 3, y: 4, buttons: 0 }]);
    }
}
