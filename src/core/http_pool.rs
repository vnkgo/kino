use crate::core::emby::{redact_urls_and_sensitive, ServerProfileExt};
use crate::core::store::ServerProfile;
use reqwest::{redirect, Client};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;
use tokio::sync::{watch, Semaphore};

const IMAGE_SEMAPHORE_PERMITS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RedirectMode {
    Default,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ClientKey {
    server_id: String,
    proxy_url: String,
    allow_invalid_certs: bool,
    redirect_mode: RedirectMode,
    user_agent: String,
}

pub struct InFlightLeaderGuard {
    pool: &'static HttpPool,
    cache_key: String,
    tx: watch::Sender<bool>,
}

impl Drop for InFlightLeaderGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = self.pool.in_flight_images.lock() {
            map.remove(&self.cache_key);
        }
        let _ = self.tx.send(true);
    }
}

pub enum ImageInFlightTicket {
    Leader(InFlightLeaderGuard),
    Waiter(watch::Receiver<bool>),
}

pub struct HttpPool {
    clients: RwLock<HashMap<ClientKey, Client>>,
    image_semaphores: RwLock<HashMap<String, Arc<Semaphore>>>,
    in_flight_images: Mutex<HashMap<String, watch::Sender<bool>>>,
}

static GLOBAL_POOL: OnceLock<HttpPool> = OnceLock::new();

impl Default for HttpPool {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpPool {
    pub fn new() -> Self {
        Self {
            clients: RwLock::new(HashMap::new()),
            image_semaphores: RwLock::new(HashMap::new()),
            in_flight_images: Mutex::new(HashMap::new()),
        }
    }

    pub fn global() -> &'static HttpPool {
        GLOBAL_POOL.get_or_init(HttpPool::new)
    }

    pub fn client_for_server(
        &self,
        profile: &ServerProfile,
        redirect_mode: RedirectMode,
    ) -> Result<Client, String> {
        let ua = profile.effective_user_agent();
        self.client_for_key(ClientKey {
            server_id: profile.id.clone(),
            proxy_url: profile.proxy_url.trim().to_string(),
            allow_invalid_certs: profile.allow_invalid_certs,
            redirect_mode,
            user_agent: ua,
        })
    }

    pub fn client_for_custom(
        &self,
        key_prefix: &str,
        proxy_url: &str,
        allow_invalid_certs: bool,
        redirect_mode: RedirectMode,
        user_agent: &str,
    ) -> Result<Client, String> {
        let ua = if user_agent.trim().is_empty() {
            "Kino/1.0".to_string()
        } else {
            user_agent.trim().to_string()
        };
        self.client_for_key(ClientKey {
            server_id: format!("custom:{key_prefix}"),
            proxy_url: proxy_url.trim().to_string(),
            allow_invalid_certs,
            redirect_mode,
            user_agent: ua,
        })
    }

    fn client_for_key(&self, key: ClientKey) -> Result<Client, String> {
        if let Ok(guard) = self.clients.read() {
            if let Some(existing) = guard.get(&key) {
                return Ok(existing.clone());
            }
        }

        let built = Self::build_client(&key)?;
        if let Ok(mut guard) = self.clients.write() {
            let entry = guard.entry(key).or_insert_with(|| built.clone());
            return Ok(entry.clone());
        }
        Ok(built)
    }

    fn build_client(key: &ClientKey) -> Result<Client, String> {
        let policy = match key.redirect_mode {
            RedirectMode::Default => redirect::Policy::default(),
            RedirectMode::None => redirect::Policy::none(),
        };
        let mut builder = Client::builder()
            .http2_adaptive_window(true)
            .tcp_keepalive(Some(Duration::from_secs(30)))
            .pool_max_idle_per_host(16)
            .pool_idle_timeout(Some(Duration::from_secs(90)))
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(30))
            .redirect(policy)
            .danger_accept_invalid_certs(key.allow_invalid_certs)
            .user_agent(key.user_agent.as_str());

        if !key.proxy_url.is_empty() {
            let proxy = reqwest::Proxy::all(&key.proxy_url)
                .map_err(|e| redact_urls_and_sensitive(&format!("代理配置无效: {e}"), &[]))?;
            builder = builder.proxy(proxy);
        }

        builder
            .build()
            .map_err(|e| redact_urls_and_sensitive(&format!("创建 HTTP 客户端失败: {e}"), &[]))
    }

    pub fn invalidate_server(&self, server_id: &str) {
        if let Ok(mut guard) = self.clients.write() {
            guard.retain(|k, _| k.server_id != server_id);
        }
        if let Ok(mut guard) = self.image_semaphores.write() {
            guard.remove(server_id);
        }
    }

    pub fn image_semaphore(&self, server_id: &str) -> Arc<Semaphore> {
        if let Ok(guard) = self.image_semaphores.read() {
            if let Some(sem) = guard.get(server_id) {
                return sem.clone();
            }
        }
        if let Ok(mut guard) = self.image_semaphores.write() {
            return guard
                .entry(server_id.to_string())
                .or_insert_with(|| Arc::new(Semaphore::new(IMAGE_SEMAPHORE_PERMITS)))
                .clone();
        }
        Arc::new(Semaphore::new(IMAGE_SEMAPHORE_PERMITS))
    }

    pub fn try_acquire_inflight_image(&'static self, cache_key: &str) -> ImageInFlightTicket {
        let mut map = self
            .in_flight_images
            .lock()
            .expect("in_flight_images mutex poisoned");
        if let Some(tx) = map.get(cache_key) {
            return ImageInFlightTicket::Waiter(tx.subscribe());
        }
        let (tx, _rx) = watch::channel(false);
        map.insert(cache_key.to_string(), tx.clone());
        ImageInFlightTicket::Leader(InFlightLeaderGuard {
            pool: self,
            cache_key: cache_key.to_string(),
            tx,
        })
    }

    #[cfg(test)]
    fn cached_client_count_for_server(&self, server_id: &str) -> usize {
        self.clients
            .read()
            .map(|g| g.keys().filter(|k| k.server_id == server_id).count())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_profile(id: &str) -> ServerProfile {
        ServerProfile {
            id: id.into(),
            name: "Test".into(),
            url: "http://127.0.0.1:8096".into(),
            backup_urls: vec![],
            username: "u".into(),
            user_id: "uid".into(),
            access_token: "tok".into(),
            device_id: "dev".into(),
            client_preset: "senplayer".into(),
            client_name: "SenPlayer".into(),
            device_name: "Windows".into(),
            client_version: "5.5.0".into(),
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            disable_transcoding: true,
            server_version: String::new(),
            last_connected_at: 0,
            last_watched_at: 0,
        }
    }

    #[test]
    fn http_pool_reuses_clients_and_invalidates_per_server() {
        let pool = HttpPool::new();
        let p1 = dummy_profile("srv-a");
        let p2 = dummy_profile("srv-b");

        let _ = pool.client_for_server(&p1, RedirectMode::Default).unwrap();
        let _ = pool.client_for_server(&p1, RedirectMode::Default).unwrap();
        assert_eq!(pool.cached_client_count_for_server("srv-a"), 1);

        let _ = pool.client_for_server(&p1, RedirectMode::None).unwrap();
        assert_eq!(pool.cached_client_count_for_server("srv-a"), 2);

        let _ = pool.client_for_server(&p2, RedirectMode::Default).unwrap();
        assert_eq!(pool.cached_client_count_for_server("srv-b"), 1);

        pool.invalidate_server("srv-a");
        assert_eq!(pool.cached_client_count_for_server("srv-a"), 0);
        assert_eq!(pool.cached_client_count_for_server("srv-b"), 1);
    }

    #[test]
    fn image_semaphore_caps_at_ten_permits_per_server() {
        let pool = HttpPool::new();
        let s1 = pool.image_semaphore("srv-1");
        let s2 = pool.image_semaphore("srv-1");
        let s3 = pool.image_semaphore("srv-2");
        assert!(Arc::ptr_eq(&s1, &s2));
        assert!(!Arc::ptr_eq(&s1, &s3));
        assert_eq!(s1.available_permits(), 10);
    }

    #[tokio::test]
    async fn inflight_coalescing_notifies_waiter_when_leader_drops() {
        let key = format!("test-coalesce-{}", uuid::Uuid::new_v4().simple());
        let leader = match HttpPool::global().try_acquire_inflight_image(&key) {
            ImageInFlightTicket::Leader(g) => g,
            ImageInFlightTicket::Waiter(_) => panic!("expected leader"),
        };
        let mut waiter = match HttpPool::global().try_acquire_inflight_image(&key) {
            ImageInFlightTicket::Waiter(rx) => rx,
            ImageInFlightTicket::Leader(_) => panic!("expected waiter"),
        };
        // Drop leader BEFORE waiter awaits -> watch channel must retain done=true (zero lost-wakeup)
        drop(leader);
        tokio::time::timeout(Duration::from_secs(1), waiter.wait_for(|done| *done))
            .await
            .expect("waiter should not time out after leader drops")
            .expect("watch channel should deliver true");

        // After leader dropped, a new request becomes leader again
        match HttpPool::global().try_acquire_inflight_image(&key) {
            ImageInFlightTicket::Leader(_) => {}
            ImageInFlightTicket::Waiter(_) => panic!("expected fresh leader after drop"),
        }
    }
}
