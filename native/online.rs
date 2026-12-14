use super::*;
use regex::Regex;
use reqwest::blocking::Client;
use std::{
    collections::HashMap,
    io::Read,
    sync::{LazyLock, atomic::Ordering},
    time::Duration,
};

static LYRICS: LazyLock<Mutex<HashMap<String, V>>> = LazyLock::new(Default::default);
fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent("Sharmanka/1.1 (desktop music player)")
        .timeout(Duration::from_secs(10))
        .build()?)
}
fn first(x: &str) -> &str {
    static SEP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i),|&|\bfeat\.?|\bft\.|\bx\b|;").unwrap());
    SEP.split(x).next().unwrap_or("").trim()
}
fn clean(x: &str) -> String {
    static NOTES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)[(\[【][^)\]】]*(prod|feat|ft\.|remaster|official|video|audio|lyric|visuali[sz]er|hd|hq|clip|премьера|клип|speed|slowed|sped)[^)\]】]*[)\]】]|\s+(feat\.?|ft\.)\s+.*$").unwrap()
    });
    NOTES
        .replace_all(x, "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn synced(raw: &str) -> Vec<V> {
    let stamps = Regex::new(r"\[(\d{1,3}):(\d{1,2}(?:\.\d{1,3})?)\]").unwrap();
    let mut result = Vec::new();
    for line in raw.lines() {
        let text = stamps.replace_all(line, "");
        for m in stamps.captures_iter(line) {
            let t = m[1].parse::<f64>().unwrap_or_default() * 60.
                + m[2].parse::<f64>().unwrap_or_default();
            result.push(json!({"time":t,"text":text.trim()}));
        }
    }
    result.sort_by(|a, b| a["time"].as_f64().partial_cmp(&b["time"].as_f64()).unwrap());
    result
}
pub fn lyrics(query: &V) -> Result<V> {
    let artist = s(&query["artist"]).trim();
    let title = s(&query["title"]).trim();
    if title.is_empty() {
        return Ok(json!({"found":false}));
    }
    let duration = query["duration"].as_f64().unwrap_or_default().round();
    let id = format!("{artist}|{title}|{duration}");
    if let Some(hit) = lock(&LYRICS).get(&id) {
        return Ok(hit.clone());
    }
    let c = client()?;
    let mut queries = vec![(artist, title.to_string()), (first(artist), clean(title))];
    if let Some((a, t)) = Regex::new(r"\s+[-–—]\s+")?
        .splitn(title, 2)
        .collect::<Vec<_>>()
        .split_first()
        && !t.is_empty()
    {
        queries.push((first(a), clean(t[0])))
    }
    queries.dedup();
    for (a, t) in queries {
        for exact in [true, false] {
            if exact && (a.is_empty() || duration <= 0.) {
                continue;
            }
            let endpoint = if exact { "get" } else { "search" };
            let mut req = c
                .get(format!("https://lrclib.net/api/{endpoint}"))
                .query(&[("track_name", &t)]);
            if !a.is_empty() {
                req = req.query(&[("artist_name", a)])
            }
            if exact {
                req = req.query(&[("duration", duration)])
            }
            let response = req.send()?;
            if !response.status().is_success() {
                continue;
            }
            let result: V = response.json()?;
            let candidates = if exact {
                std::slice::from_ref(&result)
            } else {
                list(&result)
            };
            let best = candidates
                .iter()
                .filter_map(|r| {
                    if r["instrumental"] == true
                        || (s(&r["syncedLyrics"]).is_empty() && s(&r["plainLyrics"]).is_empty())
                    {
                        return None;
                    }
                    let delta = if duration > 0. {
                        (r["duration"].as_f64().unwrap_or(duration) - duration).abs()
                    } else {
                        0.
                    };
                    if delta > 15. {
                        return None;
                    }
                    Some((
                        delta
                            + if r["syncedLyrics"].is_string() {
                                0.
                            } else {
                                5.
                            },
                        r,
                    ))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, r)) = best {
                let result = json!({"found":true,"source":"LRCLIB","trackName":r["trackName"],"artistName":r["artistName"],"synced":synced(s(&r["syncedLyrics"])),"plain":s(&r["plainLyrics"])});
                let mut cache = lock(&LYRICS);
                if cache.len() > 100 {
                    cache.clear()
                }
                cache.insert(id, result.clone());
                return Ok(result);
            }
        }
    }
    Ok(json!({"found":false}))
}
fn norm(v: &str) -> String {
    clean(v)
        .to_lowercase()
        .chars()
        .filter(|x| x.is_alphanumeric())
        .collect()
}
fn search(c: &Client, st: &State, kind: &str, a: &str, t: &str, id: &str) -> Result<V> {
    let term = format!("{a} {t}");
    let mut url = String::new();
    if let Ok(data) = c
        .get(format!("https://api.deezer.com/search/{kind}"))
        .query(&[("q", &term)])
        .send()
        .and_then(|r| r.json::<V>())
    {
        for item in list(&data["data"]) {
            if norm(s(&item["title"])) != norm(t) || norm(s(&item["artist"]["name"])) != norm(a) {
                continue;
            }
            let album = if kind == "album" {
                item
            } else {
                &item["album"]
            };
            if let Some(v) = ["cover_xl", "cover_big", "cover_medium"]
                .iter()
                .find_map(|k| album[*k].as_str())
            {
                url = v.to_owned();
                break;
            }
        }
    }
    if url.is_empty() {
        let (entity, field) = if kind == "album" {
            ("album", "collectionName")
        } else {
            ("song", "trackName")
        };
        let data: V = c
            .get("https://itunes.apple.com/search")
            .query(&[
                ("term", term.as_str()),
                ("media", "music"),
                ("entity", entity),
                ("limit", "10"),
            ])
            .send()?
            .error_for_status()?
            .json()?;
        if let Some(item) = list(&data["results"])
            .iter()
            .find(|i| norm(s(&i["artistName"])) == norm(a) && norm(s(&i[field])) == norm(t))
        {
            url = s(&item["artworkUrl100"]).replace("100x100bb", "600x600bb");
        }
    }
    if !url.starts_with("https://") {
        return Ok(V::Null);
    }
    let mut bytes = Vec::new();
    c.get(url)
        .send()?
        .error_for_status()?
        .take(10 * 1024 * 1024)
        .read_to_end(&mut bytes)?;
    media::art(st, id, &bytes)
}
pub fn covers(st: &State) -> Result<V> {
    if st.covers_busy.swap(true, Ordering::AcqRel) {
        return Ok(json!({"skipped":true}));
    }
    let result = run_search(st);
    st.covers_busy.store(false, Ordering::Release);
    result
}
fn run_search(st: &State) -> Result<V> {
    let _ = st.command("get-tracks", &json!([]), &V::Null)?;
    let path = st.dir.join("online-covers.json");
    let mut cache = read(&path).unwrap_or(json!({}));
    let mut groups = HashMap::new();
    {
        let guard = lock(&st.tracks);
        for t in guard.iter().flatten() {
            if t["coverArt"].is_string() || t["folderCover"].is_string() {
                continue;
            }
            let a = first(s(&t["artist"]));
            if a.is_empty() || a == "Неизвестный исполнитель" {
                continue;
            }
            let (kind, title) = if s(&t["album"]).is_empty() {
                ("track", s(&t["title"]))
            } else {
                ("album", s(&t["album"]))
            };
            groups
                .entry((kind, a.to_owned(), title.to_owned()))
                .or_insert_with(Vec::new)
                .push(t["id"].clone());
        }
    }
    let total = groups.len();
    let mut found = 0;
    let c = client()?;
    for (i, ((kind, a, title), ids)) in groups.into_iter().enumerate() {
        let id = format!("{kind}|{}|{}", norm(&a), norm(&title));
        let cached = &cache[&id];
        let cover = if let Some(name) = s(&cached["cover"]).strip_prefix("atom://art/")
            && st.dir.join("album-art").join(name).is_file()
        {
            cached["cover"].clone()
        } else if now().saturating_sub(cached["at"].as_u64().unwrap_or(0)) < 14 * 86400000
            && cached["cover"].is_null()
        {
            V::Null
        } else {
            std::thread::sleep(Duration::from_millis(260));
            let Ok(value) = search(&c, st, kind, &a, &title, &id) else {
                continue;
            };
            cache[&id] = json!({"cover":value,"at":now()});
            value
        };
        if cover.is_string() {
            let mut guard = lock(&st.tracks);
            for t in guard
                .iter_mut()
                .flatten()
                .filter(|t| ids.contains(&t["id"]) && t["coverArt"].is_null())
            {
                t["coverArt"] = cover.clone();
                t["coverSource"] = json!("online");
            }
            found += 1;
        }
        st.report("covers", json!({"done":i+1,"total":total,"found":found}));
        if i % 20 == 19 {
            save(&path, &cache)?;
        }
    }
    save(&path, &cache)?;
    if found > 0
        && let Some(ts) = lock(&st.tracks).as_ref()
    {
        st.cache(ts)?;
    }
    Ok(json!({"changed":found>0,"found":found,"total":total}))
}

#[cfg(test)]
mod tests {
    #[test]
    fn lrc() {
        let lines = super::synced("[00:05][00:01.5] text\n[ar:name]");
        assert_eq!(lines[0]["time"], 1.5);
        assert_eq!(lines[1]["text"], "text");
    }
}
