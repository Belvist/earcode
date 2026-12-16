//! Opt-in HTTPS listener. Only the loopback owner can start it or approve a client.
use crate::{App, api_result, browser::Browser, perform, surface};
use anyhow::{Context, Result, bail, ensure};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use axum_server::{Handle, tls_rustls::RustlsConfig};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener},
    path::PathBuf,
    time::{Duration, Instant},
};
use uuid::Uuid;

const COOKIE: &str = "__Host-earai=";
const SESSION: Duration = Duration::from_secs(8 * 3600);
const PAIR: Duration = Duration::from_secs(180);
const CLAIM_INTERVAL: Duration = Duration::from_millis(700);

/// Constant-time secret comparison: scans max(len) bytes so neither the
/// match prefix nor the length difference short-circuits the loop.
pub(crate) fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u32;
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= u32::from(x ^ y);
    }
    diff == 0
}
fn claim_throttled(last: Option<Instant>, now: Instant) -> bool {
    last.is_some_and(|t| now.duration_since(t) < CLAIM_INTERVAL)
}
#[derive(Clone)]
pub struct Access {
    pub id: String,
    pub root: PathBuf,
    pub edit: bool,
    pub browser: Option<Arc<Browser>>,
    expires: Instant,
    revoked: tokio::sync::watch::Receiver<()>,
}
impl Access {
    pub async fn ended(&self) {
        let mut rx = self.revoked.clone();
        tokio::select! {
            _=rx.changed()=>(),
            _=tokio::time::sleep_until(self.expires.into())=>(),
        }
    }
}
pub fn check_actor(app: &App) -> Result<()> {
    let id = app
        .cancel
        .lock()
        .unwrap()
        .as_ref()
        .map(|(id, _)| id.clone())
        .context("Остановлено")?;
    if !id.is_empty() {
        let guard = app.network.lock().unwrap();
        ensure!(
            guard.as_ref().is_some_and(|n| n
                .devices
                .iter()
                .any(|d| d.id == id && d.edit == Some(true) && d.expires > Instant::now())),
            "Сеанс завершён"
        );
    }
    Ok(())
}
struct Device {
    id: String,
    token: String,
    lifetime: tokio::sync::watch::Sender<()>,
    name: String,
    check: String,
    edit: Option<bool>,
    browser: Option<Arc<Browser>>,
    expires: Instant,
}
pub struct Network {
    handle: Handle<SocketAddr>,
    root: PathBuf,
    host: String,
    fingerprint: String,
    devices: Vec<Device>,
    pin: String,
    attempts: u8,
    last_claim: Option<Instant>,
    until: Instant,
    // A revocation invalidates the device immediately. Keep the listener for
    // one minute so the owner can issue another PIN from the open panel.
    idle_until: Option<Instant>,
}
impl Drop for Network {
    fn drop(&mut self) {
        self.handle.shutdown();
    }
}

fn random_code() -> String {
    format!("{:08}", rand::random_range(0..100_000_000u32))
}
impl Network {
    fn invite(&mut self) {
        self.idle_until = None;
        self.last_claim = None;
        self.pin = random_code();
        self.attempts = 5;
        self.until = Instant::now() + PAIR;
    }
    fn prune(&mut self) {
        let now = Instant::now();
        self.devices.retain(|d| d.expires > now);
        if self.until <= now || self.attempts == 0 {
            self.pin.clear();
        }
    }
    fn status(&mut self) -> Value {
        self.prune();
        let devices: Vec<_> = self
            .devices
            .iter()
            .map(|d| {
                json!({"id":d.id,"name":d.name,"check":d.check,"edit":d.edit,"browser":d.browser.is_some(),
          "seconds":d.expires.saturating_duration_since(Instant::now()).as_secs()})
            })
            .collect();
        json!({"url":format!("https://{}",self.host),"fingerprint":self.fingerprint,"pin":self.pin,
            "seconds":self.until.saturating_duration_since(Instant::now()).as_secs(),"devices":devices})
    }
    fn claim(&mut self, v: &Value) -> Result<Response> {
        self.prune();
        let now = Instant::now();
        let throttled = claim_throttled(self.last_claim, now);
        ensure!(!throttled, "Неверный код подключения");
        // Only unthrottled attempts start a new window; a throttled
        // sender must not be able to postpone pairing indefinitely.
        self.last_claim = Some(now);
        ensure!(
            !self.pin.is_empty(),
            "На компьютере создайте новый код подключения."
        );
        self.attempts -= 1;
        ensure!(
            ct_eq(v["pin"].as_str().unwrap_or(""), &self.pin),
            "Неверный код подключения"
        );
        ensure!(self.devices.len() < 12, "Слишком много устройств");
        self.pin.clear();
        let name = v["name"]
            .as_str()
            .unwrap_or("")
            .chars()
            .filter(|c| c.is_alphanumeric() || " -_".contains(*c))
            .take(38)
            .collect::<String>();
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let cookie =
            format!("{COOKIE}{token}; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age=28800");
        let check = random_code()[..6].to_owned();
        self.devices.push(Device {
            id: Uuid::new_v4().to_string(),
            token,
            lifetime: tokio::sync::watch::channel(()).0,
            name,
            check: check.clone(),
            edit: None,
            browser: None,
            expires: Instant::now() + PAIR,
        });
        Ok(([("set-cookie", cookie)], Json(json!({"check":check}))).into_response())
    }
}
fn addresses() -> Vec<Ipv4Addr> {
    // The override permits local tests without opening a LAN socket.
    if std::env::var("EARAI_PAIR_LOOPBACK").as_deref() == Ok("1") {
        return vec![Ipv4Addr::LOCALHOST];
    }
    let mut entries = local_ip_address::list_afinet_netifas().unwrap_or_default();
    entries.sort_by_key(|(iface, _)| {
        if iface == "en0" {
            0
        } else if iface.starts_with("en") || iface.starts_with("wl") {
            1
        } else {
            2
        }
    });
    let mut ips = Vec::new();
    for (_, ip) in entries {
        if let IpAddr::V4(v) = ip
            && v.is_private()
            && !ips.contains(&v)
        {
            ips.push(v)
        }
    }
    ips
}

// For managed LANs an operator can supply a certificate trusted by client devices.
// The private key is never passed to the web client or stored in the workspace.
async fn certificates(ip: Ipv4Addr) -> Result<(RustlsConfig, Vec<u8>, String)> {
    use rustls::pki_types::{CertificateDer, pem::PemObject};
    let pair = (
        std::env::var_os("EARAI_TLS_CERT"),
        std::env::var_os("EARAI_TLS_KEY"),
    );
    match pair {
        (Some(cert), Some(key)) => {
            let host = std::env::var("EARAI_TLS_HOST")
                .unwrap_or_else(|_| ip.to_string())
                .to_ascii_lowercase();
            ensure!(
                host.len() <= 253
                    && !host.is_empty()
                    && host
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || ".-".contains(c)),
                "Проверьте имя узла EARAI_TLS_HOST"
            );
            let chain = tokio::fs::read(cert).await?;
            let cert = CertificateDer::from_pem_slice(&chain)?.to_vec();
            let config = RustlsConfig::from_pem(chain, tokio::fs::read(key).await?).await?;
            Ok((config, cert, format!("{host}:8443")))
        }
        (None, None) => {
            let mut params = rcgen::CertificateParams::new(vec![ip.to_string()])?;
            let now = time::OffsetDateTime::now_utc();
            params.not_before = now - time::Duration::minutes(10);
            params.not_after = now + time::Duration::days(7);
            params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
            params
                .distinguished_name
                .push(rcgen::DnType::CommonName, "EARAI");
            let key = rcgen::KeyPair::generate()?;
            let cert = params.self_signed(&key)?.der().to_vec();
            let config = RustlsConfig::from_der(vec![cert.clone()], key.serialize_der()).await?;
            Ok((config, cert, format!("{ip}:8443")))
        }
        _ => bail!("Нужны оба параметра EARAI_TLS_CERT и EARAI_TLS_KEY"),
    }
}
async fn enable(app: App, ip: Ipv4Addr) -> Result<()> {
    ensure!(
        addresses().contains(&ip),
        "Выберите адрес этой локальной сети"
    );
    let root = app.project().root;
    ensure!(
        crate::workspace::project_boundary(&root.canonicalize()?, &app.home.canonicalize()?),
        "Для подключения выберите отдельную папку проекта, не содержащую историю EarCode"
    );
    let (config, cert, host) = certificates(ip).await?;
    let fingerprint = Sha256::digest(&cert)
        .iter()
        .map(|n| format!("{n:02X}"))
        .collect::<Vec<_>>()
        .join(":");

    let listener = TcpListener::bind((ip, 8443)).context(
        "Порт 8443 занят. Закройте другой экземпляр EarCode или приложение на этом порту.",
    )?;
    listener.set_nonblocking(true)?;

    let handle = Handle::new();
    let server = axum_server::from_tcp_rustls(listener, config)?.handle(handle.clone());
    let router = surface()
        .route("/api/{op}", post(remote))
        .layer(axum::middleware::from_fn(crate::private_headers))
        .with_state(app.clone());
    let mut network = Network {
        handle,
        root,
        host,
        fingerprint: fingerprint.clone(),
        devices: vec![],
        pin: String::new(),
        attempts: 0,
        last_claim: None,
        until: Instant::now(),
        idle_until: None,
    };
    network.invite();
    let mut active = app.network.lock().unwrap();
    ensure!(active.is_none(), "Подключение уже включено");
    *active = Some(network);
    drop(active);
    tokio::spawn(async move {
        let _ = server.serve(router.into_make_service()).await;
        let mut active = app.network.lock().unwrap();
        if active
            .as_ref()
            .is_some_and(|n| n.fingerprint == fingerprint)
        {
            active.take();
        }
    });
    Ok(())
}

pub fn shutdown(app: &App) {
    app.network.lock().unwrap().take();
    cancel_remote(app, None)
}
fn cancel_remote(app: &App, device: Option<&str>) {
    let mut cancel = app.cancel.lock().unwrap();
    if cancel
        .as_ref()
        .is_some_and(|(id, _)| !id.is_empty() && device.is_none_or(|d| d == id))
        && let Some((_, tx)) = cancel.take()
    {
        let _ = tx.send(());
    }
}
pub async fn manage(app: &App, v: &Value) -> Result<Value> {
    let action = v["action"].as_str().unwrap_or("status");
    if action == "enable" {
        let _guard = app
            .busy
            .try_lock()
            .context("Дождитесь завершения запроса")?;
        enable(app.clone(), v["ip"].as_str().context("IP")?.parse()?).await?;
    }
    if action == "disable" {
        shutdown(app);
    }
    let mut active = app.network.lock().unwrap();
    let Some(n) = active.as_mut() else {
        return Ok(json!({"ips":addresses()}));
    };
    n.prune();
    match action {
        "invite" => n.invite(),
        "approve" => {
            let d = n
                .devices
                .iter_mut()
                .find(|d| v["id"] == d.id && d.edit.is_none())
                .context("Срок подтверждения истёк")?;
            d.edit = Some(v["edit"] == true);
            if d.edit == Some(true) && v["browser"] == true {
                d.browser = Some(Arc::new(Browser::for_device()));
            }
            d.expires = Instant::now() + SESSION;
        }
        "revoke" => {
            if let Some(id) = v["id"].as_str() {
                n.devices.retain(|d| d.id != id);
                if n.devices.is_empty() && n.pin.is_empty() {
                    n.idle_until = Some(Instant::now() + Duration::from_secs(60));
                }
                cancel_remote(app, Some(id));
            }
        }
        "status" | "enable" => (),
        _ => bail!("Неизвестное действие"),
    }
    Ok(n.status())
}

pub fn maintain(app: &App) {
    let mut active = app.network.lock().unwrap();
    if let Some(n) = active.as_mut() {
        for d in n.devices.iter().filter(|d| d.expires <= Instant::now()) {
            cancel_remote(app, Some(&d.id));
        }
        n.prune();
        if n.devices.is_empty()
            && n.pin.is_empty()
            && n.idle_until.is_none_or(|t| t <= Instant::now())
        {
            active.take();
        }
    }
}
pub fn valid(app: &App, peer: &Access) -> bool {
    app.network.lock().unwrap().as_ref().is_some_and(|n| {
        n.root == peer.root
            && n.devices
                .iter()
                .any(|d| d.id == peer.id && d.edit == Some(peer.edit) && d.expires > Instant::now())
    })
}
fn authorize(
    app: &App,
    op: &str,
    headers: &HeaderMap,
    uri: &axum::http::Uri,
    v: &Value,
) -> Result<Access, Box<Response>> {
    let deny = || Box::new(StatusCode::FORBIDDEN.into_response());
    let mut active = app.network.lock().unwrap();
    let n = active.as_mut().ok_or_else(deny)?;
    let header = |k: &str| headers.get(k).and_then(|s| s.to_str().ok());
    // HTTP/2 carries the authority in the URI. If both sources are present,
    // require them to agree with the configured listener.
    let authority = uri.authority().map(|name| name.as_str());
    if authority.or(header("host")) != Some(n.host.as_str())
        || header("host").is_some_and(|h| h != n.host)
        || header("x-earai") != Some("paired")
        || header("origin") != Some(&format!("https://{}", n.host))
    {
        return Err(deny());
    }
    if crate::policy::Principal::Guest.allows(op, false) {
        return Err(Box::new(api_result(n.claim(v))));
    }
    let token = header("cookie")
        .unwrap_or("")
        .split(';')
        .find_map(|s| s.trim().strip_prefix(COOKIE))
        .ok_or_else(deny)?;
    let d = n
        .devices
        .iter()
        .find(|d| ct_eq(token, &d.token) && d.expires > Instant::now())
        .ok_or_else(deny)?;
    if v.get("session").is_some_and(|s| s != &d.id) {
        return Err(deny());
    }
    if crate::policy::Principal::Pending.allows(op, false) {
        return Err(Box::new(
            Json(json!({"check":d.check,"edit":d.edit,"session":d.id})).into_response(),
        ));
    }
    let edit = d.edit.ok_or_else(deny)?;
    let id = d.id.clone();
    let browser = d.browser.clone();
    if !(crate::policy::Principal::Device {
        edit,
        browser: browser.is_some(),
    })
    .allows(op, false)
    {
        return Err(deny());
    }
    if op == "logout" {
        n.devices.retain(|d| d.id != id);
        cancel_remote(app, Some(&id));
        return Err(Box::new(
            (
                [(
                    "set-cookie",
                    format!("{COOKIE}; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age=0"),
                )],
                Json(json!(true)),
            )
                .into_response(),
        ));
    }
    Ok(Access {
        id,
        browser,
        root: n.root.clone(),
        expires: d.expires,
        revoked: d.lifetime.subscribe(),
        edit,
    })
}
async fn remote(
    State(app): State<App>,
    Path(op): Path<String>,
    headers: HeaderMap,
    uri: axum::http::Uri,
    Json(v): Json<Value>,
) -> Response {
    let hsts = || {
        (
            "strict-transport-security",
            axum::http::HeaderValue::from_static("max-age=86400"),
        )
    };
    let peer = match authorize(&app, &op, &headers, &uri, &v) {
        Ok(peer) => peer,
        Err(response) => {
            let mut response = *response;
            response.headers_mut().insert(hsts().0, hsts().1);
            return response;
        }
    };
    let mut response = tokio::select! {
        biased;
        _=peer.ended()=>StatusCode::FORBIDDEN.into_response(),
        result=perform(app.clone(), &op, v, Some(peer.clone()))=>{
            if valid(&app,&peer){api_result(result)}else{StatusCode::FORBIDDEN.into_response()}
        }
    };
    response.headers_mut().insert(hsts().0, hsts().1);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ct_eq_only_matches_equal_secrets() {
        assert!(ct_eq("s3cret-token", "s3cret-token"));
        assert!(ct_eq("", ""));
        assert!(!ct_eq("s3cret-token", "s3cret-tokeo"));
        assert!(!ct_eq("s3cret", "s3cret-longer"));
        assert!(!ct_eq("s3cret-longer", "s3cret"));
        assert!(!ct_eq("", "x"));
    }

    #[test]
    fn claim_throttle_window_is_700ms() {
        let now = Instant::now();
        assert!(!claim_throttled(None, now));
        assert!(claim_throttled(Some(now), now));
        assert!(claim_throttled(Some(now), now + Duration::from_millis(699)));
        assert!(!claim_throttled(
            Some(now),
            now + Duration::from_millis(700)
        ));
    }
}
