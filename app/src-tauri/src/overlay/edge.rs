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
	/// The frame colour this replaced with black, to give back.
	replaced: Option<u32>,
}

impl Edge {
	pub fn new(controller: Arc<Controller>) -> Self {
		Self {
			controller,
			replaced: None,
		}
	}

	pub async fn run(mut self) {
		loop {
			let wait = self.look();
			tokio::time::sleep(wait).await;
		}
	}

	/// One look, answering how long until the next.
	fn look(&mut self) -> Duration {
		let Some(pid) = self.controller.edge_game() else {
			self.give_colour_back();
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
		if self.replaced.is_none() && win::frame_colour() != BLACK {
			self.replaced = Some(win::frame_colour());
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

	/// The frame colour as it was, unless someone has changed it since.
	fn give_colour_back(&mut self) {
		if let Some(colour) = self.replaced.take()
			&& win::frame_colour() == BLACK
		{
			win::set_frame_colour(colour);
		}
	}
}

/// The shape a game launched for the edge line opens in: borderless, at its
/// display's corner, one column narrower. Nothing else is stretched, so a
/// window the player sized or placed is never touched.
fn waiting(window: Rect, display: Rect, thin_frame: bool) -> bool {
	!thin_frame
		&& window.left == display.left
		&& window.top == display.top
		&& window.width + 1 == display.width
		&& window.height == display.height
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
		let placed = Rect {
			left: 2561,
			..launched
		};
		assert!(!waiting(placed, FOUR_K, false), "a window they placed");
	}
}
