use super::*;
use id3::{
    Tag, TagLike, Version,
    frame::{Picture, PictureType},
};
use lofty::{prelude::*, probe::Probe};
use std::collections::{BTreeMap, HashMap};

pub fn audio(s: &str) -> bool {
    matches!(
        s.rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "mp3"
            | "flac"
            | "aac"
            | "m4a"
            | "opus"
            | "ogg"
            | "wav"
            | "wma"
            | "aiff"
            | "alac"
            | "webm"
            | "mp4"
    )
}
pub fn art(st: &State, id: &str, data: &[u8]) -> Result<V> {
    let ext = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if data.starts_with(&[255, 216, 255]) {
        "jpg"
    } else if data.get(8..12) == Some(b"WEBP") {
        "webp"
    } else {
        return Err("Неподдерживаемое изображение".into());
    };
    let filename = format!("{}.{ext}", key(id));
    fs::write(st.dir.join("album-art").join(&filename), data)?;
    Ok(json!(format!("atom://art/{filename}")))
}
fn set_art(tag: &mut Tag, bytes: &[u8]) {
    tag.remove_all_pictures();
    tag.add_frame(Picture {
        mime_type: if bytes.starts_with(b"\x89PNG") {
            "image/png"
        } else {
            "image/jpeg"
        }
        .into(),
        picture_type: PictureType::CoverFront,
        description: String::new(),
        data: bytes.to_vec(),
    });
}
fn fields(tag: &mut Tag, data: &V) {
    if let Some(v) = data["title"].as_str() {
        tag.set_title(v);
    }
    if let Some(v) = data["artist"].as_str() {
        tag.set_artist(v);
    }
    if let Some(v) = data["album"].as_str() {
        tag.set_album(v);
    }
    if let Some(v) = data["genre"].as_str() {
        tag.set_genre(v);
    }
    if let Ok(y) = data["year"].to_string().trim_matches('"').parse() {
        tag.set_year(y)
    } else if data.get("year").is_some() {
        tag.remove_year()
    }
}
pub fn write_tags(t: &mut V, patch: &V) -> Result<()> {
    let path = s(&t["filePath"]).to_owned();
    if dav::remote(&path) || !path.to_lowercase().ends_with(".mp3") {
        return Ok(());
    }
    let mut tag = match Tag::read_from_path(&path) {
        Ok(x) => x,
        Err(e) if matches!(e.kind, id3::ErrorKind::NoTag) => Tag::new(),
        Err(e) => return Err(e.into()),
    };
    fields(&mut tag, patch);
    if patch["isCoverRemoved"] == true {
        tag.remove_all_pictures();
    }
    if let Some(p) = patch["customCoverPath"].as_str().filter(|x| !x.is_empty()) {
        set_art(&mut tag, &fs::read(p)?);
    }
    tag.write_to_path(&path, Version::Id3v23)?;
    let stat = fs::metadata(path)?;
    t["mtime"] = json!(mtime(&stat));
    t["size"] = json!(stat.len());
    Ok(())
}
#[napi]
pub fn select_stream(options: V) -> Option<V> {
    list(&options)
        .iter()
        .filter(|v| v["url"].is_string())
        .min_by_key(|v| {
            let format = &v["format"];
            match (
                s(&format["protocol"]),
                s(&format["mime_type"]).contains("mpeg"),
            ) {
                ("progressive", true) => 0,
                ("progressive", false) => 1,
                ("hls", true) => 2,
                _ => 3,
            }
        })
        .cloned()
}

#[napi]
pub async fn save_download(
    folder: String,
    audio: napi::bindgen_prelude::Buffer,
    metadata: V,
    picture: Option<napi::bindgen_prelude::Buffer>,
) -> napi::Result<V> {
    tokio::task::spawn_blocking(move || {
        write_download(Path::new(&folder), &audio, metadata, picture.as_deref()).map_err(error)
    })
    .await
    .map_err(error)?
}

fn write_download(folder: &Path, audio: &[u8], metadata: V, picture: Option<&[u8]>) -> Result<V> {
    use std::io::Write;
    let clean = |part: &str| {
        part.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "_")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let title = clean(s(&metadata["title"]));
    let name = if let Some(prefix) = metadata["prefix"].as_str() {
        format!("{}. {title}", clean(prefix))
    } else {
        format!("{} - {title}", clean(s(&metadata["artist"])))
    };
    fs::create_dir_all(folder)?;
    let mut tag = Tag::new();
    fields(&mut tag, &metadata);
    tag.set_text("TENC", "SoundCloud");
    if let Some(n) = metadata["trackNumber"].as_u64() {
        tag.set_track(n as u32)
    }
    if let Some(p) = picture {
        set_art(&mut tag, p)
    }

    let mut start = 0;
    if audio.starts_with(b"ID3") && audio.len() >= 10 {
        let size = audio[6..10]
            .iter()
            .fold(0usize, |x, b| (x << 7) | usize::from(b & 127));
        if size + 10 < audio.len() {
            start = size + 10
        }
    }
    // Reserve a new name atomically. Stream the tag and audio as separate writes.
    for counter in 0..10000 {
        let filename = if counter == 0 {
            format!("{name}.mp3")
        } else {
            format!("{name} ({counter}).mp3")
        };
        let path = folder.join(&filename);
        let mut file = match fs::File::create_new(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        };
        let write = (|| -> Result<()> {
            tag.write_to(&mut file, Version::Id3v23)?;
            file.write_all(&audio[start..])?;
            file.flush()?;
            Ok(())
        })();
        if let Err(e) = write {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(e);
        }
        return Ok(json!({"success":true,"filePath":path,"filename":filename}));
    }
    Err("Не удалось выбрать свободное имя файла".into())
}
fn mtime(stat: &fs::Metadata) -> u64 {
    stat.modified()
        .ok()
        .and_then(|v| v.duration_since(UNIX_EPOCH).ok())
        .unwrap_or_default()
        .as_millis() as u64
}
fn tags(st: &State, t: &mut V, file: lofty::file::TaggedFile) {
    t["duration"] = json!(file.properties().duration().as_secs_f64().round());
    t["bitrate"] = json!(file.properties().audio_bitrate());
    if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
        for (field, val) in [
            ("title", tag.title()),
            ("artist", tag.artist()),
            ("album", tag.album()),
            ("genre", tag.genre()),
        ] {
            if let Some(v) = val.filter(|v| !v.trim().is_empty()) {
                t[field] = json!(v.trim());
            }
        }
        t["year"] = json!(tag.year());
        t["discNumber"] = json!(tag.disk());
        t["trackNumber"] = json!(tag.track());
        if let Some(pic) = tag.pictures().first() {
            t["coverArt"] = art(st, s(&t["id"]), pic.data()).unwrap_or_default();
        }
        let info = format!(
            "{} {} {} {}",
            tag.comment().unwrap_or_default(),
            tag.get_string(&ItemKey::EncodedBy).unwrap_or_default(),
            s(&t["genre"]),
            s(&t["album"])
        )
        .to_lowercase();
        if info.contains("soundcloud") {
            t["source"] = json!("soundcloud")
        } else if info.contains("yandex") || info.contains("яндекс") {
            t["source"] = json!("yandex")
        }
        if matches!(
            s(&t["album"]),
            "SoundCloud" | "Яндекс Музыка" | "Yandex Music" | "Неизвестный альбом"
        ) {
            t["album"] = t["subfolderAlbum"].clone();
        }
    }
}
pub struct FileInfo {
    pub size: u64,
    pub time: u64,
    pub root: String,
}
pub fn scan(st: &State, old: &[V], roots: &[String], auth: &V) -> Result<Vec<V>> {
    let mut files = BTreeMap::new();
    let mut images = HashMap::new();
    let mut server = None;
    for root in roots {
        if dav::remote(root) {
            let dav = dav::Server::new(auth)?;
            dav.walk(root, &mut files, &mut images)?;
            server = Some(dav);
        } else {
            if !Path::new(root).is_dir() {
                return Err(format!("Папка недоступна: {root}").into());
            }
            for item in walkdir::WalkDir::new(root).into_iter().filter_entry(|e| {
                e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.')
            }) {
                let item = item?;
                if !item.file_type().is_file() {
                    continue;
                }
                let path = item.path().to_string_lossy().into_owned();
                if audio(&path) {
                    let stat = item.metadata()?;
                    files.entry(path).or_insert(FileInfo {
                        root: root.clone(),
                        time: mtime(&stat),
                        size: stat.len(),
                    });
                } else if is_cover(&path)
                    && let Some(parent) = item.path().parent()
                {
                    images.insert(parent.to_string_lossy().into_owned(), path);
                }
            }
        }
    }
    let cached: HashMap<_, _> = old.iter().map(|t| (s(&t["filePath"]), t)).collect();
    let total = files.len();
    let mut next = Vec::with_capacity(total);
    let mut covers = HashMap::new();
    for (i, (path, info)) in files.into_iter().enumerate() {
        let network = dav::remote(&path);
        let basename = path.rsplit(['\\', '/']).next().unwrap_or("");
        let name = if network {
            dav::decode(basename)
        } else {
            basename.to_owned()
        };
        if i % 10 == 0 || i + 1 == total {
            st.report(
                "scan",
                json!({"processed":i+1,"total":total,"currentFile":name}),
            );
        }
        let mut t = if let Some(t) = cached.get(path.as_str()).filter(|t| {
            t["size"].as_u64() == Some(info.size)
                && t["mtime"].as_f64().unwrap_or_default() as u64 == info.time
        }) {
            (*t).clone()
        } else {
            let relative = path
                .strip_prefix(&info.root)
                .unwrap_or(&path)
                .trim_start_matches(['\\', '/']);
            let sub = relative.split_once(['\\', '/']).map(|p| {
                if network {
                    dav::decode(p.0)
                } else {
                    p.0.to_owned()
                }
            });
            let mut t = json!({"id":key(&path),"filePath":path,"filename":name,"title":Path::new(&name).file_stem().unwrap_or_default().to_string_lossy(),
                "artist":"Неизвестный исполнитель","album":sub.as_deref().unwrap_or(""),"subfolderAlbum":sub,"duration":0,"size":info.size,"mtime":info.time,"source":"local","coverArt":null});
            if network {
                if let Some(dav) = &server
                    && let Ok(probe) = Probe::new(dav.reader(&path, info.size)).guess_file_type()
                    && let Ok(file) = probe.read()
                {
                    tags(st, &mut t, file);
                }
                if t["duration"] == 0 && t["bitrate"].as_u64().unwrap_or_default() > 0 {
                    t["duration"] = json!(info.size / 125 / t["bitrate"].as_u64().unwrap());
                }
            } else if let Ok(file) = Probe::open(&path).and_then(|p| p.read()) {
                tags(st, &mut t, file);
            }
            t
        };
        let dir = path.rsplit_once(['\\', '/']).map_or("", |x| x.0);
        if let Some(pic) = images.get(dir) {
            let cover = covers.entry(dir.to_owned()).or_insert_with(|| {
                let bytes = if network {
                    server.as_ref().and_then(|d| d.image(pic).ok())
                } else {
                    fs::read(pic).ok()
                };
                bytes
                    .and_then(|v| art(st, dir, &v).ok())
                    .unwrap_or_default()
            });
            t["folderCover"] = cover.clone();
        }
        next.push(t);
    }
    Ok(next)
}
pub fn is_cover(path: &str) -> bool {
    matches!(
        path.rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .to_lowercase()
            .as_str(),
        "cover.jpg"
            | "cover.jpeg"
            | "cover.png"
            | "folder.jpg"
            | "folder.png"
            | "front.jpg"
            | "front.png"
            | "artwork.jpg"
    )
}
