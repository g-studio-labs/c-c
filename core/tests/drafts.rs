//! Lo escrito sin mandar (`drafts.rs`): es de quien lo escribió.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{Config, Core, Listener, Session, Storage};
use serde_json::json;

#[derive(Default)]
struct MemoryStorage(Mutex<HashMap<String, String>>);

impl Storage for MemoryStorage {
    fn get(&self, key: &str) -> Option<String> {
        self.0.lock().unwrap().get(key).cloned()
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(key.into(), value.into());
        Ok(())
    }
    fn remove(&self, key: &str) {
        self.0.lock().unwrap().remove(key);
    }
}

struct Quiet;

impl Listener for Quiet {
    fn session_changed(&self, _session: Option<Session>) {}
}

fn sign_in(core: &Core, id: &str) {
    let person = serde_json::from_value(json!({ "id": id, "username": id })).unwrap();
    core.sign_in(person, format!("access-{id}"), format!("refresh-{id}")).unwrap();
}

/// Roturas que atrapa: el texto de Ana a la vista de Bob; el de Ana perdido
/// porque entró Bob; guardar bajo quien esté dentro y no bajo quien escribía;
/// un texto borrado que vuelve.
#[tokio::test]
async fn a_draft_belongs_to_who_wrote_it() {
    let core = Core::new(Config::new("http://127.0.0.1:9"), Arc::new(MemoryStorage::default()), Arc::new(Quiet)).unwrap();
    assert_eq!(core.draft("task:t1"), None);

    sign_in(&core, "ana");
    core.keep_draft("ana", "task:t1", "half a thought");
    core.keep_draft("ana", "task:t2", "another");
    assert_eq!(core.draft("task:t1").as_deref(), Some("half a thought"));

    sign_in(&core, "bob");
    assert_eq!(core.draft("task:t1"), None);
    // La última tecla de Ana llega cuando ya está Bob.
    core.keep_draft("ana", "task:t1", "half a thought, finished");
    assert_eq!(core.draft("task:t1"), None);

    sign_in(&core, "ana");
    assert_eq!(core.draft("task:t1").as_deref(), Some("half a thought, finished"));
    core.keep_draft("ana", "task:t1", "");
    assert_eq!(core.draft("task:t1"), None);
    assert_eq!(core.draft("task:t2").as_deref(), Some("another"));
}
