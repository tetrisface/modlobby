//! The container's identity, and the capabilities it may be given.

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Isolation::{
	CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows::Win32::Security::{
	CreateWellKnownSid, DeriveCapabilitySidsFromName, FreeSid, GetLengthSid, PSID,
	WELL_KNOWN_SID_TYPE, WinCapabilityInternetClientSid,
	WinCapabilityPrivateNetworkClientServerSid,
};
use windows::core::HSTRING;

/// A SID held as its bytes, so it can be cloned and sent across threads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sid(Vec<u8>);

impl Sid {
	/// The profile `name`'s SID, creating the profile the first time. The SID
	/// is a hash of the name, so it is the same on every machine.
	pub(crate) fn profile(name: &str) -> Result<Self, String> {
		let wide = HSTRING::from(name);
		let description = HSTRING::from("The sandbox modlobby runs modded games in");
		match unsafe { CreateAppContainerProfile(&wide, &wide, &description, None) } {
			Ok(psid) => Ok(unsafe { Self::taken(psid) }),
			Err(_) => Self::derived(name),
		}
	}

	/// The SID the profile `name` has, or would have, without creating it.
	pub(crate) fn derived(name: &str) -> Result<Self, String> {
		unsafe { DeriveAppContainerSidFromAppContainerName(&HSTRING::from(name)) }
			.map(|psid| unsafe { Self::taken(psid) })
			.map_err(|err| format!("the AppContainer profile {name}: {err}"))
	}

	/// The bytes of a SID Windows allocated, which is freed.
	unsafe fn taken(psid: PSID) -> Self {
		let bytes = unsafe { copy(psid) };
		unsafe { FreeSid(psid) };
		Self(bytes)
	}

	/// A pointer into the bytes, valid while `self` is.
	pub(crate) fn as_psid(&self) -> PSID {
		PSID(self.0.as_ptr() as *mut _)
	}
}

unsafe fn copy(psid: PSID) -> Vec<u8> {
	let length = unsafe { GetLengthSid(psid) } as usize;
	unsafe { std::slice::from_raw_parts(psid.0 as *const u8, length) }.to_vec()
}

/// `internetClient`: outbound to the internet, nothing inbound. What a game
/// on a server needs, and no more.
pub(crate) fn internet_client() -> Result<Vec<u8>, String> {
	capability(WinCapabilityInternetClientSid, "internetClient")
}

/// `privateNetworkClientServer`: the local network, both ways. An
/// AppContainer with `internetClient` alone cannot reach a private address.
pub(crate) fn private_network() -> Result<Vec<u8>, String> {
	capability(
		WinCapabilityPrivateNetworkClientServerSid,
		"privateNetworkClientServer",
	)
}

/// `modlobby.cursor`, a capability of our own that every container we start
/// carries: the window station lets it confine the cursor, so no container
/// is ever named there to be allowed anything (see `winsta`).
pub(crate) fn cursor() -> Result<Vec<u8>, String> {
	let failed = |err: windows::core::Error| format!("the cursor capability: {err}");
	let mut groups: *mut PSID = std::ptr::null_mut();
	let mut group_count = 0u32;
	let mut sids: *mut PSID = std::ptr::null_mut();
	let mut sid_count = 0u32;
	unsafe {
		DeriveCapabilitySidsFromName(
			&HSTRING::from("modlobby.cursor"),
			&mut groups,
			&mut group_count,
			&mut sids,
			&mut sid_count,
		)
		.map_err(failed)?;
		let derived = (sid_count > 0).then(|| copy(*sids));
		// Each SID, and each array, is the caller's to free.
		for (array, count) in [(groups, group_count), (sids, sid_count)] {
			for index in 0..count as usize {
				LocalFree(Some(HLOCAL((*array.add(index)).0)));
			}
			LocalFree(Some(HLOCAL(array as _)));
		}
		derived.ok_or_else(|| "the cursor capability: Windows derived no SID".to_owned())
	}
}

fn capability(kind: WELL_KNOWN_SID_TYPE, name: &str) -> Result<Vec<u8>, String> {
	let mut buffer = vec![0u8; 68];
	let mut size = buffer.len() as u32;
	unsafe {
		CreateWellKnownSid(kind, None, Some(PSID(buffer.as_mut_ptr() as _)), &mut size)
			.map_err(|err| format!("the {name} capability: {err}"))?;
	}
	buffer.truncate(size as usize);
	Ok(buffer)
}
