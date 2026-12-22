//! The main window, told to change shape.
//!
//! There is one window and it morphs. A second window is not an option: the
//! runtime keeps exactly one UI transport (`Command::Subscribe` replaces it),
//! so an overlay window would take the stream from the lobby behind it.
//!
//! Overlay shape is borderless, always-on-top and covering the monitor —
//! deliberately not `set_fullscreen(true)`, which asks the OS for its own
//! fullscreen treatment and then fights the game for it.
//!
//! Back in the game the window is an ordinary one again, directly behind the
//! game. It is never hidden there and it stays on the taskbar: that way back
//! needs nothing from the game or the hotkey, for when those stop answering,
//! and it is what keeps a second lobby from being started to get one.
//!
//! Both reshapes run cloaked. The toolkit's restore and maximize activate a
//! window and bring it to the front, which would put the lobby over the game
//! in the wrong shape for a moment, and each of its flag changes rewrites the
//! extended style an alpha veil depends on. The compositor's cloak is out of
//! reach of all of that.

use std::sync::Mutex;

use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

use super::seams::{ScreenId, WindowId, WindowSurface};

/// What the window looked like before it became an overlay.
#[derive(Debug, Clone, Copy)]
struct Restore {
	position: PhysicalPosition<i32>,
	/// For [`TauriSurface::leave`] to give back. A maximized window's is what
	/// [`out_of_maximized`] answered.
	size: PhysicalSize<u32>,
	decorated: bool,
	maximized: bool,
	/// The origin of the monitor `position` was on, so the same place can
	/// be found on another; see [`TauriSurface::place_back`].
	before: Option<PhysicalPosition<i32>>,
	/// The origin of the monitor the overlay was last fitted to. The window
	/// on any other has been moved by hand since.
	fitted: Option<PhysicalPosition<i32>>,
}

/// A monitor's origin and extent, in physical pixels.
type Area = (PhysicalPosition<i32>, PhysicalSize<u32>);

pub struct TauriSurface {
	window: WebviewWindow,
	/// Held in memory only. Overlay geometry is never persisted, so a crash
	/// mid-overlay cannot leave a decorationless always-on-top window behind
	/// on the next start.
	restore: Mutex<Option<Restore>>,
}

/// The alpha of a veiled window: nothing to the eye, and not 0, which leaves
/// Windows free not to draw the window. The veil waits for the page to be
/// drawn, so that would be for good.
const VEILED: u8 = 1;

impl TauriSurface {
	pub fn new(window: WebviewWindow) -> Self {
		Self {
			window,
			restore: Mutex::new(None),
		}
	}

	fn enter(&self, on: Option<ScreenId>) {
		// Unminimized before anything is read or set. A minimized window
		// reports itself unmaximized, sits at (-32000, -32000) with no size, and
		// takes none of the geometry below: the later `show` restores it to
		// whatever it was minimized from. From maximized that is a borderless
		// maximized window, which the toolkit holds to the work area — the
		// overlay stops at the taskbar's edge with raw game under it.
		let _ = self.window.unminimize();
		// A maximized window's rectangle hangs past every edge of the monitor,
		// and given back as an ordinary window it stays there: the page clipped
		// on the right, and saved that way by the window-state plugin for every
		// start after. What it goes back to is remembered instead, and the flag.
		let maximized = self.window.is_maximized().unwrap_or(false);
		let (position, size) = if maximized {
			out_of_maximized(&self.window)
		} else {
			// Inner, because that is what `set_size` takes: an outer size given
			// back grows the window by its invisible frame on every round trip.
			(
				self.window.outer_position().unwrap_or_default(),
				self.window.inner_size().unwrap_or_default(),
			)
		};
		let remembered = Restore {
			position,
			size,
			decorated: self.window.is_decorated().unwrap_or(true),
			maximized,
			before: self.own_monitor().map(|(origin, _)| origin),
			fitted: None,
		};
		// Kept from the first entry only: entered again while still in this
		// shape, the window would remember the overlay as what to go back to.
		self.restore
			.lock()
			.expect("overlay geometry")
			.get_or_insert(remembered);

		let _ = self.window.set_decorations(false);
		// Not something to maximize: the nav drags the overlay as it drags
		// any window, and a double-click there would otherwise shrink the
		// overlay to the work area, with the taskbar showing under the game.
		let _ = self.window.set_maximizable(false);
		// Nor something to resize. The window stays the whole monitor, and what
		// a person takes for the window is the card drawn inside it, whose
		// edges the page moves (`CardGrips`); a frameless window left resizable
		// grabs at the edges of the screen instead.
		resizable(&self.window, false);
		// The shadow has to go with the decorations. On Windows an undecorated
		// window with a shadow keeps an invisible frame roughly 8px wide, so a
		// window told to sit at the monitor's corner actually lands shifted
		// right and down — which showed as a thin strip of raw, undimmed game
		// along the left edge of the overlay. Positioning happens after this,
		// so the coordinates land where they say.
		let _ = self.window.set_shadow(false);
		let _ = self.window.set_always_on_top(true);

		// The game's monitor where it is known, else the one the window is
		// on. Not the same thing: the launcher pins the engine to the primary
		// monitor, wherever the lobby was, and a lobby raised from minimized
		// is on no monitor at all until it is shown.
		let Some((origin, size)) = monitor_area(on).or_else(|| self.own_monitor()) else {
			return;
		};
		// The styles are all on by now, so the page is laid out once, for this.
		if maximized {
			place(&self.window, origin, size, false);
		}
		let _ = self.window.set_position(origin);
		let _ = self.window.set_size(size);
		if let Some(restore) = self.restore.lock().expect("overlay geometry").as_mut() {
			restore.fitted = Some(origin);
		}
	}

	fn leave(&self) {
		let remembered = self.restore.lock().expect("overlay geometry").take();
		// Minimized from the taskbar while over the game, it takes none of the
		// geometry below.
		let _ = self.window.unminimize();
		let _ = self.window.set_always_on_top(false);
		let _ = self.window.set_maximizable(true);
		resizable(&self.window, true);
		let maximized = remembered.filter(|remembered| remembered.maximized);
		// Before the shadow, whose frame would have the page laid out once more
		// on the way.
		if let Some(remembered) = maximized {
			let back = self.place_back(&remembered);
			place(&self.window, back, remembered.size, true);
		}
		// Back on, unconditionally: a decorated window ignores it, and every
		// ordinary window wants its shadow.
		let _ = self.window.set_shadow(true);

		// Nothing recorded means nothing was changed: the window is frameless
		// by design, so there is no frame to give back.
		let Some(remembered) = remembered else {
			return;
		};
		let _ = self.window.set_decorations(remembered.decorated);
		if !remembered.maximized {
			let _ = self.window.set_position(self.place_back(&remembered));
			let _ = self.window.set_size(remembered.size);
		}
	}

	/// Where the window goes back to: where it was, unless it has been moved
	/// to another monitor since it was fitted over the game -- by hand, with
	/// Win+Shift+Arrow -- in which case the same place on that monitor, kept
	/// inside it. A window somebody moved is a window they wanted there.
	fn place_back(&self, remembered: &Restore) -> PhysicalPosition<i32> {
		let (Some((origin, extent)), Some(before), Some(fitted)) =
			(self.own_monitor(), remembered.before, remembered.fitted)
		else {
			return remembered.position;
		};
		if origin == fitted {
			return remembered.position;
		}
		let room = |span: u32, size: u32| span.saturating_sub(size) as i32;
		PhysicalPosition::new(
			origin.x
				+ (remembered.position.x - before.x)
					.clamp(0, room(extent.width, remembered.size.width)),
			origin.y
				+ (remembered.position.y - before.y)
					.clamp(0, room(extent.height, remembered.size.height)),
		)
	}

	/// The monitor holding most of the window, as the toolkit has it.
	fn own_monitor(&self) -> Option<Area> {
		let monitor = self.window.current_monitor().ok().flatten()?;
		Some((*monitor.position(), *monitor.size()))
	}

	/// What the window is now, as the toolkit believes it and as the OS has
	/// it. The two can disagree: the toolkit keeps its own copy of the flags
	/// and skips a change it thinks is already made, so a shape that went
	/// wrong is only visible with both side by side.
	fn log_shape(&self, over: bool) {
		let believed = (
			self.window.is_decorated().ok(),
			self.window.is_always_on_top().ok(),
			self.window.is_visible().ok(),
		);
		let (style, ex_style) = self.os_styles();
		tracing::info!(
			over,
			decorated = ?believed.0,
			on_top = ?believed.1,
			visible = ?believed.2,
			style = format_args!("{style:#x}"),
			ex_style = format_args!("{ex_style:#x}"),
			"overlay: window shaped"
		);
	}

	/// `GWL_STYLE` and `GWL_EXSTYLE` straight from the window, so the log can
	/// say what the OS has rather than what was asked for.
	#[cfg(windows)]
	fn os_styles(&self) -> (isize, isize) {
		use windows_sys::Win32::UI::WindowsAndMessaging::{
			GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW,
		};
		let Ok(hwnd) = self.window.hwnd() else {
			return (0, 0);
		};
		// SAFETY: a live handle to our own window.
		unsafe {
			(
				GetWindowLongPtrW(hwnd.0 as _, GWL_STYLE),
				GetWindowLongPtrW(hwnd.0 as _, GWL_EXSTYLE),
			)
		}
	}

	#[cfg(not(windows))]
	fn os_styles(&self) -> (isize, isize) {
		(0, 0)
	}

	/// The shape is on, or off; the page is told either way. It dresses
	/// differently over a game — a centred card on a see-through scrim, Esc
	/// and click-outside to leave. A webview that reloads mid-overlay asks
	/// `overlay_active` instead.
	fn dressed(&self, over: bool) {
		self.log_shape(over);
		let _ = self.window.emit("overlay", over);
	}

	/// The monitor the window is on, by the handle the game's window is
	/// looked up by too, so the two compare. A minimized window is on none.
	#[cfg(windows)]
	fn monitor(&self) -> Option<ScreenId> {
		let hwnd = self.window.hwnd().ok()?;
		crate::win::monitor_of(hwnd.0 as _).map(ScreenId)
	}

	/// Elsewhere the game's monitor cannot be found at all, so there is
	/// nothing for ours to be compared with.
	#[cfg(not(windows))]
	fn monitor(&self) -> Option<ScreenId> {
		None
	}
}

/// A window's alpha, through the layered-window style.
///
/// The toolkit has no opacity call, and it rewrites `GWL_EXSTYLE` from its
/// own cache whenever a flag changes, so the layered bit is put on after
/// `show()` and taken off again once the window is opaque -- the toolkit
/// never learns it was there, and it never has a chance to clear it early.
#[cfg(windows)]
fn set_alpha(window: &WebviewWindow, alpha: u8) {
	use windows_sys::Win32::UI::WindowsAndMessaging::{
		GWL_EXSTYLE, GetWindowLongPtrW, LWA_ALPHA, SetLayeredWindowAttributes, SetWindowLongPtrW,
		WS_EX_LAYERED,
	};
	let Ok(hwnd) = window.hwnd() else {
		return;
	};
	let hwnd = hwnd.0 as _;
	let layered = WS_EX_LAYERED as isize;
	// SAFETY: a live handle to our own window; plain style bits.
	unsafe {
		let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
		SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | layered);
		SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
		if alpha == u8::MAX {
			SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !layered);
		}
	}
}

#[cfg(not(windows))]
fn set_alpha(_window: &WebviewWindow, _alpha: u8) {}

/// Whether the window's own edges resize it.
#[cfg(windows)]
fn resizable(window: &WebviewWindow, on: bool) {
	let _ = window.set_resizable(on);
}

/// Elsewhere it keeps them. GTK pins a window that may not be resized to its
/// minimum size, which would shrink the overlay into a corner of the game,
/// and macOS is untried.
#[cfg(not(windows))]
fn resizable(_window: &WebviewWindow, _on: bool) {}

/// Where a maximized window goes when it is no longer, for [`place`] to give
/// back. It stays maximized until [`place`] takes it out.
#[cfg(windows)]
fn out_of_maximized(window: &WebviewWindow) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
	let normal = window
		.hwnd()
		.ok()
		.and_then(|hwnd| crate::win::normal_rect(hwnd.0 as _));
	let Some(area) = normal else {
		return Default::default();
	};
	(
		PhysicalPosition::new(area.left, area.top),
		PhysicalSize::new(area.width, area.height),
	)
}

/// Elsewhere only a window no longer maximized says where it is.
#[cfg(not(windows))]
fn out_of_maximized(window: &WebviewWindow) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
	let _ = window.unmaximize();
	(
		window.outer_position().unwrap_or_default(),
		window.inner_size().unwrap_or_default(),
	)
}

/// In or out of maximized, straight to or from the rectangle named. One step
/// where the platform has one: each shape in between is one more for the page
/// to be laid out and drawn in, with the whole lobby in it.
#[cfg(windows)]
fn place(
	window: &WebviewWindow,
	origin: PhysicalPosition<i32>,
	size: PhysicalSize<u32>,
	maximized: bool,
) {
	let area = crate::win::Rect {
		left: origin.x,
		top: origin.y,
		width: size.width,
		height: size.height,
	};
	// Queued behind the toolkit's own messages, as in `enter_overlay`.
	let target = window.clone();
	let _ = window.run_on_main_thread(move || {
		if let Ok(hwnd) = target.hwnd() {
			crate::win::set_normal_rect(hwnd.0 as _, area, maximized);
		}
	});
}

#[cfg(not(windows))]
fn place(
	window: &WebviewWindow,
	origin: PhysicalPosition<i32>,
	size: PhysicalSize<u32>,
	maximized: bool,
) {
	let _ = window.set_position(origin);
	let _ = window.set_size(size);
	if maximized {
		let _ = window.maximize();
	}
}

/// Whether the compositor draws the window. See the module doc.
#[cfg(windows)]
fn cloak(window: &WebviewWindow, cloaked: bool) {
	let Ok(hwnd) = window.hwnd() else {
		return;
	};
	if !crate::win::cloak(hwnd.0 as _, cloaked) {
		tracing::warn!(cloaked, "overlay: the compositor refused the cloak");
	}
}

#[cfg(not(windows))]
fn cloak(_window: &WebviewWindow, _cloaked: bool) {}

/// The window is about to be reshaped on its way out of the game's way.
#[cfg(windows)]
fn out_of_sight(window: &WebviewWindow) {
	cloak(window, true);
}

/// Nothing here can order a window against another process's, so nothing but
/// hiding keeps it from covering the game, and Wayland has no unminimize.
#[cfg(not(windows))]
fn out_of_sight(window: &WebviewWindow) {
	let _ = window.hide();
}

/// Reshaped, and now put where it waits: directly behind the game, or, with no
/// game's window to go behind, minimized, for the OS to say who is next. It
/// stays on the taskbar either way.
///
/// The last thing done to the window. The toolkit maximizes a maximized window
/// again on any flag change, which brings it back to the front.
#[cfg(windows)]
fn out_of_the_way(window: &WebviewWindow, behind: Option<WindowId>) {
	let placed = behind.is_some_and(|game| {
		window
			.hwnd()
			.is_ok_and(|hwnd| crate::win::place_behind(hwnd.0 as _, game.0 as _))
	});
	if !placed {
		let _ = window.minimize();
	}
	cloak(window, false);
}

#[cfg(not(windows))]
fn out_of_the_way(_window: &WebviewWindow, _behind: Option<WindowId>) {}

/// The extent of a monitor named by the game's window, where the platform
/// can say.
#[cfg(windows)]
fn monitor_area(screen: Option<ScreenId>) -> Option<Area> {
	let area = crate::win::monitor_rect(screen?.0)?;
	Some((
		PhysicalPosition::new(area.left, area.top),
		PhysicalSize::new(area.width, area.height),
	))
}

#[cfg(not(windows))]
fn monitor_area(_screen: Option<ScreenId>) -> Option<Area> {
	None
}

impl WindowSurface for TauriSurface {
	fn enter_overlay(&self, on: Option<ScreenId>) {
		// From its ordinary shape the window is on screen, behind the game.
		// Already in the overlay's it is only fitted again, in plain sight.
		let arriving = self.restore.lock().expect("overlay geometry").is_none();
		if arriving {
			cloak(&self.window, true);
		}
		self.enter(on);
		if arriving {
			// The alpha veil takes over for the page's two frames, which a
			// cloaked window may not get. Queued behind the toolkit's own
			// messages: a raise arrives from threads other than the window's.
			let window = self.window.clone();
			let _ = self.window.run_on_main_thread(move || {
				set_alpha(&window, VEILED);
				cloak(&window, false);
			});
		}
		self.dressed(true);
	}

	fn leave_overlay(&self) {
		self.leave();
		self.dressed(false);
	}

	fn show(&self) {
		let _ = self.window.show();
		let _ = self.window.unminimize();
	}

	fn show_veiled(&self) {
		let _ = self.window.show();
		let _ = self.window.unminimize();
		set_alpha(&self.window, VEILED);
		// The page answers with `overlay_painted` once the display shows it at
		// this size.
		let size = self.window.inner_size().unwrap_or_default();
		let _ = self.window.emit("overlay-veiled", size);
	}

	fn reveal(&self) {
		set_alpha(&self.window, u8::MAX);
	}

	fn lower(&self, behind: Option<WindowId>) {
		out_of_sight(&self.window);
		self.leave();
		// Queued behind the toolkit's own messages, as in `enter_overlay`.
		let window = self.window.clone();
		let _ = self
			.window
			.run_on_main_thread(move || out_of_the_way(&window, behind));
		self.dressed(false);
	}

	fn focus(&self) {
		let _ = self.window.set_focus();
	}

	fn screen(&self) -> Option<ScreenId> {
		self.monitor()
	}

	fn is_focused(&self) -> bool {
		self.window.is_focused().unwrap_or(false)
	}
}

/// Calls `then` when the page's process has ended, and the page with it. One
/// that only hangs is never reported, however long it does.
#[cfg(windows)]
pub fn when_page_lost(window: &WebviewWindow, then: impl Fn() + Send + 'static) {
	use webview2_com::Microsoft::Web::WebView2::Win32::{
		COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
		COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
	};
	use webview2_com::ProcessFailedEventHandler;

	let _ = window.with_webview(move |webview| {
		let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
			let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
			if let Some(args) = args {
				// SAFETY: `kind` outlives the call.
				unsafe { args.ProcessFailedKind(&mut kind)? };
			}
			if [
				COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
				COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
			]
			.contains(&kind)
			{
				then();
			}
			Ok(())
		}));
		// SAFETY: the webview's own thread, which `with_webview` runs this on.
		let told = unsafe {
			webview
				.controller()
				.CoreWebView2()
				.and_then(|page| page.add_ProcessFailed(&handler, &mut 0))
		};
		if let Err(err) = told {
			tracing::warn!(error = %err, "overlay: a lost page will not be noticed");
		}
	});
}

/// The main window, or nothing if it has gone.
pub fn main_window(app: &tauri::AppHandle) -> Option<WebviewWindow> {
	app.get_webview_window("main")
}
