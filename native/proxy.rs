//! Electron can talk directly to HTTP and unauthenticated SOCKS proxies.
//! Only authenticated SOCKS needs a local adapter for Chromium.
use super::*;
use std::{
    collections::HashMap,
    sync::LazyLock,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream},
    task::{JoinHandle, JoinSet},
};
use tokio_socks::tcp::{Socks4Stream, Socks5Stream};
use url::Url;

static BRIDGES: LazyLock<Mutex<HashMap<String, JoinHandle<()>>>> = LazyLock::new(Default::default);
struct Endpoint {
    scheme: &'static str,
    host: String,
    port: u16,
    user: String,
    password: String,
}
impl Endpoint {
    fn parse(config: &V) -> Result<Self> {
        let scheme = match s(&config["type"]) {
            "http" | "https" => "http",
            "socks4" => "socks4",
            _ => "socks5",
        };
        let host = s(&config["host"]).trim().trim_matches(['[', ']']);
        let host = url::Host::parse(host)
            .map(|h| h.to_string())
            .or_else(|_| {
                host.parse::<std::net::Ipv6Addr>()
                    .map(|ip| format!("[{ip}]"))
            })
            .map_err(|_| "Укажите хост прокси")?;
        let port = match &config["port"] {
            V::Null => {
                if scheme == "http" {
                    8080
                } else {
                    1080
                }
            }
            V::String(x) if x.is_empty() => {
                if scheme == "http" {
                    8080
                } else {
                    1080
                }
            }
            other => other
                .to_string()
                .trim_matches('"')
                .parse::<u16>()
                .map_err(|_| "Некорректный порт")?,
        };
        if port == 0 {
            return Err("Некорректный порт".into());
        }
        Ok(Self {
            scheme,
            host,
            port,
            user: s(&config["username"]).into(),
            password: s(&config["password"]).into(),
        })
    }
    fn address(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}
async fn relay(mut client: TcpStream, proxy: Arc<Endpoint>) -> Result<()> {
    let mut header = Vec::new();
    let mut upstream = tokio::time::timeout(Duration::from_secs(10), async {
        while !header.ends_with(b"\r\n\r\n") {
            if header.len() >= 32768 {
                return Err("Слишком большой заголовок".into());
            }
            header.push(client.read_u8().await?);
        }
        let request = std::str::from_utf8(&header)?;
        let mut lines = request.split("\r\n");
        let mut start = lines.next().unwrap_or("").split_whitespace();
        let method = start.next().ok_or("Нет метода")?;
        let dest = start.next().ok_or("Нет адреса")?;
        let url = if method == "CONNECT" {
            Url::parse(&format!("https://{dest}"))?
        } else {
            Url::parse(dest)?
        };
        if !matches!(url.scheme(), "http" | "https") {
            return Err("Недопустимая схема".into());
        }
        let host = url.host_str().ok_or("Нет хоста")?;
        let port = url.port_or_known_default().ok_or("Нет порта")?;
        let server = proxy.address();
        let mut sock = if proxy.scheme == "socks4" {
            Socks4Stream::connect_with_userid(server.as_str(), (host, port), &proxy.user)
                .await?
                .into_inner()
        } else {
            Socks5Stream::connect_with_password(
                server.as_str(),
                (host, port),
                &proxy.user,
                &proxy.password,
            )
            .await?
            .into_inner()
        };
        if method == "CONNECT" {
            client
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await?
        } else {
            let mut request = format!(
                "{method} {} HTTP/1.1\r\n",
                &url[url::Position::BeforePath..]
            );
            for line in lines.take_while(|line| !line.is_empty()) {
                if !line.to_ascii_lowercase().starts_with("proxy-") {
                    request.push_str(line);
                    request.push_str("\r\n");
                }
            }
            request.push_str("\r\n");
            sock.write_all(request.as_bytes()).await?;
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(sock)
    })
    .await??;
    copy_bidirectional(&mut client, &mut upstream).await?;
    Ok(())
}
#[napi]
pub async fn proxy_rules(service: String, cfg: V) -> napi::Result<Option<String>> {
    if let Some(task) = lock(&BRIDGES).remove(&service) {
        task.abort()
    }
    if cfg["enabled"] != true {
        return Ok(None);
    }
    let proxy = Arc::new(Endpoint::parse(&cfg).map_err(error)?);
    if proxy.user.is_empty() || proxy.scheme == "http" {
        return Ok(Some(format!("{}://{}", proxy.scheme, proxy.address())));
    }
    let server = TcpListener::bind(("127.0.0.1", 0)).await.map_err(error)?;
    let rules = format!("http://{}", server.local_addr().map_err(error)?);
    let task = tokio::spawn(async move {
        let mut clients = JoinSet::new();
        loop {
            tokio::select! {
                stream=server.accept(),if clients.len()<128=>{
                    let Ok((client,_))=stream else{break};
                    clients.spawn(relay(client,proxy.clone()));
                },
                _=clients.join_next(),if !clients.is_empty()=>{}
            }
        }
    });
    if let Some(old) = lock(&BRIDGES).insert(service, task) {
        old.abort()
    }
    Ok(Some(rules))
}
#[napi]
pub fn stop_proxies() {
    for (_, task) in lock(&BRIDGES).drain() {
        task.abort()
    }
}
fn check(cfg: &V) -> Result<V> {
    let p = Endpoint::parse(cfg)?;
    let start = Instant::now();
    for scheme in [p.scheme, "http", "socks5", "socks4"]
        .into_iter()
        .enumerate()
        .filter_map(|(i, x)| (i == 0 || x != p.scheme).then_some(x))
    {
        let protocol = match scheme {
            "socks4" => "socks4a",
            "socks5" => "socks5h",
            _ => "http",
        };
        let mut addr = Url::parse(&format!("{}://{}", protocol, p.address()))?;
        if !p.user.is_empty() {
            addr.set_username(&p.user).map_err(|_| "Некорректное имя")?;
            addr.set_password(Some(&p.password))
                .map_err(|_| "Некорректный пароль")?;
        }
        let client = reqwest::blocking::Client::builder()
            .proxy(reqwest::Proxy::all(addr)?)
            .timeout(Duration::from_secs(6))
            .build()?;
        let Ok(value) = client
            .get("https://api.ipify.org?format=json")
            .send()
            .and_then(|r| r.error_for_status()?.json::<V>())
        else {
            continue;
        };
        let Ok(ip) = s(&value["ip"]).parse::<std::net::IpAddr>() else {
            continue;
        };
        let ping = start.elapsed().as_millis();
        let geo = client
            .get(format!("https://ipapi.co/{ip}/json/"))
            .timeout(Duration::from_secs(3))
            .send()
            .and_then(|r| r.json::<V>())
            .unwrap_or_default();
        return Ok(
            json!({"success":true,"ip":ip.to_string(),"pingMs":ping,"detectedType":scheme,"country":s(&geo["country_name"]),"countryCode":geo["country_code"],"city":geo["city"]}),
        );
    }
    Err("Прокси не ответил. Проверьте адрес и параметры авторизации".into())
}
#[napi]
pub async fn test_proxy(cfg: V) -> napi::Result<V> {
    tokio::task::spawn_blocking(move || {
        check(&cfg).unwrap_or_else(|e| json!({"success":false,"error":e.to_string()}))
    })
    .await
    .map_err(error)
}
