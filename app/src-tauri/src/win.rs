//! Talking to Windows itself: the windows another process owns, and a box
//! for what has to be said before there is a window of our own.
//!
//! Two features need this and they need the same half of it: flashing the
//! engine's taskbar entry when a game starts, and putting the engine's window
//! back in front when the overlay gets out of the way. The enumeration is the
//! part that is easy to get subtly wrong — the callback contract, the pid
//! comparison, the visibility filter — so it lives once.

#![cfg(windows)]

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{HWND, LPARAM, TRUE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
	EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
	WM_CLOSE,
};
use windows_sys::core::BOOL;

struct Hunt {
	wanted: u32,
	found: Vec<HWND>,
}

unsafe extern "system" fn visit(window: HWND, state: LPARAM) -> BOOL {
	// SAFETY: `state` is the `&mut Hunt` handed to `EnumWindows` below, which
	// outlives the enumeration — it is synchronous.
	let hunt = unsafe { &mut *(state as *mut Hunt) };

	let mut owner = 0_u32;
	// SAFETY: `window` comes from the enumeration and `owner` is ours.
	unsafe { GetWindowThreadProcessId(window, &mut owner) };
	// SAFETY: a window handle from the enumeration.
	if owner == hunt.wanted && unsafe { IsWindowVisible(window) } != 0 {
		hunt.found.push(window);
	}
	// Keep going: a process may own several, and the first is not always the
	// one anybody means.
	TRUE
}

/// Every visible top-level window belonging to `pid`, in z-order.
///
/// Empty is an ordinary answer, not a failure: a game that is still loading
/// has no window yet, and one that has exited has none any more.
pub fn visible_windows_of(pid: u32) -> Vec<HWND> {
	let mut hunt = Hunt {
		wanted: pid,
		found: Vec::new(),
	};
	// SAFETY: `visit` matches the expected signature and `hunt` outlives this
	// synchronous call.
	unsafe {
		EnumWindows(Some(visit), &raw mut hunt as *mut c_void as LPARAM);
	}
	hunt.found
}

/// Asks `pid` to close its windows, as their close buttons do. `false` when
/// it has none to ask.
pub fn ask_to_close(pid: u32) -> bool {
	visible_windows_of(pid)
		.into_iter()
		// Every window is asked, so no short-circuit.
		.fold(false, |asked, window| {
			// SAFETY: any handle is accepted; a dead one is refused.
			let posted = unsafe { PostMessageW(window, WM_CLOSE, 0, 0) } != 0;
			asked | posted
		})
}

/// The monitor `window` is on, as a handle two windows on the same one share.
///
/// `None` for a window on no monitor: one minimized, which sits at
/// (-32000, -32000), or one dragged off every screen.
pub fn monitor_of(window: HWND) -> Option<isize> {
	use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow};

	// SAFETY: any handle is accepted; a dead one answers null like an
	// off-screen one.
	let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONULL) };
	(!monitor.is_null()).then_some(monitor as isize)
}

/// A monitor's rectangle, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
	pub left: i32,
	pub top: i32,
	pub width: u32,
	pub height: u32,
}

/// The rectangle of a monitor named by [`monitor_of`]. `None` for a handle
/// the OS no longer knows, which is a monitor unplugged since.
pub fn monitor_rect(monitor: isize) -> Option<Rect> {
	use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};

	let mut info = MONITORINFO {
		cbSize: size_of::<MONITORINFO>() as u32,
		..Default::default()
	};
	// SAFETY: `info` is sized as the call requires and outlives it; a dead
	// handle answers zero rather than writing anything.
	if unsafe { GetMonitorInfoW(monitor as _, &mut info) } == 0 {
		return None;
	}
	let area = info.rcMonitor;
	Some(Rect {
		left: area.left,
		top: area.top,
		width: (area.right - area.left).max(0) as u32,
		height: (area.bottom - area.top).max(0) as u32,
	})
}

/// Whether the window in front belongs to `pid`.
pub fn owns_foreground(pid: u32) -> bool {
	let mut owner = 0_u32;
	// SAFETY: both calls accept a null window, which leaves `owner` at 0 and
	// so matches no process we spawned.
	unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut owner) };
	owner == pid
}

/// Puts `window` directly under `above` in the z-order, whichever process owns
/// that one. Nothing else about either changes, and who has the keyboard least
/// of all: that stays with whoever has it. Whether it took.
pub fn place_behind(window: HWND, above: HWND) -> bool {
	use windows_sys::Win32::UI::WindowsAndMessaging::{
		SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
	};

	// SAFETY: any handle is accepted; a dead one answers zero.
	unsafe {
		SetWindowPos(
			window,
			above,
			0,
			0,
			0,
			0,
			SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
		) != 0
	}
}

/// Tells the compositor to draw `window`, a window of this process, or not.
/// Everything else goes on as usual, and unlike the layered style this is not
/// something a change of the window's styles can undo. Whether it took: a
/// session without a compositor does not.
pub fn cloak(window: HWND, cloaked: bool) -> bool {
	use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};

	let cloaked = BOOL::from(cloaked);
	// SAFETY: `cloaked` is the size given and outlives the call; a dead handle
	// answers an error.
	unsafe {
		DwmSetWindowAttribute(
			window,
			DWMWA_CLOAK as u32,
			(&raw const cloaked).cast(),
			size_of::<BOOL>() as u32,
		) >= 0
	}
}

/// `window`'s rectangle, frame included, in physical pixels.
pub fn window_rect(window: HWND) -> Option<Rect> {
	use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

	let mut area = windows_sys::Win32::Foundation::RECT::default();
	// SAFETY: `area` outlives the call; a dead handle answers zero.
	if unsafe { GetWindowRect(window, &mut area) } == 0 {
		return None;
	}
	Some(Rect {
		left: area.left,
		top: area.top,
		width: (area.right - area.left).max(0) as u32,
		height: (area.bottom - area.top).max(0) as u32,
	})
}

/// The rectangle `window` has when it is neither maximized nor minimized,
/// frame included. For [`set_normal_rect`]: Windows counts it from the work
/// area, not the monitor.
pub fn normal_rect(window: HWND) -> Option<Rect> {
	let area = placement(window)?.rcNormalPosition;
	Some(Rect {
		left: area.left,
		top: area.top,
		width: (area.right - area.left).max(0) as u32,
		height: (area.bottom - area.top).max(0) as u32,
	})
}

/// Gives `window` its [`normal_rect`] and shows it in it, or maximized on the
/// monitor it is on, in one step: it is never seen, or laid out, in a shape in
/// between. Activates it. Whether it took.
pub fn set_normal_rect(window: HWND, area: Rect, maximized: bool) -> bool {
	use windows_sys::Win32::UI::WindowsAndMessaging::{
		SW_SHOWMAXIMIZED, SW_SHOWNORMAL, SetWindowPlacement, ShowWindow,
	};

	if maximized {
		// First by itself: a placement on a window not maximized yet moves it
		// to its normal rectangle on the way.
		// SAFETY: any handle is accepted; a dead one answers zero.
		unsafe { ShowWindow(window, SW_SHOWMAXIMIZED) };
	}
	let Some(mut placement) = placement(window) else {
		return false;
	};
	placement.flags = 0;
	placement.showCmd = if maximized {
		SW_SHOWMAXIMIZED
	} else {
		SW_SHOWNORMAL
	} as u32;
	placement.rcNormalPosition = windows_sys::Win32::Foundation::RECT {
		left: area.left,
		top: area.top,
		right: area.left + area.width as i32,
		bottom: area.top + area.height as i32,
	};
	// SAFETY: `placement` carries its size and outlives the call; a dead
	// handle answers zero.
	unsafe { SetWindowPlacement(window, &placement) != 0 }
}

fn placement(window: HWND) -> Option<windows_sys::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT> {
	use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, WINDOWPLACEMENT};

	let mut placement = WINDOWPLACEMENT {
		length: size_of::<WINDOWPLACEMENT>() as u32,
		..Default::default()
	};
	// SAFETY: `placement` is sized as the call requires and outlives it; a
	// dead handle answers zero.
	(unsafe { GetWindowPlacement(window, &mut placement) } != 0).then_some(placement)
}

/// Whether `window`, another process's, has a thin frame (`WS_BORDER`).
pub fn has_thin_frame(window: HWND) -> bool {
	use windows_sys::Win32::UI::WindowsAndMessaging::{GWL_STYLE, GetWindowLongPtrW, WS_BORDER};

	// SAFETY: any handle is accepted; a dead one answers zero.
	unsafe { GetWindowLongPtrW(window, GWL_STYLE) as u32 & WS_BORDER != 0 }
}

/// Gives `window`, another process's, a thin frame and sets its rectangle,
/// frame included, to `area`. Who has the keyboard does not change. Whether
/// it took.
pub fn frame_over(window: HWND, area: Rect) -> bool {
	use windows_sys::Win32::UI::WindowsAndMessaging::{
		GWL_STYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
		SetWindowLongPtrW, SetWindowPos, WS_BORDER,
	};

	// SAFETY: plain style bits and a rectangle on a handle from the
	// enumeration; a dead one answers zero.
	unsafe {
		let style = GetWindowLongPtrW(window, GWL_STYLE);
		SetWindowLongPtrW(window, GWL_STYLE, style | WS_BORDER as isize);
		SetWindowPos(
			window,
			std::ptr::null_mut(),
			area.left,
			area.top,
			area.width as i32,
			area.height as i32,
			SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
		) != 0
	}
}

/// The colour Windows draws every thin window frame in, `0x00BBGGRR`.
pub fn frame_colour() -> u32 {
	use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOWFRAME, GetSysColor};

	// SAFETY: takes a colour index and touches no memory.
	unsafe { GetSysColor(COLOR_WINDOWFRAME) }
}

/// Sets [`frame_colour`] for the whole desktop until sign-out; nothing is
/// written to the registry.
pub fn set_frame_colour(colour: u32) {
	use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOWFRAME, SetSysColors};

	let index = COLOR_WINDOWFRAME;
	// SAFETY: one index and one colour, both outliving the call.
	unsafe { SetSysColors(1, &index, &colour) };
}

/// The [`frame_colour`] Windows keeps for the next sign-in, which
/// [`set_frame_colour`] does not touch. `None` where it keeps none.
pub fn saved_frame_colour() -> Option<u32> {
	use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};

	let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
	let (key, name) = (wide(r"Control Panel\Colors"), wide("WindowFrame"));
	let mut text = [0_u16; 32];
	let mut size = size_of_val(&text) as u32;
	// SAFETY: both names are NUL-terminated and outlive the call, and `text`
	// holds the `size` bytes the call may write, NUL included.
	let read = unsafe {
		RegGetValueW(
			HKEY_CURRENT_USER,
			key.as_ptr(),
			name.as_ptr(),
			RRF_RT_REG_SZ,
			std::ptr::null_mut(),
			text.as_mut_ptr().cast(),
			&mut size,
		)
	};
	if read != 0 {
		return None;
	}
	let end = text
		.iter()
		.position(|&unit| unit == 0)
		.unwrap_or(text.len());
	colour_of(&String::from_utf16_lossy(&text[..end]))
}

/// A colour as the registry writes it, `"R G B"`, as [`frame_colour`] gives
/// it: `0x00BBGGRR`.
fn colour_of(text: &str) -> Option<u32> {
	let parts: Vec<u8> = text
		.split_whitespace()
		.map(str::parse)
		.collect::<Result<_, _>>()
		.ok()?;
	let &[red, green, blue] = parts.as_slice() else {
		return None;
	};
	Some(u32::from(red) | (u32::from(green) << 8) | (u32::from(blue) << 16))
}

/// A modal error box with nothing behind it.
pub fn alert(title: &str, message: &str) {
	use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

	let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
	let (title, message) = (wide(title), wide(message));
	// SAFETY: both strings are NUL-terminated and outlive the call, which
	// blocks until the box is dismissed; a null owner window is accepted.
	unsafe {
		MessageBoxW(
			std::ptr::null_mut(),
			message.as_ptr(),
			title.as_ptr(),
			MB_OK | MB_ICONERROR,
		)
	};
}

#[cfg(test)]
mod tests {
	use std::cell::RefCell;
	use std::os::windows::io::AsRawHandle;
	use std::ptr::{null, null_mut};

	use windows_sys::Win32::Foundation::{GENERIC_ALL, LRESULT, WAIT_OBJECT_0, WPARAM};
	use windows_sys::Win32::Graphics::Dwm::{
		DWM_CLOAKED_APP, DWMWA_CLOAKED, DwmGetWindowAttribute,
	};
	use windows_sys::Win32::System::StationsAndDesktops::{CreateDesktopW, SetThreadDesktop};
	use windows_sys::Win32::System::Threading::WaitForSingleObject;
	use windows_sys::Win32::UI::Input::Ime::{ImmDisableIME, ImmGetDefaultIMEWnd};
	use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, SetActiveWindow};
	use windows_sys::Win32::UI::WindowsAndMessaging::{
		CreateWindowExW, DefWindowProcW, GW_HWNDNEXT, GWL_EXSTYLE, GWLP_WNDPROC, GetWindow,
		GetWindowLongPtrW, IsZoomed, MSG, PM_REMOVE, PeekMessageW, SW_MAXIMIZE, SW_RESTORE,
		SW_SHOWNORMAL, SetWindowLongPtrW, ShowWindow, WM_SIZE, WS_OVERLAPPEDWINDOW,
	};

	use super::*;

	fn wide(text: &str) -> Vec<u16> {
		text.encode_utf16().chain(Some(0)).collect()
	}

	/// How long a test on its own desktop may take, its thread's exit included.
	/// They take milliseconds.
	const PRIVATE_DESKTOP_LIMIT_MS: u32 = 30_000;

	/// Runs `test` on a thread of its own, on a Windows desktop of its own:
	/// windows made there can be shown, maximized and activated with nothing
	/// happening on the screen anyone is using.
	///
	/// The thread has no input method. A first window otherwise brings the
	/// system's text services along, whose teardown can hang the thread's exit
	/// with a core spinning, and with it `cargo test` and the pre-push hook.
	/// The wait is bounded too, so whatever else hangs fails the test instead.
	fn on_a_private_desktop(name: &str, test: impl FnOnce() + Send + 'static) {
		let name = wide(&format!("modlobby-test-{}-{name}", std::process::id()));
		let thread = std::thread::spawn(move || {
			// SAFETY: 0 names this thread, which has no window yet: the call
			// only counts before the first. The name is NUL-terminated and
			// outlives the call; the nulls ask for the defaults. A thread that
			// owns no window yet may change desktop. The desktop goes with the
			// process.
			unsafe {
				assert_ne!(ImmDisableIME(0), 0, "no input method on this thread");
				let desktop = CreateDesktopW(name.as_ptr(), null(), null(), 0, GENERIC_ALL, null());
				assert!(!desktop.is_null(), "a desktop of our own");
				assert_ne!(SetThreadDesktop(desktop), 0, "and this thread on it");
			}
			test();
		});
		// SAFETY: the handle is the thread's own and lives as long as `thread`.
		let ended =
			unsafe { WaitForSingleObject(thread.as_raw_handle(), PRIVATE_DESKTOP_LIMIT_MS) };
		assert_eq!(
			ended, WAIT_OBJECT_0,
			"the test on its own desktop, and its thread's exit, within {PRIVATE_DESKTOP_LIMIT_MS} ms"
		);
		thread.join().expect("the test on its own desktop");
	}

	fn a_window() -> HWND {
		let (class, title) = (wide("STATIC"), wide("modlobby test"));
		// SAFETY: both strings are NUL-terminated and outlive the call, and
		// `STATIC` is a class the system has registered.
		let window = unsafe {
			CreateWindowExW(
				0,
				class.as_ptr(),
				title.as_ptr(),
				WS_OVERLAPPEDWINDOW,
				0,
				0,
				400,
				300,
				null_mut(),
				null_mut(),
				null_mut(),
				null(),
			)
		};
		assert!(!window.is_null(), "a window to test with");
		// SAFETY: a live window of this thread.
		assert!(
			unsafe { ImmGetDefaultIMEWnd(window) }.is_null(),
			"no input method came along, see `on_a_private_desktop`"
		);
		window
	}

	/// The next window down that can be seen. Hidden windows, such as the
	/// helpers an input method brings along outside these tests, can sit
	/// between a window and anything it is placed under.
	fn next_seen_below(window: HWND) -> HWND {
		let mut below = window;
		loop {
			// SAFETY: a live window from this thread, or one the system lists.
			below = unsafe { GetWindow(below, GW_HWNDNEXT) };
			if below.is_null() || unsafe { IsWindowVisible(below) } != 0 {
				return below;
			}
		}
	}

	fn cloaked(window: HWND) -> bool {
		let mut how = 0_u32;
		// SAFETY: `how` is the size asked for and outlives the call.
		let answered = unsafe {
			DwmGetWindowAttribute(
				window,
				DWMWA_CLOAKED as u32,
				(&raw mut how).cast(),
				size_of::<u32>() as u32,
			)
		};
		assert!(answered >= 0, "the compositor answers: {answered:#x}");
		how & DWM_CLOAKED_APP != 0
	}

	/// The registry writes red first; Windows takes the bytes the other way
	/// round, which a grey never shows.
	#[test]
	fn a_saved_colour_is_read_in_the_order_windows_takes_it() {
		assert_eq!(colour_of("100 100 100"), Some(0x64_64_64));
		assert_eq!(colour_of("255 0 0"), Some(0x00_00_ff));
		assert_eq!(colour_of("1 2"), None);
		assert_eq!(colour_of("grey"), None);
	}

	#[test]
	fn a_process_is_asked_to_close_once_it_has_a_window_to_see() {
		on_a_private_desktop("close", || {
			let window = a_window();
			assert!(!ask_to_close(std::process::id()), "still loading");

			// SAFETY: a live window of this thread, and a message of ours.
			unsafe {
				ShowWindow(window, SW_SHOWNORMAL);
				assert!(ask_to_close(std::process::id()));
				let mut message: MSG = std::mem::zeroed();
				let heard = PeekMessageW(&raw mut message, window, WM_CLOSE, WM_CLOSE, PM_REMOVE);
				assert_ne!(heard, 0, "the close reached the window");
			}
		});
	}

	#[test]
	fn a_window_placed_behind_another_is_directly_under_it_and_stays_active() {
		on_a_private_desktop("behind", || {
			let bottom = a_window();
			let middle = a_window();
			let top = a_window();
			// SAFETY: live windows of this thread.
			unsafe {
				ShowWindow(bottom, SW_SHOWNORMAL);
				ShowWindow(middle, SW_SHOWNORMAL);
				ShowWindow(top, SW_SHOWNORMAL);
				SetActiveWindow(top);
			}

			assert!(place_behind(top, bottom));

			// SAFETY: as above.
			unsafe {
				assert_eq!(next_seen_below(bottom), top, "right under it");
				assert_eq!(
					GetActiveWindow(),
					top,
					"who has the keyboard is a separate step"
				);
			}
		});
	}

	/// What the surface leans on. The toolkit restores and maximizes a window
	/// on its way behind a game, both of which bring it to the front, and then
	/// rewrites its extended style, which takes the layered bit an alpha veil
	/// needs. A cloak has to hold through all of it.
	#[test]
	fn a_cloak_holds_through_a_maximize_a_restore_and_a_style_rewrite() {
		on_a_private_desktop("cloak", || {
			let window = a_window();
			// SAFETY: a live window of this thread.
			unsafe { ShowWindow(window, SW_SHOWNORMAL) };
			assert!(!cloaked(window));

			assert!(cloak(window, true), "the compositor takes the request");
			assert!(cloaked(window));

			// SAFETY: as above; the style goes back as it was read.
			unsafe {
				ShowWindow(window, SW_MAXIMIZE);
				assert_ne!(IsZoomed(window), 0, "really maximized");
				assert!(cloaked(window), "through a maximize");

				ShowWindow(window, SW_RESTORE);
				assert_eq!(IsZoomed(window), 0, "really restored");
				assert!(cloaked(window), "through a restore");

				let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
				SetWindowLongPtrW(window, GWL_EXSTYLE, style);
				assert!(cloaked(window), "through a style rewrite");
			}

			assert!(cloak(window, false));
			assert!(!cloaked(window));
		});
	}

	thread_local! {
		/// The insides given to a window whose procedure is [`note_sizes`].
		static SIZES: RefCell<Vec<(isize, isize)>> = const { RefCell::new(Vec::new()) };
	}

	unsafe extern "system" fn note_sizes(
		window: HWND,
		message: u32,
		wparam: WPARAM,
		lparam: LPARAM,
	) -> LRESULT {
		if message == WM_SIZE {
			let size = (lparam & 0xffff, (lparam >> 16) & 0xffff);
			SIZES.with_borrow_mut(|sizes| sizes.push(size));
		}
		// SAFETY: the message as it came.
		unsafe { DefWindowProcW(window, message, wparam, lparam) }
	}

	/// Each size is one more the whole page is laid out and drawn for.
	#[test]
	fn a_window_leaves_and_reenters_maximized_in_one_size_each() {
		on_a_private_desktop("one-size", || {
			let window = a_window();
			// SAFETY: a live window of this thread, and a procedure that hands
			// on every message.
			unsafe {
				SetWindowLongPtrW(window, GWLP_WNDPROC, note_sizes as *const () as isize);
				ShowWindow(window, SW_SHOWNORMAL);
				ShowWindow(window, SW_MAXIMIZE);
			}
			let normal = normal_rect(window).expect("a normal rectangle");
			assert_eq!((normal.width, normal.height), (400, 300));
			let whole = monitor_of(window)
				.and_then(monitor_rect)
				.expect("a monitor");

			SIZES.take();
			assert!(set_normal_rect(window, whole, false));
			// SAFETY: as above, and below.
			assert_eq!(unsafe { IsZoomed(window) }, 0, "out of maximized");
			let now = window_rect(window).expect("a rectangle");
			assert_eq!((now.width, now.height), (whole.width, whole.height));
			assert_eq!(SIZES.take().len(), 1, "straight to the whole monitor");

			assert!(set_normal_rect(window, normal, true));
			assert_ne!(unsafe { IsZoomed(window) }, 0, "maximized again");
			assert_eq!(
				normal_rect(window),
				Some(normal),
				"and back to where it was"
			);
			assert_eq!(SIZES.take().len(), 1, "straight to maximized");
		});
	}
}
