//! Grants on files and directories for the container's SID.

use std::path::Path;

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
	EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS,
	SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID,
	TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
};
use windows::Win32::Security::{
	ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, EqualSid, GetAce, NO_INHERITANCE,
	NO_PROPAGATE_INHERIT_ACE, OBJECT_INHERIT_ACE, PSECURITY_DESCRIPTOR, PSID,
	SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows::core::{HSTRING, PWSTR};

/// `FILE_GENERIC_READ`: on a directory, listing it; on a file, reading it.
pub(crate) const READ: u32 = 0x0012_0089;
/// `FILE_GENERIC_EXECUTE`, for the engine's own directory.
pub(crate) const EXECUTE: u32 = 0x0012_00A0;
/// `FILE_ALL_ACCESS`, for the one directory the engine writes.
pub(crate) const ALL: u32 = 0x001F_01FF;
/// Read, write, run and delete -- `FILE_GENERIC_READ | FILE_GENERIC_WRITE |
/// FILE_GENERIC_EXECUTE | DELETE` -- but never `WRITE_DAC` or `WRITE_OWNER`:
/// for a write directory that holds a read-only place, where an entry the
/// game gave itself would reach that place at the next grant.
pub(crate) const MODIFY: u32 = READ | EXECUTE | 0x0012_0116 | 0x0001_0000;
/// `FILE_DELETE_CHILD`: deleting or renaming what is in a directory, without
/// rights on the thing itself.
pub(crate) const DELETE_CHILD: u32 = 0x0000_0040;
/// `FILE_LIST_DIRECTORY | SYNCHRONIZE`: what an older engine's C `stat` needs
/// of the directory above one it looks at, which it searches for the name.
pub(crate) const LIST: u32 = 0x0010_0001;

/// How far a grant reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Inherit {
	/// The directory and everything under it.
	Tree,
	/// The directory and the files directly in it, never its directories.
	Files,
	/// The directory alone.
	This,
}

pub(crate) fn trustee(sid: PSID) -> TRUSTEE_W {
	TRUSTEE_W {
		pMultipleTrustee: std::ptr::null_mut(),
		MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
		TrusteeForm: TRUSTEE_IS_SID,
		TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
		ptstrName: PWSTR(sid.0 as *mut u16),
	}
}

/// Adds `access` for `sid` on `path`, reaching as far as `inherit` says.
pub(crate) fn grant(path: &Path, sid: PSID, access: u32, inherit: Inherit) -> Result<(), String> {
	let entry = EXPLICIT_ACCESS_W {
		grfAccessPermissions: access,
		grfAccessMode: GRANT_ACCESS,
		grfInheritance: match inherit {
			Inherit::Tree => SUB_CONTAINERS_AND_OBJECTS_INHERIT,
			Inherit::Files => OBJECT_INHERIT_ACE | NO_PROPAGATE_INHERIT_ACE,
			Inherit::This => NO_INHERITANCE,
		},
		Trustee: trustee(sid),
	};
	apply(path, entry)
}

/// Whether `path` itself carries the entry [`grant`] makes for `sid` with
/// `access` and `inherit`: exactly that, explicit, not inherited from above.
pub(crate) fn holds(path: &Path, sid: PSID, access: u32, inherit: Inherit) -> bool {
	/// `ACCESS_ALLOWED_ACE_TYPE`.
	const ALLOWED: u8 = 0;
	/// The inheritance bits of an entry, `INHERITED_ACE` among them.
	const INHERITANCE: u32 = 0x1F;
	let wanted = match inherit {
		Inherit::Tree => SUB_CONTAINERS_AND_OBJECTS_INHERIT,
		Inherit::Files => OBJECT_INHERIT_ACE | NO_PROPAGATE_INHERIT_ACE,
		Inherit::This => NO_INHERITANCE,
	}
	.0;
	let name = HSTRING::from(path.as_os_str());
	unsafe {
		let mut dacl: *mut ACL = std::ptr::null_mut();
		let mut descriptor = PSECURITY_DESCRIPTOR::default();
		if GetNamedSecurityInfoW(
			&name,
			SE_FILE_OBJECT,
			DACL_SECURITY_INFORMATION,
			None,
			None,
			Some(&mut dacl),
			None,
			&mut descriptor,
		)
		.is_err()
		{
			return false;
		}
		let found = !dacl.is_null()
			&& (0..u32::from((*dacl).AceCount)).any(|index| {
				let mut ace: *mut core::ffi::c_void = std::ptr::null_mut();
				if GetAce(dacl, index, &mut ace).is_err() {
					return false;
				}
				let ace = &*(ace as *const ACCESS_ALLOWED_ACE);
				ace.Header.AceType == ALLOWED
					&& u32::from(ace.Header.AceFlags) & INHERITANCE == wanted
					&& ace.Mask == access
					&& EqualSid(PSID(&ace.SidStart as *const u32 as *mut _), sid).is_ok()
			});
		LocalFree(Some(HLOCAL(descriptor.0)));
		found
	}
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

	/// Only the exact entry a grant makes counts as holding: another access,
	/// another reach, or a copy inherited from above is not it.
	#[test]
	fn holds_is_the_entry_a_grant_makes_and_no_other() {
		let sid = super::super::sid::Sid::profile(super::super::PROFILE).unwrap();
		let sid = sid.as_psid();
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path().join("games");
		let child = root.join("game.sdd");
		std::fs::create_dir_all(&child).unwrap();
		assert!(
			!holds(&root, sid, READ, Inherit::Tree),
			"nothing before the grant"
		);
		grant(&root, sid, READ, Inherit::Tree).unwrap();
		assert!(holds(&root, sid, READ, Inherit::Tree));
		assert!(
			!holds(&root, sid, READ | EXECUTE, Inherit::Tree),
			"another access"
		);
		assert!(!holds(&root, sid, READ, Inherit::Files), "another reach");
		assert!(
			!holds(&child, sid, READ, Inherit::Tree),
			"inherited, not granted"
		);
		revoke(&root, sid).unwrap();
		assert!(
			!holds(&root, sid, READ, Inherit::Tree),
			"nothing after the revoke"
		);

		// Every grant a plan makes reads back as written: one Windows stored
		// otherwise would never hold, and would be made again at every start.
		for (index, (access, inherit)) in [
			(READ, Inherit::Tree),
			(READ | EXECUTE, Inherit::Tree),
			(ALL, Inherit::Tree),
			(MODIFY, Inherit::Tree),
			(MODIFY & !DELETE_CHILD, Inherit::Files),
			(LIST, Inherit::This),
		]
		.into_iter()
		.enumerate()
		{
			let place = dir.path().join(index.to_string());
			std::fs::create_dir(&place).unwrap();
			grant(&place, sid, access, inherit).unwrap();
			assert!(
				holds(&place, sid, access, inherit),
				"{access:#x} {inherit:?}"
			);
			revoke(&place, sid).unwrap();
		}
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
		grant(&root, sid.as_psid(), READ, Inherit::Tree).unwrap();
		assert_eq!(effective(&root, sid.as_psid()) & READ, READ);
		revoke(&root, sid.as_psid()).unwrap();
		assert_eq!(
			effective(&root, sid.as_psid()) & READ,
			0,
			"nothing after the revoke"
		);
	}
}
