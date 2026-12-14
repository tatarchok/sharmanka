mod catalog;
mod dav;
mod media;
mod online;
mod player;
mod proxy;

use napi_derive::napi;
use serde_json::{Value as V, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::UNIX_EPOCH,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
fn error(e: impl ToString) -> napi::Error {
    napi::Error::from_reason(e.to_string())
}
fn lock<T>(x: &Mutex<T>) -> MutexGuard<'_, T> {
    x.lock().unwrap_or_else(|e| e.into_inner())
}
fn s(x: &V) -> &str {
    x.as_str().unwrap_or("")
}
fn list(x: &V) -> &[V] {
    x.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn key(x: &str) -> String {
    format!("{:x}", md5::compute(x.to_lowercase()))
}
fn now() -> u64 {
    UNIX_EPOCH.elapsed().unwrap_or_default().as_millis() as u64
}
fn merge(to: &mut V, from: &V) {
    if to.is_object()
        && let Some(map) = from.as_object()
    {
        for (k, v) in map {
            merge(&mut to[k], v)
        }
    } else {
        *to = from.clone()
    }
}
fn read(path: &Path) -> Result<V> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn save(path: &Path, data: &impl serde::Serialize) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec(data)?)?;
    fs::rename(tmp, path)?;
    Ok(())
}
struct State {
    dir: PathBuf,
    config: Mutex<V>,
    tracks: Mutex<Option<Vec<V>>>,
    progress: Mutex<V>,
    covers_busy: std::sync::atomic::AtomicBool,
}
impl State {
    fn update(&self, apply: impl FnOnce(&mut V) -> Result<()>) -> Result<()> {
        let mut current = lock(&self.config);
        let mut next = current.clone();
        apply(&mut next)?;
        if *current != next {
            save(&self.dir.join("config.json"), &next)?;
            *current = next;
        }
        Ok(())
    }
    fn report(&self, channel: &str, event: V) {
        lock(&self.progress)[channel] = event;
    }
}

#[napi]
pub struct Core {
    shared: Arc<State>,
}

#[napi]
impl Core {
    #[napi(constructor)]
    pub fn new(path: String, legacy: Vec<String>) -> napi::Result<Self> {
        let dir = PathBuf::from(path);
        fs::create_dir_all(dir.join("album-art")).map_err(error)?;
        let mut config: V = serde_json::from_str(include_str!("defaults.json")).map_err(error)?;
        let target = dir.join("config.json");
        if let Some(path) = std::iter::once(target.clone())
            .chain(
                legacy
                    .into_iter()
                    .map(|p| PathBuf::from(p).join("config.json")),
            )
            .find(|p| p.is_file())
        {
            let old = read(&path).map_err(error)?;
            merge(&mut config, &old);
            if path != target {
                save(&target, &config).map_err(error)?;
            }
        }
        Ok(Self {
            shared: Arc::new(State {
                dir,
                config: Mutex::new(config),
                tracks: Mutex::new(None),
                progress: Mutex::new(json!({})),
                covers_busy: false.into(),
            }),
        })
    }
    #[napi]
    pub fn get(&self, field: Option<String>) -> V {
        let cfg = lock(&self.shared.config);
        field.map_or_else(|| cfg.clone(), |k| cfg[k].clone())
    }
    #[napi]
    pub fn set(&self, field: String, value: V) -> napi::Result<()> {
        self.shared
            .update(|cfg| {
                cfg[field] = value;
                Ok(())
            })
            .map_err(error)
    }
    #[napi]
    pub fn save(&self, mut patch: V) -> napi::Result<()> {
        // A renderer may still have the snapshot from before the last like / playlist edit.
        if !patch.is_object()
            || ["library", "settings", "proxy"]
                .iter()
                .any(|key| patch.get(key).is_some_and(|v| !v.is_object()))
        {
            return Err(error("Некорректная конфигурация"));
        }
        if let Some(l) = patch.get_mut("library").and_then(V::as_object_mut) {
            for field in ["likedTrackIds", "albums", "playlists", "remote"] {
                l.remove(field);
            }
        }
        self.shared
            .update(|cfg| {
                if let Some(library) = patch.get_mut("library").and_then(V::as_object_mut)
                    && library.get("musicFolder") == Some(&cfg["library"]["musicFolder"])
                {
                    // Preserve extra album folders added since the settings snapshot.
                    library.remove("folders");
                }
                merge(cfg, &patch);
                Ok(())
            })
            .map_err(error)
    }
    #[napi]
    pub fn progress(&self, kind: String) -> V {
        lock(&self.shared.progress)[kind].take()
    }
    // A single JSON string for the result avoids thousands of N-API property calls.
    #[napi]
    pub async fn run(&self, cmd: String, args: V, auth: V) -> napi::Result<String> {
        let state = self.shared.clone();
        napi::tokio::task::spawn_blocking(move || -> napi::Result<String> {
            let value = match cmd.as_str() {
                "remote:test" => dav::test(&args[0]),
                "remote:upload" => dav::upload(&auth, s(&args[0]), s(&args[1])),
                "lyrics:get" => online::lyrics(&args[0]),
                "find-covers" => online::covers(&state),
                _ => state.command(&cmd, &args, &auth),
            }
            .map_err(error)?;
            serde_json::to_string(&value).map_err(error)
        })
        .await
        .map_err(error)?
    }
}
