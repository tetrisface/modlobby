//! The game's window stretched over the pixel column its picture leaves free.
//!
//! With the edge line on, a game that would cover its display is launched one
//! column short of it (`recoil::window_mode::edge_line`): on some displays
//! every switch away from a game whose picture covers the display exactly goes
//! black for a second or more. Windows hides the taskbar only behind a window
//! that covers the display, so the window is then stretched over that column.
//!
//! The picture keeps its size because SDL answers the frame calculation
//! (`WM_NCCALCSIZE`) of a borderless window it may not resize with the size the
//! window was made at, from the top-left corner. What the stretch adds is
//! frame, drawn in the system's thin-frame colour. That colour belongs to the
//! whole desktop, so every thin frame is black while a game of ours has one.
//! The player's own colour comes back from where Windows keeps it, not from
//! memory, so a lobby that closed or restarted during a game gives it back too.

#![cfg(windows)]

use std::sync::Arc;
use std::time::Duration;

use super::Controller;
use crate::win::{self, Rect};

/// How often the game's window is looked at while a game runs.
const LOOK: Duration = Duration::from_millis(500);
/// How often to look for a game starting.
const IDLE: Duration = Duration::from_secs(1);
const BLACK: u32 = 0;

pub struct Edge {
	controller: Arc<Controller>,
}

impl Edge {
	pub fn new(controller: Arc<Controller>) -> Self {
		Self { controller }
	}

	pub async fn run(self) {
		loop {
			let wait = self.look();
			tokio::time::sleep(wait).await;
		}
	}

	/// One look, answering how long until the next.
	fn look(&self) -> Duration {
		let Some(pid) = self.controller.edge_game() else {
			give_colour_back();
			return IDLE;
		};
		let Some(window) = win::visible_windows_of(pid).into_iter().next() else {
			return LOOK;
		};
		let (Some(area), Some(display)) = (
			win::window_rect(window),
			win::monitor_of(window).and_then(win::monitor_rect),
		) else {
			return LOOK;
		};
		if !waiting(area, display, win::has_thin_frame(window)) {
			return LOOK;
		}
		if win::frame_colour() != BLACK {
			win::set_frame_colour(BLACK);
		}
		let stretched = win::frame_over(window, display);
		tracing::info!(
			pid,
			stretched,
			"edge line: the game's window covers its display"
		);
		LOOK
	}
}

/// The player's frame colour where ours is still showing.
fn give_colour_back() {
	if win::frame_colour() != BLACK {
		return;
	}
	if let Some(saved) = win::saved_frame_colour().filter(|&saved| saved != BLACK) {
		win::set_frame_colour(saved);
	}
}

/// The shape a game launched for the edge line opens in: borderless, its
/// display's height and one column narrower. Where on the display does not
/// matter: a window that size belongs in the corner, and one opened with the
/// edge line off may sit a pixel beside it. No other size is touched, so a
/// window the player sized never is.
fn waiting(window: Rect, display: Rect, thin_frame: bool) -> bool {
	!thin_frame && window.width + 1 == display.width && window.height == display.height
}

#[cfg(test)]
mod tests {
	use super::*;

	const FOUR_K: Rect = Rect {
		left: 2560,
		top: 0,
		width: 3840,
		height: 2160,
	};

	#[test]
	fn only_the_shape_the_edge_line_launches_is_stretched() {
		let launched = Rect {
			width: 3839,
			..FOUR_K
		};
		assert!(waiting(launched, FOUR_K, false));
		assert!(!waiting(launched, FOUR_K, true), "already stretched");
		assert!(
			!waiting(FOUR_K, FOUR_K, false),
			"covering: not launched for it"
		);
		let sized = Rect {
			width: 1920,
			height: 1080,
			..FOUR_K
		};
		assert!(!waiting(sized, FOUR_K, false), "a window they sized");
		let a_pixel_off = Rect {
			left: 2561,
			..launched
		};
		assert!(
			waiting(a_pixel_off, FOUR_K, false),
			"the edge line switched on during a game that opened off the corner"
		);
	}
}
