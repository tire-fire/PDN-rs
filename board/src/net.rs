use core::future::Future;
use core::{
    cell::{Cell, RefCell},
    task::Poll,
};
use embassy_net::{dns::DnsQueryType, tcp::TcpSocket, StackResources};
use embedded_tls::*;
use esp_hal::rng::Rng;
use esp_radio::wifi::{self, AuthenticationMethodConfig, WifiController};
use pdn_link::server;
use pdn_link::service::{bounded, pause, Job};
use rand_core::RngCore;
use sha2::Digest;
pub const BASE: &str = match option_env!("PDN_BASE_URL") {
    Some(v) => v,
    None => "",
};
const CA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ca.der"));
pub fn hash(v: &str) -> Option<[u8; 32]> {
    if v.len() != 64 || !v.is_ascii() {
        return None;
    }
    let mut out = [0; 32];
    for (i, x) in out.iter_mut().enumerate() {
        *x = u8::from_str_radix(&v[i * 2..i * 2 + 2], 16).ok()?
    }
    Some(out)
}
struct Entropy(Rng);
impl RngCore for Entropy {
    fn next_u32(&mut self) -> u32 {
        self.0.random()
    }
    fn next_u64(&mut self) -> u64 {
        rand_core::impls::next_u64_via_u32(self)
    }
    fn fill_bytes(&mut self, d: &mut [u8]) {
        self.0.read(d)
    }
    fn try_fill_bytes(&mut self, d: &mut [u8]) -> Result<(), rand_core::Error> {
        self.fill_bytes(d);
        Ok(())
    }
}
impl rand_core::CryptoRng for Entropy {}
type Suite = Aes128GcmSha256;
struct Client {
    verify: pki::CertVerifier<'static, Suite, NoClock, 8192>,
    leaf: [u8; 32],
}
impl TlsVerifier<Suite> for Client {
    fn set_hostname_verification(&mut self, name: &str) -> Result<(), TlsError> {
        self.verify.set_hostname_verification(name)
    }
    fn verify_certificate(&mut self, t: &Sha256, cert: CertificateRef) -> Result<(), TlsError> {
        let Some(CertificateEntryRef::X509(der)) = cert.entries.first() else {
            return Err(TlsError::InvalidCertificate);
        };
        if Sha256::digest(der)[..] != self.leaf {
            return Err(TlsError::InvalidCertificate);
        }
        self.verify.verify_certificate(t, cert)
    }
    fn verify_signature(&mut self, v: CertificateVerifyRef) -> Result<(), TlsError> {
        self.verify.verify_signature(v)
    }
}
impl CryptoProvider for Client {
    type CipherSuite = Suite;
    type Signature = [u8; 64];
    fn rng(&mut self) -> impl CryptoRngCore {
        Entropy(Rng::new())
    }
    fn verifier(&mut self) -> Result<&mut impl TlsVerifier<Suite>, TlsError> {
        Ok(self)
    }
}
async fn exchange(wifi: &mut WifiController<'_>, req: &[u8], out: &mut [u8]) -> Option<usize> {
    let authority = BASE.strip_prefix("https://")?.split('/').next()?;
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (authority, 443),
    };
    if CA.is_empty() {
        return None;
    }
    let leaf = hash(option_env!("PDN_LEAF_SHA256")?)?;
    let ssid = option_env!("PDN_SSID")?.try_into().ok()?;
    let password = option_env!("PDN_PASSWORD")?.try_into().ok()?;
    let sta = wifi::sta::StationConfig::default()
        .with_ssid(ssid)
        .with_authentication(AuthenticationMethodConfig::Wpa2Personal(password));
    wifi.set_config(&wifi::Config::Station(sta)).ok()?;
    wifi.connect_async().await.ok()?;
    let mut resources = StackResources::<5>::new();
    let (stack, mut driver) = embassy_net::new(
        wifi::Interface::station(),
        embassy_net::Config::dhcpv4(Default::default()),
        &mut resources,
        Entropy(Rng::new()).next_u64(),
    );
    let mut runner = core::pin::pin!(driver.run());
    let mut work = core::pin::pin!(async {
        stack.wait_config_up().await;
        let ip = *stack.dns_query(host, DnsQueryType::A).await.ok()?.first()?;
        let mut rx = [0; 4096];
        let mut tx = [0; 2048];
        let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
        socket.connect((ip, port)).await.ok()?;
        let mut r = [0; 16640];
        let mut w = [0; 4096];
        let mut conn = TlsConnection::<_, Suite>::new(socket, &mut r, &mut w);
        let config = TlsConfig::new().with_server_name(host);
        let client = Client {
            leaf,
            verify: pki::CertVerifier::new(Certificate::X509(CA)),
        };
        conn.open(TlsContext::new(&config, client)).await.ok()?;
        let mut sent = 0;
        while sent < req.len() {
            let n = conn.write(&req[sent..]).await.ok()?;
            if n == 0 {
                return None;
            }
            sent += n
        }
        conn.flush().await.ok()?;
        let mut used = 0;
        loop {
            let mut probe = [0; 1];
            let buf = if used == out.len() {
                &mut probe[..]
            } else {
                &mut out[used..]
            };
            let n = match conn.read(buf).await {
                Ok(n) => n,
                Err(TlsError::ConnectionClosed) => 0,
                Err(_) => return None,
            };
            if n == 0 {
                return Some(used);
            }
            if used == out.len() {
                return None;
            }
            used += n;
        }
    });
    core::future::poll_fn(|cx| {
        let _ = runner.as_mut().poll(cx);
        work.as_mut().poll(cx)
    })
    .await
}
// One in-flight request and one queued successor. Buffers stay owned by the
// worker through disconnect. A completion must be consumed before dispatch.
pub struct ClientQueue {
    request: RefCell<[u8; 4608]>,
    queued: Cell<Option<(Job, usize, u32)>>,
    active: Cell<Option<Job>>,
    reply: RefCell<[u8; 8192]>,
    result: Cell<Option<(Job, u16, usize)>>,
    pub ready: Cell<bool>,
}
impl ClientQueue {
    pub fn new() -> Self {
        Self {
            request: RefCell::new([0; 4608]),
            queued: Cell::new(None),
            active: Cell::new(None),
            reply: RefCell::new([0; 8192]),
            result: Cell::new(None),
            ready: Cell::new(false),
        }
    }
    fn enqueue(&self, job: Job, len: usize) {
        self.queued.set(Some((job, len, super::millis())));
    }
    pub fn busy(&self) -> bool {
        self.active.get().is_some() || self.queued.get().is_some() || self.result.get().is_some()
    }
    pub fn crash(&self, record: &pdn_link::crash::Record, mac: [u8; 6]) -> bool {
        if self.busy() {
            return false;
        }
        if let Ok(n) = pdn_link::crash::request(BASE, record, mac, &mut *self.request.borrow_mut())
        {
            self.enqueue(Job::Crash, n);
            return true;
        }
        false
    }
    pub fn legacy(&self, body: &[u8]) -> bool {
        if self.busy() {
            return false;
        }
        if let Ok(n) = server::put(BASE, body, &mut *self.request.borrow_mut()) {
            self.enqueue(Job::Legacy, n);
            return true;
        }
        false
    }
    pub fn fetch(&self, reg: &mut server::Registration) {
        if self.queued.get().is_some() || matches!(self.active.get(), Some(Job::Fetch(_))) {
            return;
        }
        match server::request(BASE, Some(reg.pin), &[], &mut *self.request.borrow_mut()) {
            Ok(n) => self.enqueue(Job::Fetch(reg.pin), n),
            Err(_) => {
                let _ = reg.respond(super::millis(), 0, &[]);
            }
        }
    }
    pub fn consume(&self, reg: &mut server::Registration) -> Option<(Job, bool)> {
        let (job, status, n) = self.result.take()?;
        match job {
            Job::Fetch(pin) => reg.fetched(super::millis(), pin, status, &self.reply.borrow()[..n]),
            _ => return Some((job, (200..300).contains(&status))),
        }
        None
    }
    pub fn upload(
        &self,
        j: &pdn_link::journal::Journal,
        f: &mut impl pdn_link::journal::Flash,
    ) -> Option<()> {
        if self.busy() || j.count() == 0 {
            return None;
        }
        let batch = server::UploadBatch::read(j, f).ok()?;
        let body = batch.request(BASE, &mut *self.request.borrow_mut()).ok()?;
        self.enqueue(Job::Upload(batch.rows().len()), body.end);
        Some(())
    }
    pub async fn run(
        &self,
        wifi: &mut WifiController<'_>,
        air: &esp_radio::esp_now::EspNowManager,
    ) {
        let mut last = None;
        loop {
            let (job, len, start) = core::future::poll_fn(|_| {
                if self.result.get().is_none() {
                    if let Some(q) = self.queued.take() {
                        return Poll::Ready(q);
                    }
                }
                let now = super::millis();
                if !self.ready.get() && last.is_none_or(|t| now.wrapping_sub(t) >= 100) {
                    self.ready.set(crate::airlink::pin(wifi, air));
                    last = Some(now);
                }
                Poll::Pending
            })
            .await;
            self.active.set(Some(job));
            self.ready.set(false);
            let mut req = [0; 4608];
            req[..len].copy_from_slice(&self.request.borrow()[..len]);
            let mut out = [0; 8192];
            let mut attempt = 0;
            let elapsed = || super::millis().wrapping_sub(start);
            loop {
                let response = bounded(
                    exchange(wifi, &req[..len], &mut out),
                    super::millis,
                    job.exchange_timeout(elapsed()),
                )
                .await;
                if wifi.is_connected() {
                    let _ =
                        bounded(wifi.disconnect_async(), super::millis, Job::DISCONNECT_MS).await;
                }
                let _ = wifi.set_config(&wifi::Config::Station(Default::default()));
                let (status, body) = response
                    .flatten()
                    .and_then(|n| server::response_in_place(&mut out[..n]).ok())
                    .unwrap_or((0, &[]));
                // One reconnect for a dropped PUT, reusing the original match IDs.
                // An HTTP response, malformed body or expired timer goes to the game.
                let delay = match (job, attempt, response) {
                    (Job::Upload(_), 0, Some(None | Some(0))) => Some(200),
                    _ => job.retry_delay(attempt, status),
                };
                if let Some(ms) = delay {
                    if self.queued.get().is_none() && job.exchange_timeout(elapsed()) > ms {
                        attempt += 1;
                        pause(super::millis, ms).await;
                        continue;
                    }
                }
                self.reply.borrow_mut()[..body.len()].copy_from_slice(body);
                self.result.set(Some((job, status, body.len())));
                break;
            }
            self.active.set(None);
            last = None;
        }
    }
}
