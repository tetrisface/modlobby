//! A server the settings no longer list is not one to stay logged in to, nor
//! one to go on keeping a password and a way in for -- whoever took it out,
//! the Servers page or an edit of the file. A changed host is a server gone,
//! since the host is what a server is known by.

use std::sync::Mutex;

use settings::model::ServerEntry;
use settings::{CredentialStore, credentials};
use spring_protocol::server_id;

/// The servers the settings listed when they were last pushed.
pub struct Listed(Mutex<Vec<ServerEntry>>);

impl Listed {
	pub fn new(servers: Vec<ServerEntry>) -> Self {
		Self(Mutex::new(servers))
	}

	/// Takes `servers` as the list, and answers those on the last one that
	/// are not on this.
	pub fn replace(&self, servers: &[ServerEntry]) -> Vec<ServerEntry> {
		let mut listed = self.0.lock().expect("listed servers");
		let gone = listed
			.iter()
			.filter(|was| {
				!servers
					.iter()
					.any(|now| server_id(&now.host) == server_id(&was.host))
			})
			.cloned()
			.collect();
		*listed = servers.to_vec();
		gone
	}
}

/// Logs out of each server, and forgets its password and the way in that
/// worked.
pub async fn forget(
	client: &lobby_runtime::Client,
	store: &dyn CredentialStore,
	gone: Vec<ServerEntry>,
) {
	for entry in gone {
		let server = server_id(&entry.host);
		tracing::info!(%server, "a server left the settings; what was kept for it goes");
		let _ = client.logout(Some(server.clone())).await;
		if !entry.username.is_empty()
			&& let Err(err) = credentials::forget(store, &server, &entry.username)
		{
			tracing::warn!(%err, %server, "the password of a server taken out stays kept");
		}
		let _ = client.forget_way(entry.host).await;
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn server(host: &str) -> ServerEntry {
		ServerEntry {
			host: host.into(),
			..ServerEntry::default()
		}
	}

	fn hosts(entries: &[ServerEntry]) -> Vec<&str> {
		entries.iter().map(|entry| entry.host.as_str()).collect()
	}

	#[test]
	fn a_server_taken_out_or_moved_is_gone_and_one_renamed_in_case_is_not() {
		let listed = Listed::new(vec![
			server("lobby.example"),
			server("Other.example"),
			server("moved.example"),
		]);

		let gone = listed.replace(&[server("other.example"), server("elsewhere.example")]);

		assert_eq!(hosts(&gone), ["lobby.example", "moved.example"]);
		assert!(
			listed
				.replace(&[server("other.example"), server("elsewhere.example")])
				.is_empty(),
			"each is gone once"
		);
	}
}
