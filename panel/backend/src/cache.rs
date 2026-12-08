use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;

use crate::error::{ApiError, ApiResult};

/// Small cache used for aggregated node stats, rate limits and API key
/// lookups. Redis is used when reachable; otherwise an in-process map with
/// TTLs keeps single-node deployments fully functional.
#[derive(Clone)]
pub struct Cache {
    inner: Arc<Inner>,
}

struct Inner {
    redis: Option<ConnectionManager>,
    memory: Mutex<HashMap<String, MemoryEntry>>,
}

struct MemoryEntry {
    value: String,
    expires: Instant,
}

impl Cache {
    pub async fn connect(redis_url: Option<&str>) -> Self {
        let redis = match redis_url {
            Some(url) => {
                let client = match redis::Client::open(url) {
                    Ok(client) => client,
                    Err(err) => {
                        tracing::warn!(error = %err, "invalid REDIS_URL, using in-process cache");
                        return Self::memory_only();
                    }
                };
                match tokio::time::timeout(Duration::from_secs(3), ConnectionManager::new(client))
                    .await
                {
                    Ok(Ok(manager)) => {
                        tracing::info!("connected to redis");
                        Some(manager)
                    }
                    Ok(Err(err)) => {
                        tracing::warn!(error = %err, "redis unavailable, using in-process cache");
                        None
                    }
                    Err(_) => {
                        tracing::warn!("redis connection timed out, using in-process cache");
                        None
                    }
                }
            }
            None => None,
        };

        Self {
            inner: Arc::new(Inner {
                redis,
                memory: Mutex::new(HashMap::new()),
            }),
        }
    }

    fn memory_only() -> Self {
        Self {
            inner: Arc::new(Inner {
                redis: None,
                memory: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub fn redis_connected(&self) -> bool {
        self.inner.redis.is_some()
    }

    pub async fn get(&self, key: &str) -> Option<String> {
        if let Some(redis) = &self.inner.redis {
            let mut conn = redis.clone();
            match conn.get::<_, Option<String>>(key).await {
                Ok(value) => return value,
                Err(err) => tracing::debug!(error = %err, key, "redis get failed"),
            }
        }
        let mut memory = self.inner.memory.lock();
        match memory.get(key) {
            Some(entry) if entry.expires > Instant::now() => Some(entry.value.clone()),
            Some(_) => {
                memory.remove(key);
                None
            }
            None => None,
        }
    }

    pub async fn set(&self, key: &str, value: String, ttl: Duration) {
        if let Some(redis) = &self.inner.redis {
            let mut conn = redis.clone();
            if let Err(err) = conn
                .set_ex::<_, _, ()>(key, value.clone(), ttl.as_secs().max(1))
                .await
            {
                tracing::debug!(error = %err, key, "redis set failed");
            }
        }
        let mut memory = self.inner.memory.lock();
        if memory.len() > 10_000 {
            let now = Instant::now();
            memory.retain(|_, entry| entry.expires > now);
        }
        memory.insert(
            key.to_string(),
            MemoryEntry {
                value,
                expires: Instant::now() + ttl,
            },
        );
    }

    pub async fn del(&self, key: &str) {
        if let Some(redis) = &self.inner.redis {
            let mut conn = redis.clone();
            let _ = conn.del::<_, ()>(key).await;
        }
        self.inner.memory.lock().remove(key);
    }

    /// Atomic-ish counter used by the rate limiter. Redis gives an accurate
    /// shared counter; the memory fallback is per-process.
    pub async fn incr(&self, key: &str, ttl: Duration) -> i64 {
        if let Some(redis) = &self.inner.redis {
            let mut conn = redis.clone();
            let result: redis::RedisResult<(i64, bool)> = redis::pipe()
                .atomic()
                .incr(key, 1)
                .expire(key, ttl.as_secs().max(1) as i64)
                .query_async(&mut conn)
                .await;
            if let Ok((count, _)) = result {
                return count;
            }
        }
        let now = Instant::now();
        let mut memory = self.inner.memory.lock();
        let entry = memory
            .entry(key.to_string())
            .or_insert_with(|| MemoryEntry {
                value: "0".into(),
                expires: now + ttl,
            });
        if entry.expires <= now {
            entry.value = "0".into();
            entry.expires = now + ttl;
        }
        let next = entry.value.parse::<i64>().unwrap_or(0) + 1;
        entry.value = next.to_string();
        next
    }
}

/// Fixed-window rate limiter shared by login, SFTP authentication and heavy
/// API routes.
#[derive(Clone)]
pub struct RateLimiter {
    cache: Cache,
}

impl RateLimiter {
    pub fn new(cache: Cache) -> Self {
        Self { cache }
    }

    pub async fn check(
        &self,
        bucket: &str,
        key: &str,
        limit: i64,
        window: Duration,
    ) -> ApiResult<()> {
        let counter_key = format!("blooming:rl:{bucket}:{key}");
        let count = self.cache.incr(&counter_key, window).await;
        if count > limit {
            tracing::warn!(bucket, key, count, limit, "rate limit exceeded");
            return Err(ApiError::rate_limited(format!(
                "too many requests; retry in {} seconds",
                window.as_secs()
            )));
        }
        Ok(())
    }
}
