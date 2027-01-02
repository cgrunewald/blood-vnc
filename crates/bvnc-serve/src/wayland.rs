//! Wayland, on compositors that let programs show and use them: Hyprland, sway and others made with wlroots.
//!
//! ```text
//!  a display   ext-image-copy-capture, else wlr-screencopy      ─► Cap ─► Picture
//!  a window    ext-image-copy-capture of it (Hyprland says where it is)
//!  input       wlr-virtual-pointer, virtual-keyboard with a keymap of our own; clipboard: wlr-data-control
//! ```
//! A frame is asked for once and comes when something changed, so a still screen costs nothing.
use crate::{Desk, Picture, Result, What, Window, hypr, keymap, red_first, x11::lay};
use blood_vnc::Request;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_output, wl_registry, wl_seat, wl_shm, wl_shm_pool};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{ext_foreign_toplevel_handle_v1 as handle, ext_foreign_toplevel_list_v1 as handles};
use wayland_protocols::ext::image_capture_source::v1::client::{ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1 as WindowSources, ext_image_capture_source_v1::ExtImageCaptureSourceV1 as Source, ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1 as OutputSources};
use wayland_protocols::ext::image_copy_capture::v1::client::{ext_image_copy_capture_frame_v1 as frame, ext_image_copy_capture_manager_v1 as copier, ext_image_copy_capture_session_v1 as session};
use wayland_protocols::xdg::xdg_output::zv1::client::{zxdg_output_manager_v1::ZxdgOutputManagerV1 as Places, zxdg_output_v1 as placed};
use wayland_protocols_hyprland::toplevel_mapping::v1::client::{hyprland_toplevel_mapping_manager_v1::HyprlandToplevelMappingManagerV1 as Mapping, hyprland_toplevel_window_mapping_handle_v1 as mapped};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 as Keyboards, zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1 as Keyboard};
use wayland_protocols_wlr::data_control::v1::client::{zwlr_data_control_device_v1 as device, zwlr_data_control_manager_v1::ZwlrDataControlManagerV1 as Clipboards, zwlr_data_control_offer_v1 as offer, zwlr_data_control_source_v1 as source};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{zwlr_foreign_toplevel_handle_v1 as lever, zwlr_foreign_toplevel_manager_v1 as levers};
use wayland_protocols_wlr::output_power_management::v1::client::{zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1 as Powers, zwlr_output_power_v1 as power};
use wayland_protocols_wlr::screencopy::v1::client::{zwlr_screencopy_frame_v1 as shot, zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 as Shots};
use wayland_protocols_wlr::virtual_pointer::v1::client::{zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 as Pointers, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1 as Pointer};

const TEXT: [&str; 4] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING"];
/// Marks a clipboard of ours, so that it doesn't come back to the client.
const OURS: &str = "application/x-bvnc";

pub struct Output {
    o: wl_output::WlOutput,
    pub name: String,
    /// Where it is among the others, and its size there.
    at: (i32, i32),
    size: (i32, i32),
}

/// A buffer that the compositor fills.
struct Buffer {
    b: wl_buffer::WlBuffer,
    at: *mut std::ffi::c_void,
    shape: Shape,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Shape {
    w: u32,
    h: u32,
    stride: u32,
    format: wl_shm::Format,
}

impl Shape {
    fn len(&self) -> usize {
        self.stride as usize * self.h as usize
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.b.destroy();
        // SAFETY: it was mapped with this length, and nothing borrows it now.
        _ = unsafe { munmap(self.at, self.shape.len()) };
    }
}

enum From {
    Ext(session::ExtImageCopyCaptureSessionV1, Source),
    Wlr(wl_output::WlOutput),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Idle,
    Asked,
    Ready,
}

/// Pictures of one display or window.
struct Cap {
    from: From,
    /// What the compositor wants to fill.
    size: (u32, u32),
    format: Option<wl_shm::Format>,
    known: bool,
    buffer: Option<Buffer>,
    step: Step,
    /// How its content is turned, and whether the last row comes first.
    turn: u32,
    flipped: bool,
    frames: u64,
    over: bool,
}

#[derive(Default)]
struct State {
    outputs: Vec<Output>,
    caps: HashMap<u32, Cap>,
    shm: Option<wl_shm::WlShm>,
    tops: Vec<(handle::ExtForeignToplevelHandleV1, String)>,
    levers: Vec<(lever::ZwlrForeignToplevelHandleV1, u64)>,
    /// The types of the offer that comes, and the offers with text.
    types: Vec<String>,
    selection: Option<(offer::ZwlrDataControlOfferV1, Vec<String>)>,
    changed: bool,
    ours: String,
}

/// The formats that can be read, all with 32 bits.
fn readable(f: wl_shm::Format) -> bool {
    use wl_shm::Format::*;
    matches!(f, Xrgb8888 | Argb8888 | Xbgr8888 | Abgr8888 | Xrgb2101010 | Argb2101010 | Xbgr2101010 | Abgr2101010)
}

impl State {
    fn buffer(&self, shape: Shape, q: &QueueHandle<State>) -> Result<Buffer> {
        let fd = rustix::fs::memfd_create("bvnc", rustix::fs::MemfdFlags::CLOEXEC)?;
        rustix::fs::ftruncate(&fd, shape.len() as u64)?;
        // SAFETY: a new mapping of our own memory.
        let at = unsafe { mmap(std::ptr::null_mut(), shape.len(), ProtFlags::READ, MapFlags::SHARED, &fd, 0)? };
        let pool = self.shm.as_ref().ok_or("no shared memory")?.create_pool(fd.as_fd(), shape.len() as i32, q, ());
        let b = pool.create_buffer(0, shape.w as i32, shape.h as i32, shape.stride as i32, shape.format, q, ());
        pool.destroy();
        Ok(Buffer { b, at, shape })
    }

    /// Gives a capture the buffer it wants.
    fn fit(&mut self, id: u32, stride: Option<u32>, q: &QueueHandle<State>) -> bool {
        let Some(c) = self.caps.get(&id) else { return false };
        let (Some(format), (w @ 1..=16384, h @ 1..=16384)) = (c.format, c.size) else { return false };
        let shape = Shape { w, h, stride: stride.unwrap_or(w * 4).max(w * 4), format };
        if c.buffer.as_ref().is_none_or(|b| b.shape != shape) {
            let Ok(b) = self.buffer(shape, q) else { return false };
            self.caps.get_mut(&id).unwrap().buffer = Some(b);
        }
        true
    }

    /// Asks for the next picture, which comes when something has changed.
    fn ask(&mut self, id: u32, shots: Option<&Shots>, q: &QueueHandle<State>) {
        let Some(c) = self.caps.get_mut(&id).filter(|c| c.step == Step::Idle && !c.over) else { return };
        match &c.from {
            From::Wlr(o) => {
                if let Some(s) = shots {
                    (c.format, c.step) = (None, Step::Asked);
                    s.capture_output(0, o, q, id);
                }
            }
            From::Ext(s, _) if c.known => {
                let s = s.clone();
                if self.fit(id, None, q) {
                    let c = self.caps.get_mut(&id).unwrap();
                    let (f, b) = (s.create_frame(q, id), c.buffer.as_ref().unwrap());
                    f.attach_buffer(&b.b);
                    f.damage_buffer(0, 0, b.shape.w as i32, b.shape.h as i32);
                    f.capture();
                    c.step = Step::Asked;
                }
            }
            From::Ext(..) => {}
        }
    }

    /// The picture that has come, if one has.
    fn take(&mut self, id: u32) -> Option<Picture> {
        let c = self.caps.get_mut(&id).filter(|c| c.step == Step::Ready)?;
        c.step = Step::Idle;
        c.frames += 1;
        let b = c.buffer.as_ref()?;
        // SAFETY: the mapping is this long, and the compositor is done with it until the next frame is asked for.
        let all = unsafe { std::slice::from_raw_parts(b.at.cast::<u8>(), b.shape.len()) };
        let row = b.shape.w as usize * 4;
        let mut pixels = Vec::with_capacity(row * b.shape.h as usize);
        let rows = all.chunks_exact(b.shape.stride as usize);
        if c.flipped { rows.rev().for_each(|r| pixels.extend_from_slice(&r[..row])) } else { rows.for_each(|r| pixels.extend_from_slice(&r[..row])) }
        plain(&mut pixels, b.shape.format);
        Some(turned(Picture { width: b.shape.w as u16, height: b.shape.h as u16, pixels }, c.turn))
    }
}

/// Red first, 8 bits each.
fn plain(pixels: &mut [u8], format: wl_shm::Format) {
    use wl_shm::Format::*;
    let ten = |p: &[u8; 4], red: u32| {
        let v = u32::from_le_bytes(*p);
        let part = |at: u32| (v >> (at + 2)) as u8;
        [part(red), part(10), part(20 - red), 255]
    };
    let all = pixels.as_chunks_mut::<4>().0;
    match format {
        Xbgr8888 | Abgr8888 => all.iter_mut().for_each(|p| p[3] = 255),
        Xrgb2101010 | Argb2101010 => all.iter_mut().for_each(|p| *p = ten(p, 20)),
        Xbgr2101010 | Abgr2101010 => all.iter_mut().for_each(|p| *p = ten(p, 0)),
        _ => red_first(pixels),
    }
}

/// Upright again, from a buffer of an output with this wl_output.transform: turned by 90° steps against the clock, and
/// from 4 on mirrored before that.
fn turned(p: Picture, how: u32) -> Picture {
    if how == 0 {
        return p;
    }
    let (w, h) = (p.width as usize, p.height as usize);
    let (tw, th) = if how % 2 == 1 { (h, w) } else { (w, h) };
    let from = p.pixels.as_chunks::<4>().0;
    let mut pixels = Vec::with_capacity(from.len() * 4);
    for y in 0..th {
        for x in 0..tw {
            let x = if how >= 4 { tw - 1 - x } else { x };
            let (sx, sy) = match how % 4 {
                0 => (x, y),
                1 => (y, h - 1 - x),
                2 => (w - 1 - x, h - 1 - y),
                _ => (w - 1 - y, x),
            };
            pixels.extend_from_slice(&from[sy * w + sx]);
        }
    }
    Picture { width: tw as u16, height: th as u16, pixels }
}

pub struct Wayland {
    c: Connection,
    queue: EventQueue<State>,
    q: QueueHandle<State>,
    s: State,
    seat: wl_seat::WlSeat,
    shots: Option<Shots>,
    copier: Option<(copier::ExtImageCopyCaptureManagerV1, OutputSources)>,
    windows: Option<WindowSources>,
    mapping: Option<Mapping>,
    clipboards: Option<(Clipboards, device::ZwlrDataControlDeviceV1)>,
    powers: Option<Powers>,
    pointer: Option<Pointer>,
    keyboard: Option<Keyboard>,
    keys: keymap::Keys,
    hypr: Option<hypr::Hypr>,
    what: What,
    /// The output that is shown, or that the pointer moves on.
    output: usize,
    /// The app in app mode, the window's address in window mode.
    app: String,
    window: u64,
    shown: Vec<Shown>,
    origin: (i32, i32),
    scale: f64,
    buttons: u32,
    began: Instant,
    next: u32,
    last: Picture,
    watched: bool,
    nudged: bool,
    text: (Sender<String>, Receiver<String>),
}

/// A window in the picture.
struct Shown {
    cap: u32,
    of: hypr::Client,
    picture: Option<Picture>,
}

impl Wayland {
    fn connect() -> Result<Wayland> {
        let c = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
        let (globals, mut queue) = registry_queue_init::<State>(&c)?;
        let q = queue.handle();
        let mut s = State::default();
        let seat = globals.bind(&q, 1..=5, ())?;
        s.shm = Some(globals.bind(&q, 1..=1, ())?);
        let places: Option<Places> = globals.bind(&q, 1..=3, ()).ok();
        for g in globals.contents().clone_list().iter().filter(|g| g.interface == "wl_output") {
            let i = s.outputs.len();
            let o: wl_output::WlOutput = globals.registry().bind(g.name, g.version.min(4), &q, i);
            if let Some(p) = &places {
                p.get_xdg_output(&o, &q, i);
            }
            s.outputs.push(Output { o, name: format!("output {}", i + 1), at: (0, 0), size: (0, 0) });
        }
        let copier = globals.bind(&q, 1..=1, ()).ok().zip(globals.bind(&q, 1..=1, ()).ok());
        let clipboards = globals.bind::<Clipboards, _, _>(&q, 1..=2, ()).ok().map(|m| {
            let d = m.get_data_device(&seat, &q, ());
            (m, d)
        });
        _ = globals.bind::<handles::ExtForeignToplevelListV1, _, _>(&q, 1..=1, ());
        _ = globals.bind::<levers::ZwlrForeignToplevelManagerV1, _, _>(&q, 1..=3, ());
        let (shots, windows, mapping, powers) = (globals.bind(&q, 1..=3, ()).ok(), globals.bind(&q, 1..=1, ()).ok(), globals.bind(&q, 1..=1, ()).ok(), globals.bind(&q, 1..=1, ()).ok());
        let pointers: Option<Pointers> = globals.bind(&q, 1..=2, ()).ok();
        let keyboards: Option<Keyboards> = globals.bind(&q, 1..=1, ()).ok();
        queue.roundtrip(&mut s)?;
        // What those objects have to say comes a turn later.
        queue.roundtrip(&mut s)?;
        s.changed = false;
        let mut w = Wayland {
            hypr: hypr::Hypr::find(), c, queue, q, s, seat, shots, copier, windows, mapping, clipboards, powers, pointer: None, keyboard: None, keys: keymap::Keys::new(), what: What::Display, output: 0,
            app: String::new(), window: 0, shown: vec![], origin: (0, 0), scale: 1.0, buttons: 0, began: Instant::now(), next: 0, last: Picture::default(), watched: true, nudged: false, text: channel(),
        };
        w.pointer = pointers.map(|p| p.create_virtual_pointer(Some(&w.seat), &w.q, ()));
        w.keyboard = keyboards.map(|k| k.create_virtual_keyboard(&w.seat, &w.q, ()));
        w.send_keymap()?;
        Ok(w)
    }

    pub fn open(what: &What, output: Option<&str>) -> Result<Wayland> {
        let mut w = Wayland::connect()?;
        if w.s.outputs.is_empty() {
            return Err("this desktop has no display that is on".into());
        }
        if let Some(name) = output {
            w.output = w.s.outputs.iter().position(|o| o.name == name).ok_or_else(|| format!("there is no display {name}"))?;
        }
        w.what = what.clone();
        if *what == What::Display {
            let o = w.s.outputs[w.output].o.clone();
            let from = match (&w.copier, &w.shots) {
                (Some((m, sources)), _) => {
                    let source = sources.create_source(&o, &w.q, ());
                    From::Ext(m.create_session(&source, copier::Options::empty(), &w.q, 0), source)
                }
                (None, Some(_)) => From::Wlr(o),
                _ => return Err("this desktop doesn't let other programs show it: that works on X11, and on Wayland with Hyprland, sway and others made with wlroots".into()),
            };
            w.capture(from);
        } else {
            let all = w.clients()?;
            let list: Vec<Window> = all.iter().map(hypr::Client::window).collect();
            let first = what.pick(&list).first().map(|w| w.id.clone()).ok_or_else(|| format!("no window fits {what:?}; see --list"))?;
            let c = all.iter().find(|c| c.id == first).unwrap();
            (w.window, w.app) = (c.address, c.app.clone());
        }
        Ok(w)
    }

    /// Windows, the one used last first. Only Hyprland says where they are, without which they can't be used.
    fn clients(&self) -> Result<Vec<hypr::Client>> {
        match (&self.hypr, &self.windows, &self.copier) {
            (Some(h), Some(_), Some(_)) => h.clients(),
            _ => Err("on Wayland, single windows and apps can be shown on Hyprland only; the whole display works".into()),
        }
    }

    fn capture(&mut self, from: From) -> u32 {
        let id = self.next;
        self.next += 1;
        self.s.caps.insert(id, Cap { from, size: (0, 0), format: None, known: false, buffer: None, step: Step::Idle, turn: 0, flipped: false, frames: 0, over: false });
        id
    }

    fn stop(&mut self, id: u32) {
        if let Some(Cap { from: From::Ext(session, source), .. }) = self.s.caps.remove(&id) {
            session.destroy();
            source.destroy();
        }
    }

    /// Sends what is waiting and takes what has come, without waiting for more.
    fn pump(&mut self) -> Result<()> {
        loop {
            self.queue.dispatch_pending(&mut self.s)?;
            self.queue.flush()?;
            let Some(guard) = self.queue.prepare_read() else { continue };
            let ready = {
                let fd = guard.connection_fd();
                let mut all = [PollFd::new(&fd, PollFlags::IN)];
                poll(&mut all, Some(&Timespec { tv_sec: 0, tv_nsec: 0 })).unwrap_or(0) > 0
            };
            if !ready {
                return Ok(());
            }
            guard.read()?;
        }
    }

    fn now(&self) -> u32 {
        self.began.elapsed().as_millis() as u32
    }

    fn send_keymap(&mut self) -> Result<()> {
        let Some(k) = &self.keyboard else { return Ok(()) };
        let mut text = self.keys.keymap().into_bytes();
        text.push(0);
        let fd = rustix::fs::memfd_create("bvnc-keys", rustix::fs::MemfdFlags::CLOEXEC)?;
        let mut f = std::fs::File::from(fd);
        f.write_all(&text)?;
        k.keymap(1, f.as_fd(), text.len() as u32);
        Ok(())
    }

    fn key(&mut self, keysym: u32, down: bool) -> Result<()> {
        if down && self.what != What::Display && !crate::keys::is_modifier(keysym) && !self.front()? {
            return Ok(());
        }
        let Some(hit) = (if down { self.keys.press(keysym) } else { self.keys.release(keysym) }) else { return Ok(()) };
        if hit.new_keymap {
            self.send_keymap()?;
        }
        let (now, Some(k)) = (self.now(), &self.keyboard) else { return Ok(()) };
        if let Some(mods) = hit.mods_for_it {
            k.modifiers(mods, 0, 0, 0);
        }
        k.key(now, hit.code, down as u32);
        if hit.mods_for_it.is_some() || hit.mods_changed {
            k.modifiers(self.keys.mods(), 0, 0, 0);
        }
        Ok(self.c.flush()?)
    }

    fn pointer(&mut self, x: u32, y: u32, buttons: u32) -> Result<()> {
        let (x, y) = (self.origin.0 + (f64::from(x) / self.scale) as i32, self.origin.1 + (f64::from(y) / self.scale) as i32);
        if self.what != What::Display {
            if buttons & !self.buttons != 0 && !self.front()? {
                return Ok(());
            }
            // Between the windows is something else. What is held goes on, so that a drag can end.
            if self.buttons == 0 && !self.shown.iter().any(|s| s.of.holds(x, y)) {
                return Ok(());
            }
        }
        let (now, Some(p)) = (self.now(), &self.pointer) else { return Ok(()) };
        // All outputs together are the pointer's area.
        let all = &self.s.outputs;
        let (l, t) = (all.iter().map(|o| o.at.0).min().unwrap_or(0), all.iter().map(|o| o.at.1).min().unwrap_or(0));
        let (r, b) = (all.iter().map(|o| o.at.0 + o.size.0).max().unwrap_or(1), all.iter().map(|o| o.at.1 + o.size.1).max().unwrap_or(1));
        p.motion_absolute(now, (x - l).max(0) as u32, (y - t).max(0) as u32, (r - l).max(1) as u32, (b - t).max(1) as u32);
        p.frame();
        for (i, code) in [(0, 0x110), (1, 0x112), (2, 0x111), (7, 0x113), (8, 0x114)] {
            let (was, is) = (self.buttons >> i & 1, buttons >> i & 1);
            if was != is {
                p.button(now, code, if is == 1 { wayland_client::protocol::wl_pointer::ButtonState::Pressed } else { wayland_client::protocol::wl_pointer::ButtonState::Released });
                p.frame();
            }
        }
        // The wheel: up, down, left, right.
        use wayland_client::protocol::wl_pointer::{Axis, AxisSource};
        for (i, axis, step) in [(3, Axis::VerticalScroll, -1), (4, Axis::VerticalScroll, 1), (5, Axis::HorizontalScroll, -1), (6, Axis::HorizontalScroll, 1)] {
            if buttons >> i & 1 == 1 && self.buttons >> i & 1 == 0 {
                p.axis_source(AxisSource::Wheel);
                p.axis_discrete(now, axis, f64::from(step * 15), step);
                p.frame();
            }
        }
        self.buttons = buttons;
        Ok(self.c.flush()?)
    }

    /// Whether what is shown gets keys and clicks now, after asking for it if need be.
    fn front(&mut self) -> Result<bool> {
        let Some(h) = &self.hypr else { return Ok(false) };
        let ours = |a: Option<u64>, shown: &[Shown]| a.is_some_and(|a| shown.iter().any(|s| s.of.address == a));
        if ours(h.active(), &self.shown) {
            return Ok(true);
        }
        let Some(to) = self.shown.iter().map(|s| s.of.address).find(|a| *a == self.window).or(self.shown.last().map(|s| s.of.address)) else { return Ok(false) };
        if let Some(m) = &self.mapping {
            for (i, (l, a)) in self.s.levers.iter().enumerate() {
                if *a == 0 {
                    m.get_window_for_toplevel_wlr(l, &self.q, i);
                }
            }
        }
        self.queue.roundtrip(&mut self.s)?;
        if let Some((l, _)) = self.s.levers.iter().find(|(_, a)| *a == to) {
            l.activate(&self.seat);
        }
        self.queue.roundtrip(&mut self.s)?;
        for _ in 0..20 {
            if ours(self.hypr.as_ref().and_then(hypr::Hypr::active), &self.shown) {
                return Ok(true);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(false)
    }

    /// Learns what was copied, on a thread of its own: the program that has it may be slow.
    fn clipboard(&mut self) {
        if !std::mem::take(&mut self.s.changed) {
            return;
        }
        let Some((o, types)) = &self.s.selection else { return };
        // A window's client only gets what is copied while that is in front.
        let active = self.hypr.as_ref().and_then(hypr::Hypr::active);
        let theirs = self.what != What::Display && !self.shown.iter().any(|s| Some(s.of.address) == active);
        // Password managers mark what they copy.
        if theirs || types.iter().any(|t| t == OURS || t == "x-kde-passwordManagerHint") {
            return;
        }
        let (Some(kind), Ok((r, w))) = (TEXT.iter().find(|t| types.iter().any(|k| k == *t)), rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)) else { return };
        o.receive((*kind).to_owned(), w.as_fd());
        _ = self.c.flush();
        let tell = self.text.0.clone();
        std::thread::spawn(move || {
            let mut all = vec![];
            if std::fs::File::from(r).take(1 << 20).read_to_end(&mut all).is_ok() && !all.is_empty() {
                _ = tell.send(String::from_utf8_lossy(&all).into_owned());
            }
        });
    }

    fn look_display(&mut self) -> Result<Option<Picture>> {
        let c = &self.s.caps[&0];
        if c.over {
            return Err("the display was turned off or taken away".into());
        }
        // A display that sleeps has no picture.
        if c.frames == 0 && !self.nudged && self.began.elapsed() > Duration::from_secs(1) {
            self.nudged = true;
            if let Some(p) = &self.powers {
                p.get_output_power(&self.s.outputs[self.output].o, &self.q, ()).set_mode(power::Mode::On);
            }
            if let Some(p) = &self.pointer {
                p.motion(self.now(), 1.0, 0.0);
                p.frame();
            }
        }
        let p = self.s.take(0);
        if self.watched {
            self.s.ask(0, self.shots.as_ref(), &self.q);
        }
        self.c.flush()?;
        if let Some(p) = &p {
            let o = &self.s.outputs[self.output];
            (self.origin, self.scale) = (o.at, if o.size.0 > 0 { f64::from(p.width) / f64::from(o.size.0) } else { 1.0 });
        }
        Ok(p)
    }

    fn look_windows(&mut self) -> Result<Option<Picture>> {
        let mut all = self.clients()?;
        all.retain(|c| match self.what {
            What::Window(_) => c.address == self.window,
            _ => c.app == self.app,
        });
        if all.is_empty() {
            return Err("the window was closed".into());
        }
        // An app's windows on other workspaces would lie over these. The one used last comes first here.
        let workspace = all[0].workspace;
        all.retain(|c| c.workspace == workspace);
        all.reverse();
        let gone: Vec<u32> = self.shown.iter().filter(|s| !all.iter().any(|c| c.address == s.of.address)).map(|s| s.cap).collect();
        gone.iter().for_each(|id| self.stop(*id));
        let mut old: Vec<Shown> = std::mem::take(&mut self.shown).into_iter().filter(|s| !gone.contains(&s.cap)).collect();
        let (mut changed, mut shown) = (!gone.is_empty(), vec![]);
        for c in all {
            if let Some(i) = old.iter().position(|s| s.of.address == c.address) {
                let mut s = old.swap_remove(i);
                changed |= s.of.at != c.at || s.of.size != c.size;
                s.of = c;
                shown.push(s);
                continue;
            }
            // Its handle may come a moment after the window.
            let (Some((h, _)), Some((m, _)), Some(sources)) = (self.s.tops.iter().find(|t| t.1 == c.id), &self.copier, &self.windows) else { continue };
            let source = sources.create_source(h, &self.q, ());
            let id = self.next;
            let session = m.create_session(&source, copier::Options::empty(), &self.q, id);
            self.capture(From::Ext(session, source));
            shown.push(Shown { cap: id, of: c, picture: None });
        }
        for s in &mut shown {
            if let Some(p) = self.s.take(s.cap) {
                s.picture = Some(p);
                changed = true;
            }
            if self.watched {
                self.s.ask(s.cap, None, &self.q);
            }
        }
        self.c.flush()?;
        self.shown = shown;
        let seen: Vec<(&Shown, &Picture)> = self.shown.iter().filter_map(|s| Some((s, s.picture.as_ref()?))).collect();
        if !changed || seen.is_empty() {
            return Ok(None);
        }
        let k = seen.iter().map(|(s, p)| f64::from(p.width) / f64::from(s.of.size.0.max(1))).fold(1.0, f64::max);
        let (x, y) = (seen.iter().map(|(s, _)| s.of.at.0).min().unwrap(), seen.iter().map(|(s, _)| s.of.at.1).min().unwrap());
        let place = |v: i32| (f64::from(v) * k).round() as i32;
        let right = seen.iter().map(|(s, p)| place(s.of.at.0 - x) + i32::from(p.width)).max().unwrap();
        let low = seen.iter().map(|(s, p)| place(s.of.at.1 - y) + i32::from(p.height)).max().unwrap();
        let mut p = Picture::new(right.clamp(1, 16384) as u16, low.clamp(1, 16384) as u16);
        for (s, from) in &seen {
            lay(&mut p, &from.pixels, place(s.of.at.0 - x), place(s.of.at.1 - y), from.width.into());
        }
        (self.origin, self.scale) = ((x, y), k);
        if p == self.last {
            return Ok(None);
        }
        self.last = p.clone();
        Ok(Some(p))
    }
}

/// The names of the displays, when programs may show them.
pub fn outputs() -> Result<Vec<String>> {
    let w = Wayland::connect()?;
    if w.copier.is_none() && w.shots.is_none() {
        return Ok(vec![]);
    }
    Ok(w.s.outputs.into_iter().map(|o| o.name).collect())
}

pub fn list() -> Result<Vec<Window>> {
    Ok(Wayland::connect()?.clients()?.iter().map(hypr::Client::window).collect())
}

impl Desk for Wayland {
    fn look(&mut self) -> Result<Option<Picture>> {
        self.pump()?;
        self.clipboard();
        if self.what == What::Display { self.look_display() } else { self.look_windows() }
    }

    fn watched(&mut self, yes: bool) {
        self.watched = yes;
    }

    fn act(&mut self, r: &Request) -> Result<()> {
        match r {
            Request::Pointer { x, y, buttons } => self.pointer(*x, *y, *buttons),
            Request::Key { keysym, down, .. } => self.key(*keysym, *down),
            Request::Clipboard(t) => {
                if let Some((m, d)) = &self.clipboards {
                    self.s.ours = t.clone();
                    let s = m.create_data_source(&self.q, ());
                    TEXT.iter().chain([&OURS]).for_each(|t| s.offer((*t).to_owned()));
                    d.set_selection(Some(&s));
                }
                // The paste that follows finds it there.
                self.queue.roundtrip(&mut self.s)?;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn copied(&mut self) -> Option<String> {
        self.text.1.try_iter().last()
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<wl_output::WlOutput, usize> for State {
    fn event(s: &mut Self, _: &wl_output::WlOutput, e: wl_output::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        // Its place for compositors without xdg-output, which says it better.
        match (e, s.outputs.get_mut(*i)) {
            (wl_output::Event::Name { name }, Some(o)) => o.name = name,
            (wl_output::Event::Mode { width, height, .. }, Some(o)) if o.size == (0, 0) => o.size = (width, height),
            _ => {}
        }
    }
}

impl Dispatch<placed::ZxdgOutputV1, usize> for State {
    fn event(s: &mut Self, _: &placed::ZxdgOutputV1, e: placed::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        match (e, s.outputs.get_mut(*i)) {
            (placed::Event::LogicalPosition { x, y }, Some(o)) => o.at = (x, y),
            (placed::Event::LogicalSize { width, height }, Some(o)) => o.size = (width, height),
            (placed::Event::Name { name }, Some(o)) => o.name = name,
            _ => {}
        }
    }
}

impl Dispatch<session::ExtImageCopyCaptureSessionV1, u32> for State {
    fn event(s: &mut Self, _: &session::ExtImageCopyCaptureSessionV1, e: session::Event, id: &u32, _: &Connection, _: &QueueHandle<Self>) {
        let Some(c) = s.caps.get_mut(id) else { return };
        match e {
            session::Event::BufferSize { width, height } => c.size = (width, height),
            session::Event::ShmFormat { format: WEnum::Value(f) } if readable(f) && (c.known || c.format.is_none()) => (c.format, c.known) = (Some(f), false),
            session::Event::Done => c.known = true,
            session::Event::Stopped => c.over = true,
            _ => {}
        }
    }
}

impl Dispatch<frame::ExtImageCopyCaptureFrameV1, u32> for State {
    fn event(s: &mut Self, f: &frame::ExtImageCopyCaptureFrameV1, e: frame::Event, id: &u32, _: &Connection, _: &QueueHandle<Self>) {
        let c = s.caps.get_mut(id);
        match e {
            frame::Event::Transform { transform: WEnum::Value(t) } => _ = c.map(|c| c.turn = t as u32),
            frame::Event::Ready => {
                f.destroy();
                _ = c.map(|c| c.step = Step::Ready);
            }
            frame::Event::Failed { reason } => {
                f.destroy();
                if let Some(c) = c {
                    c.step = Step::Idle;
                    c.over |= reason == WEnum::Value(frame::FailureReason::Stopped);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<shot::ZwlrScreencopyFrameV1, u32> for State {
    fn event(s: &mut Self, f: &shot::ZwlrScreencopyFrameV1, e: shot::Event, id: &u32, _: &Connection, q: &QueueHandle<Self>) {
        let Some(c) = s.caps.get_mut(id) else { return };
        let mut go = None;
        match e {
            shot::Event::Buffer { format: WEnum::Value(format), width, height, stride } if readable(format) && c.format.is_none() => {
                (c.format, c.size) = (Some(format), (width, height));
                // Before version 3 there is one kind, and no word that all have been said.
                go = Some(stride);
            }
            shot::Event::Flags { flags: WEnum::Value(v) } => c.flipped = v.contains(shot::Flags::YInvert),
            shot::Event::Ready { .. } => {
                f.destroy();
                c.step = Step::Ready;
            }
            shot::Event::Failed => {
                f.destroy();
                c.step = Step::Idle;
            }
            _ => {}
        }
        if let Some(stride) = go {
            let first = c.frames == 0;
            if s.fit(*id, Some(stride), q) {
                let b = &s.caps[id].buffer.as_ref().unwrap().b;
                if first || f.version() < 2 { f.copy(b) } else { f.copy_with_damage(b) }
            }
        }
    }
}

impl Dispatch<handles::ExtForeignToplevelListV1, ()> for State {
    fn event(_: &mut Self, _: &handles::ExtForeignToplevelListV1, _: handles::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    event_created_child!(State, handles::ExtForeignToplevelListV1, [handles::EVT_TOPLEVEL_OPCODE => (handle::ExtForeignToplevelHandleV1, ())]);
}

impl Dispatch<handle::ExtForeignToplevelHandleV1, ()> for State {
    fn event(s: &mut Self, h: &handle::ExtForeignToplevelHandleV1, e: handle::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            handle::Event::Identifier { identifier } => s.tops.push((h.clone(), identifier)),
            handle::Event::Closed => {
                s.tops.retain(|t| t.0 != *h);
                h.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<levers::ZwlrForeignToplevelManagerV1, ()> for State {
    fn event(s: &mut Self, _: &levers::ZwlrForeignToplevelManagerV1, e: levers::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let levers::Event::Toplevel { toplevel } = e {
            s.levers.push((toplevel, 0));
        }
    }
    event_created_child!(State, levers::ZwlrForeignToplevelManagerV1, [levers::EVT_TOPLEVEL_OPCODE => (lever::ZwlrForeignToplevelHandleV1, ())]);
}

impl Dispatch<lever::ZwlrForeignToplevelHandleV1, ()> for State {
    fn event(s: &mut Self, l: &lever::ZwlrForeignToplevelHandleV1, e: lever::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let lever::Event::Closed = e {
            s.levers.retain(|t| t.0 != *l);
            l.destroy();
        }
    }
}

impl Dispatch<mapped::HyprlandToplevelWindowMappingHandleV1, usize> for State {
    fn event(s: &mut Self, m: &mapped::HyprlandToplevelWindowMappingHandleV1, e: mapped::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let (mapped::Event::WindowAddress { address_hi, address }, Some(l)) = (&e, s.levers.get_mut(*i)) {
            l.1 = u64::from(*address_hi) << 32 | u64::from(*address);
        }
        m.destroy();
    }
}

impl Dispatch<device::ZwlrDataControlDeviceV1, ()> for State {
    fn event(s: &mut Self, _: &device::ZwlrDataControlDeviceV1, e: device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            device::Event::DataOffer { .. } => s.types.clear(),
            device::Event::Selection { id } => {
                if let Some((old, _)) = s.selection.take() {
                    old.destroy();
                }
                s.selection = id.map(|o| (o, std::mem::take(&mut s.types)));
                s.changed = true;
            }
            device::Event::PrimarySelection { id: Some(o) } => o.destroy(),
            _ => {}
        }
    }
    event_created_child!(State, device::ZwlrDataControlDeviceV1, [device::EVT_DATA_OFFER_OPCODE => (offer::ZwlrDataControlOfferV1, ())]);
}

impl Dispatch<offer::ZwlrDataControlOfferV1, ()> for State {
    fn event(s: &mut Self, _: &offer::ZwlrDataControlOfferV1, e: offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let offer::Event::Offer { mime_type } = e {
            s.types.push(mime_type);
        }
    }
}

impl Dispatch<source::ZwlrDataControlSourceV1, ()> for State {
    fn event(s: &mut Self, o: &source::ZwlrDataControlSourceV1, e: source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            source::Event::Send { fd, .. } => give(fd, s.ours.clone()),
            source::Event::Cancelled => o.destroy(),
            _ => {}
        }
    }
}

/// The program that pastes may be slow to read.
fn give(fd: OwnedFd, text: String) {
    std::thread::spawn(move || std::fs::File::from(fd).write_all(text.as_bytes()));
}

delegate_noop!(State: ignore wl_seat::WlSeat);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
delegate_noop!(State: ignore copier::ExtImageCopyCaptureManagerV1);
delegate_noop!(State: ignore OutputSources);
delegate_noop!(State: ignore WindowSources);
delegate_noop!(State: ignore Source);
delegate_noop!(State: ignore Places);
delegate_noop!(State: ignore Mapping);
delegate_noop!(State: ignore Keyboards);
delegate_noop!(State: ignore Keyboard);
delegate_noop!(State: ignore Clipboards);
delegate_noop!(State: ignore Shots);
delegate_noop!(State: ignore Pointers);
delegate_noop!(State: ignore Pointer);
delegate_noop!(State: ignore Powers);
delegate_noop!(State: ignore power::ZwlrOutputPowerV1);

#[cfg(test)]
mod tests {
    use super::*;

    /// 3 wide, 2 high: 1 2 3 / 4 5 6.
    fn p() -> Picture {
        Picture { width: 3, height: 2, pixels: (1..=6).flat_map(|n| [n, 0, 0, 255]).collect() }
    }

    #[test]
    fn a_turned_display_is_upright() {
        let all = |how| {
            let t = turned(p(), how);
            (t.width, t.height, t.pixels.chunks(4).map(|p| p[0]).collect::<Vec<_>>())
        };
        assert_eq!(all(0), (3, 2, vec![1, 2, 3, 4, 5, 6]));
        assert_eq!(all(1), (2, 3, vec![4, 1, 5, 2, 6, 3]));
        assert_eq!(all(2), (3, 2, vec![6, 5, 4, 3, 2, 1]));
        assert_eq!(all(3), (2, 3, vec![3, 6, 2, 5, 1, 4]));
        assert_eq!(all(4), (3, 2, vec![3, 2, 1, 6, 5, 4]));
    }

    #[test]
    fn colours_of_every_format() {
        use wl_shm::Format::*;
        let ten = |r: u32, g: u32, b: u32| (r << 22 | g << 12 | b << 2).to_le_bytes();
        for (format, bytes) in [(Xrgb8888, [3, 2, 1, 0]), (Xbgr8888, [1, 2, 3, 0]), (Xrgb2101010, ten(1, 2, 3)), (Xbgr2101010, ten(3, 2, 1))] {
            let mut px = bytes;
            plain(&mut px, format);
            assert_eq!(px, [1, 2, 3, 255], "{format:?}");
        }
    }
}
