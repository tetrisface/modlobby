//! The session's window station, where cursor rights live.
//!
//! SDL confines and warps the cursor for the game window, which takes
//! `WINSTA_WRITEATTRIBUTES`; an AppContainer token does not have it. The
//! grant goes to the cursor capability our containers carry, never to a
//! container: while the station allows any container anything, no new
//! sandboxed Chromium GPU process can load user32, so a lobby started
//! mid-game, Edge and Chrome all open blank (measured on Chromium 158). A
//! deny for a container, or an allow for a capability, does no such harm.
//!
//! What is written here is harmless and the same at every launch, so it
//! stays for the logon session: nothing has to outlive a game, or a lobby
//! that took one over, to take it away again.

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
	ACCESS_MODE, DENY_ACCESS, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetSecurityInfo, REVOKE_ACCESS,
	SE_WINDOW_OBJECT, SetEntriesInAclW, SetSecurityInfo,
};
use windows::Win32::Security::{
	ACL, DACL_SECURITY_INFORMATION, NO_INHERITANCE, PSECURITY_DESCRIPTOR, PSID,
};
use windows::Win32::System::StationsAndDesktops::GetProcessWindowStation;

use super::acl::trustee;

// winuser.h window-station rights.
const WINSTA_ACCESSCLIPBOARD: u32 = 0x0004;
const WINSTA_WRITEATTRIBUTES: u32 = 0x0010;
const WINSTA_READSCREEN: u32 = 0x0200;

/// Lets whatever carries `cursor` confine and warp the cursor, and denies
/// `container` the clipboard and the screen contents. An allow an older
/// modlobby gave any of `ours`, the containers of every profile, is taken
/// away.
pub(crate) fn confine(container: PSID, cursor: PSID, ours: &[PSID]) -> Result<(), String> {
	let station = unsafe { GetProcessWindowStation() }.map_err(|err| failed("opening", err))?;
	confine_on(HANDLE(station.0), container, cursor, ours)
}

fn confine_on(station: HANDLE, container: PSID, cursor: PSID, ours: &[PSID]) -> Result<(), String> {
	let entries: Vec<EXPLICIT_ACCESS_W> = ours
		.iter()
		.map(|sid| entry(*sid, 0, REVOKE_ACCESS))
		.chain([
			entry(
				container,
				WINSTA_READSCREEN | WINSTA_ACCESSCLIPBOARD,
				DENY_ACCESS,
			),
			entry(cursor, WINSTA_WRITEATTRIBUTES, GRANT_ACCESS),
		])
		.collect();
	change(station, &entries)
}

fn entry(sid: PSID, access: u32, mode: ACCESS_MODE) -> EXPLICIT_ACCESS_W {
	EXPLICIT_ACCESS_W {
		grfAccessPermissions: access,
		grfAccessMode: mode,
		grfInheritance: NO_INHERITANCE,
		Trustee: trustee(sid),
	}
}

fn failed(what: &str, err: windows::core::Error) -> String {
	format!("{what} the window station: {err}")
}

/// `entries` merged into the station's own.
fn change(station: HANDLE, entries: &[EXPLICIT_ACCESS_W]) -> Result<(), String> {
	unsafe {
		let mut old: *mut ACL = std::ptr::null_mut();
		let mut descriptor = PSECURITY_DESCRIPTOR::default();
		GetSecurityInfo(
			station,
			SE_WINDOW_OBJECT,
			DACL_SECURITY_INFORMATION,
			None,
			None,
			Some(&mut old),
			None,
			Some(&mut descriptor),
		)
		.ok()
		.map_err(|err| failed("reading", err))?;
		let mut new: *mut ACL = std::ptr::null_mut();
		let result = SetEntriesInAclW(Some(entries), Some(old), &mut new)
			.ok()
			.map_err(|err| failed("changing", err))
			.and_then(|()| {
				SetSecurityInfo(
					station,
					SE_WINDOW_OBJECT,
					DACL_SECURITY_INFORMATION,
					None,
					None,
					Some(new),
					None,
				)
				.ok()
				.map_err(|err| failed("writing", err))
			});
		if !new.is_null() {
			LocalFree(Some(HLOCAL(new as _)));
		}
		LocalFree(Some(HLOCAL(descriptor.0)));
		result
	}
}

#[cfg(test)]
mod tests {
	use windows::Win32::Security::Authorization::{
		ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertStringSidToSidW,
		SDDL_REVISION_1,
	};
	use windows::Win32::System::StationsAndDesktops::{CloseWindowStation, CreateWindowStationW};
	use windows::core::{HSTRING, PCWSTR, PWSTR};

	use super::*;

	const CONTAINER: &str = "S-1-15-2-11-22-33-44-55-66-77";
	const OTHER: &str = "S-1-15-2-88-99-111-222-333-444-555";
	const CURSOR: &str = "S-1-15-3-1024-1-2-3-4-5-6-7-8";

	/// `WINSTA_ALL_ACCESS`, and the rights to read and write its entries.
	const OWN: u32 = 0x37F | 0x2_0000 | 0x4_0000;

	/// Left allocated: a test's few bytes.
	fn sid(text: &str) -> PSID {
		let mut sid = PSID::default();
		unsafe { ConvertStringSidToSidW(&HSTRING::from(text), &mut sid) }.unwrap();
		sid
	}

	/// The station's entries, each as SDDL.
	fn entries(station: HANDLE) -> Vec<String> {
		unsafe {
			let mut descriptor = PSECURITY_DESCRIPTOR::default();
			GetSecurityInfo(
				station,
				SE_WINDOW_OBJECT,
				DACL_SECURITY_INFORMATION,
				None,
				None,
				None,
				None,
				Some(&mut descriptor),
			)
			.ok()
			.unwrap();
			let mut text = PWSTR::null();
			ConvertSecurityDescriptorToStringSecurityDescriptorW(
				descriptor,
				SDDL_REVISION_1,
				DACL_SECURITY_INFORMATION,
				&mut text,
				None,
			)
			.unwrap();
			let sddl = text.to_string().unwrap();
			LocalFree(Some(HLOCAL(text.0 as _)));
			LocalFree(Some(HLOCAL(descriptor.0)));
			sddl.split('(')
				.skip(1)
				.map(|ace| format!("({ace}"))
				.collect()
		}
	}

	/// An allow an older modlobby gave a container of ours is taken away: any
	/// allow for a container keeps every new sandboxed Chromium GPU process
	/// from starting. The container is only ever denied, the cursor right
	/// goes to the capability, and a second launch writes what the first did.
	#[test]
	fn a_container_is_only_ever_denied_and_a_second_launch_changes_nothing() {
		let station = unsafe { CreateWindowStationW(PCWSTR::null(), 0, OWN, None) }.unwrap();
		let handle = HANDLE(station.0);
		let (container, other, cursor) = (sid(CONTAINER), sid(OTHER), sid(CURSOR));
		let allow = |sid| entry(sid, WINSTA_WRITEATTRIBUTES, GRANT_ACCESS);
		change(handle, &[allow(container), allow(other)]).unwrap();

		confine_on(handle, container, cursor, &[container, other]).unwrap();
		let once = entries(handle);
		let naming = |sid: &str| -> Vec<&String> {
			once.iter()
				.filter(|ace| ace.ends_with(&format!(";{sid})")))
				.collect()
		};
		assert_eq!(
			naming(CONTAINER),
			[&format!("(D;;0x204;;;{CONTAINER})")],
			"{once:?}"
		);
		assert!(naming(OTHER).is_empty(), "{once:?}");
		assert!(
			matches!(naming(CURSOR)[..], [ace] if ace.starts_with("(A;")),
			"{once:?}"
		);

		confine_on(handle, container, cursor, &[container, other]).unwrap();
		assert_eq!(entries(handle), once);
		unsafe { CloseWindowStation(station) }.unwrap();
	}
}
