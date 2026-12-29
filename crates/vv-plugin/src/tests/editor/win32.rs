use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindow, IsWindowVisible, SendMessageW};

fn window(size: (i32, i32)) -> (Window, Arc<AtomicUsize>) {
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    let waker: Waker = Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    (
        Window::new("Venturi test", size, true, waker).unwrap(),
        wakes,
    )
}

fn client_size(window: &Window) -> (i32, i32) {
    let mut rect = RECT::default();
    unsafe { GetClientRect(window.hwnd, &mut rect) };
    (rect.right, rect.bottom)
}

#[test]
fn the_plugin_gets_a_client_area_of_the_size_it_asked_for() {
    let (mut window, _) = window((640, 360));
    assert_eq!(client_size(&window), (640, 360));
    assert_eq!(window.idle(), None);
}

#[test]
fn a_resize_by_the_plugin_is_not_reported_back_and_one_by_the_user_is() {
    let (mut window, wakes) = window((640, 360));
    window.resizer()(800, 500);
    assert_eq!(client_size(&window), (800, 500));
    assert_eq!(window.idle(), None);

    let before = wakes.load(Ordering::SeqCst);
    set_client_size(window.hwnd, (700, 400));
    assert!(wakes.load(Ordering::SeqCst) > before);
    assert_eq!(window.idle(), Some((700, 400)));
    assert_eq!(window.idle(), None);
}

#[test]
fn closing_hides_the_window_and_leaves_it_to_drop() {
    let (window, wakes) = window((320, 200));
    let hwnd = window.hwnd;
    assert!(window.is_open());
    let before = wakes.load(Ordering::SeqCst);
    unsafe { SendMessageW(hwnd, WM_CLOSE, 0, 0) };
    assert!(!window.is_open());
    assert_eq!(wakes.load(Ordering::SeqCst), before + 1);
    assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
    assert_ne!(unsafe { IsWindow(hwnd) }, 0);
    drop(window);
    assert_eq!(unsafe { IsWindow(hwnd) }, 0);
}
