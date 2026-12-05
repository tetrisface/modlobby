//! Grants on files and directories for the container's SID.

use std::path::Path;

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
	DENY_ACCESS, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE,
	REVOKE_ACCESS, SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID,
	TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
};
use windows::Win32::Security::{
	ACL, DACL_SECURITY_INFORMATION, NO_INHERITANCE, PSECURITY_DESCRIPTOR, PSID,
	SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows::core::{HSTRING, PWSTR};

/// `FILE_GENERIC_READ`: on a directory, listing it; on a file, reading it.
pub(crate) const READ: u32 = 0x0012_0089;
/// `FILE_GENERIC_EXECUTE`, for the engine's own directory.
pub(crate) const EXECUTE: u32 = 0x0012_00A0;
/// `FILE_ALL_ACCESS`, for the one directory the engine writes.
pub(crate) const ALL: u32 = 0x001F_01FF;

pub(crate) fn trustee(sid: PSID) -> TRUSTEE_W {
	TRUSTEE_W {
		pMultipleTrustee: std::ptr::null_mut(),
		MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
		TrusteeForm: TRUSTEE_IS_SID,
		TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
		ptstrName: PWSTR(sid.0 as *mut u16),
	}
}

/// Adds `access` for `sid` on `path`. With `inherit`, everything under a
/// directory gets it too; without, the directory object alone does, which
/// lets the engine list a data root without reading what is in it.
pub(crate) fn grant(path: &Path, sid: PSID, access: u32, inherit: bool) -> Result<(), String> {
	let entry = EXPLICIT_ACCESS_W {
		grfAccessPermissions: access,
		grfAccessMode: GRANT_ACCESS,
		grfInheritance: if inherit {
			SUB_CONTAINERS_AND_OBJECTS_INHERIT
		} else {
			NO_INHERITANCE
		},
		Trustee: trustee(sid),
	};
	apply(path, entry)
}

/// Every way to change a file or directory -- its data, attributes,
/// permissions, owner, and deleting it or what is in it -- but neither
/// `READ_CONTROL` nor `SYNCHRONIZE`, which reading and running take too.
pub(crate) const WRITE: u32 = 0x0000_0002 // FILE_WRITE_DATA / FILE_ADD_FILE
	| 0x0000_0004 // FILE_APPEND_DATA / FILE_ADD_SUBDIRECTORY
	| 0x0000_0010 // FILE_WRITE_EA
	| 0x0000_0040 // FILE_DELETE_CHILD
	| 0x0000_0100 // FILE_WRITE_ATTRIBUTES
	| 0x0001_0000 // DELETE
	| 0x0004_0000 // WRITE_DAC
	| 0x0008_0000; // WRITE_OWNER

/// Denies `sid` [`WRITE`] on `path` and everything under it. An explicit
/// deny is checked before any grant inherited from above, so a place
/// inside the write directory stays read-only.
pub(crate) fn deny_write(path: &Path, sid: PSID) -> Result<(), String> {
	let entry = EXPLICIT_ACCESS_W {
		grfAccessPermissions: WRITE,
		grfAccessMode: DENY_ACCESS,
		grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
		Trustee: trustee(sid),
	};
	apply(path, entry)
}

/// Removes every entry for `sid` on `path`.
pub(crate) fn revoke(path: &Path, sid: PSID) -> Result<(), String> {
	let entry = EXPLICIT_ACCESS_W {
		grfAccessPermissions: 0,
		grfAccessMode: REVOKE_ACCESS,
		grfInheritance: NO_INHERITANCE,
		Trustee: trustee(sid),
	};
	apply(path, entry)
}

fn apply(path: &Path, entry: EXPLICIT_ACCESS_W) -> Result<(), String> {
	let name = HSTRING::from(path.as_os_str());
	let failed =
		|what: &str, err: windows::core::Error| format!("{what} {}: {err}", path.display());
	unsafe {
		let mut old: *mut ACL = std::ptr::null_mut();
		let mut descriptor = PSECURITY_DESCRIPTOR::default();
		GetNamedSecurityInfoW(
			&name,
			SE_FILE_OBJECT,
			DACL_SECURITY_INFORMATION,
			None,
			None,
			Some(&mut old),
			None,
			&mut descriptor,
		)
		.ok()
		.map_err(|err| failed("reading the permissions of", err))?;
		let mut new: *mut ACL = std::ptr::null_mut();
		let result = SetEntriesInAclW(Some(&[entry]), Some(old), &mut new)
			.ok()
			.map_err(|err| failed("changing the permissions of", err))
			.and_then(|()| {
				SetNamedSecurityInfoW(
					&name,
					SE_FILE_OBJECT,
					DACL_SECURITY_INFORMATION,
					None,
					None,
					Some(new),
					None,
				)
				.ok()
				.map_err(|err| failed("writing the permissions of", err))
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
	use super::*;
	use windows::Win32::Security::Authorization::GetEffectiveRightsFromAclW;

	/// What the ACL on `path` grants `sid`, as the system computes it.
	fn effective(path: &Path, sid: PSID) -> u32 {
		let name = HSTRING::from(path.as_os_str());
		unsafe {
			let mut dacl: *mut ACL = std::ptr::null_mut();
			let mut descriptor = PSECURITY_DESCRIPTOR::default();
			GetNamedSecurityInfoW(
				&name,
				SE_FILE_OBJECT,
				DACL_SECURITY_INFORMATION,
				None,
				None,
				Some(&mut dacl),
				None,
				&mut descriptor,
			)
			.ok()
			.unwrap();
			let mut rights = 0u32;
			let trustee = trustee(sid);
			GetEffectiveRightsFromAclW(dacl, &trustee, &mut rights)
				.ok()
				.unwrap();
			LocalFree(Some(HLOCAL(descriptor.0)));
			rights
		}
	}

	#[test]
	fn deny_write_wins_over_an_inherited_grant() {
		let sid = super::super::sid::Sid::profile(super::super::PROFILE).unwrap();
		let dir = tempfile::tempdir().unwrap();
		let write = dir.path().join("data");
		let engine = write.join("engine");
		std::fs::create_dir_all(engine.join("2026.09")).unwrap();
		grant(&write, sid.as_psid(), ALL, true).unwrap();
		deny_write(&engine, sid.as_psid()).unwrap();
		const FILE_WRITE_DATA: u32 = 0x2;
		let inside = engine.join("2026.09");
		assert_eq!(effective(&inside, sid.as_psid()) & FILE_WRITE_DATA, 0);
		assert_eq!(effective(&inside, sid.as_psid()) & READ, READ, "still read");
		assert_eq!(
			effective(&write, sid.as_psid()) & FILE_WRITE_DATA,
			FILE_WRITE_DATA,
			"the rest stays writable"
		);
		revoke(&engine, sid.as_psid()).unwrap();
		revoke(&write, sid.as_psid()).unwrap();
	}

	#[test]
	fn a_root_with_non_ascii_in_its_path_is_granted_and_listed() {
		let sid = super::super::sid::Sid::profile(super::super::PROFILE).unwrap();
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path().join("spiel ü");
		std::fs::create_dir(&root).unwrap();
		assert_eq!(
			effective(&root, sid.as_psid()) & READ,
			0,
			"nothing before the grant"
		);
		grant(&root, sid.as_psid(), READ, false).unwrap();
		assert_eq!(effective(&root, sid.as_psid()) & READ, READ);
		revoke(&root, sid.as_psid()).unwrap();
		assert_eq!(
			effective(&root, sid.as_psid()) & READ,
			0,
			"nothing after the revoke"
		);
	}
}
