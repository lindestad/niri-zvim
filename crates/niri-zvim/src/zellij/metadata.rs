use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    fs,
    hash::{Hash, Hasher},
    io::{BufRead, BufReader},
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
};

use tokio::{
    sync::mpsc,
    time::{Duration, sleep},
};

use super::bridge::RefreshEvent;

pub(super) async fn watch_session_metadata(
    metadata: PathBuf,
    refreshes: mpsc::UnboundedSender<RefreshEvent>,
) {
    let mut last_topology = metadata_topology_stamp(&metadata);
    loop {
        sleep(Duration::from_millis(50)).await;
        let topology = metadata_topology_stamp(&metadata);
        if topology == last_topology {
            continue;
        }
        sleep(Duration::from_millis(20)).await;
        last_topology = metadata_topology_stamp(&metadata);
        if refreshes.send(RefreshEvent::MetadataChanged).is_err() {
            break;
        }
    }
}

pub(super) fn session_info_dir() -> PathBuf {
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .unwrap_or_else(|| PathBuf::from("."));
    cache.join("zellij/contract_version_1/session_info")
}

fn metadata_topology_stamp(path: &Path) -> Option<u64> {
    let contents = fs::read_to_string(path).ok()?;
    Some(metadata_topology_fingerprint(&contents))
}

fn metadata_topology_fingerprint(contents: &str) -> u64 {
    const STATE_FIELDS: &[&str] = &[
        "position ",
        "active ",
        "are_floating_panes_visible ",
        "id ",
        "is_plugin ",
        "is_focused ",
        "is_floating ",
        "is_suppressed ",
        "pane_x ",
        "pane_y ",
        "pane_rows ",
        "pane_columns ",
        "pane_id type=",
        "is_selectable ",
        "tab_position ",
    ];
    let mut hasher = DefaultHasher::new();
    for line in contents.lines().map(str::trim) {
        if STATE_FIELDS.iter().any(|field| line.starts_with(field)) {
            line.hash(&mut hasher);
        }
    }
    hasher.finish()
}

pub(super) fn plugin_path() -> PathBuf {
    if let Some(path) = std::env::var_os("NIRI_ZVIM_ZELLIJ_PLUGIN") {
        return path.into();
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    config.join("zellij/plugins/niri-zvim.wasm")
}

pub(super) fn socket_dir() -> PathBuf {
    let root = std::env::var_os("ZELLIJ_SOCKET_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_RUNTIME_DIR").map(|runtime| PathBuf::from(runtime).join("zellij"))
        })
        .unwrap_or_else(|| PathBuf::from("/tmp/zellij"));
    root.join("contract_version_1")
}

#[derive(Default)]
pub(super) struct SessionSockets {
    // Older releases use the session name itself as the socket filename.
    names: BTreeMap<String, Option<String>>,
}

impl SessionSockets {
    pub(super) fn scan(&mut self, sockets: &Path, info: &Path) {
        let mut live = BTreeMap::new();
        if let Ok(entries) = fs::read_dir(sockets) {
            for entry in entries.flatten() {
                if !entry.file_type().is_ok_and(|kind| kind.is_socket()) {
                    continue;
                }
                let Ok(id) = entry.file_name().into_string() else {
                    continue;
                };
                // Cache the name while the socket lives. Metadata can briefly be
                // empty while Zellij rewrites it after a pane change.
                let name = self
                    .names
                    .remove(&id)
                    .flatten()
                    .or_else(|| session_name(&session_metadata_path(info, &id)));
                live.insert(id, name);
            }
        }
        self.names = live;
    }

    pub(super) fn pending_metadata(&self) -> bool {
        self.names.values().any(Option::is_none)
    }

    pub(super) fn socket_id(&self, session: &str) -> Option<&str> {
        if session.is_empty() || session.contains('/') || matches!(session, "." | "..") {
            return None;
        }
        self.names.iter().find_map(|(id, name)| {
            (name.as_deref().unwrap_or(id) == session).then_some(id.as_str())
        })
    }
}

fn session_name(metadata: &Path) -> Option<String> {
    let file = fs::File::open(metadata).ok()?;
    let header = BufReader::new(file).lines().next()?.ok()?;
    serde_json::from_str(header.strip_prefix("name ")?).ok()
}

pub(super) fn session_metadata_path(info: &Path, id: &str) -> PathBuf {
    info.join(id).join("session-metadata.kdl")
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    #[test]
    fn resolves_live_socket_ids_even_when_metadata_arrives_late() {
        let tmp = tempfile::tempdir().unwrap();
        let sockets = tmp.path().join("sockets");
        let info = tmp.path().join("session_info");
        let id = "dc799e98cc50";
        fs::create_dir(&sockets).unwrap();
        fs::create_dir_all(info.join(id)).unwrap();
        let socket = sockets.join(id);
        let _listener = UnixListener::bind(&socket).unwrap();
        let mut sessions = SessionSockets::default();
        sessions.scan(&sockets, &info);
        assert!(sessions.pending_metadata());
        assert_eq!(sessions.socket_id("dev"), None);

        let metadata = info.join(id).join("session-metadata.kdl");
        fs::write(&metadata, "name \"dev\"\ntabs {\n    name \"other\"\n}").unwrap();
        sessions.scan(&sockets, &info);
        assert!(!sessions.pending_metadata());
        assert_eq!(sessions.socket_id("dev"), Some(id));
        assert_eq!(sessions.socket_id("other"), None);
        assert_eq!(sessions.socket_id(id), None);

        fs::write(&metadata, "").unwrap();
        sessions.scan(&sockets, &info);
        assert_eq!(sessions.socket_id("dev"), Some(id));
        fs::remove_file(socket).unwrap();
        sessions.scan(&sockets, &info);
        assert_eq!(sessions.socket_id("dev"), None);
    }

    #[test]
    fn accepts_named_sockets_but_ignores_lock_files() {
        let tmp = tempfile::tempdir().unwrap();
        let _listener = UnixListener::bind(tmp.path().join("work")).unwrap();
        fs::write(tmp.path().join(".work.lock"), "").unwrap();
        let mut sessions = SessionSockets::default();
        sessions.scan(tmp.path(), tmp.path());
        assert_eq!(sessions.socket_id("work"), Some("work"));
        assert_eq!(sessions.socket_id(".work.lock"), None);
    }

    #[test]
    fn rejects_ghostty_titles_that_are_not_session_names() {
        for title in ["", ".", "..", "/home/user", "project/src"] {
            let mut sessions = SessionSockets::default();
            sessions.names.insert("socket".into(), Some(title.into()));
            assert_eq!(sessions.socket_id(title), None, "accepted {title:?}");
        }
    }

    #[test]
    fn metadata_fingerprint_ignores_cursor_but_tracks_topology() {
        let first = "id 1\npane_columns 40\ncursor_coordinates_in_pane 2 3\n";
        let moved_cursor = "id 1\npane_columns 40\ncursor_coordinates_in_pane 9 8\n";
        let resized = "id 1\npane_columns 80\ncursor_coordinates_in_pane 9 8\n";

        assert_eq!(
            metadata_topology_fingerprint(first),
            metadata_topology_fingerprint(moved_cursor)
        );
        assert_ne!(
            metadata_topology_fingerprint(first),
            metadata_topology_fingerprint(resized)
        );
    }

    #[test]
    fn metadata_fingerprint_tracks_client_pane_history() {
        let first = "pane_id type=\"terminal\" 0\npane_id type=\"terminal\" 1\n";
        let second = "pane_id type=\"terminal\" 1\npane_id type=\"terminal\" 0\n";

        assert_ne!(
            metadata_topology_fingerprint(first),
            metadata_topology_fingerprint(second)
        );
    }
}
