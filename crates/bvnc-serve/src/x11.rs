//! X11: each window's own picture from the Composite extension, so that what covers it doesn't show.
use crate::{Desk, Picture, Result, What, Window, keys, red_first};
use blood_vnc::Request;
use std::collections::HashMap;
use x11rb::connection::Connection;
use x11rb::protocol::composite::{ConnectionExt as _, Redirect};
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::*;
use x11rb::protocol::{Event, xtest::ConnectionExt as _};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, CURRENT_TIME, NONE};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST_STACKING, _NET_WM_NAME, _NET_ACTIVE_WINDOW, _NET_SUPPORTED, UTF8_STRING, CLIPBOARD, TARGETS, BVNC,
    }
}

/// A window on the screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Shown {
    window: u32,
    /// The child of the root that it is in: itself, or its window manager's frame.
    top: u32,
    x: i32,
    y: i32,
    w: u16,
    h: u16,
}

pub struct X11 {
    c: RustConnection,
    root: u32,
    atoms: Atoms,
    what: What,
    /// The window in window mode, and the class whose windows belong to it or to the app.
    window: u32,
    class: String,
    redirected: Vec<u32>,
    /// What the last picture is made of, and where it is on the screen.
    shown: Vec<Shown>,
    origin: (i32, i32),
    last: Picture,
    buttons: u32,
    shift: Vec<u32>,
    /// The keycode pressed for each keysym, so that the same one goes up.
    down: HashMap<u32, u8>,
    spare: Option<u8>,
    /// Owns the clipboard for clients.
    owner: u32,
    ours: String,
    copied: Option<String>,
}

fn text(c: &RustConnection, w: u32, property: u32) -> Option<String> {
    let r = c.get_property(false, w, property, AtomEnum::ANY, 0, 4096).ok()?.reply().ok()?;
    (!r.value.is_empty()).then(|| String::from_utf8_lossy(&r.value).into_owned())
}

/// The second of the two names in WM_CLASS is the app's.
fn class(c: &RustConnection, w: u32) -> Option<String> {
    let t = text(c, w, AtomEnum::WM_CLASS.into())?;
    t.split('\0').filter(|p| !p.is_empty()).next_back().map(str::to_owned)
}

fn connect() -> Result<(RustConnection, u32, Atoms)> {
    let (c, n) = x11rb::connect(None).map_err(|e| format!("no X11 display: {e}"))?;
    let root = c.setup().roots[n].root;
    c.composite_query_version(0, 4)?.reply().map_err(|_| "the X server has no Composite extension")?;
    c.xtest_get_version(2, 2)?.reply().map_err(|_| "the X server has no XTEST extension")?;
    c.xfixes_query_version(5, 0)?.reply()?;
    let atoms = Atoms::new(&c)?.reply()?;
    Ok((c, root, atoms))
}

/// The apps' windows, the lowest first: as the window manager says, or those on the root if there is none.
fn windows(c: &RustConnection, root: u32, atoms: &Atoms) -> Result<Vec<u32>> {
    let r = c.get_property(false, root, atoms._NET_CLIENT_LIST_STACKING, AtomEnum::WINDOW, 0, 4096)?.reply()?;
    if let Some(all) = r.value32().map(|v| v.collect::<Vec<_>>()).filter(|v| !v.is_empty()) {
        return Ok(all);
    }
    Ok(c.query_tree(root)?.reply()?.children.into_iter().filter(|w| class(c, *w).is_some()).collect())
}

/// Where a window is, if it can be seen at all.
fn place(c: &RustConnection, root: u32, w: u32) -> Option<Shown> {
    let a = c.get_window_attributes(w).ok()?.reply().ok()?;
    let g = c.get_geometry(w).ok()?.reply().ok()?;
    if a.map_state != MapState::VIEWABLE || a.class != WindowClass::INPUT_OUTPUT {
        return None;
    }
    let p = c.translate_coordinates(w, root, 0, 0).ok()?.reply().ok()?;
    let mut top = w;
    loop {
        let t = c.query_tree(top).ok()?.reply().ok()?;
        if t.parent == root || t.parent == NONE {
            break;
        }
        top = t.parent;
    }
    Some(Shown { window: w, top, x: p.dst_x.into(), y: p.dst_y.into(), w: g.width, h: g.height })
}

pub fn list() -> Result<Vec<Window>> {
    let (c, root, atoms) = connect()?;
    Ok(described(&c, root, &atoms)?.into_iter().map(|(_, w)| w).collect())
}

/// The highest first: of two that fit, the one in front is meant.
fn described(c: &RustConnection, root: u32, atoms: &Atoms) -> Result<Vec<(u32, Window)>> {
    let all = windows(c, root, atoms)?.into_iter().rev();
    Ok(all
        .filter_map(|w| {
            let s = place(c, root, w)?;
            let title = text(c, w, atoms._NET_WM_NAME).or_else(|| text(c, w, AtomEnum::WM_NAME.into())).unwrap_or_default();
            Some((w, Window { id: w.to_string(), app: class(c, w).unwrap_or_default(), title, width: s.w.into(), height: s.h.into() }))
        })
        .collect())
}

impl X11 {
    pub fn open(what: &What) -> Result<X11> {
        let (c, root, atoms) = connect()?;
        let (mut window, mut app) = (NONE, String::new());
        if *what != What::Display {
            let all = described(&c, root, &atoms)?;
            let list: Vec<Window> = all.iter().map(|(_, w)| w.clone()).collect();
            let first = what.pick(&list).first().map(|w| (*w).clone()).ok_or_else(|| format!("no window fits {what:?}; see --list"))?;
            (window, app) = (first.id.parse()?, first.app);
        }
        let owner = c.generate_id()?;
        c.create_window(COPY_DEPTH_FROM_PARENT, owner, root, -1, -1, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new())?;
        c.xfixes_select_selection_input(owner, atoms.CLIPBOARD, SelectionEventMask::SET_SELECTION_OWNER)?;
        c.flush()?;
        Ok(X11 {
            c, root, atoms, what: what.clone(), window, class: app, redirected: vec![], shown: vec![], origin: (0, 0), last: Picture::default(),
            buttons: 0, shift: vec![], down: HashMap::new(), spare: None, owner, ours: String::new(), copied: None,
        })
    }

    /// The windows to show, the lowest first. Menus and the like are windows of their own, without a manager.
    fn targets(&self) -> Result<Vec<Shown>> {
        let (c, root) = (&self.c, self.root);
        let mut all: Vec<u32> = match self.what {
            What::Display => return Ok(vec![]),
            What::Window(_) => vec![self.window],
            What::App(_) => windows(c, root, &self.atoms)?.into_iter().filter(|w| class(c, *w).as_deref() == Some(&self.class)).collect(),
        };
        for w in c.query_tree(root)?.reply()?.children {
            let menu = c.get_window_attributes(w)?.reply().is_ok_and(|a| a.override_redirect && a.map_state == MapState::VIEWABLE);
            if menu && !all.contains(&w) && class(c, w).as_deref() == Some(&self.class) {
                all.push(w);
            }
        }
        Ok(all.into_iter().filter_map(|w| place(c, root, w)).collect())
    }

    fn grab(&self, drawable: u32, w: u16, h: u16) -> Result<Vec<u8>> {
        let i = self.c.get_image(ImageFormat::Z_PIXMAP, drawable, 0, 0, w, h, !0)?.reply()?;
        if i.data.len() != w as usize * h as usize * 4 {
            return Err(format!("only screens with 32 bits per pixel, not depth {}", i.depth).into());
        }
        Ok(i.data)
    }

    /// The window's own pixels, whatever lies over it.
    fn own(&mut self, s: &Shown) -> Result<Vec<u8>> {
        if !self.redirected.contains(&s.window) {
            self.c.composite_redirect_window(s.window, Redirect::AUTOMATIC)?.check()?;
            self.redirected.push(s.window);
        }
        let pixmap = self.c.generate_id()?;
        self.c.composite_name_window_pixmap(s.window, pixmap)?.check()?;
        let border = self.c.get_geometry(s.window)?.reply()?.border_width;
        let i = self.c.get_image(ImageFormat::Z_PIXMAP, pixmap, border as i16, border as i16, s.w, s.h, !0)?.reply();
        self.c.free_pixmap(pixmap)?;
        let data = i?.data;
        if data.len() != s.w as usize * s.h as usize * 4 {
            return Err("only windows with 32 bits per pixel".into());
        }
        Ok(data)
    }

    /// Makes the window the one that gets keys, and puts it in front of others.
    fn front(&self) -> Result<()> {
        let Some(s) = self.shown.iter().find(|s| s.window == self.window).or(self.shown.last()) else { return Ok(()) };
        let focus = self.c.get_input_focus()?.reply()?.focus;
        if self.inside(focus)? {
            return Ok(());
        }
        let managed = self.c.get_property(false, self.root, self.atoms._NET_SUPPORTED, AtomEnum::ATOM, 0, 4096)?.reply()?.value32().is_some_and(|mut v| v.any(|a| a == self.atoms._NET_ACTIVE_WINDOW));
        if managed {
            let m = ClientMessageEvent::new(32, s.window, self.atoms._NET_ACTIVE_WINDOW, [2, CURRENT_TIME, 0, 0, 0]);
            self.c.send_event(false, self.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, m)?;
        } else {
            self.c.configure_window(s.top, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))?;
            self.c.set_input_focus(InputFocus::PARENT, s.window, CURRENT_TIME)?;
        }
        self.c.sync()?;
        // A window manager takes its time.
        for _ in 0..20 {
            if self.inside(self.c.get_input_focus()?.reply()?.focus)? {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Ok(())
    }

    /// Whether a window is one of those shown or inside one.
    fn inside(&self, w: u32) -> Result<bool> {
        let mut w = w;
        while w > 1 && w != self.root {
            if self.shown.iter().any(|s| s.window == w) {
                return Ok(true);
            }
            match self.c.query_tree(w)?.reply() {
                Ok(t) => w = t.parent,
                Err(_) => break,
            }
        }
        Ok(false)
    }

    /// Whether what is at this place of the screen belongs to what is shown.
    fn ours_at(&self, x: i32, y: i32) -> Result<bool> {
        let top = self.c.translate_coordinates(self.root, self.root, x as i16, y as i16)?.reply()?.child;
        Ok(self.shown.iter().any(|s| s.top == top))
    }

    fn pointer(&mut self, x: u32, y: u32, buttons: u32) -> Result<()> {
        let (x, y) = (self.origin.0 + x as i32, self.origin.1 + y as i32);
        let pressed = buttons & !self.buttons;
        if self.what != What::Display {
            if pressed != 0 {
                self.front()?;
            }
            // Something else may still be there. What is held goes on, so that a drag can end.
            if self.buttons == 0 && !self.ours_at(x, y)? {
                return Ok(());
            }
        }
        self.c.xtest_fake_input(MOTION_NOTIFY_EVENT, 0, CURRENT_TIME, self.root, x as i16, y as i16, 0)?;
        for i in 0..9 {
            let (was, is) = (self.buttons >> i & 1, buttons >> i & 1);
            if was != is {
                let kind = if is == 1 { BUTTON_PRESS_EVENT } else { BUTTON_RELEASE_EVENT };
                self.c.xtest_fake_input(kind, i as u8 + 1, CURRENT_TIME, self.root, 0, 0, 0)?;
            }
        }
        self.buttons = buttons;
        Ok(self.c.flush()?)
    }

    fn fake_key(&self, code: u8, down: bool) -> Result<()> {
        let kind = if down { KEY_PRESS_EVENT } else { KEY_RELEASE_EVENT };
        self.c.xtest_fake_input(kind, code, CURRENT_TIME, self.root, 0, 0, 0)?;
        Ok(())
    }

    /// The key that makes this keysym, and whether it needs Shift, if that matters.
    fn find(&self, keysym: u32) -> Result<Option<(u8, Option<bool>)>> {
        let s = self.c.setup();
        let m = self.c.get_keyboard_mapping(s.min_keycode, s.max_keycode - s.min_keycode + 1)?.reply()?;
        let per = m.keysyms_per_keycode as usize;
        let lower = char::from_u32(keysym).filter(char::is_ascii_uppercase).map(|c| c.to_ascii_lowercase() as u32);
        for (i, k) in m.keysyms.chunks(per).enumerate() {
            let code = s.min_keycode + i as u8;
            if k[0] == keysym {
                // A letter alone on its key stands for both cases, and F1 doesn't care.
                let alone = k.get(1).is_none_or(|u| *u == 0 || *u == keysym);
                return Ok(Some((code, if alone && !(0x61..=0x7a).contains(&keysym) { None } else { Some(false) })));
            }
            if k.get(1) == Some(&keysym) || lower.is_some_and(|l| k[0] == l) {
                return Ok(Some((code, Some(true))));
            }
        }
        Ok(None)
    }

    /// Gives a keysym that no key has to one that has none.
    fn lend(&mut self, keysym: u32) -> Result<Option<u8>> {
        let s = self.c.setup();
        if self.spare.is_none() {
            let m = self.c.get_keyboard_mapping(s.min_keycode, s.max_keycode - s.min_keycode + 1)?.reply()?;
            self.spare = m.keysyms.chunks(m.keysyms_per_keycode as usize).rposition(|k| k.iter().all(|s| *s == 0)).map(|i| s.min_keycode + i as u8);
        }
        let Some(code) = self.spare else { return Ok(None) };
        self.c.change_keyboard_mapping(1, code, 2, &[keysym, keysym])?.check()?;
        // Programs read the new mapping when they hear of it.
        std::thread::sleep(std::time::Duration::from_millis(20));
        Ok(Some(code))
    }

    fn key(&mut self, keysym: u32, down: bool) -> Result<()> {
        if !down {
            self.shift.retain(|s| *s != keysym);
            if let Some(code) = self.down.remove(&keysym) {
                self.fake_key(code, false)?;
                self.c.flush()?;
            }
            return Ok(());
        }
        if self.what != What::Display && !keys::is_modifier(keysym) {
            self.front()?;
            if !self.inside(self.c.get_input_focus()?.reply()?.focus)? {
                return Ok(());
            }
        }
        let (code, wants) = match self.find(keysym)? {
            Some(k) => k,
            None => match self.lend(keysym)? {
                Some(code) => (code, None),
                None => return Ok(()),
            },
        };
        // Some clients send `A` without Shift, or keep Shift down for a `(` that has a key of its own here.
        let has = !self.shift.is_empty();
        let shift = self.find(0xffe1)?.map(|k| k.0);
        let held: Vec<u8> = self.shift.iter().filter_map(|s| self.down.get(s).copied()).collect();
        match (wants, shift) {
            (Some(true), Some(shift)) if !has => {
                self.fake_key(shift, true)?;
                self.fake_key(code, true)?;
                self.fake_key(shift, false)?;
            }
            (Some(false), _) if has => {
                held.iter().try_for_each(|s| self.fake_key(*s, false))?;
                self.fake_key(code, true)?;
                held.iter().try_for_each(|s| self.fake_key(*s, true))?;
            }
            _ => self.fake_key(code, true)?,
        }
        if keys::is_shift(keysym) {
            self.shift.push(keysym);
        }
        self.down.insert(keysym, code);
        Ok(self.c.flush()?)
    }

    /// Whether this window, which is often one that nobody sees, is of a program that is shown.
    fn copies_for_us(&self, w: u32) -> bool {
        let program = |w: u32| w & !self.c.setup().resource_id_mask;
        self.what == What::Display || self.shown.iter().any(|s| program(s.window) == program(w))
    }

    /// Answers programs that paste, and learns what was copied.
    fn events(&mut self) -> Result<()> {
        while let Some(e) = self.c.poll_for_event()? {
            match e {
                Event::XfixesSelectionNotify(e) if e.owner != self.owner && e.owner != NONE && self.copies_for_us(e.owner) => {
                    self.c.convert_selection(self.owner, self.atoms.CLIPBOARD, self.atoms.UTF8_STRING, self.atoms.BVNC, CURRENT_TIME)?;
                    self.c.flush()?;
                }
                Event::SelectionNotify(e) if e.property == self.atoms.BVNC => {
                    let r = self.c.get_property(true, self.owner, self.atoms.BVNC, AtomEnum::ANY, 0, 1 << 20)?.reply()?;
                    if r.type_ == self.atoms.UTF8_STRING {
                        self.copied = Some(String::from_utf8_lossy(&r.value).into_owned());
                    }
                }
                Event::SelectionRequest(e) => {
                    let property = if e.property == NONE { e.target } else { e.property };
                    let known = if e.target == self.atoms.TARGETS {
                        self.c.change_property32(PropMode::REPLACE, e.requestor, property, AtomEnum::ATOM, &[self.atoms.TARGETS, self.atoms.UTF8_STRING])?;
                        true
                    } else if e.target == self.atoms.UTF8_STRING {
                        self.c.change_property8(PropMode::REPLACE, e.requestor, property, self.atoms.UTF8_STRING, self.ours.as_bytes())?;
                        true
                    } else {
                        false
                    };
                    let n = SelectionNotifyEvent {
                        response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: e.time, requestor: e.requestor, selection: e.selection,
                        target: e.target, property: if known { property } else { NONE },
                    };
                    self.c.send_event(false, e.requestor, EventMask::NO_EVENT, n)?;
                    self.c.flush()?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl Desk for X11 {
    fn look(&mut self) -> Result<Option<Picture>> {
        self.events()?;
        let mut p;
        if self.what == What::Display {
            let g = self.c.get_geometry(self.root)?.reply()?;
            p = Picture { width: g.width, height: g.height, pixels: self.grab(self.root, g.width, g.height)? };
            red_first(&mut p.pixels);
        } else {
            let all = self.targets()?;
            let main: Vec<&Shown> = match self.what {
                What::Window(_) => all.iter().filter(|s| s.window == self.window).collect(),
                _ => all.iter().collect(),
            };
            if main.is_empty() {
                // Hidden or minimised is not gone: the picture stays.
                let gone = match self.what {
                    What::Window(_) => self.c.get_window_attributes(self.window)?.reply().is_err(),
                    _ => !windows(&self.c, self.root, &self.atoms)?.iter().any(|w| class(&self.c, *w).as_deref() == Some(&self.class)),
                };
                return if gone { Err("the window was closed".into()) } else { Ok(None) };
            }
            let (x, y) = (main.iter().map(|s| s.x).min().unwrap(), main.iter().map(|s| s.y).min().unwrap());
            let right = main.iter().map(|s| s.x + i32::from(s.w)).max().unwrap();
            let low = main.iter().map(|s| s.y + i32::from(s.h)).max().unwrap();
            p = Picture::new((right - x).clamp(1, 16384) as u16, (low - y).clamp(1, 16384) as u16);
            for s in &all {
                // It may close at any moment.
                let Ok(mut data) = self.own(s) else { continue };
                red_first(&mut data);
                lay(&mut p, &data, s.x - x, s.y - y, s.w.into());
            }
            self.shown = all;
            self.origin = (x, y);
        }
        if p == self.last {
            return Ok(None);
        }
        self.last = p.clone();
        Ok(Some(p))
    }

    fn act(&mut self, r: &Request) -> Result<()> {
        match r {
            Request::Pointer { x, y, buttons } => self.pointer(*x, *y, *buttons),
            Request::Key { keysym, down, .. } => self.key(*keysym, *down),
            Request::Clipboard(t) => {
                self.ours = t.clone();
                self.c.set_selection_owner(self.owner, self.atoms.CLIPBOARD, CURRENT_TIME)?;
                Ok(self.c.flush()?)
            }
            _ => Ok(()),
        }
    }

    fn copied(&mut self) -> Option<String> {
        self.copied.take()
    }
}

/// Puts a picture `w` wide at `x`, `y` of another, as far as it is inside.
pub(crate) fn lay(to: &mut Picture, from: &[u8], x: i32, y: i32, w: i32) {
    let (tw, th) = (i32::from(to.width), i32::from(to.height));
    let (a, b) = (x.max(0), (x + w).min(tw));
    if a >= b {
        return;
    }
    for (row, line) in from.chunks_exact(w as usize * 4).enumerate() {
        let ty = y + row as i32;
        if (0..th).contains(&ty) {
            let at = (ty * tw + a) as usize * 4;
            let n = (b - a) as usize * 4;
            let s = (a - x) as usize * 4;
            to.pixels[at..at + n].copy_from_slice(&line[s..s + n]);
        }
    }
}
