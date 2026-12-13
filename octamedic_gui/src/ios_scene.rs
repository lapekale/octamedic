//! A minimal scene delegate for iOS 27, which refuses to launch apps that
//! only use the app-delegate life cycle. winit 0.28 still creates its window
//! from the app delegate, so this delegate attaches that window to the
//! connecting scene and forwards the active/resigned transitions to the app
//! delegate, where winit turns them into Resumed/Suspended events.

use std::{
    collections::{HashSet, VecDeque},
    ffi::CStr,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, Bool, Imp, NSObjectProtocol, Sel};
use objc2::{ClassType, class, define_class, extern_protocol, msg_send, sel};
use objc2_foundation::{NSObject, NSRect};

use crate::framework::keys::{KeyCode, KeyMods};

// The window winit made key and visible, recorded by the swizzle below.
// UIApplication.windows does not reliably include a window that has no
// scene yet, so the scene delegate cannot find winit's window that way.
static RECORDED_WINDOW: AtomicUsize = AtomicUsize::new(0);
static ATTACHED_SCENE: AtomicUsize = AtomicUsize::new(0);
static ATTACHING: AtomicBool = AtomicBool::new(false);
static LEAVING: AtomicBool = AtomicBool::new(false);
static PHYSICAL_KEYS: OnceLock<Mutex<HashSet<u16>>> = OnceLock::new();
static KEY_EVENTS: OnceLock<Mutex<VecDeque<PhysicalKeyEvent>>> = OnceLock::new();
static KEYBOARD_FOCUS_LOST: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug)]
pub struct PhysicalKeyEvent {
    pub key: Option<KeyCode>,
    pub pressed: bool,
    pub repeat: bool,
    pub mods: KeyMods,
    pub characters: Vec<char>,
}

pub fn take_physical_key_events() -> Vec<PhysicalKeyEvent> {
    KEY_EVENTS
        .get_or_init(|| Mutex::new(VecDeque::new()))
        .lock()
        .map(|mut events| events.drain(..).collect())
        .unwrap_or_default()
}

pub fn take_keyboard_focus_lost() -> bool {
    KEYBOARD_FOCUS_LOST.swap(false, Ordering::SeqCst)
}

fn reset_physical_keyboard() {
    if let Some(keys) = PHYSICAL_KEYS.get() {
        if let Ok(mut keys) = keys.lock() {
            keys.clear();
        }
    }
    if let Some(events) = KEY_EVENTS.get() {
        if let Ok(mut events) = events.lock() {
            events.clear();
        }
    }
    KEYBOARD_FOCUS_LOST.store(true, Ordering::SeqCst);
}

fn physical_key(usage: u16) -> Option<KeyCode> {
    Some(match usage {
        0x04 => KeyCode::A,
        0x05 => KeyCode::B,
        0x06 => KeyCode::C,
        0x07 => KeyCode::D,
        0x08 => KeyCode::E,
        0x09 => KeyCode::F,
        0x0a => KeyCode::G,
        0x0b => KeyCode::H,
        0x0c => KeyCode::I,
        0x0d => KeyCode::J,
        0x0e => KeyCode::K,
        0x0f => KeyCode::L,
        0x10 => KeyCode::M,
        0x11 => KeyCode::N,
        0x12 => KeyCode::O,
        0x13 => KeyCode::P,
        0x14 => KeyCode::Q,
        0x15 => KeyCode::R,
        0x16 => KeyCode::S,
        0x17 => KeyCode::T,
        0x18 => KeyCode::U,
        0x19 => KeyCode::V,
        0x1a => KeyCode::W,
        0x1b => KeyCode::X,
        0x1c => KeyCode::Y,
        0x1d => KeyCode::Z,
        0x1e => KeyCode::Key1,
        0x1f => KeyCode::Key2,
        0x20 => KeyCode::Key3,
        0x21 => KeyCode::Key4,
        0x22 => KeyCode::Key5,
        0x23 => KeyCode::Key6,
        0x24 => KeyCode::Key7,
        0x25 => KeyCode::Key8,
        0x26 => KeyCode::Key9,
        0x27 => KeyCode::Key0,
        0x28 => KeyCode::Return,
        0x29 => KeyCode::Escape,
        0x2a => KeyCode::Back,
        0x2b => KeyCode::Tab,
        0x2c => KeyCode::Space,
        0x2d => KeyCode::Minus,
        0x2e => KeyCode::Equals,
        0x2f => KeyCode::LBracket,
        0x30 => KeyCode::RBracket,
        0x31 => KeyCode::Backslash,
        0x33 => KeyCode::Semicolon,
        0x34 => KeyCode::Apostrophe,
        0x35 => KeyCode::Grave,
        0x36 => KeyCode::Comma,
        0x37 => KeyCode::Period,
        0x38 => KeyCode::Slash,
        0x39 => KeyCode::Capital,
        0x3a => KeyCode::F1,
        0x3b => KeyCode::F2,
        0x3c => KeyCode::F3,
        0x3d => KeyCode::F4,
        0x3e => KeyCode::F5,
        0x3f => KeyCode::F6,
        0x40 => KeyCode::F7,
        0x41 => KeyCode::F8,
        0x42 => KeyCode::F9,
        0x43 => KeyCode::F10,
        0x44 => KeyCode::F11,
        0x45 => KeyCode::F12,
        0x46 => KeyCode::Snapshot,
        0x47 => KeyCode::Scroll,
        0x48 => KeyCode::Pause,
        0x49 => KeyCode::Insert,
        0x4a => KeyCode::Home,
        0x4b => KeyCode::PageUp,
        0x4c => KeyCode::Delete,
        0x4d => KeyCode::End,
        0x4e => KeyCode::PageDown,
        0x4f => KeyCode::Right,
        0x50 => KeyCode::Left,
        0x51 => KeyCode::Down,
        0x52 => KeyCode::Up,
        0x58 => KeyCode::NumpadEnter,
        0x59 => KeyCode::Numpad1,
        0x5a => KeyCode::Numpad2,
        0x5b => KeyCode::Numpad3,
        0x5c => KeyCode::Numpad4,
        0x5d => KeyCode::Numpad5,
        0x5e => KeyCode::Numpad6,
        0x5f => KeyCode::Numpad7,
        0x60 => KeyCode::Numpad8,
        0x61 => KeyCode::Numpad9,
        0x62 => KeyCode::Numpad0,
        0x63 => KeyCode::NumpadDecimal,
        0x67 => KeyCode::Numlock,
        0xe0 => KeyCode::LControl,
        0xe1 => KeyCode::LShift,
        0xe2 => KeyCode::LAlt,
        0xe3 => KeyCode::LWin,
        0xe4 => KeyCode::RControl,
        0xe5 => KeyCode::RShift,
        0xe6 => KeyCode::RAlt,
        0xe7 => KeyCode::RWin,
        _ => return None,
    })
}

unsafe fn append_physical_presses(presses: *mut AnyObject, pressed: bool) {
    let Some(presses) = (unsafe { presses.as_ref() }) else {
        return;
    };
    let all: *mut AnyObject = unsafe { msg_send![presses, allObjects] };
    let Some(all) = (unsafe { all.as_ref() }) else {
        return;
    };
    let down = PHYSICAL_KEYS.get_or_init(|| Mutex::new(HashSet::new()));
    let queue = KEY_EVENTS.get_or_init(|| Mutex::new(VecDeque::new()));
    let count: usize = unsafe { msg_send![all, count] };
    for index in 0..count {
        let press: *mut AnyObject = unsafe { msg_send![all, objectAtIndex: index] };
        let Some(press) = (unsafe { press.as_ref() }) else {
            continue;
        };
        let key: *mut AnyObject = unsafe { msg_send![press, key] };
        let Some(key) = (unsafe { key.as_ref() }) else {
            continue;
        };
        let usage: isize = unsafe { msg_send![key, keyCode] };
        let usage = usage as u16;
        let repeat = match down.lock() {
            Ok(mut keys) if pressed => !keys.insert(usage),
            Ok(mut keys) => {
                keys.remove(&usage);
                false
            }
            Err(_) => false,
        };
        let flags: usize = unsafe { msg_send![key, modifierFlags] };
        let mut mods = KeyMods::NONE;
        if flags & (1 << 17) != 0 {
            mods |= KeyMods::SHIFT;
        }
        if flags & (1 << 18) != 0 {
            mods |= KeyMods::CTRL;
        }
        if flags & (1 << 19) != 0 {
            mods |= KeyMods::ALT;
        }
        if flags & (1 << 20) != 0 {
            mods |= KeyMods::LOGO;
        }
        let mut characters = Vec::new();
        if pressed {
            let string: *mut AnyObject = unsafe { msg_send![key, characters] };
            if let Some(string) = unsafe { string.as_ref() } {
                let utf8: *const std::ffi::c_char = unsafe { msg_send![string, UTF8String] };
                if !utf8.is_null() {
                    let text = unsafe { CStr::from_ptr(utf8) }.to_string_lossy();
                    characters.extend(text.chars());
                }
            }
        }
        if let Ok(mut queue) = queue.lock() {
            queue.push_back(PhysicalKeyEvent {
                key: physical_key(usage),
                pressed,
                repeat,
                mods,
                characters,
            });
        }
    }
}

unsafe extern "C-unwind" fn can_become_first_responder(_this: *mut AnyObject, _cmd: Sel) -> Bool {
    Bool::YES
}

unsafe extern "C-unwind" fn physical_presses_began(
    _this: *mut AnyObject,
    _cmd: Sel,
    presses: *mut AnyObject,
    _event: *mut AnyObject,
) {
    unsafe { append_physical_presses(presses, true) };
}

unsafe extern "C-unwind" fn physical_presses_ended(
    _this: *mut AnyObject,
    _cmd: Sel,
    presses: *mut AnyObject,
    _event: *mut AnyObject,
) {
    unsafe { append_physical_presses(presses, false) };
}

fn install_physical_keyboard(class: *mut AnyClass) {
    unsafe {
        let can_focus: Imp = std::mem::transmute(
            can_become_first_responder as unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool,
        );
        let began: Imp = std::mem::transmute(
            physical_presses_began
                as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject),
        );
        let ended: Imp = std::mem::transmute(
            physical_presses_ended
                as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject),
        );
        objc2::ffi::class_addMethod(
            class,
            sel!(canBecomeFirstResponder),
            can_focus,
            c"B@:".as_ptr(),
        );
        objc2::ffi::class_addMethod(
            class,
            sel!(pressesBegan:withEvent:),
            began,
            c"v@:@@".as_ptr(),
        );
        objc2::ffi::class_addMethod(
            class,
            sel!(pressesEnded:withEvent:),
            ended,
            c"v@:@@".as_ptr(),
        );
        objc2::ffi::class_addMethod(
            class,
            sel!(pressesCancelled:withEvent:),
            ended,
            c"v@:@@".as_ptr(),
        );
    }
}

unsafe extern "C" {
    fn NSSetUncaughtExceptionHandler(handler: Option<extern "C" fn(*mut AnyObject)>);
    fn objc_getClassList(buffer: *mut *mut AnyObject, buffer_count: i32) -> i32;
    fn class_copyMethodList(cls: *mut AnyObject, out_count: *mut u32) -> *mut *mut AnyObject;
    fn method_getImplementation(method: *mut AnyObject) -> usize;
    fn method_getName(method: *mut AnyObject) -> *mut AnyObject;
    fn sel_getName(sel: *mut AnyObject) -> *const std::ffi::c_char;
    fn class_getName(cls: *mut AnyObject) -> *const std::ffi::c_char;
    fn free(ptr: *mut std::ffi::c_void);
}

unsafe fn resolve_frame(address: usize) -> String {
    unsafe {
        let count = objc_getClassList(std::ptr::null_mut(), 0);
        if count <= 0 {
            return format!("{address:#x}");
        }
        let mut classes = vec![std::ptr::null_mut::<AnyObject>(); count as usize];
        objc_getClassList(classes.as_mut_ptr(), count);
        let mut best_distance = usize::MAX;
        let mut best = String::new();
        for class in classes {
            if class.is_null() {
                continue;
            }
            let mut method_count: u32 = 0;
            let methods = class_copyMethodList(class, &mut method_count);
            if methods.is_null() {
                continue;
            }
            for index in 0..method_count as usize {
                let method = *methods.add(index);
                let implementation = method_getImplementation(method);
                if implementation != 0 && implementation <= address {
                    let distance = address - implementation;
                    if distance < best_distance && distance < 0x20000 {
                        best_distance = distance;
                        let class_name = class_getName(class);
                        let selector = sel_getName(method_getName(method));
                        let class_text = if class_name.is_null() {
                            "?".to_string()
                        } else {
                            std::ffi::CStr::from_ptr(class_name)
                                .to_string_lossy()
                                .into_owned()
                        };
                        let selector_text = if selector.is_null() {
                            "?".to_string()
                        } else {
                            std::ffi::CStr::from_ptr(selector)
                                .to_string_lossy()
                                .into_owned()
                        };
                        best = format!("{class_text} {selector_text} +{distance}");
                    }
                }
            }
            free(methods as *mut std::ffi::c_void);
        }
        if best.is_empty() {
            format!("{address:#x}")
        } else {
            best
        }
    }
}

extern "C" fn log_uncaught_exception(exception: *mut AnyObject) {
    unsafe {
        let Some(exception) = exception.as_ref() else {
            return;
        };
        let name: *mut AnyObject = msg_send![exception, name];
        let reason: *mut AnyObject = msg_send![exception, reason];
        let read = |string: *mut AnyObject| -> String {
            match string.as_ref() {
                Some(string) => {
                    let utf8: *const std::ffi::c_char = msg_send![string, UTF8String];
                    if utf8.is_null() {
                        String::new()
                    } else {
                        std::ffi::CStr::from_ptr(utf8)
                            .to_string_lossy()
                            .into_owned()
                    }
                }
                None => String::new(),
            }
        };
        let symbols: *mut AnyObject = msg_send![exception, callStackSymbols];
        let mut frames: Vec<String> = Vec::new();
        if let Some(symbols) = symbols.as_ref() {
            let count: usize = msg_send![symbols, count];
            for index in 0..count {
                let symbol: *mut AnyObject = msg_send![symbols, objectAtIndex: index];
                frames.push(read(symbol));
            }
        }
        let mut report = format!("{}: {}\n", read(name), read(reason));
        for frame in &frames {
            report.push_str(frame);
            report.push('\n');
        }
        if let Ok(home) = std::env::var("HOME") {
            let _ = std::fs::write(format!("{home}/Documents/crash.txt"), &report);
        }
        let addresses: *mut AnyObject = msg_send![exception, callStackReturnAddresses];
        let mut resolved: Vec<String> = Vec::new();
        if let Some(addresses) = addresses.as_ref() {
            let count: usize = msg_send![addresses, count];
            for index in 3..count.min(13) {
                let number: *mut AnyObject = msg_send![addresses, objectAtIndex: index];
                if let Some(number) = number.as_ref() {
                    let address: usize = msg_send![number, unsignedIntegerValue];
                    resolved.push(format!("{index}:{}", resolve_frame(address)));
                }
            }
        }
        eprintln!("octamedic crash: {}", resolved.join(" | "));
    }
}

// The window's real safe-area insets in physical pixels, left and
// right, bypassing the zeroed safeAreaInsets winit sees. The overlay
// keeps its keys inside these.
pub fn safe_insets() -> [f32; 2] {
    unsafe {
        let recorded = RECORDED_WINDOW.load(Ordering::SeqCst) as *mut AnyObject;
        let Some(window) = recorded.as_ref() else {
            return [0.0, 0.0];
        };
        let insets: EdgeInsets = msg_send![window, octamedicSafeAreaInsets];
        let screen: *mut AnyObject = msg_send![window, screen];
        let scale: f64 = match screen.as_ref() {
            Some(screen) => msg_send![screen, scale],
            None => 1.0,
        };
        [(insets.left * scale) as f32, (insets.right * scale) as f32]
    }
}

pub fn is_leaving() -> bool {
    LEAVING.load(Ordering::SeqCst)
}

fn geometry_bypass_allowed() -> bool {
    // Startup is also "inactive" until the scene becomes active, so
    // applicationState cannot distinguish launch from leaving. The
    // scene callbacks set LEAVING instead: geometry is only handed
    // back to UIKit unmodified while the app is on its way out.
    !LEAVING.load(Ordering::SeqCst)
}

unsafe extern "C-unwind" fn recorded_make_key_and_visible(this: *mut AnyObject, _cmd: Sel) {
    RECORDED_WINDOW.store(this as usize, Ordering::SeqCst);
    if let Some(window) = unsafe { this.as_ref() } {
        let _: () = unsafe { msg_send![window, octamedicMakeKeyAndVisible] };
    }
}

unsafe extern "C-unwind" fn unconverted_rect(
    this: *mut AnyObject,
    _cmd: Sel,
    rect: NSRect,
    space: *mut AnyObject,
) -> NSRect {
    // Only winit's screen-space conversion on the window is bypassed;
    // every other conversion goes through the original implementation.
    if let Some(view) = unsafe { this.as_ref() } {
        let is_window: bool = unsafe { msg_send![view, isKindOfClass: class!(UIWindow)] };
        if is_window && geometry_bypass_allowed() {
            let screen: *mut AnyObject = unsafe { msg_send![view, screen] };
            if let Some(screen) = unsafe { screen.as_ref() } {
                let screen_space: *mut AnyObject = unsafe { msg_send![screen, coordinateSpace] };
                if space == screen_space {
                    return rect;
                }
            }
        }
        return unsafe { msg_send![view, octamedicConvertRect: rect toCoordinateSpace: space] };
    }
    rect
}

// winit converts the window bounds to screen space for its inner size,
// which swaps the axes of a landscape window and makes wgpu configure a
// portrait drawable. Returning the rect unchanged keeps the size in
// window coordinates.
fn install_rect_conversion_fix() {
    unsafe {
        // The method lives on UIView, so the replacement is added there
        // too; adding it only to UIWindow would leave other views
        // without the original implementation to call.
        let cls = class!(UIView) as *const AnyClass as *mut AnyClass;
        let imp: Imp = std::mem::transmute(
            unconverted_rect
                as unsafe extern "C-unwind" fn(
                    *mut AnyObject,
                    Sel,
                    NSRect,
                    *mut AnyObject,
                ) -> NSRect,
        );
        objc2::ffi::class_addMethod(
            cls,
            sel!(octamedicConvertRect:toCoordinateSpace:),
            imp,
            c"{CGRect={CGPoint=dd}{CGSize=dd}}@:{CGRect={CGPoint=dd}{CGSize=dd}}@".as_ptr(),
        );
        let original =
            objc2::ffi::class_getInstanceMethod(cls, sel!(convertRect:toCoordinateSpace:));
        let replacement =
            objc2::ffi::class_getInstanceMethod(cls, sel!(octamedicConvertRect:toCoordinateSpace:));
        if !original.is_null() && !replacement.is_null() {
            objc2::ffi::method_exchangeImplementations(original as *mut _, replacement as *mut _);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct EdgeInsets {
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
}

unsafe impl objc2::Encode for EdgeInsets {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct(
        "UIEdgeInsets",
        &[
            objc2::Encoding::Double,
            objc2::Encoding::Double,
            objc2::Encoding::Double,
            objc2::Encoding::Double,
        ],
    );
}

unsafe extern "C-unwind" fn zero_safe_area_insets(this: *mut AnyObject, _cmd: Sel) -> EdgeInsets {
    // Only the window's insets are zeroed (winit reads those); other
    // views keep UIKit's values.
    if let Some(view) = unsafe { this.as_ref() } {
        let is_window: bool = unsafe { msg_send![view, isKindOfClass: class!(UIWindow)] };
        if !is_window || !geometry_bypass_allowed() {
            return unsafe { msg_send![view, octamedicSafeAreaInsets] };
        }
    }
    EdgeInsets {
        top: 0.0,
        left: 0.0,
        bottom: 0.0,
        right: 0.0,
    }
}

// winit subtracts the safe area from its inner size, but this is a
// full-screen app: the surface, viewport, and touch mapping all use the
// full window size.
fn install_safe_area_fix() {
    unsafe {
        // As above: safeAreaInsets is a UIView method.
        let cls = class!(UIView) as *const AnyClass as *mut AnyClass;
        let imp: Imp = std::mem::transmute(
            zero_safe_area_insets as unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> EdgeInsets,
        );
        objc2::ffi::class_addMethod(
            cls,
            sel!(octamedicSafeAreaInsets),
            imp,
            c"{UIEdgeInsets=dddd}@:".as_ptr(),
        );
        let original = objc2::ffi::class_getInstanceMethod(cls, sel!(safeAreaInsets));
        let replacement = objc2::ffi::class_getInstanceMethod(cls, sel!(octamedicSafeAreaInsets));
        if !original.is_null() && !replacement.is_null() {
            objc2::ffi::method_exchangeImplementations(original as *mut _, replacement as *mut _);
        }
    }
}

// Records every window that is made key and visible, so the scene delegate
// can attach winit's window to the scene when it connects.
fn install_window_recorder() {
    unsafe {
        let cls = class!(UIWindow) as *const AnyClass as *mut AnyClass;
        let imp: Imp = std::mem::transmute(
            recorded_make_key_and_visible as unsafe extern "C-unwind" fn(*mut AnyObject, Sel),
        );
        objc2::ffi::class_addMethod(cls, sel!(octamedicMakeKeyAndVisible), imp, c"v@:".as_ptr());
        let original = objc2::ffi::class_getInstanceMethod(cls, sel!(makeKeyAndVisible));
        let recorded = objc2::ffi::class_getInstanceMethod(cls, sel!(octamedicMakeKeyAndVisible));
        if !original.is_null() && !recorded.is_null() {
            objc2::ffi::method_exchangeImplementations(original as *mut _, recorded as *mut _);
        }
    }
}

extern_protocol!(
    // SAFETY: The name is correct, and the protocol inherits from
    // NSObjectProtocol. All of its methods are optional.
    pub unsafe trait UISceneDelegate: NSObjectProtocol {
        #[unsafe(method(scene:willConnectToSession:options:))]
        #[optional]
        fn scene_will_connect(
            &self,
            scene: *mut AnyObject,
            session: *mut AnyObject,
            options: *mut AnyObject,
        );

        #[unsafe(method(sceneDidBecomeActive:))]
        #[optional]
        fn scene_did_become_active(&self, scene: *mut AnyObject);

        #[unsafe(method(sceneWillEnterForeground:))]
        #[optional]
        fn scene_will_enter_foreground(&self, scene: *mut AnyObject);

        #[unsafe(method(sceneWillResignActive:))]
        #[optional]
        fn scene_will_resign_active(&self, scene: *mut AnyObject);

        #[unsafe(method(sceneDidEnterBackground:))]
        #[optional]
        fn scene_did_enter_background(&self, scene: *mut AnyObject);
    }
);

extern_protocol!(
    // SAFETY: The name is correct, and the protocol inherits from
    // UISceneDelegate. Its window property is optional.
    pub unsafe trait UIWindowSceneDelegate: UISceneDelegate {
        #[unsafe(method(window))]
        #[optional]
        fn window(&self) -> *mut AnyObject;

        #[unsafe(method(setWindow:))]
        #[optional]
        fn set_window(&self, window: *mut AnyObject);
    }
);

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this class does
    // not implement Drop.
    #[unsafe(super = NSObject)]
    #[name = "OctaMEDICSceneDelegate"]
    struct OctaMEDICSceneDelegate;

    unsafe impl NSObjectProtocol for OctaMEDICSceneDelegate {}

    unsafe impl UISceneDelegate for OctaMEDICSceneDelegate {
        #[unsafe(method(scene:willConnectToSession:options:))]
        fn scene_will_connect(
            &self,
            scene: *mut AnyObject,
            _session: *mut AnyObject,
            _options: *mut AnyObject,
        ) {
            unsafe {
                LEAVING.store(false, Ordering::SeqCst);
                ensure_launched();
                attach_windows(scene);
                schedule_attach(self, scene);
            }
        }

        #[unsafe(method(sceneDidBecomeActive:))]
        fn scene_did_become_active(&self, scene: *mut AnyObject) {
            unsafe {
                // ggez ignores Resumed/Suspended, and forwarding them
                // synchronously makes winit process events inside the
                // scene transition, which crashes in UIKit. Only the
                // window attach is needed here.
                LEAVING.store(false, Ordering::SeqCst);
                attach_windows(scene);
            }
        }

        #[unsafe(method(sceneWillEnterForeground:))]
        fn scene_will_enter_foreground(&self, _scene: *mut AnyObject) {
            // Wait for sceneDidBecomeActive; touching the window
            // scene mid-transition crashes inside UIKit.
        }

        #[unsafe(method(sceneWillResignActive:))]
        fn scene_will_resign_active(&self, _scene: *mut AnyObject) {
            // See sceneDidBecomeActive: no synchronous forwarding.
            LEAVING.store(true, Ordering::SeqCst);
            reset_physical_keyboard();
            unsafe { remove_window_gesture_recognizers() };
        }

        #[unsafe(method(sceneDidEnterBackground:))]
        fn scene_did_enter_background(&self, _scene: *mut AnyObject) {
            LEAVING.store(true, Ordering::SeqCst);
        }
    }

    unsafe impl UIWindowSceneDelegate for OctaMEDICSceneDelegate {
        #[unsafe(method(window))]
        fn window(&self) -> *mut AnyObject {
            // UIKit asks the window-scene delegate for its window
            // during scene transitions; answer with winit's window
            // instead of nil.
            RECORDED_WINDOW.load(Ordering::SeqCst) as *mut AnyObject
        }

        #[unsafe(method(setWindow:))]
        fn set_window(&self, window: *mut AnyObject) {
            if !window.is_null() {
                RECORDED_WINDOW.store(window as usize, Ordering::SeqCst);
            }
        }
    }

    impl OctaMEDICSceneDelegate {
        #[unsafe(method(attachWindows:))]
        fn attach_windows_method(&self, scene: *mut AnyObject) {
            unsafe { attach_windows(scene) }
        }
    }
);

// Attaches the windows again on the next run-loop turn, in case winit only
// creates or shows its window after the scene callback returns.
unsafe fn schedule_attach(delegate: &OctaMEDICSceneDelegate, scene: *mut AnyObject) {
    let _: () = unsafe {
        msg_send![delegate, performSelector: sel!(attachWindows:) withObject: scene afterDelay: 0.0f64]
    };
}

/// Registers the scene delegate class so UIKit can find it by the name in the
/// scene manifest. Call before the event loop starts.
fn install_example_song() {
    if let Ok(home) = std::env::var("HOME") {
        let path = format!("{home}/Documents/example.mmd0");
        if !std::path::Path::new(&path).exists() {
            let _ = std::fs::write(path, include_bytes!("../../example_meds/example.mmd0"));
        }
    }
}

pub fn register() {
    install_example_song();
    unsafe { NSSetUncaughtExceptionHandler(Some(log_uncaught_exception)) };
    install_window_recorder();
    install_rect_conversion_fix();
    install_safe_area_fix();
    let cls = OctaMEDICSceneDelegate::class();
    // The protocol conformance declared above is only added if UIKit's
    // UISceneDelegate protocol is already registered when the class is
    // created; force the scene classes to load and add it explicitly.
    let _ = class!(UIScene);
    let _ = class!(UIWindowScene);
    for name in [c"UISceneDelegate", c"UIWindowSceneDelegate"] {
        if let Some(protocol) = AnyProtocol::get(name) {
            unsafe {
                objc2::ffi::class_addProtocol(cls as *const AnyClass as *mut AnyClass, protocol);
            }
        }
    }
}

// The leave crash is a gesture recognizer resetting during touch
// delivery and inserting a nil touch. winit reads touches directly
// and needs no recognizers, so remove any from the view tree.
unsafe fn remove_gesture_recognizers(view: &AnyObject) {
    unsafe {
        let recognizers: *mut AnyObject = msg_send![view, gestureRecognizers];
        if let Some(recognizers) = recognizers.as_ref() {
            let count: usize = msg_send![recognizers, count];
            for index in 0..count {
                let recognizer: *mut AnyObject = msg_send![recognizers, objectAtIndex: index];
                if let Some(recognizer) = recognizer.as_ref() {
                    let _: () = msg_send![view, removeGestureRecognizer: recognizer];
                }
            }
        }
        let subviews: *mut AnyObject = msg_send![view, subviews];
        if let Some(subviews) = subviews.as_ref() {
            let count: usize = msg_send![subviews, count];
            for index in 0..count {
                let subview: *mut AnyObject = msg_send![subviews, objectAtIndex: index];
                if let Some(subview) = subview.as_ref() {
                    remove_gesture_recognizers(subview);
                }
            }
        }
    }
}

unsafe fn remove_window_gesture_recognizers() {
    let recorded = RECORDED_WINDOW.load(Ordering::SeqCst) as *mut AnyObject;
    if let Some(window) = recorded.as_ref() {
        unsafe { remove_gesture_recognizers(window) };
    }
}

// Puts winit's window into the scene and shows it. winit creates its window
// before the scene connects, so without this it stays invisible.
unsafe fn attach_windows(scene: *mut AnyObject) {
    // Layout during attach can deliver a resize, which reattaches;
    // UIKit does not tolerate nested scene changes.
    if ATTACHING.swap(true, Ordering::SeqCst) {
        return;
    }
    attach_windows_inner(scene);
    ATTACHING.store(false, Ordering::SeqCst);
}

unsafe fn attach_windows_inner(scene: *mut AnyObject) {
    let scene_ptr = scene as usize;
    let Some(scene) = scene.as_ref() else {
        return;
    };
    let is_window_scene: bool = msg_send![scene, isKindOfClass: class!(UIWindowScene)];
    if !is_window_scene {
        return;
    }
    let mut windows: Vec<*mut AnyObject> = Vec::new();
    let recorded = RECORDED_WINDOW.load(Ordering::SeqCst) as *mut AnyObject;
    if !recorded.is_null() {
        windows.push(recorded);
    }
    let app: *mut AnyObject = msg_send![class!(UIApplication), sharedApplication];
    if let Some(app) = app.as_ref() {
        let key_window: *mut AnyObject = msg_send![app, keyWindow];
        if !key_window.is_null() && !windows.contains(&key_window) {
            windows.push(key_window);
        }
        let app_windows: *mut AnyObject = msg_send![app, windows];
        if let Some(app_windows) = app_windows.as_ref() {
            let count: usize = msg_send![app_windows, count];
            for index in 0..count {
                let window: *mut AnyObject = msg_send![app_windows, objectAtIndex: index];
                if !window.is_null() && !windows.contains(&window) {
                    windows.push(window);
                }
            }
        }
    }
    let has_windows = !windows.is_empty();
    // The window frame is in screen coordinates (portrait); the scene
    // rotation transform turns it into the landscape bounds.
    let screen: *mut AnyObject = msg_send![scene, screen];
    let bounds: Option<NSRect> = screen.as_ref().map(|screen| msg_send![screen, bounds]);
    for window in windows {
        let Some(window) = window.as_ref() else {
            continue;
        };
        // Re-setting the scene or key status during a foreground
        // transition can disturb UIKit's scene bookkeeping; only do
        // it when the window is not already in this scene.
        let current_scene: *mut AnyObject = msg_send![window, windowScene];
        if current_scene as usize != scene_ptr {
            let _: () = msg_send![window, setWindowScene: scene];
        }
        if let Some(bounds) = bounds {
            let _: () = msg_send![window, setFrame: bounds];
        }
        let is_key: bool = msg_send![window, isKeyWindow];
        let is_hidden: bool = msg_send![window, isHidden];
        if !is_key || is_hidden {
            let _: () = msg_send![window, makeKeyAndVisible];
        }
        let window_bounds: NSRect = msg_send![window, bounds];
        // The bounds origin is offset by the rotation; the root view
        // fills the window from a zero origin.
        let mut view_frame = window_bounds;
        view_frame.origin.x = 0.0;
        view_frame.origin.y = 0.0;
        remove_gesture_recognizers(window);
        let root: *mut AnyObject = msg_send![window, rootViewController];
        if let Some(root) = root.as_ref() {
            let view: *mut AnyObject = msg_send![root, view];
            if let Some(view) = view.as_ref() {
                let view_class = objc2::ffi::object_getClass(view);
                if !view_class.is_null() {
                    install_physical_keyboard(view_class as *mut AnyClass);
                }
                remove_gesture_recognizers(view);
                let _: () = msg_send![view, setAutoresizingMask: 18usize];
                let _: () = msg_send![view, setFrame: view_frame];
                let _: () = msg_send![view, layoutIfNeeded];
                let _: Bool = msg_send![view, becomeFirstResponder];
                // winit reports the inner size in screen space (portrait),
                // so wgpu configures a portrait drawable for a landscape
                // layer. Size the Metal layer's drawable to the view.
                let layer: *mut AnyObject = msg_send![view, layer];
                if let Some(layer) = layer.as_ref() {
                    let sublayers: *mut AnyObject = msg_send![layer, sublayers];
                    if let Some(sublayers) = sublayers.as_ref() {
                        let count: usize = msg_send![sublayers, count];
                        for index in 0..count {
                            let sublayer: *mut AnyObject =
                                msg_send![sublayers, objectAtIndex: index];
                            let Some(sublayer) = sublayer.as_ref() else {
                                continue;
                            };
                            let is_metal: bool =
                                msg_send![sublayer, isKindOfClass: class!(CAMetalLayer)];
                            if is_metal {
                                let scale: f64 = msg_send![view, contentScaleFactor];
                                let view_bounds: NSRect = msg_send![view, bounds];
                                let drawable = objc2_foundation::NSSize {
                                    width: view_bounds.size.width * scale,
                                    height: view_bounds.size.height * scale,
                                };
                                let _: () = msg_send![sublayer, setFrame: view_bounds];
                                let _: () = msg_send![sublayer, setDrawableSize: drawable];
                            }
                        }
                    }
                }
            }
        }
    }
}

// Touch locations arrive in window coordinates, whose origin is offset
// by the rotation transform. This returns that offset in physical
// pixels, so the app can map touches from the window's top-left.
pub fn touch_origin() -> [f32; 2] {
    unsafe {
        let recorded = RECORDED_WINDOW.load(Ordering::SeqCst) as *mut AnyObject;
        let Some(window) = recorded.as_ref() else {
            return [0.0, 0.0];
        };
        let bounds: NSRect = msg_send![window, bounds];
        let screen: *mut AnyObject = msg_send![window, screen];
        let scale: f64 = match screen.as_ref() {
            Some(screen) => msg_send![screen, scale],
            None => 1.0,
        };
        [
            (bounds.origin.x * scale) as f32,
            (bounds.origin.y * scale) as f32,
        ]
    }
}

// Re-runs the attach for the current scene. Called after a resize, when
// the rotation has settled and the window bounds are final.
pub fn reattach() {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(UIApplication), sharedApplication];
        let Some(app) = app.as_ref() else {
            return;
        };
        let scenes: *mut AnyObject = msg_send![app, connectedScenes];
        let Some(scenes) = scenes.as_ref() else {
            return;
        };
        let all: *mut AnyObject = msg_send![scenes, allObjects];
        let Some(all) = all.as_ref() else {
            return;
        };
        let count: usize = msg_send![all, count];
        for index in 0..count {
            let scene: *mut AnyObject = msg_send![all, objectAtIndex: index];
            attach_windows(scene);
        }
    }
}

// Delivers didFinishLaunching to winit's delegate if UIKit has not. winit
// only starts its event loop (and drawing) from that call.
unsafe fn ensure_launched() {
    // winit makes its queued windows key and visible from
    // didFinishLaunching, so a recorded window means UIKit delivered it.
    if RECORDED_WINDOW.load(Ordering::SeqCst) != 0 {
        return;
    }
    let app: *mut AnyObject = msg_send![class!(UIApplication), sharedApplication];
    let Some(app) = app.as_ref() else {
        return;
    };
    let delegate: *mut AnyObject = msg_send![app, delegate];
    if let Some(delegate) = delegate.as_ref() {
        eprintln!("octamedic ios_scene: delivering didFinishLaunching to winit");
        let _: bool = msg_send![delegate, application: app didFinishLaunchingWithOptions: std::ptr::null_mut::<AnyObject>()];
    }
}
