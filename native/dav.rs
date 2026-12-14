use super::*;
use reqwest::{
    Method,
    blocking::{Client, RequestBuilder},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Read,
    time::Duration,
};
use url::Url;

pub fn remote(x: &str) -> bool {
    x.starts_with("https://") || x.starts_with("http://")
}
pub fn decode(x: &str) -> String {
    percent_encoding::percent_decode_str(x)
        .decode_utf8_lossy()
        .into_owned()
}
fn segment(x: &str) -> String {
    let mut out = String::new();
    for b in decode(x).bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char)
        } else {
            out.push_str(&format!("%{b:02X}"))
        }
    }
    out
}
fn canonical(url: &Url) -> String {
    let parts = url
        .path()
        .split('/')
        .filter(|x| !x.is_empty())
        .map(segment)
        .collect::<Vec<_>>()
        .join("/");
    format!("{}/{}", url.origin().ascii_serialization(), parts)
}
pub fn inside(root: &str, path: &str) -> bool {
    let (Ok(r), Ok(p)) = (Url::parse(root), Url::parse(path)) else {
        return false;
    };
    if !remote(root)
        || r.origin() != p.origin()
        || !p.username().is_empty()
        || p.password().is_some()
    {
        return false;
    }
    if p.path().split('/').any(|x| {
        let v = decode(x);
        v.contains(['\\', '/']) || v == ".." || v == "."
    }) {
        return false;
    }
    let root = canonical(&r);
    let file = canonical(&p);
    file == root || file.starts_with(&format!("{}/", root.trim_end_matches('/')))
}
pub struct Server {
    root: String,
    user: String,
    password: String,
    http: Client,
}
struct Entry {
    path: String,
    dir: bool,
    size: u64,
    time: u64,
}
impl Server {
    pub fn new(auth: &V) -> Result<Self> {
        let root = s(&auth["url"]).to_owned();
        if !inside(&root, &root) {
            return Err("Проверьте адрес WebDAV".into());
        }
        Ok(Self {
            root,
            user: s(&auth["username"]).into(),
            password: s(&auth["password"]).into(),
            http: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(30))
                .build()?,
        })
    }
    fn request(&self, method: &str, path: &str) -> Result<RequestBuilder> {
        if !inside(&self.root, path) {
            return Err("Путь вне хранилища WebDAV".into());
        }
        let mut req = self
            .http
            .request(Method::from_bytes(method.as_bytes())?, path);
        if !self.user.is_empty() {
            req = req.basic_auth(&self.user, Some(&self.password))
        }
        Ok(req)
    }
    fn list(&self, dir: &str) -> Result<Vec<Entry>> {
        let base = Url::parse(&format!("{}/", dir.trim_end_matches('/')))?;
        let res=self.request("PROPFIND",base.as_str())?.header("Depth","1").header("Content-Type","application/xml")
            .body(r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/><d:getlastmodified/></d:prop></d:propfind>"#)
            .send()?.error_for_status()?;
        if !res.status().is_success() {
            return Err("Сервер перенаправляет запрос. Укажите конечный адрес WebDAV".into());
        }
        let xml = res.text()?;
        let doc = roxmltree::Document::parse(&xml)?;
        if doc.root_element().tag_name().name() != "multistatus" {
            return Err("Некорректный ответ WebDAV".into());
        }
        let mut entries = Vec::new();
        for row in doc
            .descendants()
            .filter(|n| n.tag_name().name() == "response")
        {
            let field = |k: &str| {
                row.descendants()
                    .find(|n| n.tag_name().name() == k)
                    .and_then(|n| n.text())
                    .unwrap_or_default()
            };
            let href = field("href");
            let target = base.join(href)?;
            if !inside(base.as_str(), target.as_str()) {
                continue;
            }
            let path = canonical(&target);
            let dir = row
                .descendants()
                .any(|n| n.tag_name().name() == "collection")
                || href.ends_with('/');
            if path == canonical(&base) {
                if !dir {
                    return Err("Это файл, а не папка".into());
                }
                continue;
            }
            let time = httpdate::parse_http_date(field("getlastmodified"))
                .ok()
                .and_then(|v| v.duration_since(UNIX_EPOCH).ok())
                .unwrap_or_default()
                .as_millis() as u64;
            entries.push(Entry {
                path,
                dir,
                time,
                size: field("getcontentlength").parse().unwrap_or_default(),
            });
        }
        Ok(entries)
    }
    pub fn walk(
        &self,
        root: &str,
        files: &mut BTreeMap<String, media::FileInfo>,
        images: &mut HashMap<String, String>,
    ) -> Result<()> {
        let mut todo = vec![(root.to_owned(), 0)];
        let mut seen = HashSet::new();
        while let Some((dir, depth)) = todo.pop() {
            if depth > 20 || !seen.insert(dir.clone()) {
                continue;
            }
            for item in self.list(&dir)? {
                if item.dir {
                    todo.push((item.path, depth + 1))
                } else if media::audio(&item.path) {
                    files.insert(
                        item.path,
                        media::FileInfo {
                            size: item.size,
                            time: item.time,
                            root: root.into(),
                        },
                    );
                } else if media::is_cover(&item.path) {
                    images.insert(dir.clone(), item.path);
                }
            }
        }
        Ok(())
    }
    pub fn image(&self, path: &str) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        self.request("GET", path)?
            .send()?
            .error_for_status()?
            .take(12 * 1024 * 1024)
            .read_to_end(&mut data)?;
        Ok(data)
    }

    pub fn reader<'a>(&'a self, path: &'a str, len: u64) -> RangeReader<'a> {
        RangeReader {
            server: self,
            path,
            len,
            pos: 0,
            blocks: BTreeMap::new(),
        }
    }
}

// Lofty may seek to the tail for ID3v1 or MP4 metadata. Read only the
// requested blocks and cap per-track I/O on malformed or unusually large tags.
pub struct RangeReader<'a> {
    server: &'a Server,
    path: &'a str,
    len: u64,
    pos: u64,
    blocks: BTreeMap<u64, Vec<u8>>,
}
impl std::io::Seek for RangeReader<'_> {
    fn seek(&mut self, from: std::io::SeekFrom) -> std::io::Result<u64> {
        use std::io::SeekFrom::*;
        self.pos = match from {
            Start(x) => Some(x),
            Current(x) => self.pos.checked_add_signed(x),
            End(x) => self.len.checked_add_signed(x),
        }
        .ok_or(std::io::ErrorKind::InvalidInput)?;
        Ok(self.pos)
    }
}
impl Read for RangeReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        use std::io::{Error, ErrorKind};
        if self.pos >= self.len || buf.is_empty() {
            return Ok(0);
        }
        const BLOCK: u64 = 128 * 1024;
        let begin = self.pos / BLOCK * BLOCK;
        if !self.blocks.contains_key(&begin) {
            if self.blocks.len() >= 32 {
                return Err(Error::other("Лимит чтения метаданных"));
            }
            let end = begin.saturating_add(BLOCK).min(self.len) - 1;
            let response = self
                .server
                .request("GET", self.path)
                .map_err(Error::other)?
                .header("Range", format!("bytes={begin}-{end}"))
                .send()
                .and_then(|r| r.error_for_status())
                .map_err(Error::other)?;
            if begin != 0 && response.status() != 206 {
                return Err(Error::other("WebDAV не поддерживает чтение диапазонов"));
            }
            let mut chunk = Vec::new();
            response.take(end - begin + 1).read_to_end(&mut chunk)?;
            self.blocks.insert(begin, chunk);
        }
        let bytes = self.blocks[&begin]
            .get((self.pos - begin) as usize..)
            .ok_or(ErrorKind::UnexpectedEof)?;
        let n = buf.len().min(bytes.len());
        buf[..n].copy_from_slice(&bytes[..n]);
        self.pos += n as u64;
        Ok(n)
    }
}

pub fn test(auth: &V) -> Result<V> {
    let d = Server::new(auth)?;
    let entries = d.list(&d.root)?;
    let folders = entries.iter().filter(|v| v.dir).count();
    Ok(json!({"success":true,"folders":folders,"files":entries.len()-folders}))
}
pub fn remove(auth: &V, path: &str) -> Result<()> {
    let res = Server::new(auth)?
        .request("DELETE", path)?
        .send()?
        .error_for_status()?;
    if !res.status().is_success() {
        return Err("Сервер не удалил трек".into());
    }
    Ok(())
}
pub fn upload(auth: &V, folder: &str, root: &str) -> Result<V> {
    let d = Server::new(auth)?;
    let mut count = 0;
    for entry in walkdir::WalkDir::new(folder).min_depth(1) {
        let e = entry?;
        let mut url = Url::parse(root)?;
        for part in e.path().strip_prefix(folder)?.components() {
            url.path_segments_mut()
                .map_err(|_| "Некорректный адрес")?
                .pop_if_empty()
                .push(&part.as_os_str().to_string_lossy());
        }
        let status = if e.file_type().is_dir() {
            let status = d.request("MKCOL", url.as_str())?.send()?.status();
            if status.as_u16() == 405 {
                continue;
            }
            status
        } else if e.file_type().is_file() {
            count += 1;
            d.request("PUT", url.as_str())?
                .body(fs::File::open(e.path())?)
                .send()?
                .status()
        } else {
            continue;
        };
        if !status.is_success() {
            return Err(format!("Ошибка загрузки WebDAV {status}").into());
        }
    }
    Ok(json!(count))
}
