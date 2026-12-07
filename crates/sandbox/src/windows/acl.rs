//! Grants on files and directories for the container's SID.

use std::path::Path;

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
	EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS,
	SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID,
	TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
};
use windows::Win32::Security::{
	ACCESS_ALLOWED_ACE, ACL, CreatePrivateObjectSecurityEx, DACL_SECURITY_INFORMATION,
	DestroyPrivateObjectSecurity, EqualSid, GENERIC_MAPPING, GROUP_SECURITY_INFORMATION, GetAce,
	GetSecurityDescriptorControl, InitializeSecurityDescriptor, NO_INHERITANCE,
	NO_PROPAGATE_INHERIT_ACE, OBJECT_INHERIT_ACE, OBJECT_SECURITY_INFORMATION,
	OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_AUTO_INHERIT_REQ,
	SE_DACL_AUTO_INHERITED, SE_DACL_PROTECTED, SECURITY_DESCRIPTOR, SECURITY_DESCRIPTOR_CONTROL,
	SEF_AVOID_OWNER_CHECK, SEF_AVOID_PRIVILEGE_CHECK, SEF_DACL_AUTO_INHERIT,
	SUB_CONTAINERS_AND_OBJECTS_INHERIT, SetFileSecurityW, SetSecurityDescriptorControl,
	SetSecurityDescriptorDacl,
};

/// `SECURITY_DESCRIPTOR_REVISION`.
const SECURITY_DESCRIPTOR_REVISION: u32 = 1;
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
	match inherit {
		Inherit::Tree => apply(path, entry),
		Inherit::This => apply_alone(path, entry),
		Inherit::Files => apply_alone(path, entry).and_then(|()| reinherit_files(path)),
	}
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

/// `entry` merged into `path`'s permissions and written the usual way:
/// Windows then walks everything under `path`, handing each item what the
/// folder hands down. A grant reaching the whole tree needs that walk, and a
/// revoke needs it whatever it removes, so no copy is left anywhere below.
fn apply(path: &Path, entry: EXPLICIT_ACCESS_W) -> Result<(), String> {
	change(path, entry, |name, new, _| unsafe {
		SetNamedSecurityInfoW(
			name,
			SE_FILE_OBJECT,
			DACL_SECURITY_INFORMATION,
			None,
			None,
			Some(new),
			None,
		)
		.ok()
		.map_err(|err| err.to_string())
	})
}

/// `entry` merged into `path`'s permissions and written to `path` alone,
/// inheriting from above as it did. Nothing below is walked, which is right
/// only for an entry nothing below takes: what `path` hands down already is
/// unchanged, and the walk would hand every item the same again -- on a data
/// directory, seconds of rewriting tens of thousands of files.
fn apply_alone(path: &Path, entry: EXPLICIT_ACCESS_W) -> Result<(), String> {
	change(path, entry, |name, new, read| unsafe {
		let (mut control, mut revision) = (0u16, 0u32);
		GetSecurityDescriptorControl(read, &mut control, &mut revision)
			.map_err(|err| err.to_string())?;
		// Still inheriting from above, still protected or not: the kernel
		// keeps a list auto-inherited only when the write asks it to.
		let inheriting =
			SE_DACL_AUTO_INHERITED.0 | SE_DACL_AUTO_INHERIT_REQ.0 | SE_DACL_PROTECTED.0;
		let mut kept = control & (SE_DACL_AUTO_INHERITED.0 | SE_DACL_PROTECTED.0);
		if kept & SE_DACL_AUTO_INHERITED.0 != 0 {
			kept |= SE_DACL_AUTO_INHERIT_REQ.0;
		}
		let mut held = SECURITY_DESCRIPTOR::default();
		let descriptor = PSECURITY_DESCRIPTOR(&mut held as *mut SECURITY_DESCRIPTOR as *mut _);
		InitializeSecurityDescriptor(descriptor, SECURITY_DESCRIPTOR_REVISION)
			.and_then(|()| SetSecurityDescriptorDacl(descriptor, true, Some(new), false))
			.and_then(|()| {
				SetSecurityDescriptorControl(
					descriptor,
					SECURITY_DESCRIPTOR_CONTROL(inheriting),
					SECURITY_DESCRIPTOR_CONTROL(kept),
				)
			})
			.and_then(|()| SetFileSecurityW(name, DACL_SECURITY_INFORMATION, descriptor).ok())
			.map_err(|err| err.to_string())
	})
}

/// Each file directly in `dir` takes again what `dir` hands down, as
/// Windows' walk would give it; nothing deeper is touched. Links are left
/// alone, as that walk leaves them, and so is a file protected from
/// inheriting.
fn reinherit_files(dir: &Path) -> Result<(), String> {
	let failed = |err: std::io::Error| format!("listing {}: {err}", dir.display());
	for entry in std::fs::read_dir(dir).map_err(failed)? {
		let entry = entry.map_err(failed)?;
		let kind = entry.file_type().map_err(failed)?;
		if kind.is_file() && !kind.is_symlink() {
			reinherit(&entry.path())?;
		}
	}
	Ok(())
}

/// How a file's generic rights read as its specific ones.
const FILE_MAPPING: GENERIC_MAPPING = GENERIC_MAPPING {
	GenericRead: READ,
	GenericWrite: 0x0012_0116,
	GenericExecute: EXECUTE,
	GenericAll: ALL,
};

/// `file`'s permissions worked out again from its folder's, by the rule a
/// file made there gets them: its own entries kept, and what the folder
/// hands down in place of what it held. Written whole: on Windows Server
/// 2022, `SetNamedSecurityInfoW` asked to re-inherit left a file holding
/// only what it held before.
fn reinherit(file: &Path) -> Result<(), String> {
	let folder = file.parent().ok_or("a file outside any folder")?;
	let own = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
	read(folder, |_, _, parent| {
		read_holding(file, own, |name, _, current| unsafe {
			let (mut control, mut revision) = (0u16, 0u32);
			GetSecurityDescriptorControl(current, &mut control, &mut revision)
				.map_err(|err| err.to_string())?;
			if control & SE_DACL_PROTECTED.0 != 0 {
				return Ok(());
			}
			let mut new = PSECURITY_DESCRIPTOR::default();
			CreatePrivateObjectSecurityEx(
				Some(parent),
				Some(current),
				&mut new,
				None,
				false,
				SEF_DACL_AUTO_INHERIT | SEF_AVOID_OWNER_CHECK | SEF_AVOID_PRIVILEGE_CHECK,
				None,
				&FILE_MAPPING,
			)
			.map_err(|err| err.to_string())?;
			// Still marked as inheriting, as a file made there is: the kernel
			// keeps the mark only when the write asks it to.
			let inheriting = SE_DACL_AUTO_INHERITED.0 | SE_DACL_AUTO_INHERIT_REQ.0;
			let written = SetSecurityDescriptorControl(
				new,
				SECURITY_DESCRIPTOR_CONTROL(inheriting),
				SECURITY_DESCRIPTOR_CONTROL(inheriting),
			)
			.and_then(|()| SetFileSecurityW(name, DACL_SECURITY_INFORMATION, new).ok())
			.map_err(|err| err.to_string());
			let _ = DestroyPrivateObjectSecurity(&new);
			written
		})
	})
	.map_err(|err| format!("handing {} its folder's permissions: {err}", file.display()))
}

/// `entry` merged into what `path` holds, handed to `write` with the
/// descriptor it was read from.
fn change(
	path: &Path,
	entry: EXPLICIT_ACCESS_W,
	write: impl FnOnce(&HSTRING, *mut ACL, PSECURITY_DESCRIPTOR) -> Result<(), String>,
) -> Result<(), String> {
	read(path, |name, old, descriptor| unsafe {
		let mut new: *mut ACL = std::ptr::null_mut();
		let result = SetEntriesInAclW(Some(&[entry]), Some(old), &mut new)
			.ok()
			.map_err(|err| format!("changing the permissions: {err}"))
			.and_then(|()| write(name, new, descriptor));
		if !new.is_null() {
			LocalFree(Some(HLOCAL(new as _)));
		}
		result
	})
	.map_err(|err| format!("{}: {err}", path.display()))
}

/// `path`'s permissions and the descriptor they came in, for `with`; freed
/// after.
fn read<T>(
	path: &Path,
	with: impl FnOnce(&HSTRING, *mut ACL, PSECURITY_DESCRIPTOR) -> Result<T, String>,
) -> Result<T, String> {
	read_holding(path, DACL_SECURITY_INFORMATION, with)
}

/// [`read`], the descriptor holding `info`.
fn read_holding<T>(
	path: &Path,
	info: OBJECT_SECURITY_INFORMATION,
	with: impl FnOnce(&HSTRING, *mut ACL, PSECURITY_DESCRIPTOR) -> Result<T, String>,
) -> Result<T, String> {
	let name = HSTRING::from(path.as_os_str());
	unsafe {
		let mut dacl: *mut ACL = std::ptr::null_mut();
		let mut descriptor = PSECURITY_DESCRIPTOR::default();
		GetNamedSecurityInfoW(
			&name,
			SE_FILE_OBJECT,
			info,
			None,
			None,
			Some(&mut dacl),
			None,
			&mut descriptor,
		)
		.ok()
		.map_err(|err| format!("reading the permissions: {err}"))?;
		let result = with(&name, dacl, descriptor);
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

	/// The rights `sid` holds on `path` through entries inherited from above.
	fn inherited(path: &Path, sid: PSID) -> u32 {
		const INHERITED: u8 = 0x10;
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
			let mut rights = 0;
			for index in 0..u32::from((*dacl).AceCount) {
				let mut ace: *mut core::ffi::c_void = std::ptr::null_mut();
				GetAce(dacl, index, &mut ace).unwrap();
				let ace = &*(ace as *const ACCESS_ALLOWED_ACE);
				if ace.Header.AceType == 0
					&& ace.Header.AceFlags & INHERITED != 0
					&& EqualSid(PSID(&ace.SidStart as *const u32 as *mut _), sid).is_ok()
				{
					rights |= ace.Mask;
				}
			}
			LocalFree(Some(HLOCAL(descriptor.0)));
			rights
		}
	}

	/// The control bits of `path`'s permissions that say how it inherits.
	fn inheriting(path: &Path) -> u16 {
		use windows::Win32::Security::GetSecurityDescriptorControl;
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
			let (mut control, mut revision) = (0u16, 0u32);
			GetSecurityDescriptorControl(descriptor, &mut control, &mut revision).unwrap();
			LocalFree(Some(HLOCAL(descriptor.0)));
			control & (SE_DACL_AUTO_INHERITED.0 | SE_DACL_PROTECTED.0)
		}
	}

	/// `path`'s permissions as SDDL, its inheritance flags among them.
	fn sddl(path: &Path) -> String {
		use windows::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW;
		read(path, |_, _, descriptor| unsafe {
			let mut text = PWSTR::null();
			ConvertSecurityDescriptorToStringSecurityDescriptorW(
				descriptor,
				SECURITY_DESCRIPTOR_REVISION,
				DACL_SECURITY_INFORMATION,
				&mut text,
				None,
			)
			.map_err(|err| err.to_string())?;
			let held = text.to_string().map_err(|err| err.to_string());
			LocalFree(Some(HLOCAL(text.0 as _)));
			held
		})
		.unwrap()
	}

	/// A grant that reaches only the files in its folder is handed to the
	/// files there, already or later, and to nothing deeper; the folder keeps
	/// inheriting as it did; and the revoke takes it back from the files too.
	#[test]
	fn a_grant_to_a_folders_files_reaches_them_and_nothing_deeper() {
		let sid = super::super::sid::Sid::profile(super::super::PROFILE).unwrap();
		let sid = sid.as_psid();
		let dir = tempfile::tempdir().unwrap();
		let top = dir.path().join("data");
		let games = top.join("games");
		std::fs::create_dir_all(&games).unwrap();
		let (file, later) = (top.join("infolog.txt"), top.join("later.txt"));
		std::fs::write(&file, "").unwrap();
		std::fs::write(games.join("game.sdz"), "").unwrap();
		let before = inheriting(&top);
		let access = MODIFY & !DELETE_CHILD;

		grant(&top, sid, access, Inherit::Files).unwrap();

		assert!(holds(&top, sid, access, Inherit::Files));
		assert_eq!(inheriting(&top), before, "the folder inherits as it did");
		assert_eq!(
			inherited(&file, sid),
			access,
			"a file there holds {}, its folder {}",
			sddl(&file),
			sddl(&top)
		);
		std::fs::write(&later, "").unwrap();
		assert_eq!(inherited(&later, sid), access, "a file made later");
		assert_eq!(sddl(&file), sddl(&later), "the same as a file made later");
		assert_eq!(inherited(&games, sid), 0, "not a folder in it");
		assert_eq!(
			inherited(&games.join("game.sdz"), sid),
			0,
			"nor what is in that"
		);

		revoke(&top, sid).unwrap();
		assert_eq!(
			inherited(&top.join("infolog.txt"), sid),
			0,
			"revoked from the files"
		);
	}

	/// A grant to list a folder hands nothing down.
	#[test]
	fn a_grant_to_list_a_folder_hands_nothing_down() {
		let sid = super::super::sid::Sid::profile(super::super::PROFILE).unwrap();
		let sid = sid.as_psid();
		let dir = tempfile::tempdir().unwrap();
		let top = dir.path().join("modlobby");
		let data = top.join("data");
		std::fs::create_dir_all(&data).unwrap();
		std::fs::write(top.join("settings.json"), "").unwrap();
		let before = inheriting(&top);

		grant(&top, sid, LIST, Inherit::This).unwrap();

		assert!(holds(&top, sid, LIST, Inherit::This));
		assert_eq!(inheriting(&top), before, "the folder inherits as it did");
		assert_eq!(inherited(&data, sid), 0);
		assert_eq!(inherited(&top.join("settings.json"), sid), 0);

		// Written alone, it still takes what its parent hands down, and gives
		// it back up when the parent stops.
		grant(dir.path(), sid, READ, Inherit::Tree).unwrap();
		assert_eq!(inherited(&top, sid), READ);
		assert_eq!(inherited(&data, sid), READ);
		revoke(dir.path(), sid).unwrap();
		assert_eq!(inherited(&top, sid), 0);
		assert!(holds(&top, sid, LIST, Inherit::This), "its own entry stays");

		revoke(&top, sid).unwrap();
		assert!(!holds(&top, sid, LIST, Inherit::This));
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
