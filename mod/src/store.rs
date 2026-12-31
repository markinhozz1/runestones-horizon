//! Persistence backends. World state always goes through `world_data_files` at runtime.
//! FakeHost does not implement that service, so tests use [`MemoryStore`].

#[cfg(not(test))]
use crate::ids::SAVE_FILE;
#[cfg(not(test))]
use mod_api::{ConfigFileError, ConfigPath, ServerHost};
#[cfg(test)]
use std::collections::BTreeMap;
#[cfg(test)]
use std::sync::Mutex;

/// Read and write the world's runestone save blob.
pub trait WorldStore {
    fn read(&self) -> Result<Option<Vec<u8>>, String>;
    fn write(&self, bytes: &[u8]) -> Result<(), String>;
    fn write_named_backup(&self, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn read_named_backup(&self, name: &str) -> Result<Option<Vec<u8>>, String>;
}

/// In-memory store used by unit tests and as a fallback when the world files refuse a write.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryStore {
    bytes: Mutex<Option<Vec<u8>>>,
    backups: Mutex<BTreeMap<String, Vec<u8>>>,
}

#[cfg(test)]
pub fn test_store() -> &'static MemoryStore {
    static STORE: std::sync::OnceLock<MemoryStore> = std::sync::OnceLock::new();
    STORE.get_or_init(MemoryStore::new)
}

#[cfg(test)]
pub fn reset_test_store() {
    let _ = test_store().write(&[]);
    if let Ok(mut guard) = test_store().bytes.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = test_store().backups.lock() {
        guard.clear();
    }
}

#[cfg(test)]
impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[cfg(test)]
impl WorldStore for MemoryStore {
    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        match self.bytes.lock() {
            Ok(guard) => Ok(guard.clone()),
            Err(_) => Err("memory store lock poisoned".to_string()),
        }
    }

    fn write(&self, bytes: &[u8]) -> Result<(), String> {
        match self.bytes.lock() {
            Ok(mut guard) => {
                *guard = Some(bytes.to_vec());
                Ok(())
            }
            Err(_) => Err("memory store lock poisoned".to_string()),
        }
    }

    fn write_named_backup(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        match self.backups.lock() {
            Ok(mut guard) => {
                guard.insert(name.to_string(), bytes.to_vec());
                Ok(())
            }
            Err(_) => Err("memory store lock poisoned".to_string()),
        }
    }

    fn read_named_backup(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        match self.backups.lock() {
            Ok(guard) => Ok(guard.get(name).cloned()),
            Err(_) => Err("memory store lock poisoned".to_string()),
        }
    }
}

/// Runtime store bound to the current save's `horizon-mod-data/runestones/` folder.
#[cfg(not(test))]
pub struct HostStore<'a> {
    host: &'a dyn ServerHost,
}

#[cfg(not(test))]
impl<'a> HostStore<'a> {
    pub fn new(host: &'a dyn ServerHost) -> Self {
        Self { host }
    }
}

#[cfg(not(test))]
impl WorldStore for HostStore<'_> {
    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        let path = ConfigPath::new(SAVE_FILE).map_err(|err| format!("{err:?}"))?;
        match self.host.world_data_files().read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(ConfigFileError::NotFound) => Ok(None),
            Err(err) => Err(format!("{err:?}")),
        }
    }

    fn write(&self, bytes: &[u8]) -> Result<(), String> {
        let path = ConfigPath::new(SAVE_FILE).map_err(|err| format!("{err:?}"))?;
        self.host
            .world_data_files()
            .write(&path, bytes)
            .map_err(|err| format!("{err:?}"))
    }

    fn write_named_backup(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let path = ConfigPath::new(name).map_err(|err| format!("{err:?}"))?;
        self.host
            .world_data_files()
            .write(&path, bytes)
            .map_err(|err| format!("{err:?}"))
    }

    fn read_named_backup(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let path = ConfigPath::new(name).map_err(|err| format!("{err:?}"))?;
        match self.host.world_data_files().read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(ConfigFileError::NotFound) => Ok(None),
            Err(err) => Err(format!("{err:?}")),
        }
    }
}
