//! A VNC (RFB) client and server whose core is written in Blood and linked as a static library.
//!
//! [`Client`] does no I/O: give it what the server sent, send what [`Client::take_out`] returns, and read the
//! framebuffer. [`Connection`] does that over a TCP stream. [`Kitty`] shows the framebuffer in a terminal.
//!
//! ```no_run
//! let mut vnc = blood_vnc::Connection::open("127.0.0.1:5900", blood_vnc::Options::default())?;
//! loop {
//!     for event in vnc.wait()? {
//!         if let blood_vnc::Event::Frame = event {
//!             let (w, h) = vnc.client.size();
//!             println!("{w}x{h}, {} changed areas", vnc.client.take_damage().len());
//!         }
//!     }
//! }
//! # Ok::<(), std::io::Error>(())
//! ```
//!
//! [`Server`] is the other side: show it a screen, and it sends a client what changed. [`Guest`] does that over a TCP
//! stream.
use std::cell::Cell;
use std::io::{self, Read, Write};
use std::marker::PhantomData;
use std::net::{TcpStream, ToSocketAddrs};

mod ffi {
    unsafe extern "C" {
        pub fn bv_new(shared: u32, encoding: i32, quality: i32, compression: i32, stream: u32, cursor: u32) -> u64;
        pub fn bv_free(h: u64);
        pub fn bv_configure(h: u64, shared: u32, encoding: i32, quality: i32, compression: i32, stream: u32, cursor: u32);
        pub fn bv_threads(h: u64, n: u32);
        pub fn bv_feed(h: u64, data: *const u8, len: usize, fb: *mut u8, fb_len: usize) -> u32;
        pub fn bv_take_out(h: u64, out: *mut u8, len: usize) -> u32;
        pub fn bv_event(h: u64, out: *mut u32, len: usize) -> u32;
        pub fn bv_event_text(h: u64, out: *mut u8, len: usize);
        pub fn bv_take_damage(h: u64, out: *mut u32, len: usize) -> u32;
        pub fn bv_width(h: u64) -> u32;
        pub fn bv_height(h: u64) -> u32;
        pub fn bv_abilities(h: u64) -> u32;
        pub fn bv_key(h: u64, keysym: u32, code: u32, down: u32);
        pub fn bv_pointer(h: u64, x: u32, y: u32, buttons: u32);
        pub fn bv_credentials(h: u64, user: *const u8, user_len: usize, password: *const u8, password_len: usize);
        pub fn bv_clipboard(h: u64, text: *const u8, len: usize);
        pub fn bv_resize(h: u64, width: u32, height: u32) -> u32;
        pub fn bv_power(h: u64, what: u32);
        pub fn bv_request(h: u64, changes_only: u32);
        pub fn bv_keysym(c: u32) -> u32;
        pub fn bv_server_new(w: u32, h: u32, name: *const u8, name_len: usize, password: *const u8, password_len: usize, challenge: *const u8, challenge_len: usize) -> u64;
        pub fn bv_server_free(h: u64);
        pub fn bv_server_feed(h: u64, data: *const u8, len: usize) -> u32;
        pub fn bv_server_event(h: u64, i: u32, out: *mut u32, len: usize);
        pub fn bv_server_event_text(h: u64, i: u32, out: *mut u8, len: usize);
        pub fn bv_server_heard(h: u64);
        pub fn bv_server_out(h: u64) -> u64;
        pub fn bv_server_take_out(h: u64, out: *mut u8, len: usize);
        pub fn bv_server_show(h: u64, fb: *const u8, len: usize) -> u32;
        pub fn bv_server_state(h: u64) -> u32;
        pub fn bv_server_resize(h: u64, width: u32, height: u32);
        pub fn bv_server_cursor(h: u64, w: u32, hgt: u32, x: u32, y: u32, px: *const u8, len: usize);
        pub fn bv_server_clipboard(h: u64, text: *const u8, len: usize);
        pub fn bv_server_name(h: u64, name: *const u8, len: usize);
        pub fn bv_server_bell(h: u64);
        pub fn bv_kitty_new(id: u32, tiles: u32, compress: u32) -> u64;
        pub fn bv_kitty_free(h: u64);
        pub fn bv_kitty_place(h: u64, width: u32, height: u32, cols: u32, rows: u32, cell_w: u32, cell_h: u32);
        pub fn bv_kitty_draw(h: u64, fb: *const u8, fb_len: usize, areas: *const u32, len: usize) -> u64;
        pub fn bv_kitty_remove(h: u64) -> u64;
        pub fn bv_kitty_take(h: u64, out: *mut u8, len: usize);
        pub fn bv_kitty_locate(h: u64, px: u32, py: u32) -> u64;
        pub fn bvrt_last_trap_code() -> i32;
    }
}

/// How rectangles can be encoded. The server chooses; the client only says what it likes best.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Encoding {
    Raw = 0,
    Rre = 2,
    Hextile = 5,
    Zlib = 6,
    Tight = 7,
    Zrle = 16,
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Let others stay connected to the desktop.
    pub shared: bool,
    pub encoding: Encoding,
    /// JPEG quality from 0 to 9, or `None` for lossless.
    pub quality: Option<u8>,
    /// How hard the server compresses, from 0 to 9.
    pub compression: u8,
    /// Let the server send updates without being asked, if it can.
    pub stream: bool,
    /// Receive the pointer's image instead of having it drawn into the framebuffer.
    pub cursor: bool,
    /// How many threads may decode: 1 for only the caller's, 0 for up to 8.
    pub threads: u32,
    pub user: Option<String>,
    pub password: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Options { shared: true, encoding: Encoding::Tight, quality: Some(6), compression: 2, stream: true, cursor: true, threads: 0, user: None, password: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Connected { width: u32, height: u32, name: String },
    /// The desktop has another size, and so has the framebuffer, which is black until the next frame.
    Resize { width: u32, height: u32 },
    /// An update is in the framebuffer.
    Frame,
    Bell,
    Clipboard(String),
    /// A new pointer image, as RGBA.
    Cursor { width: u32, height: u32, hot_x: u32, hot_y: u32, rgba: Vec<u8> },
    Name(String),
    /// Call [`Client::credentials`] to go on.
    CredentialsNeeded { user: bool },
    Refused { status: u32, reason: String },
    Failed(String),
    /// See [`Client::abilities`].
    Abilities,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// What the server supports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Abilities {
    pub resize: bool,
    pub power: bool,
    pub keycodes: bool,
    pub stream: bool,
    pub clipboard: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Power {
    Shutdown = 2,
    Reboot = 3,
    Reset = 4,
}

/// The keysym of a character.
pub fn keysym(c: char) -> u32 {
    unsafe { ffi::bv_keysym(c as u32) }
}

/// A connection without its I/O.
pub struct Client {
    handle: u64,
    /// Not `Sync`: the handle takes one call at a time.
    _one: PhantomData<Cell<()>>,
    pixels: Vec<u8>,
}

impl Client {
    pub fn new(options: &Options) -> Client {
        let o = options;
        let handle = unsafe {
            ffi::bv_new(o.shared as u32, o.encoding as i32, o.quality.map_or(-1, i32::from), o.compression.into(), o.stream as u32, o.cursor as u32)
        };
        unsafe { ffi::bv_threads(handle, o.threads) };
        let mut client = Client { handle, _one: PhantomData, pixels: Vec::new() };
        if let Some(password) = &o.password {
            client.credentials(o.user.as_deref().unwrap_or(""), password);
        }
        client
    }

    /// Decodes bytes from the server and returns what happened.
    pub fn feed(&mut self, data: &[u8]) -> Vec<Event> {
        let mut events = Vec::new();
        let mut data = data;
        loop {
            let n = unsafe { ffi::bv_feed(self.handle, data.as_ptr(), data.len(), self.pixels.as_mut_ptr(), self.pixels.len()) };
            // A trap leaves the core without its state. It is a bug there, never something a server may cause.
            let trap = unsafe { ffi::bvrt_last_trap_code() };
            assert!(trap == 0, "blood-vnc's core trapped (code {trap})");
            for _ in 0..n {
                events.push(self.event());
            }
            data = &[];
            let (w, h) = self.size();
            let want = w as usize * h as usize * 4;
            if want == self.pixels.len() {
                return events;
            }
            // The core waits for a framebuffer of the new size.
            self.pixels.clear();
            self.pixels.resize(want, 0);
        }
    }

    fn event(&mut self) -> Event {
        let mut e = [0u32; 6];
        unsafe { ffi::bv_event(self.handle, e.as_mut_ptr(), e.len()) };
        let mut text = vec![0u8; e[5] as usize];
        unsafe { ffi::bv_event_text(self.handle, text.as_mut_ptr(), text.len()) };
        if e[0] == 6 {
            return Event::Cursor { width: e[1], height: e[2], hot_x: e[3], hot_y: e[4], rgba: text };
        }
        let text = String::from_utf8_lossy(&text).into_owned();
        match e[0] {
            1 => Event::Connected { width: e[1], height: e[2], name: text },
            2 => Event::Resize { width: e[1], height: e[2] },
            3 => Event::Frame,
            4 => Event::Bell,
            5 => Event::Clipboard(text),
            7 => Event::Name(text),
            8 => Event::CredentialsNeeded { user: e[1] & 1 != 0 },
            9 => Event::Refused { status: e[1], reason: text },
            11 => Event::Abilities,
            _ => Event::Failed(text),
        }
    }

    /// Bytes that must go to the server. Send them after every other call.
    pub fn take_out(&mut self) -> Vec<u8> {
        let mut all = Vec::new();
        let mut part = [0u8; 4096];
        loop {
            let n = unsafe { ffi::bv_take_out(self.handle, part.as_mut_ptr(), part.len()) } as usize;
            all.extend_from_slice(&part[..n]);
            if n < part.len() {
                return all;
            }
        }
    }

    pub fn size(&self) -> (u32, u32) {
        unsafe { (ffi::bv_width(self.handle), ffi::bv_height(self.handle)) }
    }

    /// The desktop: rows from the top, each pixel red, green, blue, 255.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// The areas that changed since the last call.
    pub fn take_damage(&mut self) -> Vec<Rect> {
        let mut r = [0u32; 129 * 4];
        let n = unsafe { ffi::bv_take_damage(self.handle, r.as_mut_ptr(), r.len()) } as usize;
        r[..n * 4].chunks_exact(4).map(|c| Rect { x: c[0], y: c[1], width: c[2], height: c[3] }).collect()
    }

    pub fn abilities(&self) -> Abilities {
        let a = unsafe { ffi::bv_abilities(self.handle) };
        Abilities { resize: a & 1 != 0, power: a & 2 != 0, keycodes: a & 4 != 0, stream: a & 16 != 0, clipboard: a & 32 != 0 }
    }

    pub fn configure(&mut self, o: &Options) {
        unsafe {
            ffi::bv_threads(self.handle, o.threads);
            ffi::bv_configure(self.handle, o.shared as u32, o.encoding as i32, o.quality.map_or(-1, i32::from), o.compression.into(), o.stream as u32, o.cursor as u32)
        }
    }

    /// `code` is the key's XT scan code (`0xe0 xx` as `0x80 | xx`), or 0 if you don't know it.
    pub fn key(&mut self, keysym: u32, code: u32, down: bool) {
        unsafe { ffi::bv_key(self.handle, keysym, code, down as u32) }
    }

    /// Buttons from bit 0: left, middle, right, wheel up, down, left, right, back, forward.
    pub fn pointer(&mut self, x: u32, y: u32, buttons: u32) {
        unsafe { ffi::bv_pointer(self.handle, x, y, buttons) }
    }

    pub fn credentials(&mut self, user: &str, password: &str) {
        unsafe { ffi::bv_credentials(self.handle, user.as_ptr(), user.len(), password.as_ptr(), password.len()) }
    }

    pub fn set_clipboard(&mut self, text: &str) {
        unsafe { ffi::bv_clipboard(self.handle, text.as_ptr(), text.len()) }
    }

    /// Asks for another desktop size. Returns false if the server can't.
    pub fn resize(&mut self, width: u16, height: u16) -> bool {
        unsafe { ffi::bv_resize(self.handle, width.into(), height.into()) != 0 }
    }

    pub fn power(&mut self, what: Power) {
        unsafe { ffi::bv_power(self.handle, what as u32) }
    }

    /// Asks for everything again, or for changes. The core asks by itself; you rarely need this.
    pub fn request(&mut self, changes_only: bool) {
        unsafe { ffi::bv_request(self.handle, changes_only as u32) }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        unsafe { ffi::bv_free(self.handle) }
    }
}

/// A client on a TCP connection, for one thread.
pub struct Connection {
    pub client: Client,
    stream: TcpStream,
    buffer: Vec<u8>,
}

impl Connection {
    pub fn open(address: impl ToSocketAddrs, options: Options) -> io::Result<Connection> {
        let stream = TcpStream::connect(address)?;
        stream.set_nodelay(true)?;
        Ok(Connection { client: Client::new(&options), stream, buffer: vec![0; 1024 * 1024] })
    }

    /// Sends what is waiting, reads once, and returns what happened. Fails with `UnexpectedEof` when the server is
    /// gone, and with `WouldBlock` or `TimedOut` if the stream has a read timeout.
    pub fn wait(&mut self) -> io::Result<Vec<Event>> {
        self.flush()?;
        let n = self.stream.read(&mut self.buffer)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let events = self.client.feed(&self.buffer[..n]);
        self.flush()?;
        Ok(events)
    }

    /// Sends keys, pointer moves and requests now.
    pub fn flush(&mut self) -> io::Result<()> {
        let out = self.client.take_out();
        self.stream.write_all(&out)
    }

    pub fn stream(&self) -> &TcpStream {
        &self.stream
    }
}

/// What a client did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// It may see the screen now. `shared`: others may stay connected.
    Joined { shared: bool },
    /// `code` is the key's XT scan code (`0xe0 xx` as `0x80 | xx`), or 0 if the client didn't say.
    Key { keysym: u32, code: u32, down: bool },
    /// Buttons from bit 0: left, middle, right, wheel up, down, left, right.
    Pointer { x: u32, y: u32, buttons: u32 },
    Clipboard(String),
    /// The password was wrong. The connection is over.
    Denied,
    /// What came made no sense. The connection is over.
    Failed(String),
}

/// The server side of one client's connection, without its I/O: give it what the client sent, send what
/// [`Server::take_out`] returns, and call [`Server::show`] with the screen whenever it may have changed.
///
/// There is no encryption, and VNC reads only 8 characters of a password. Listen on this machine only and use a tunnel.
pub struct Server {
    handle: u64,
    _one: PhantomData<Cell<()>>,
    size: (u32, u32),
}

impl Server {
    /// Without a password, everyone may come in.
    pub fn new(width: u16, height: u16, name: &str, password: Option<&str>) -> Server {
        let (password, salt) = (password.unwrap_or(""), salt());
        let (w, h) = (u32::from(width), u32::from(height));
        let handle = unsafe { ffi::bv_server_new(w, h, name.as_ptr(), name.len(), password.as_ptr(), password.len(), salt.as_ptr(), salt.len()) };
        Server { handle, _one: PhantomData, size: (w, h) }
    }

    /// Handles bytes from the client and returns what it did.
    pub fn feed(&mut self, data: &[u8]) -> Vec<Request> {
        let n = unsafe { ffi::bv_server_feed(self.handle, data.as_ptr(), data.len()) };
        self.check();
        let all = (0..n).map(|i| self.request(i)).collect();
        unsafe { ffi::bv_server_heard(self.handle) };
        all
    }

    fn check(&self) {
        // A bug in the core, never something a client may cause.
        let trap = unsafe { ffi::bvrt_last_trap_code() };
        assert!(trap == 0, "blood-vnc's core trapped (code {trap})");
    }

    fn request(&self, i: u32) -> Request {
        let mut e = [0u32; 5];
        unsafe { ffi::bv_server_event(self.handle, i, e.as_mut_ptr(), e.len()) };
        let mut text = vec![0u8; e[4] as usize];
        unsafe { ffi::bv_server_event_text(self.handle, i, text.as_mut_ptr(), text.len()) };
        let text = String::from_utf8_lossy(&text).into_owned();
        match e[0] {
            1 => Request::Joined { shared: e[1] != 0 },
            2 => Request::Key { keysym: e[1], code: e[3], down: e[2] != 0 },
            3 => Request::Pointer { x: e[1], y: e[2], buttons: e[3] },
            4 => Request::Clipboard(text),
            5 => Request::Denied,
            _ => Request::Failed(text),
        }
    }

    /// Bytes that must go to the client. Send them after every other call.
    pub fn take_out(&mut self) -> Vec<u8> {
        let mut out = vec![0u8; unsafe { ffi::bv_server_out(self.handle) } as usize];
        unsafe { ffi::bv_server_take_out(self.handle, out.as_mut_ptr(), out.len()) };
        out
    }

    /// Sends what changed on the screen since the client last got it, if it waits for an update. `pixels` are rows from
    /// the top, 4 bytes each: red, green, blue and one that doesn't matter. Returns whether there was anything to send.
    ///
    /// Call it only when what it sent before has gone out. A slow client then gets fewer updates, not late ones.
    pub fn show(&mut self, pixels: &[u8]) -> bool {
        assert_eq!(pixels.len(), self.size.0 as usize * self.size.1 as usize * 4, "the screen is {}x{}", self.size.0, self.size.1);
        let sent = unsafe { ffi::bv_server_show(self.handle, pixels.as_ptr(), pixels.len()) != 0 };
        self.check();
        sent
    }

    /// The client waits for an update.
    pub fn waiting(&self) -> bool {
        unsafe { ffi::bv_server_state(self.handle) & 1 != 0 }
    }

    /// [`Server::show`] has something for the client even if the screen is as it was: you can skip it otherwise.
    pub fn owes(&self) -> bool {
        unsafe { ffi::bv_server_state(self.handle) & 8 != 0 }
    }

    /// The client draws the pointer itself: see [`Server::set_cursor`]. Otherwise draw it into the screen.
    pub fn draws_cursor(&self) -> bool {
        unsafe { ffi::bv_server_state(self.handle) & 2 != 0 }
    }

    /// The connection is over. Close it when [`Server::take_out`] has been sent.
    pub fn closed(&self) -> bool {
        unsafe { ffi::bv_server_state(self.handle) & 4 != 0 }
    }

    /// The screen has another size from the next [`Server::show`] on. Ends the connection of a client that can't follow.
    pub fn resize(&mut self, width: u16, height: u16) {
        self.size = (width.into(), height.into());
        unsafe { ffi::bv_server_resize(self.handle, width.into(), height.into()) }
    }

    /// The pointer's image as RGBA, and the pixel of it that points.
    pub fn set_cursor(&mut self, width: u16, height: u16, hot: (u16, u16), rgba: &[u8]) {
        assert_eq!(rgba.len(), width as usize * height as usize * 4);
        unsafe { ffi::bv_server_cursor(self.handle, width.into(), height.into(), hot.0.into(), hot.1.into(), rgba.as_ptr(), rgba.len()) }
    }

    pub fn set_clipboard(&mut self, text: &str) {
        unsafe { ffi::bv_server_clipboard(self.handle, text.as_ptr(), text.len()) }
    }

    pub fn set_name(&mut self, name: &str) {
        unsafe { ffi::bv_server_name(self.handle, name.as_ptr(), name.len()) }
    }

    pub fn bell(&mut self) {
        unsafe { ffi::bv_server_bell(self.handle) }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        unsafe { ffi::bv_server_free(self.handle) }
    }
}

/// 16 bytes that nobody can guess: the standard library seeds its hash maps from the system's random numbers.
fn salt() -> [u8; 16] {
    use std::hash::{BuildHasher, RandomState};
    let mut b = [0; 16];
    b[..8].copy_from_slice(&RandomState::new().hash_one(0u8).to_le_bytes());
    b[8..].copy_from_slice(&RandomState::new().hash_one(1u8).to_le_bytes());
    b
}

/// A client that connected to us over TCP, for one thread.
pub struct Guest {
    pub server: Server,
    stream: TcpStream,
    buffer: Vec<u8>,
}

impl Guest {
    /// `pace` is how long [`Guest::wait`] waits for the client at most, and so how often the screen can change.
    pub fn new(stream: TcpStream, server: Server, pace: std::time::Duration) -> io::Result<Guest> {
        // Only TCP has it, and a socket pair may be behind this as well.
        _ = stream.set_nodelay(true);
        stream.set_read_timeout(Some(pace))?;
        Ok(Guest { server, stream, buffer: vec![0; 65536] })
    }

    /// Sends what is waiting, reads once, and returns what the client did, if anything. Fails with `UnexpectedEof`
    /// when it is gone or was sent away.
    pub fn wait(&mut self) -> io::Result<Vec<Request>> {
        self.flush()?;
        if self.server.closed() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let n = match self.stream.read(&mut self.buffer) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => n,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => 0,
            Err(e) => return Err(e),
        };
        let all = self.server.feed(&self.buffer[..n]);
        self.flush()?;
        Ok(all)
    }

    /// [`Server::show`], and sends it.
    pub fn show(&mut self, pixels: &[u8]) -> io::Result<()> {
        self.server.show(pixels);
        self.flush()
    }

    pub fn flush(&mut self) -> io::Result<()> {
        let out = self.server.take_out();
        self.stream.write_all(&out)
    }

    pub fn stream(&self) -> &TcpStream {
        &self.stream
    }
}

/// Shows a framebuffer in a terminal that knows the kitty graphics protocol.
pub struct Kitty {
    handle: u64,
    _one: PhantomData<Cell<()>>,
}

impl Kitty {
    /// `tiles` draws with many small images, for terminals that can't edit one in place (most but kitty).
    /// `compress` pays off when the terminal is on another machine.
    pub fn new(image_id: u32, tiles: bool, compress: bool) -> Kitty {
        Kitty { handle: unsafe { ffi::bv_kitty_new(image_id, tiles as u32, compress as u32) }, _one: PhantomData }
    }

    /// Fits a picture into the terminal. `cell` is the size of one cell in pixels. The next `draw` sends everything.
    pub fn place(&mut self, width: u32, height: u32, cols: u32, rows: u32, cell: (u32, u32)) {
        unsafe { ffi::bv_kitty_place(self.handle, width, height, cols, rows, cell.0, cell.1) }
    }

    /// Escape codes that show the changed areas. The terminal answers `ESC _ G i=...;OK ESC \` when it is done;
    /// wait for that before drawing again.
    pub fn draw(&mut self, pixels: &[u8], damage: &[Rect]) -> Vec<u8> {
        let areas: Vec<u32> = damage.iter().flat_map(|r| [r.x, r.y, r.width, r.height]).collect();
        let n = unsafe { ffi::bv_kitty_draw(self.handle, pixels.as_ptr(), pixels.len(), areas.as_ptr(), areas.len()) };
        self.take(n)
    }

    /// Escape codes that remove the picture.
    pub fn remove(&mut self) -> Vec<u8> {
        let n = unsafe { ffi::bv_kitty_remove(self.handle) };
        self.take(n)
    }

    fn take(&mut self, n: u64) -> Vec<u8> {
        let mut out = vec![0u8; n as usize];
        unsafe { ffi::bv_kitty_take(self.handle, out.as_mut_ptr(), out.len()) };
        out
    }

    /// The desktop pixel under a pixel of the terminal.
    pub fn locate(&self, x: u32, y: u32) -> (u32, u32) {
        let v = unsafe { ffi::bv_kitty_locate(self.handle, x, y) };
        (v as u32, (v >> 32) as u32)
    }
}

impl Drop for Kitty {
    fn drop(&mut self) {
        unsafe { ffi::bv_kitty_free(self.handle) }
    }
}
