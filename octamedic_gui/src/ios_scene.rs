//! A minimal scene delegate for iOS 27, which refuses to launch apps that
//! only use the app-delegate life cycle. winit 0.28 still creates its window
//! from the app delegate, so this delegate attaches that window to the
//! connecting scene and forwards the active/resigned transitions to the app
//! delegate, where winit turns them into Resumed/Suspended events.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, Imp, NSObjectProtocol, Sel};
use objc2::{ClassType, class, define_class, extern_protocol, msg_send, sel};
use objc2_foundation::{NSObject, NSRect};

// The window winit made key and visible, recorded by the swizzle below.
// UIApplication.windows does not reliably include a window that has no
// scene yet, so the scene delegate cannot find winit's window that way.
static RECORDED_WINDOW: AtomicUsize = AtomicUsize::new(0);
static ATTACHED_SCENE: AtomicUsize = AtomicUsize::new(0);
static ATTACHING: AtomicBool = AtomicBool::new(false);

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
    // Only winit's screen-space conversion is bypassed; UIKit's own
    // conversions go through the original implementation.
    if let Some(window) = unsafe { this.as_ref() } {
        let screen: *mut AnyObject = unsafe { msg_send![window, screen] };
        if let Some(screen) = unsafe { screen.as_ref() } {
            let screen_space: *mut AnyObject = unsafe { msg_send![screen, coordinateSpace] };
            if space == screen_space {
                return rect;
            }
        }
        return unsafe {
            msg_send![window, octamedicConvertRect: rect toCoordinateSpace: space]
        };
    }
    rect
}

// winit converts the window bounds to screen space for its inner size,
// which swaps the axes of a landscape window and makes wgpu configure a
// portrait drawable. Returning the rect unchanged keeps the size in
// window coordinates.
fn install_rect_conversion_fix() {
    unsafe {
        let cls = class!(UIWindow) as *const AnyClass as *mut AnyClass;
        let imp: Imp = std::mem::transmute(
            unconverted_rect
                as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, NSRect, *mut AnyObject) -> NSRect,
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

unsafe extern "C-unwind" fn zero_safe_area_insets(
    this: *mut AnyObject,
    _cmd: Sel,
) -> EdgeInsets {
    // Only the window's insets are zeroed (winit reads those); other
    // views keep UIKit's values.
    if let Some(view) = unsafe { this.as_ref() } {
        let is_window: bool = unsafe { msg_send![view, isKindOfClass: class!(UIWindow)] };
        if !is_window {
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
        let cls = class!(UIWindow) as *const AnyClass as *mut AnyClass;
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
        let replacement =
            objc2::ffi::class_getInstanceMethod(cls, sel!(octamedicSafeAreaInsets));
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
                ensure_launched();
                attach_windows(scene);
                schedule_attach(self, scene);
            }
        }

        #[unsafe(method(sceneDidBecomeActive:))]
        fn scene_did_become_active(&self, scene: *mut AnyObject) {
            unsafe {
                forward_to_app_delegate(sel!(applicationDidBecomeActive:));
                attach_windows(scene);
                schedule_attach(self, scene);
            }
        }

        #[unsafe(method(sceneWillEnterForeground:))]
        fn scene_will_enter_foreground(&self, scene: *mut AnyObject) {
            unsafe {
                attach_windows(scene);
                schedule_attach(self, scene);
            }
        }

        #[unsafe(method(sceneWillResignActive:))]
        fn scene_will_resign_active(&self, _scene: *mut AnyObject) {
            unsafe { forward_to_app_delegate(sel!(applicationWillResignActive:)) }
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
pub fn register() {
    install_window_recorder();
    install_rect_conversion_fix();
    install_safe_area_fix();
    let cls = OctaMEDICSceneDelegate::class();
    // The protocol conformance declared above is only added if UIKit's
    // UISceneDelegate protocol is already registered when the class is
    // created; force the scene classes to load and add it explicitly.
    let _ = class!(UIScene);
    if let Some(protocol) = AnyProtocol::get(c"UISceneDelegate") {
        unsafe {
            objc2::ffi::class_addProtocol(cls as *const AnyClass as *mut AnyClass, protocol);
        }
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
        let _: () = msg_send![window, setWindowScene: scene];
        if let Some(bounds) = bounds {
            let _: () = msg_send![window, setFrame: bounds];
        }
        let _: () = msg_send![window, makeKeyAndVisible];
        let window_bounds: NSRect = msg_send![window, bounds];
        // The bounds origin is offset by the rotation; the root view
        // fills the window from a zero origin.
        let mut view_frame = window_bounds;
        view_frame.origin.x = 0.0;
        view_frame.origin.y = 0.0;
        let root: *mut AnyObject = msg_send![window, rootViewController];
        if let Some(root) = root.as_ref() {
            let view: *mut AnyObject = msg_send![root, view];
            if let Some(view) = view.as_ref() {
                let _: () = msg_send![view, setAutoresizingMask: 18usize];
                let _: () = msg_send![view, setFrame: view_frame];
                let _: () = msg_send![view, layoutIfNeeded];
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

// Sends an app-delegate life-cycle message to winit's delegate, which is
// where its Resumed/Suspended events come from.
unsafe fn forward_to_app_delegate(selector: Sel) {
    let app: *mut AnyObject = msg_send![class!(UIApplication), sharedApplication];
    let Some(app) = app.as_ref() else {
        return;
    };
    let delegate: *mut AnyObject = msg_send![app, delegate];
    if let Some(delegate) = delegate.as_ref() {
        let _: *mut AnyObject = msg_send![delegate, performSelector: selector withObject: app];
    }
}
