//! macOS 14 and later: pictures from a ScreenCaptureKit stream (screenshots of two programs at once get lost), which draws only the windows it is asked for; input as events,
//! after Accessibility has put the window in front and says that it is what lies under the pointer.
use crate::{Desk, Picture, Result, What, Window};
use blood_vnc::Request;
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_application_services::{AXError, AXIsProcessTrusted, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{CFArray, CFBoolean, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize};
use objc2_core_graphics::*;
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::*;
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSObject, NSObjectProtocol, NSString};
use objc2_screen_capture_kit::*;
use std::ptr::NonNull;
use std::sync::{Mutex, OnceLock};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

/// A window on the screen. Places are in points from the top left corner of the main display.
#[derive(Clone, Debug)]
struct Shown {
    id: u32,
    pid: i32,
    app: String,
    title: String,
    layer: i64,
    at: CGRect,
}

/// What the stream is set to.
#[derive(PartialEq)]
struct Want {
    area: CGRect,
    size: (usize, usize),
    rate: u32,
}

define_class!(
    /// Gets the stream's pictures, on a thread of macOS: the newest (still blue first), and why it stopped.
    #[unsafe(super(NSObject))]
    #[ivars = Mutex<(Option<Picture>, Option<String>)>]
    #[name = "BvncEye"]
    struct Eye;

    unsafe impl NSObjectProtocol for Eye {}

    unsafe impl SCStreamOutput for Eye {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn output(&self, _: &SCStream, b: &CMSampleBuffer, _: SCStreamOutputType) {
            // One without a picture says that nothing has changed.
            if let Some(p) = unsafe { b.image_buffer() }.and_then(|i| copy(&i)) {
                self.ivars().lock().unwrap().0 = Some(p);
            }
        }
    }

    unsafe impl SCStreamDelegate for Eye {
        #[unsafe(method(stream:didStopWithError:))]
        fn stopped(&self, _: &SCStream, e: &NSError) {
            self.ivars().lock().unwrap().1 = Some(e.localizedDescription().to_string());
        }
    }
);

fn copy(i: &CVPixelBuffer) -> Option<Picture> {
    let read = CVPixelBufferLockFlags::ReadOnly;
    if unsafe { CVPixelBufferLockBaseAddress(i, read) } != 0 {
        return None;
    }
    let (w, h, row) = (CVPixelBufferGetWidth(i), CVPixelBufferGetHeight(i), CVPixelBufferGetBytesPerRow(i));
    let from = CVPixelBufferGetBaseAddress(i).cast::<u8>();
    let p = (!from.is_null() && row >= w * 4).then(|| {
        let mut pixels = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            // SAFETY: it is locked, and has `h` rows of `row` bytes.
            pixels.extend_from_slice(unsafe { std::slice::from_raw_parts(from.add(y * row), w * 4) });
        }
        Picture { width: w as u16, height: h as u16, pixels }
    });
    unsafe { CVPixelBufferUnlockBaseAddress(i, read) };
    p
}

pub struct Mac {
    what: What,
    window: u32,
    app: String,
    content: Option<Retained<SCShareableContent>>,
    /// The windows the filter was made for.
    made_for: Option<Vec<u32>>,
    filter: Option<(Retained<SCContentFilter>, CGRect)>,
    /// The highest first.
    shown: Vec<Shown>,
    origin: CGPoint,
    scale: f64,
    eye: Retained<Eye>,
    stream: Option<Retained<SCStream>>,
    want: Option<Want>,
    new_filter: bool,
    watched: bool,
    rate: u32,
    last: Picture,
    failures: u32,
    buttons: u32,
    clicked: Option<(Instant, CGPoint, i64)>,
    modifiers: Vec<u32>,
    copies: isize,
    /// The app was in front when it was last looked at, so what was copied meanwhile is its.
    in_front: bool,
}

/// What a completion handler gives, for the thread that waits.
struct Sent<T>(T);
// SAFETY: these objects don't change any more, and may be released on any thread.
unsafe impl<T> Send for Sent<T> {}

fn failure(e: *mut NSError) -> String {
    unsafe { e.as_ref() }.map_or("macOS didn't say why".into(), |e| e.localizedDescription().to_string())
}

const PATIENCE: Duration = Duration::from_secs(3);

/// To macOS, all copies of a program are one that records, and a new one takes the place of the one before: that gets no
/// pictures any more, and no answers. So there is only one, as long as it runs.
fn only_one() -> Result<()> {
    static LOCK: OnceLock<Option<std::fs::File>> = OnceLock::new();
    let free = LOCK.get_or_init(|| {
        let name = std::env::current_exe().ok()?.file_name()?.to_string_lossy().into_owned();
        let f = std::fs::File::create(std::env::temp_dir().join(format!("{name}.recording"))).ok()?;
        f.try_lock().ok()?;
        Some(f)
    });
    free.as_ref().map(|_| ()).ok_or_else(|| "it runs already, and macOS lets only one of them record: show both with one, as in --window A --window B".into())
}

/// Every month, macOS asks anew, and answers nothing until somebody presses a button.
const WAITING: &str = "macOS sends no picture: look at this Mac's screen, it may ask whether to allow recording";

fn content() -> Result<Retained<SCShareableContent>> {
    let (tell, told) = channel();
    let done = RcBlock::new(move |c: *mut SCShareableContent, e: *mut NSError| {
        _ = tell.send(Sent(unsafe { Retained::retain(c) }.ok_or_else(|| failure(e))));
    });
    unsafe { SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(false, true, &done) };
    Ok(told.recv_timeout(PATIENCE).map_err(|_| WAITING)?.0?)
}

/// Windows, the highest first. Without `hidden`, only those on the screen.
fn windows(hidden: bool) -> Vec<Shown> {
    let which = if hidden { CGWindowListOption::OptionAll } else { CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements };
    let Some(all) = CGWindowListCopyWindowInfo(which, 0) else { return vec![] };
    // SAFETY: it is an array of dictionaries with string keys, and these types are the same in both frameworks.
    let all: &NSArray<NSDictionary<NSString, AnyObject>> = unsafe { &*(&raw const *all).cast() };
    let me = std::process::id() as i32;
    all.iter()
        .filter_map(|w| {
            let get = |k: &str| w.objectForKey(&NSString::from_str(k));
            let number = |k: &str| get(k)?.downcast::<NSNumber>().ok().map(|n| n.doubleValue());
            let text = |k: &str| get(k).and_then(|t| t.downcast::<NSString>().ok()).map(|t| t.to_string()).unwrap_or_default();
            let bounds = get("kCGWindowBounds")?.downcast::<NSDictionary>().ok()?;
            let side = |k: &str| bounds.objectForKey(&NSString::from_str(k))?.downcast::<NSNumber>().ok().map(|n| n.doubleValue());
            let s = Shown {
                id: number("kCGWindowNumber")? as u32,
                pid: number("kCGWindowOwnerPID")? as i32,
                app: text("kCGWindowOwnerName"),
                title: text("kCGWindowName"),
                layer: number("kCGWindowLayer")? as i64,
                at: CGRect::new(CGPoint::new(side("X")?, side("Y")?), CGSize::new(side("Width")?, side("Height")?)),
            };
            (s.pid != me && number("kCGWindowAlpha") != Some(0.0) && s.at.size.width >= 1.0 && s.at.size.height >= 1.0).then_some(s)
        })
        .collect()
}

fn described(all: &[Shown]) -> Vec<Window> {
    all.iter()
        // Smaller ones are parts of apps that nobody thinks of as windows.
        .filter(|s| s.layer == 0 && s.at.size.width >= 40.0 && s.at.size.height >= 40.0)
        .map(|s| Window { id: s.id.to_string(), app: s.app.clone(), title: s.title.clone(), width: s.at.size.width as u32, height: s.at.size.height as u32 })
        .collect()
}

fn may_look() -> Result<()> {
    // Starts the connection to the window server, which a program without an interface doesn't have.
    CGMainDisplayID();
    if !CGPreflightScreenCaptureAccess() && !CGRequestScreenCaptureAccess() {
        return Err("macOS doesn't let it see the screen: allow it under System Settings > Privacy & Security > Screen & System Audio Recording, and start it again".into());
    }
    Ok(())
}

pub fn list() -> Result<Vec<Window>> {
    may_look()?;
    Ok(described(&windows(false)))
}

fn inside(r: &CGRect, p: CGPoint) -> bool {
    p.x >= r.origin.x && p.y >= r.origin.y && p.x < r.origin.x + r.size.width && p.y < r.origin.y + r.size.height
}

fn common(a: &CGRect, b: &CGRect) -> CGRect {
    let (x, y) = (a.origin.x.max(b.origin.x), a.origin.y.max(b.origin.y));
    let (right, low) = ((a.origin.x + a.size.width).min(b.origin.x + b.size.width), (a.origin.y + a.size.height).min(b.origin.y + b.size.height));
    CGRect::new(CGPoint::new(x, y), CGSize::new((right - x).max(0.0), (low - y).max(0.0)))
}

fn around<'a>(all: impl Iterator<Item = &'a CGRect>) -> CGRect {
    let (mut x, mut y, mut right, mut low) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for r in all {
        (x, y) = (x.min(r.origin.x), y.min(r.origin.y));
        (right, low) = (right.max(r.origin.x + r.size.width), low.max(r.origin.y + r.size.height));
    }
    CGRect::new(CGPoint::new(x, y), CGSize::new(right - x, low - y))
}

fn attribute(e: &AXUIElement, name: &str) -> Option<CFRetained<CFType>> {
    let mut v: *const CFType = std::ptr::null();
    let r = unsafe { e.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut v)) };
    let v = NonNull::new(v.cast_mut()).filter(|_| r == AXError::Success)?;
    Some(unsafe { CFRetained::from_raw(v) })
}

fn is_true(e: &AXUIElement, name: &str) -> bool {
    attribute(e, name).and_then(|v| v.downcast::<CFBoolean>().ok()).is_some_and(|b| b.as_bool())
}

fn place(e: &AXUIElement) -> Option<CGRect> {
    let (mut p, mut s) = (CGPoint::ZERO, CGSize::ZERO);
    let at = attribute(e, "AXPosition")?.downcast::<AXValue>().ok()?;
    let size = attribute(e, "AXSize")?.downcast::<AXValue>().ok()?;
    let both = unsafe { at.value(AXValueType::CGPoint, NonNull::from(&mut p).cast()) && size.value(AXValueType::CGSize, NonNull::from(&mut s).cast()) };
    both.then(|| CGRect::new(p, s))
}

fn same(a: &CGRect, b: &CGRect) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < 2.0;
    near(a.origin.x, b.origin.x) && near(a.origin.y, b.origin.y) && near(a.size.width, b.size.width) && near(a.size.height, b.size.height)
}

fn program(pid: i32) -> CFRetained<AXUIElement> {
    let e = unsafe { AXUIElement::new_application(pid) };
    // An app that hangs doesn't hang us.
    unsafe { e.set_messaging_timeout(1.0) };
    e
}

impl Mac {
    pub fn open(what: &What, view_only: bool, rate: u32) -> Result<Mac> {
        may_look()?;
        only_one()?;
        let eye = Eye::alloc().set_ivars(Mutex::default());
        let eye: Retained<Eye> = unsafe { msg_send![super(eye), init] };
        if !view_only && !unsafe { AXIsProcessTrusted() } {
            return Err("macOS doesn't let it type and click: allow it under System Settings > Privacy & Security > Accessibility and start it again, or use --view-only".into());
        }
        let (mut window, mut app) = (0, String::new());
        if *what != What::Display {
            let all = described(&windows(false));
            let first = what.pick(&all).first().map(|w| (*w).clone()).ok_or_else(|| format!("no window fits {what:?}; see --list"))?;
            (window, app) = (first.id.parse()?, first.app);
        }
        Ok(Mac {
            what: what.clone(), window, app, content: None, made_for: None, filter: None, shown: vec![], origin: CGPoint::ZERO, scale: 1.0,
            eye, stream: None, want: None, new_filter: false, watched: false, rate, last: Picture::default(), failures: 0, buttons: 0, clicked: None, modifiers: vec![], copies: NSPasteboard::generalPasteboard().changeCount(), in_front: false,
        })
    }

    /// The windows to show and the area they take, or nothing if none is on the screen.
    fn targets(&self) -> Option<(Vec<Shown>, CGRect)> {
        let mut all = windows(false);
        let main = all.iter().find(|s| s.id == self.window).cloned();
        let area = match self.what {
            What::Display => return Some((vec![], CGDisplayBounds(CGMainDisplayID()))),
            What::Window(_) => main.as_ref()?.at,
            What::App(_) => {
                all.retain(|s| s.app == self.app);
                around(all.iter().filter(|s| s.layer == 0).map(|s| &s.at))
            }
        };
        // Menus, and sheets, which lie in the window and have no title. The layers from 20 are the Dock's and the menu bar's.
        let extra = |s: &Shown| matches!(s.layer, 1..=19 | 26..=101);
        if let Some(main) = main.filter(|_| matches!(self.what, What::Window(_))) {
            let mut above = true;
            all.retain(|s| {
                above &= s.id != main.id;
                let middle = CGPoint::new(s.at.origin.x + s.at.size.width / 2.0, s.at.origin.y + s.at.size.height / 2.0);
                s.id == main.id || (s.pid == main.pid && above && (extra(s) || (s.layer == 0 && s.title.is_empty() && inside(&main.at, middle))))
            });
        } else {
            all.retain(|s| s.layer == 0 || extra(s));
        }
        (area.size.width >= 1.0).then_some((all, area))
    }

    fn is_gone(&self) -> bool {
        let all = windows(true);
        match self.what {
            What::Display => false,
            What::Window(_) => !all.iter().any(|s| s.id == self.window),
            What::App(_) => !all.iter().any(|s| s.app == self.app),
        }
    }

    /// Makes the filter for these windows, and returns the display they are on.
    fn aim(&mut self, all: &[Shown], area: &CGRect) -> Result<bool> {
        let ids: Vec<u32> = all.iter().map(|s| s.id).collect();
        let size = |r: &CGRect| r.size.width * r.size.height;
        if self.made_for.as_ref() == Some(&ids) && self.filter.as_ref().is_some_and(|(_, d)| size(&common(d, area)) >= size(area) * 0.5) {
            return Ok(true);
        }
        let content = self.content.insert(content()?);
        let displays = unsafe { content.displays() };
        let shared = |d: &SCDisplay| size(&common(&unsafe { d.frame() }, area));
        let display = displays.iter().max_by(|a, b| shared(a).total_cmp(&shared(b))).ok_or("there is no display")?;
        let mut complete = true;
        let filter = if self.what == What::Display {
            unsafe { SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), &display, &NSArray::new()) }
        } else {
            let some: Vec<_> = unsafe { content.windows() }.iter().filter(|w| ids.contains(&unsafe { w.windowID() })).collect();
            if some.is_empty() {
                return Ok(false);
            }
            // That list can be behind: then it is asked again next time.
            complete = some.len() == ids.len();
            unsafe { SCContentFilter::initWithDisplay_includingWindows(SCContentFilter::alloc(), &display, &NSArray::from_retained_slice(&some)) }
        };
        self.filter = Some((filter, unsafe { display.frame() }));
        self.new_filter = true;
        self.made_for = complete.then_some(ids);
        Ok(true)
    }

    /// Has the stream show this area, and starts it if it doesn't run.
    fn stream(&mut self, area: &CGRect) -> Result<()> {
        let (filter, display) = self.filter.as_ref().ok_or("nothing to capture")?;
        let side = |points: f64| (points * self.scale).round().clamp(1.0, 16384.0) as usize;
        let want = Want { area: *area, size: (side(area.size.width), side(area.size.height)), rate: if self.watched { self.rate } else { 2 } };
        if self.stream.is_some() && self.want.as_ref() == Some(&want) && !self.new_filter {
            return Ok(());
        }
        let c = unsafe { SCStreamConfiguration::new() };
        unsafe {
            c.setWidth(want.size.0);
            c.setHeight(want.size.1);
            c.setSourceRect(CGRect::new(CGPoint::new(area.origin.x - display.origin.x, area.origin.y - display.origin.y), area.size));
            c.setPixelFormat(kCVPixelFormatType_32BGRA);
            c.setColorSpaceName(kCGColorSpaceSRGB);
            c.setMinimumFrameInterval(CMTime::new(1, want.rate as i32));
            c.setShowsCursor(false);
            c.setIgnoreShadowsDisplay(true);
        }
        let (tell, told) = channel();
        let done = RcBlock::new(move |e: *mut NSError| _ = tell.send(if e.is_null() { Ok(()) } else { Err(failure(e)) }));
        let answer = || told.recv_timeout(PATIENCE).map_err(|_| WAITING.to_owned()).and_then(|r| r);
        if let Some(s) = &self.stream {
            if self.new_filter {
                unsafe { s.updateContentFilter_completionHandler(filter, Some(&done)) };
                answer()?;
            }
            unsafe { s.updateConfiguration_completionHandler(&c, Some(&done)) };
            answer()?;
        } else {
            let to: &ProtocolObject<dyn SCStreamDelegate> = ProtocolObject::from_ref(&*self.eye);
            let s = unsafe { SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), filter, &c, Some(to)) };
            let queue = DispatchQueue::new("bvnc.pictures", None);
            unsafe { s.addStreamOutput_type_sampleHandlerQueue_error(ProtocolObject::from_ref(&*self.eye), SCStreamOutputType::Screen, Some(&queue)) }.map_err(|e| e.localizedDescription().to_string())?;
            unsafe { s.startCaptureWithCompletionHandler(Some(&done)) };
            if let Err(e) = answer() {
                // It may run all the same.
                unsafe { s.stopCaptureWithCompletionHandler(None) };
                return Err(e.into());
            }
            self.stream = Some(s);
        }
        (self.new_filter, self.want) = (false, Some(want));
        Ok(())
    }

    /// The newest picture that came, unless it is of another size than what is wanted now.
    fn newest(&self) -> Result<Option<Picture>> {
        let mut seen = self.eye.ivars().lock().unwrap();
        if let Some(e) = &seen.1 {
            return Err(format!("macOS stopped the recording: {e}").into());
        }
        let size = self.want.as_ref().map(|w| w.size);
        let Some(mut p) = seen.0.take().filter(|p| Some((p.width as usize, p.height as usize)) == size) else { return Ok(None) };
        drop(seen);
        crate::red_first(&mut p.pixels);
        Ok(Some(p))
    }

    /// Whether what is at this place belongs to what is shown.
    fn ours_at(&self, p: CGPoint) -> bool {
        let mut e: *const AXUIElement = std::ptr::null();
        let all = unsafe { AXUIElement::new_system_wide() };
        let r = unsafe { all.copy_element_at_position(p.x as f32, p.y as f32, NonNull::from(&mut e)) };
        let Some(e) = NonNull::new(e.cast_mut()).filter(|_| r == AXError::Success) else { return false };
        let e = unsafe { CFRetained::from_raw(e) };
        let mut pid = 0;
        if unsafe { e.pid(NonNull::from(&mut pid)) } != AXError::Success {
            return false;
        }
        // Of that program, the highest window there.
        windows(false).iter().find(|s| s.pid == pid && inside(&s.at, p)).is_some_and(|s| self.shown.iter().any(|o| o.id == s.id))
    }

    /// The window that gets keys: in window mode that one, in app mode the highest.
    fn main(&self) -> Option<&Shown> {
        self.shown.iter().find(|s| s.id == self.window && matches!(self.what, What::Window(_))).or_else(|| self.shown.iter().find(|s| s.layer == 0))
    }

    /// Whether keys go to what is shown.
    fn has_keys(&self, s: &Shown) -> bool {
        let app = program(s.pid);
        if !is_true(&app, "AXFrontmost") {
            return false;
        }
        let Some(w) = attribute(&app, "AXFocusedWindow").and_then(|w| w.downcast::<AXUIElement>().ok()) else { return false };
        place(&w).is_some_and(|at| self.shown.iter().any(|o| o.pid == s.pid && same(&o.at, &at)))
    }

    /// Puts this window in front and gives it the keys.
    fn front(&self, s: &Shown) -> bool {
        if self.has_keys(s) {
            return true;
        }
        let app = program(s.pid);
        let yes = CFBoolean::new(true);
        let find = || {
            let all = attribute(&app, "AXWindows")?.downcast::<CFArray>().ok()?;
            // SAFETY: that attribute is an array of elements.
            let all = unsafe { CFRetained::cast_unchecked::<CFArray<AXUIElement>>(all) };
            all.iter().find(|w| place(w).is_some_and(|at| same(&at, &s.at)))
        };
        if let Some(w) = find() {
            unsafe {
                _ = w.set_attribute_value(&CFString::from_str("AXMain"), yes);
                _ = w.perform_action(&CFString::from_str("AXRaise"));
            }
        }
        unsafe { _ = app.set_attribute_value(&CFString::from_str("AXFrontmost"), yes) };
        let end = Instant::now() + Duration::from_millis(700);
        while Instant::now() < end {
            if self.has_keys(s) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    fn pointer(&mut self, x: u32, y: u32, buttons: u32) {
        let p = CGPoint::new(self.origin.x + (f64::from(x) + 0.5) / self.scale, self.origin.y + (f64::from(y) + 0.5) / self.scale);
        // The wheel's are not held.
        let (wheel, buttons) = (buttons & 0x78, buttons & 7);
        if self.what != What::Display && self.buttons == 0 {
            if buttons != 0 || wheel != 0 {
                // In app mode, the window that is clicked.
                let meant = self.shown.iter().find(|s| inside(&s.at, p)).filter(|s| s.layer == 0 && matches!(self.what, What::App(_))).or(self.main()).cloned();
                if let Some(s) = meant.filter(|_| buttons != 0 || !self.ours_at(p)) {
                    self.front(&s);
                    // The keys move before the windows do.
                    let end = Instant::now() + Duration::from_millis(700);
                    while !self.ours_at(p) && Instant::now() < end {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
            if !self.ours_at(p) {
                return;
            }
        }
        let flags = self.flags();
        let post = |e: Option<CFRetained<CGEvent>>, clicks: i64| {
            CGEvent::set_flags(e.as_deref(), flags);
            if clicks > 0 {
                CGEvent::set_integer_value_field(e.as_deref(), CGEventField::MouseEventClickState, clicks);
            }
            CGEvent::post(CGEventTapLocation::HIDEventTap, e.as_deref());
        };
        use CGEventType as T;
        let kinds = [
            (1, CGMouseButton::Left, T::LeftMouseDown, T::LeftMouseUp, T::LeftMouseDragged),
            (2, CGMouseButton::Center, T::OtherMouseDown, T::OtherMouseUp, T::OtherMouseDragged),
            (4, CGMouseButton::Right, T::RightMouseDown, T::RightMouseUp, T::RightMouseDragged),
        ];
        let held = kinds.iter().find(|k| self.buttons & k.0 != 0);
        let (kind, button) = held.map_or((T::MouseMoved, CGMouseButton::Left), |k| (k.4, k.1));
        post(CGEvent::new_mouse_event(None, kind, p, button), 0);
        for (bit, button, down, up, _) in kinds {
            if (self.buttons ^ buttons) & bit == 0 {
                continue;
            }
            if buttons & bit != 0 {
                let again = self.clicked.filter(|(t, q, _)| t.elapsed() < Duration::from_millis(500) && (q.x - p.x).abs() < 5.0 && (q.y - p.y).abs() < 5.0);
                self.clicked = Some((Instant::now(), p, again.map_or(1, |c| c.2 + 1)));
            }
            post(CGEvent::new_mouse_event(None, if buttons & bit != 0 { down } else { up }, p, button), self.clicked.map_or(1, |c| c.2));
        }
        self.buttons = buttons;
        let turn = |up: u32, down: u32| i32::from(wheel & up != 0) * 3 - i32::from(wheel & down != 0) * 3;
        if wheel != 0 {
            post(CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Line, 2, turn(8, 16), turn(32, 64), 0), 0);
        }
    }

    fn flags(&self) -> CGEventFlags {
        self.modifiers.iter().filter_map(|k| modifier(*k)).fold(CGEventFlags(0), |all, (_, f)| all | f)
    }

    fn key(&mut self, keysym: u32, down: bool) {
        if modifier(keysym).is_some() {
            self.modifiers.retain(|k| *k != keysym);
            if down {
                self.modifiers.push(keysym);
            }
        }
        let to = match self.what {
            What::Display => None,
            _ => {
                let Some(s) = self.main().cloned() else { return };
                // Also when it goes up: what was pressed there is released there.
                if down && modifier(keysym).is_none() && !self.front(&s) {
                    return;
                }
                Some(s.pid)
            }
        };
        let text = crate::keys::character(keysym);
        let found = modifier(keysym).map(|(code, _)| (code, false)).or_else(|| code(keysym));
        if found.is_none() && text.is_none() {
            return;
        }
        let (code, shifted) = found.unwrap_or((0, false));
        let e = CGEvent::new_keyboard_event(None, code, down);
        let mut flags = self.flags();
        if shifted {
            flags |= CGEventFlags::MaskShift;
        }
        CGEvent::set_flags(e.as_deref(), flags);
        // What the client typed, whatever the layout here; but a shortcut is a key.
        if let Some(t) = text.filter(|_| found.is_none() || !flags.intersects(CGEventFlags::MaskCommand | CGEventFlags::MaskControl)) {
            let mut b = [0; 2];
            let t = t.encode_utf16(&mut b);
            unsafe { CGEvent::keyboard_set_unicode_string(e.as_deref(), t.len() as _, t.as_ptr()) };
        }
        match to {
            // Nothing else can get it.
            Some(pid) => CGEvent::post_to_pid(pid, e.as_deref()),
            None => CGEvent::post(CGEventTapLocation::HIDEventTap, e.as_deref()),
        }
    }
}

/// Apple's number for a modifier, and its flag.
fn modifier(keysym: u32) -> Option<(u16, CGEventFlags)> {
    Some(match keysym {
        0xffe1 => (56, CGEventFlags::MaskShift),
        0xffe2 => (60, CGEventFlags::MaskShift),
        0xffe3 => (59, CGEventFlags::MaskControl),
        0xffe4 => (62, CGEventFlags::MaskControl),
        0xffe9 => (58, CGEventFlags::MaskAlternate),
        0xffea | 0xfe03 => (61, CGEventFlags::MaskAlternate),
        0xffe7 | 0xffeb => (55, CGEventFlags::MaskCommand),
        0xffe8 | 0xffec => (54, CGEventFlags::MaskCommand),
        _ => return None,
    })
}

/// The key on an American keyboard, and whether it needs Shift.
fn code(keysym: u32) -> Option<(u16, bool)> {
    const PLAIN: [(&str, &str, &[u16]); 4] = [
        ("`1234567890-=", "~!@#$%^&*()_+", &[50, 18, 19, 20, 21, 23, 22, 26, 28, 25, 29, 27, 24]),
        ("qwertyuiop[]\\", "QWERTYUIOP{}|", &[12, 13, 14, 15, 17, 16, 32, 34, 31, 35, 33, 30, 42]),
        ("asdfghjkl;'", "ASDFGHJKL:\"", &[0, 1, 2, 3, 5, 4, 38, 40, 37, 41, 39]),
        ("zxcvbnm,./ ", "ZXCVBNM<>? ", &[6, 7, 8, 9, 11, 45, 46, 43, 47, 44, 49]),
    ];
    if let Some(c) = crate::keys::character(keysym) {
        for (plain, shifted, codes) in PLAIN {
            if let Some(i) = plain.find(c) {
                return Some((codes[i], false));
            }
            if let Some(i) = shifted.find(c) {
                return Some((codes[i], true));
            }
        }
        return None;
    }
    let f = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90];
    let code = match keysym {
        0xff08 => 51,
        0xff09 | 0xfe20 => 48,
        0xff0d => 36,
        0xff8d => 76,
        0xff1b => 53,
        0xffff => 117,
        0xff50 => 115,
        0xff51 => 123,
        0xff52 => 126,
        0xff53 => 124,
        0xff54 => 125,
        0xff55 => 116,
        0xff56 => 121,
        0xff57 => 119,
        0xff63 | 0xff6a => 114,
        0xffe5 => 57,
        0xffbe..=0xffd1 => f[(keysym - 0xffbe) as usize],
        _ => return None,
    };
    Some((code, keysym == 0xfe20))
}

impl Desk for Mac {
    fn look(&mut self) -> Result<Option<Picture>> {
        autoreleasepool(|_| {
            let Some((all, area)) = self.targets() else {
                // Hidden or minimised is not gone: the picture stays.
                return if self.is_gone() { Err("the window was closed".into()) } else { Ok(None) };
            };
            let mut area = area;
            let ready = self.aim(&all, &area).and_then(|ready| {
                if ready {
                    let (filter, display) = self.filter.as_ref().unwrap();
                    area = common(&area, display);
                    self.scale = f64::from(unsafe { filter.pointPixelScale() }).max(1.0);
                    self.stream(&area)?;
                }
                Ok(ready)
            });
            match ready {
                Ok(true) => self.failures = 0,
                Ok(false) => return Ok(None),
                // A window may close at any moment, and then the next look tells. And answers get lost.
                Err(e) if self.failures < if e.to_string() == WAITING { 4 } else { 20 } => {
                    self.failures += 1;
                    self.made_for = None;
                    return Ok(None);
                }
                Err(e) => return Err(e),
            }
            (self.shown, self.origin) = (all, area.origin);
            let Some(p) = self.newest()? else { return Ok(None) };
            if p == self.last {
                return Ok(None);
            }
            self.last = p.clone();
            Ok(Some(p))
        })
    }

    fn watched(&mut self, yes: bool) {
        self.watched = yes;
    }

    fn act(&mut self, r: &Request) -> Result<()> {
        autoreleasepool(|_| match r {
            Request::Pointer { x, y, buttons } => self.pointer(*x, *y, *buttons),
            Request::Key { keysym, down, .. } => self.key(*keysym, *down),
            Request::Clipboard(t) => {
                let board = NSPasteboard::generalPasteboard();
                board.clearContents();
                board.setString_forType(&NSString::from_str(t), unsafe { NSPasteboardTypeString });
                self.copies = board.changeCount();
            }
            _ => {}
        });
        Ok(())
    }

    fn copied(&mut self) -> Option<String> {
        autoreleasepool(|_| {
            let board = NSPasteboard::generalPasteboard();
            let n = board.changeCount();
            let front = self.what == What::Display || self.main().is_some_and(|s| is_true(&program(s.pid), "AXFrontmost"));
            // Both before and after: nobody copied elsewhere and came here quickly.
            let ours = front && std::mem::replace(&mut self.in_front, front);
            if n == self.copies {
                return None;
            }
            self.copies = n;
            // Password managers mark what they copy.
            let secret = board.types().is_some_and(|t| t.iter().any(|t| t.to_string() == "org.nspasteboard.ConcealedType"));
            (ours && !secret).then(|| board.stringForType(unsafe { NSPasteboardTypeString })).flatten().map(|t| t.to_string())
        })
    }
}
