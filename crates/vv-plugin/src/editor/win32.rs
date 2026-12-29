//! The editor's top-level window, hosting the plugin's child HWND. Its
//! messages are dispatched by the app's own event loop, on the same thread.
use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::Once;

use vst3::Steinberg::{FIDString, kPlatformTypeHWND};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOW, HBRUSH};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CS_DBLCLKS, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow,
    GW_CHILD, GWL_STYLE, GWLP_USERDATA, GetClientRect, GetWindow, GetWindowLongPtrW, IDC_ARROW,
    IsIconic, LoadCursorW, RegisterClassW, SIZE_MINIMIZED, SW_HIDE, SW_RESTORE, SW_SHOW,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, WM_CLOSE, WM_NCCREATE, WM_SETFOCUS, WM_SIZE, WNDCLASSW, WS_CAPTION,
    WS_CLIPCHILDREN, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_THICKFRAME,
};

use super::Resizer;
use crate::Waker;

pub(super) const VIEW_TYPE: FIDString = kPlatformTypeHWND;

// Windows belong to the thread that makes them: any thread will do as long as
// it pumps messages.
pub(super) fn check_thread() -> Result<(), String> {
    Ok(())
}

/// What a plugin that scales itself should draw at.
pub(super) fn content_scale() -> f32 {
    // SAFETY: a plain query.
    unsafe { GetDpiForSystem() as f32 / 96.0 }
}

struct State {
    closed: Cell<bool>,
    resized: Cell<bool>,
    waker: Waker,
}

pub(super) struct Window {
    hwnd: HWND,
    state: Rc<State>,
    size: Rc<Cell<(i32, i32)>>,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

const CLASS: *const u16 = windows_sys::w!("VenturiPluginEditor");

fn register_class() {
    static REGISTERED: Once = Once::new();
    REGISTERED.call_once(|| {
        // SAFETY: a zeroed class with the fields it needs; the strings are static.
        unsafe {
            let class = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(window_proc),
                hInstance: GetModuleHandleW(std::ptr::null()),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_WINDOW + 1) as usize as HBRUSH,
                lpszClassName: CLASS,
                ..std::mem::zeroed()
            };
            RegisterClassW(&class);
        }
    });
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the pointer `Window::new` passes, cleared before its state goes.
    unsafe {
        if msg == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
        if let Some(state) = state.as_ref() {
            match msg {
                // Destroyed by `Drop`, after the plugin's view is detached.
                WM_CLOSE => {
                    state.closed.set(true);
                    ShowWindow(hwnd, SW_HIDE);
                    (state.waker)();
                    return 0;
                }
                WM_SIZE if wparam != SIZE_MINIMIZED as usize => {
                    state.resized.set(true);
                    (state.waker)();
                }
                WM_SETFOCUS => {
                    let child = GetWindow(hwnd, GW_CHILD);
                    if !child.is_null() {
                        SetFocus(child);
                    }
                    return 0;
                }
                _ => {}
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

/// The outer size of a window of `style` with this client area.
fn outer_size((width, height): (i32, i32), style: u32, dpi: u32) -> (i32, i32) {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    // SAFETY: a valid rect, changed only on success.
    unsafe { AdjustWindowRectExForDpi(&mut rect, style, 0, 0, dpi) };
    (rect.right - rect.left, rect.bottom - rect.top)
}

fn set_client_size(hwnd: HWND, size: (i32, i32)) {
    // SAFETY: calls on a window of this thread.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let (width, height) = outer_size(size, style, GetDpiForWindow(hwnd));
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, width, height, flags);
    }
}

impl Window {
    pub fn new(
        title: &str,
        size: (i32, i32),
        resizable: bool,
        waker: Waker,
    ) -> Result<Self, String> {
        register_class();
        let mut style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        if resizable {
            style |= WS_THICKFRAME | WS_MAXIMIZEBOX;
        }
        let state = Rc::new(State {
            closed: Cell::new(false),
            resized: Cell::new(false),
            waker,
        });
        // SAFETY: a registered class; `state` outlives the window (see `Drop`).
        let hwnd = unsafe {
            let (width, height) = outer_size(size, style, GetDpiForSystem());
            CreateWindowExW(
                0,
                CLASS,
                wide(title).as_ptr(),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                width,
                height,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                Rc::as_ptr(&state).cast(),
            )
        };
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        // The monitor it opened on can have another DPI than the system's.
        set_client_size(hwnd, size);
        state.resized.set(false);
        // SAFETY: the window just made.
        unsafe { ShowWindow(hwnd, SW_SHOW) };
        Ok(Self {
            hwnd,
            state,
            size: Rc::new(Cell::new(size)),
        })
    }

    pub fn parent(&self) -> *mut c_void {
        self.hwnd.cast()
    }

    pub fn resizer(&self) -> Resizer {
        let (hwnd, size) = (self.hwnd, self.size.clone());
        Rc::new(move |width, height| {
            size.set((width, height));
            set_client_size(hwnd, (width, height));
        })
    }

    /// The new size when the user resized the window.
    pub fn idle(&mut self) -> Option<(i32, i32)> {
        if !self.state.resized.take() {
            return None;
        }
        let mut rect = RECT::default();
        // SAFETY: a live window and a rect to fill.
        if unsafe { GetClientRect(self.hwnd, &mut rect) } == 0 {
            return None;
        }
        let now = (rect.right, rect.bottom);
        (now != self.size.replace(now)).then_some(now)
    }

    pub fn raise(&self) {
        // SAFETY: a live window of this thread.
        unsafe {
            if IsIconic(self.hwnd) != 0 {
                ShowWindow(self.hwnd, SW_RESTORE);
            }
            SetForegroundWindow(self.hwnd);
        }
    }

    // Minimizing is not closing.
    pub fn is_open(&self) -> bool {
        !self.state.closed.get()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: a live window of this thread; it must not see `state` again.
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
#[path = "../tests/editor/win32.rs"]
mod tests;
