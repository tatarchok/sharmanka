use super::*;
use std::collections::{BTreeMap, HashMap, HashSet};

pub fn roots(l: &V) -> Vec<String> {
    let mut paths = Vec::new();
    for x in std::iter::once(&l["musicFolder"]).chain(list(&l["folders"])) {
        let p = s(x).trim();
        if !p.is_empty() && !paths.iter().any(|a: &String| a.eq_ignore_ascii_case(p)) {
            paths.push(p.to_string());
        }
    }
    paths
}
fn inside(root: &str, path: &str) -> bool {
    if dav::remote(root) {
        return dav::inside(root, path);
    }
    Path::new(&path.to_lowercase()).starts_with(root.to_lowercase())
}
fn all(tracks: &[V], l: &V) -> Vec<V> {
    let likes: HashSet<_> = list(&l["likedTrackIds"]).iter().map(s).collect();
    let mut out = tracks.to_vec();
    for t in &mut out {
        t["isLiked"] = json!(likes.contains(s(&t["id"])));
    }
    out.sort_by_key(|t| std::cmp::Reverse(t["mtime"].as_f64().unwrap_or_default() as u64));
    out
}
fn index(ts: &[V]) -> HashMap<&str, &V> {
    ts.iter().map(|t| (s(&t["id"]), t)).collect()
}
fn playlists(ts: &[V], l: &V) -> V {
    let by_id = index(ts);
    let mut items = list(&l["playlists"]).to_vec();
    for p in &mut items {
        let tracks: Vec<_> = list(&p["trackIds"])
            .iter()
            .filter_map(|id| by_id.get(s(id)))
            .collect();
        p["coverArt"] = json!(tracks.iter().find_map(|t| t["coverArt"].as_str()));
        p["tracksCount"] = json!(tracks.len());
        p["tracks"] = json!(tracks);
    }
    V::Array(items)
}
fn parent(p: &str) -> &str {
    p.rsplit_once(['\\', '/']).map_or("", |x| x.0)
}
fn name(p: &str) -> String {
    let n = p.rsplit(['\\', '/']).next().unwrap_or("");
    if dav::remote(p) {
        dav::decode(n)
    } else {
        n.to_owned()
    }
}
fn common<'a>(ts: &[&'a V], k: &str) -> Option<&'a str> {
    let mut counts = BTreeMap::new();
    for t in ts {
        let x = s(&t[k]);
        if !x.is_empty() {
            *counts.entry(x).or_insert(0) += 1;
        }
    }
    counts.into_iter().max_by_key(|x| x.1).map(|x| x.0)
}
pub fn albums(ts: &[V], l: &V) -> V {
    let roots = roots(l);
    let mut groups: BTreeMap<&str, Vec<&V>> = BTreeMap::new();
    let disc = regex::Regex::new(r"(?i)^(cd|disc|disk)\s*\d+$").unwrap();
    let overrides = list(&l["albums"]);
    for t in ts {
        let mut dir = parent(s(&t["filePath"]));
        if disc.is_match(&name(dir)) {
            dir = parent(dir)
        } else if roots.iter().any(|r| dir.eq_ignore_ascii_case(r))
            && !overrides.iter().any(|a| a["folderPath"] == dir)
        {
            continue;
        }
        if !dir.is_empty() {
            groups.entry(dir).or_default().push(t);
        }
    }
    let mut out = Vec::new();
    for (dir, mut tracks) in groups {
        tracks.sort_by(|a, b| {
            let order = |t: &V| {
                (
                    t["discNumber"].as_u64().unwrap_or(1),
                    t["trackNumber"].as_u64().unwrap_or(0),
                )
            };
            order(a)
                .cmp(&order(b))
                .then_with(|| s(&a["filename"]).cmp(s(&b["filename"])))
        });
        let id = format!("album_{}", key(dir));
        let title = name(dir);
        let mut item = json!({"id":id,"folderPath":dir,"title":common(&tracks,"album").unwrap_or(&title),
            "artist":common(&tracks,"artist").unwrap_or("Неизвестный исполнитель"),"year":tracks.iter().find_map(|t|t["year"].as_u64()),
            "source":tracks[0]["source"],"isCustom":false,"coverArt":tracks.iter().find_map(|t|t["folderCover"].as_str()).or_else(||tracks.iter().find_map(|t|t["coverArt"].as_str()))});
        if let Some(a) = overrides
            .iter()
            .find(|a| a["id"] == id || a["folderPath"] == dir)
        {
            merge(&mut item, a);
            item["isCustom"] = json!(true);
        }
        item["tracksCount"] = json!(tracks.len());
        item["totalDuration"] = json!(
            tracks
                .iter()
                .filter_map(|t| t["duration"].as_f64())
                .sum::<f64>()
        );
        item["tracks"] = json!(tracks);
        out.push(item);
    }
    let by_id = index(ts);
    for a in overrides {
        if out.iter().any(|x| x["id"] == a["id"]) {
            continue;
        }
        let tracks: Vec<_> = list(&a["trackIds"])
            .iter()
            .filter_map(|t| by_id.get(s(t)))
            .collect();
        if tracks.is_empty() {
            continue;
        }
        let mut item = a.clone();
        item["tracksCount"] = json!(tracks.len());
        item["totalDuration"] = json!(
            tracks
                .iter()
                .filter_map(|t| t["duration"].as_f64())
                .sum::<f64>()
        );
        item["tracks"] = json!(tracks);
        item["isCustom"] = json!(true);
        out.push(item);
    }
    out.sort_by(|a, b| s(&a["title"]).cmp(s(&b["title"])));
    V::Array(out)
}
pub fn unique(ids: &V) -> V {
    let mut seen = HashSet::new();
    V::Array(
        list(ids)
            .iter()
            .filter(|v| v.is_string() && seen.insert(s(v)))
            .cloned()
            .collect(),
    )
}
fn edit_playlist(l: &mut V, cmd: &str, a: &V) -> Result<()> {
    let ps = l["playlists"].as_array_mut().ok_or("Ошибка плейлистов")?;
    if cmd == "create-playlist" {
        let time = now();
        ps.push(json!({"name":a[0],"id":format!("pl_{time}_{:x}",rand::random::<u32>()),"createdAt":time,"trackIds":unique(&a[1])}));
    } else if cmd == "delete-playlist" {
        ps.retain(|p| p["id"] != a[0]);
    } else if let Some(p) = ps.iter_mut().find(|p| p["id"] == a[0]) {
        match cmd {
            "rename-playlist" => p["name"] = a[1].clone(),
            "set-playlist-tracks" => p["trackIds"] = unique(&a[1]),
            "remove-from-playlist" | "add-to-playlist" => {
                let ts = p["trackIds"].as_array_mut().ok_or("Ошибка списка")?;
                if cmd == "remove-from-playlist" {
                    ts.retain(|x| *x != a[1])
                } else if !ts.contains(&a[1]) {
                    ts.push(a[1].clone())
                }
            }
            _ => return Err("Неизвестная команда".into()),
        }
    }
    Ok(())
}
impl State {
    fn load(&self, roots: &[String]) -> Result<Vec<V>> {
        let cache = self.dir.join("library-cache.json");
        if !cache.exists() || roots.is_empty() {
            return Ok(vec![]);
        }
        let mut ts: Vec<V> = match serde_json::from_slice(&fs::read(&cache)?) {
            Ok(tracks) => tracks,
            Err(_) => {
                // Invalid caches are recoverable. Keep a copy and rescan the configured roots.
                fs::rename(
                    &cache,
                    self.dir.join(format!("library-cache-{}.invalid", now())),
                )?;
                return Ok(Vec::new());
            }
        };
        let covers = read(&self.dir.join("remote-covers.json")).unwrap_or_default();
        ts.retain_mut(|t| {
            let path = s(&t["filePath"]);
            if !roots.iter().any(|r| inside(r, path)) {
                return false;
            }
            if dav::remote(path) {
                let cover = &covers[parent(path).to_lowercase()];
                if cover.is_string() {
                    t["folderCover"] = cover.clone();
                }
                true
            } else {
                Path::new(path).is_file()
            }
        });
        Ok(ts)
    }
    pub fn cache(&self, tracks: &[V]) -> Result<()> {
        save(&self.dir.join("library-cache.json"), &tracks)
    }
    pub fn command(&self, cmd: &str, a: &V, auth: &V) -> Result<V> {
        let mut guard = lock(&self.tracks);
        let mut l = lock(&self.config)["library"].clone();
        let mut paths = roots(&l);
        if guard.is_none() {
            *guard = Some(self.load(&paths)?)
        }
        let tracks = guard.as_mut().unwrap();
        let id = &a[0];
        match cmd {
            "get-tracks" => Ok(V::Array(all(tracks, &l))),
            "get-albums" => Ok(albums(&all(tracks, &l), &l)),
            "get-playlists" => Ok(playlists(&all(tracks, &l), &l)),
            "toggle-like" => {
                let mut add = false;
                self.update(|cfg| {
                    let likes = cfg["library"]["likedTrackIds"]
                        .as_array_mut()
                        .ok_or("Ошибка избранного")?;
                    add = !likes.contains(id);
                    if add {
                        likes.push(id.clone())
                    } else {
                        likes.retain(|v| v != id)
                    }
                    Ok(())
                })?;
                Ok(json!(add))
            }
            "create-playlist"
            | "rename-playlist"
            | "delete-playlist"
            | "set-playlist-tracks"
            | "add-to-playlist"
            | "remove-from-playlist" => {
                self.update(|cfg| {
                    edit_playlist(&mut cfg["library"], cmd, a)?;
                    l = cfg["library"].clone();
                    Ok(())
                })?;
                Ok(playlists(&all(tracks, &l), &l))
            }
            "scan-folders" | "add-album-folder" => {
                let add = cmd == "add-album-folder";
                let path = s(id);
                if add {
                    if !Path::new(path).is_dir() {
                        return Err("Нужна папка альбома".into());
                    }
                    if !paths.iter().any(|r| inside(r, path)) {
                        paths.push(path.to_owned())
                    }
                }
                let next = media::scan(self, tracks, &paths, auth)?;
                if roots(&lock(&self.config)["library"]) != roots(&l) {
                    return Err("Изменились папки медиатеки".into());
                }
                if add {
                    if !next.iter().any(|t| inside(path, s(&t["filePath"]))) {
                        return Err("В папке нет музыки".into());
                    }
                    self.update(|cfg|{
                        let library=&mut cfg["library"];
                        library["folders"]=json!(paths);
                        let albums=library["albums"].as_array_mut().ok_or("Ошибка альбомов")?;
                        if !albums.iter().any(|x|x["folderPath"]==*id){
                            albums.push(json!({"id":format!("album_{}",key(path)),"folderPath":path,"title":name(path),
                                "trackIds":next.iter().filter(|t|inside(path,s(&t["filePath"]))).map(|t|&t["id"]).collect::<Vec<_>>()}));
                        }
                        l=library.clone();
                        Ok(())
                    })?;
                }
                self.cache(&next)?;
                *tracks = next;
                if !add {
                    return Ok(V::Array(all(tracks, &l)));
                }
                let items = albums(&all(tracks, &l), &l);
                Ok(
                    json!({"album":list(&items).iter().find(|x|x["folderPath"]==*id),"albums":items}),
                )
            }
            "update-track" | "update-album" => {
                let mut patch = id.clone();
                patch.as_object_mut().ok_or("Нет полей")?.retain(|k, _| {
                    matches!(
                        k.as_str(),
                        "id" | "title" | "artist" | "album" | "genre" | "year" | "coverArt"
                    )
                });
                if let Some(path) = id["customCoverPath"].as_str().filter(|p| !p.is_empty()) {
                    patch["coverArt"] = media::art(self, s(&id["id"]), &fs::read(path)?)?;
                }
                if id["isCoverRemoved"] == true {
                    patch["coverArt"] = V::Null;
                }
                if cmd == "update-track" {
                    let t = tracks
                        .iter_mut()
                        .find(|t| t["id"] == id["id"])
                        .ok_or("Трек не найден")?;
                    let mut next = t.clone();
                    merge(&mut next, &patch);
                    media::write_tags(&mut next, id)?;
                    *t = next;
                    let result = json!({"success":true,"track":t});
                    self.cache(tracks)?;
                    Ok(result)
                } else {
                    self.update(|cfg| {
                        let items = cfg["library"]["albums"]
                            .as_array_mut()
                            .ok_or("Нет альбомов")?;
                        if let Some(i) = items.iter_mut().find(|x| x["id"] == id["id"]) {
                            merge(i, &patch)
                        } else {
                            items.push(patch)
                        }
                        l = cfg["library"].clone();
                        Ok(())
                    })?;
                    Ok(albums(&all(tracks, &l), &l))
                }
            }
            "delete-track" | "delete-album" => {
                let album = cmd == "delete-album";
                let mut ids = HashSet::new();
                if album {
                    let items = albums(tracks, &l);
                    let item = list(&items)
                        .iter()
                        .find(|x| x["id"] == *id)
                        .ok_or("Альбом не найден")?;
                    ids.extend(list(&item["tracks"]).iter().map(|t| s(&t["id"]).to_owned()));
                } else {
                    ids.insert(s(id).to_owned());
                }
                if a[1] != false {
                    // Only delete indexed audio, never recursively delete an entire user directory.
                    for t in tracks.iter().filter(|t| ids.contains(s(&t["id"]))) {
                        let file = s(&t["filePath"]);
                        if !paths.iter().any(|r| inside(r, file)) || !media::audio(file) {
                            return Err("Файл вне медиатеки".into());
                        }
                        if dav::remote(file) {
                            dav::remove(auth, file)?
                        } else if Path::new(file).is_file() {
                            fs::remove_file(file)?
                        }
                    }
                }
                tracks.retain(|t| !ids.contains(s(&t["id"])));
                self.update(|cfg| {
                    let library = &mut cfg["library"];
                    let prune = |v: &mut V| {
                        if let Some(ts) = v.as_array_mut() {
                            ts.retain(|x| !ids.contains(s(x)))
                        }
                    };
                    prune(&mut library["likedTrackIds"]);
                    for group in ["albums", "playlists"] {
                        if let Some(items) = library[group].as_array_mut() {
                            if album && group == "albums" {
                                items.retain(|i| i["id"] != *id)
                            }
                            for item in items {
                                prune(&mut item["trackIds"])
                            }
                        }
                    }
                    l = library.clone();
                    Ok(())
                })?;
                self.cache(tracks)?;
                if album {
                    Ok(albums(&all(tracks, &l), &l))
                } else {
                    Ok(json!({"success":true,"trackId":id}))
                }
            }
            _ => Err(format!("Неизвестная команда {cmd}").into()),
        }
    }
}
