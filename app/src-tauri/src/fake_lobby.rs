//! A lobby server to test the app against: on this machine, without
//! encryption, and letting anybody in.

use std::path::Path;
use std::sync::{Arc, Mutex};

use settings::model::ServerEntry;
use settings::{MemoryStore, credentials};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

use crate::state::App;

pub const HOST: &str = "127.0.0.1";

/// How the server is met: what it tells whoever logs in, before it says that
/// was all, and what it answers a join with.
#[derive(Default)]
pub struct FakeLobby {
	pub flood: String,
	pub join: String,
}

/// Every line sent to the server by somebody logged in.
type Heard = Arc<Mutex<Vec<String>>>;

impl FakeLobby {
	/// The app, set to log in to this server as `me` when it starts, and what
	/// the server hears from it.
	pub fn app(self, dir: &Path) -> (App, Heard) {
		let heard = Heard::default();
		let port = tauri::async_runtime::block_on(self.open(Arc::clone(&heard)));
		let settings = settings::Store::open(dir).unwrap();
		settings
			.update(|settings| {
				settings.account.remember_password = true;
				settings.account.auto_login = true;
				settings.servers.push(ServerEntry {
					host: HOST.into(),
					username: "me".into(),
					builtin: None,
					ports: vec![port],
					allow_unencrypted: true,
					..ServerEntry::bar()
				});
			})
			.unwrap();
		let kept = MemoryStore::default();
		credentials::keep(&kept, HOST, "me", "secret").unwrap();
		let mut app = App::open(settings);
		app.credentials = Arc::new(kept);
		(app, heard)
	}

	/// Serves every connection to the port it returns.
	async fn open(self, heard: Heard) -> u16 {
		let listener = TcpListener::bind((HOST, 0)).await.unwrap();
		let port = listener.local_addr().unwrap().port();
		let lobby = Arc::new(self);
		tokio::spawn(async move {
			while let Ok((socket, _)) = listener.accept().await {
				tokio::spawn(Arc::clone(&lobby).serve(socket, Arc::clone(&heard)));
			}
		});
		port
	}

	/// Greets, takes any login and tells the flood. Whatever else opens the
	/// conversation -- `STLS`, a TLS hello -- is hung up on, as such a server
	/// does to the encrypted ways in.
	async fn serve(self: Arc<Self>, mut socket: TcpStream, heard: Heard) {
		let (read, mut write) = socket.split();
		let _ = write.write_all(b"TASSERVER 0.38 * 8201 0\n").await;
		let mut lines = BufReader::new(read).lines();
		let mut logged_in = false;
		while let Ok(Some(line)) = lines.next_line().await {
			let said = if let Some(login) = line.strip_prefix("LOGIN ") {
				logged_in = true;
				let name = login.split(' ').next().unwrap_or_default();
				format!("ACCEPTED {name}\n{}LOGININFOEND\n", self.flood)
			} else if !logged_in {
				return;
			} else if line.starts_with("JOINBATTLE ") {
				self.join.clone()
			} else {
				String::new()
			};
			heard.lock().unwrap().push(line);
			let _ = write.write_all(said.as_bytes()).await;
		}
	}
}
