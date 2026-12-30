//! A desktop nobody looks at. Windows draws one desktop at a time, so a
//! window on another is on no screen, takes no focus and has no entry in the
//! taskbar.

use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
	ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES};
use windows::Win32::System::StationsAndDesktops::{
	CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, HDESK,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// `DESKTOP_ALL_ACCESS`: every right on the desktop itself.
const ALL: u32 = 0x01FF;

pub(crate) struct Desktop {
	handle: HDESK,
	pub name: HSTRING,
}

// A desktop handle is a kernel object; the pointer is an opaque id.
unsafe impl Send for Desktop {}
unsafe impl Sync for Desktop {}

impl Desktop {
	/// A desktop the signed-in user and `container` may use. A container runs
	/// at low integrity, which the desktop says it takes.
	pub(crate) fn new(container: PSID) -> Result<Self, String> {
		static COUNT: AtomicU32 = AtomicU32::new(0);
		let failed = |err: windows::core::Error| format!("making a desktop out of sight: {err}");
		let count = COUNT.fetch_add(1, Ordering::Relaxed);
		let name = HSTRING::from(format!("modlobby-{}-{count}", std::process::id()));
		unsafe {
			let mut text = PWSTR::null();
			ConvertSidToStringSidW(container, &mut text).map_err(failed)?;
			let sid = text.to_string().unwrap_or_default();
			LocalFree(Some(HLOCAL(text.0 as _)));
			let rights = HSTRING::from(format!(
				"D:(A;;{ALL:#x};;;IU)(A;;{ALL:#x};;;SY)(A;;{ALL:#x};;;{sid})S:(ML;;NW;;;LW)"
			));
			let mut descriptor = PSECURITY_DESCRIPTOR::default();
			ConvertStringSecurityDescriptorToSecurityDescriptorW(
				&rights,
				SDDL_REVISION_1,
				&mut descriptor,
				None,
			)
			.map_err(failed)?;
			let security = SECURITY_ATTRIBUTES {
				nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
				lpSecurityDescriptor: descriptor.0,
				bInheritHandle: false.into(),
			};
			let made = CreateDesktopW(
				&name,
				PCWSTR::null(),
				None,
				DESKTOP_CONTROL_FLAGS(0),
				ALL,
				Some(&security),
			);
			LocalFree(Some(HLOCAL(descriptor.0)));
			made.map(|handle| Self { handle, name }).map_err(failed)
		}
	}
}

impl Drop for Desktop {
	fn drop(&mut self) {
		// The desktop goes once nothing on it is left either.
		let _ = unsafe { CloseDesktop(self.handle) };
	}
}
