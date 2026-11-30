use std::{
    collections::BTreeMap,
    fs, io,
    path::Path,
    sync::{Arc, mpsc},
    thread,
};

use steel_extension_api::players::Uuid;

use super::catalog::{DEFAULT_QUICK, Product};
use crate::{Mutex, lock};

type Presets = BTreeMap<String, Vec<Product>>;
const QUICK_CAPACITY: usize = 21;

pub(super) struct Preferences {
    values: Arc<Mutex<Presets>>,
    writer: Mutex<Option<Writer>>,
}

struct Writer {
    pending: mpsc::SyncSender<()>,
    worker: thread::JoinHandle<Result<(), String>>,
}

impl Preferences {
    pub fn load(directory: &Path) -> Result<Self, String> {
        fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        let path = directory.join("quickbuy.toml");
        let presets: Presets = match fs::read_to_string(&path) {
            Ok(text) => {
                toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Presets::new(),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        for (uuid, products) in &presets {
            let duplicate = products
                .iter()
                .enumerate()
                .any(|(index, product)| products[..index].contains(product));
            if Uuid::parse(uuid).is_none() || products.len() > QUICK_CAPACITY || duplicate {
                return Err(format!("Ungültiger Schnelleinkauf für {uuid}"));
            }
        }

        let values = Arc::new(Mutex::new(presets));
        let records = Arc::clone(&values);
        let (pending, requests) = mpsc::sync_channel(1);
        // A single writer keeps file I/O off the tick and packet threads. A pending notification
        // covers all changes up to the moment the writer captures the next snapshot.
        let worker = thread::Builder::new()
            .name("bedwars-quickbuy".into())
            .spawn(move || {
                let mut last_write = Ok(());
                while requests.recv().is_ok() {
                    let snapshot = lock(&records).clone();
                    last_write = save(&path, &snapshot);
                    if let Err(error) = &last_write {
                        eprintln!("Bedwars Schnelleinkauf: {error}");
                    }
                }
                last_write
            })
            .map_err(|error| error.to_string())?;

        Ok(Self {
            values,
            writer: Mutex::new(Some(Writer { pending, worker })),
        })
    }

    pub fn get(&self, player: Uuid) -> Vec<Product> {
        lock(&self.values)
            .get(&player.to_string())
            .cloned()
            .unwrap_or_else(|| DEFAULT_QUICK.to_vec())
    }

    pub fn toggle(&self, player: Uuid, product: Product) -> Result<(), String> {
        let writer = lock(&self.writer);
        let writer = writer.as_ref().ok_or("Der Schnelleinkauf wurde beendet")?;
        let mut presets = lock(&self.values);
        let list = presets
            .entry(player.to_string())
            .or_insert_with(|| DEFAULT_QUICK.to_vec());
        if let Some(index) = list.iter().position(|&entry| entry == product) {
            list.remove(index);
        } else if list.len() < QUICK_CAPACITY {
            list.push(product);
        } else {
            return Err("Schnelleinkauf ist voll".into());
        }
        match writer.pending.try_send(()) {
            Ok(()) | Err(mpsc::TrySendError::Full(())) => Ok(()),
            Err(mpsc::TrySendError::Disconnected(())) => {
                Err("Schnelleinkauf konnte nicht gespeichert werden".into())
            }
        }
    }

    pub fn shutdown(&self) -> Result<(), String> {
        let Some(Writer { pending, worker }) = lock(&self.writer).take() else {
            return Ok(());
        };
        drop(pending);
        worker
            .join()
            .map_err(|_| "Hintergrundspeicher für den Schnelleinkauf ist ausgefallen".to_owned())?
    }
}

fn save(path: &Path, snapshot: &Presets) -> Result<(), String> {
    let encoded = toml::to_string(snapshot).map_err(|error| error.to_string())?;
    let temporary = path.with_extension("toml.tmp");
    fs::write(&temporary, encoded).map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::rename(&temporary, path).map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shutdown_flushes_the_latest_quick_buy_selection() -> Result<(), String> {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("bedwars-quickbuy-{}-{nonce}", std::process::id()));
        let player = Uuid::default();
        let preferences = Preferences::load(&directory)?;
        preferences.toggle(player, Product::Wool)?;
        preferences.toggle(player, Product::Obsidian)?;
        preferences.shutdown()?;

        let restored = Preferences::load(&directory)?;
        let items = restored.get(player);
        assert!(!items.contains(&Product::Wool));
        assert!(items.contains(&Product::Obsidian));
        restored.shutdown()?;
        fs::remove_dir_all(directory).map_err(|error| error.to_string())
    }
}
