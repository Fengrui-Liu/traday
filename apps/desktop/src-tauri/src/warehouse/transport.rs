//! All market, filings and public-table requests pass the same per-host gate.
use super::*;
use crate::sources::Sources;
use reqwest::{header, RequestBuilder, StatusCode};
use serde_json::Value;
use std::{
    future::{poll_fn, Future},
    pin::Pin,
    task::Poll,
    time::Duration,
};

pub(crate) type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Run borrowed async tasks concurrently while preserving result order and dropping
/// completed tasks immediately so locks and permits are released as soon as possible.
pub(crate) async fn try_join_all<'a, T, E>(
    futures: Vec<BoxFuture<'a, std::result::Result<T, E>>>,
) -> std::result::Result<Vec<T>, E> {
    let mut active: Vec<_> = futures.into_iter().map(Some).collect();
    let mut results: Vec<Option<T>> = (0..active.len()).map(|_| None).collect();
    poll_fn(|cx| {
        let mut pending = false;
        for i in 0..active.len() {
            if let Some(fut) = active[i].as_mut() {
                match fut.as_mut().poll(cx) {
                    Poll::Ready(Ok(val)) => {
                        active[i] = None;
                        results[i] = Some(val);
                    }
                    Poll::Ready(Err(err)) => {
                        active.clear();
                        return Poll::Ready(Err(err));
                    }
                    Poll::Pending => pending = true,
                }
            }
        }
        if pending {
            Poll::Pending
        } else {
            Poll::Ready(Ok(std::mem::take(&mut results)
                .into_iter()
                .map(Option::unwrap)
                .collect()))
        }
    })
    .await
}

/// Run borrowed async tasks concurrently to completion while preserving result order.
pub(crate) async fn join_all<'a, T>(futures: Vec<BoxFuture<'a, T>>) -> Vec<T> {
    let mut active: Vec<_> = futures.into_iter().map(Some).collect();
    let mut results: Vec<Option<T>> = (0..active.len()).map(|_| None).collect();
    poll_fn(|cx| {
        let mut pending = false;
        for i in 0..active.len() {
            if let Some(fut) = active[i].as_mut() {
                match fut.as_mut().poll(cx) {
                    Poll::Ready(val) => {
                        active[i] = None;
                        results[i] = Some(val);
                    }
                    Poll::Pending => pending = true,
                }
            }
        }
        if pending {
            Poll::Pending
        } else {
            Poll::Ready(
                std::mem::take(&mut results)
                    .into_iter()
                    .map(Option::unwrap)
                    .collect(),
            )
        }
    })
    .await
}

fn sec_host(host: &str) -> bool {
    matches!(host, "www.sec.gov" | "data.sec.gov")
}

fn host_concurrency(host: &str) -> usize {
    match host {
        "data.sec.gov" | "www.sec.gov" | "finnhub.io" => 2,
        _ => 3,
    }
}

fn host_interval_ms(host: &str) -> i64 {
    match host {
        "data.sec.gov" => 200,
        "www.sec.gov" => 250,
        "query1.finance.yahoo.com" | "api.fiscaldata.treasury.gov" => 250,
        "fred.stlouisfed.org" => 350,
        "stooq.com" => 400,
        "finnhub.io" => 1050,
        _ => 500,
    }
}

// Inspect only the beginning of an error page. Never surface or persist raw HTML.
fn sec_denial(page: &[u8]) -> &'static str {
    let text = String::from_utf8_lossy(page).to_ascii_lowercase();
    if text.contains("request rate threshold exceeded") {
        "sec.rateLimited"
    } else if text.contains("undeclared automated tool") {
        "sec.undeclared"
    } else {
        "sec.forbidden"
    }
}

fn retry_seconds(value: Option<&str>, now: i64) -> Option<i64> {
    let raw = value?.trim();
    raw.parse::<u32>().ok().map(i64::from).or_else(|| {
        chrono::DateTime::parse_from_rfc2822(raw)
            .ok()
            .map(|date| (date.timestamp() - now).max(0))
    })
}

impl Warehouse {
    // Reserve before sending. Reopening a window cannot reset a provider's cooldown.
    fn reserve(&self, host: &str, now: i64, interval: i64, quota: Option<i64>) -> Result<u64> {
        let day = Utc::now().date_naive().to_string();
        self.with(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let (next, retry, count): (i64, i64, i64) = tx
                .query_row(
                    "SELECT next_ms, retry_ms, CASE WHEN day=?2 THEN requests ELSE 0 END
                 FROM _limits WHERE host=?1",
                    params![host, day],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?
                .unwrap_or_default();
            // Both EDGAR hosts share one fair-access policy, even across app restarts.
            if sec_host(host) && tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM _limits WHERE host IN ('www.sec.gov','data.sec.gov') AND retry_ms > ?1)",
                [now], |row| row.get::<_,bool>(0)
            )? {
                return Ok(Err("sec.cooldown".into()));
            }
            if retry > now {
                return Ok(Err(format!(
                    "来源暂缓请求，{} 秒后重试",
                    (retry - now + 999) / 1000
                )));
            }
            if quota.is_some_and(|q| count >= q) {
                return Ok(Err("该来源已达本日请求配额".into()));
            }
            if next > now {
                return Ok(Ok((next - now) as u64));
            }
            tx.execute(
                "INSERT INTO _limits VALUES(?1,?2,0,0,?3,?4)
                 ON CONFLICT(host) DO UPDATE SET next_ms=?2, day=?3, requests=?4",
                params![host, now + interval, day, count + 1],
            )?;
            tx.commit()?;
            Ok(Ok(0))
        })?
    }
    fn success(&self, host: &str) -> Result<()> {
        self.with(|db| {
            db.execute(
                "UPDATE _limits SET retry_ms=0, failures=0
                 WHERE host=?1 AND failures>0 AND retry_ms<=?2",
                params![host, Utc::now().timestamp_millis()],
            )?;
            Ok(())
        })
    }
    fn backoff(&self, host: &str, seconds: Option<i64>, base: i64) -> Result<i64> {
        let now = Utc::now().timestamp_millis();
        self.with(|db| {
            let failures: i64 =
                db.query_row("SELECT failures FROM _limits WHERE host=?1", [host], |r| {
                    r.get(0)
                })?;
            let delay = seconds
                .unwrap_or_else(|| (base << failures.clamp(0, 7)).min(900))
                .max(1);
            db.execute(
                "UPDATE _limits SET retry_ms=max(retry_ms,?2),failures=failures+1 WHERE host=?1",
                params![host, now + delay * 1000],
            )?;
            Ok(delay)
        })
    }
}
impl Sources {
    pub(crate) async fn download_bytes(
        &self,
        epoch: u64,
        host: &str,
        mut req: RequestBuilder,
        old: &Stamp,
        ttl: i64,
        max: usize,
    ) -> Result<(Option<Vec<u8>>, Stamp)> {
        let w = &self.warehouse;
        let host_sem = w.host_semaphore(host, host_concurrency(host));
        let _host_slot = host_sem
            .acquire_owned()
            .await
            .map_err(|_| "主机下载队列已关闭")?;
        let _slot = w.downloads.acquire().await.map_err(|_| "下载队列已关闭")?;
        let interval = host_interval_ms(host);
        // A deployment may configure a lower per-host daily allowance.
        let key = format!(
            "TRADAY_DAILY_LIMIT_{}",
            host.replace(['.', '-'], "_").to_ascii_uppercase()
        );
        let quota = std::env::var(key)
            .ok()
            .and_then(|n| n.parse::<i64>().ok())
            .filter(|n| *n >= 0);
        // Pace request starts per host without serializing full HTTP downloads.
        {
            let _pace = w.lock(&format!("http:{host}")).await;
            loop {
                if !self.access(epoch)? {
                    return Err("公开数据访问已关闭".into());
                }
                let delay = w.reserve(host, Utc::now().timestamp_millis(), interval, quota)?;
                if delay == 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(delay.min(1500))).await;
            }
        }
        if let Some(etag) = &old.etag {
            req = req.header(header::IF_NONE_MATCH, etag)
        }
        if let Some(date) = &old.modified {
            req = req.header(header::IF_MODIFIED_SINCE, date)
        }
        #[cfg(test)]
        w.requests
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut res = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                w.backoff(host, None, 5)?;
                return Err(if sec_host(host) {
                    "sec.unavailable"
                } else if e.is_timeout() {
                    "数据源请求超时"
                } else {
                    "无法连接数据源，请检查网络和 HTTPS 证书"
                }
                .into());
            }
        };
        let now = Utc::now();
        let header = |name| {
            res.headers()
                .get(name)
                .and_then(|s| s.to_str().ok())
                .map(str::to_owned)
        };
        let status = res.status();
        if sec_host(host)
            && matches!(
                status,
                StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
            )
        {
            let retry = retry_seconds(header(header::RETRY_AFTER).as_deref(), now.timestamp());
            let reason = if status == StatusCode::TOO_MANY_REQUESTS {
                "sec.rateLimited"
            } else {
                let mut page = Vec::new();
                while page.len() < 8192 {
                    let Ok(Some(chunk)) = res.chunk().await else {
                        break;
                    };
                    page.extend_from_slice(&chunk[..chunk.len().min(8192 - page.len())]);
                }
                sec_denial(&page)
            };
            if reason == "sec.rateLimited" {
                w.backoff(host, Some(retry.unwrap_or(0).max(600)), 600)?;
            } else if retry.is_some() {
                w.backoff(host, retry, 60)?;
            }
            return Err(reason.into());
        }
        if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
            let wait = w.backoff(
                host,
                retry_seconds(header(header::RETRY_AFTER).as_deref(), now.timestamp()),
                if status.as_u16() == 429 { 60 } else { 5 },
            )?;
            if sec_host(host) {
                return Err("sec.unavailable".into());
            }
            return Err(format!("数据源返回 HTTP {status}，{wait} 秒后再试"));
        }
        self.access(epoch)?;
        let next_check = now.timestamp() + ttl;
        if status == StatusCode::NOT_MODIFIED && (old.etag.is_some() || old.modified.is_some()) {
            w.success(host)?;
            return Ok((
                None,
                Stamp {
                    next_check,
                    observed: old.observed.clone(),
                    etag: header(header::ETAG).or_else(|| old.etag.clone()),
                    modified: header(header::LAST_MODIFIED).or_else(|| old.modified.clone()),
                },
            ));
        }
        if !status.is_success() {
            return Err(format!("数据源返回 HTTP {status}"));
        }
        let stamp = Stamp {
            observed: now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            next_check,
            etag: header(header::ETAG),
            modified: header(header::LAST_MODIFIED),
        };
        let mut buf = vec![];
        while let Some(bytes) = res.chunk().await.map_err(|_| {
            if sec_host(host) {
                "sec.unavailable"
            } else {
                "数据传输中断"
            }
        })? {
            if buf.len() + bytes.len() > max {
                return Err(format!("来源响应超过 {} KB", max / 1024));
            }
            buf.extend_from_slice(&bytes)
        }
        self.access(epoch)?;
        w.success(host)?;
        Ok((Some(buf), stamp))
    }

    pub(crate) async fn download_text(
        &self,
        epoch: u64,
        host: &str,
        req: RequestBuilder,
        old: &Stamp,
        ttl: i64,
        max: usize,
    ) -> Result<(Option<String>, Stamp)> {
        let (buf, stamp) = self.download_bytes(epoch, host, req, old, ttl, max).await?;
        let text = match buf {
            Some(bytes) => Some(String::from_utf8(bytes).map_err(|_| "来源未返回有效 UTF-8 文本")?),
            None => None,
        };
        Ok((text, stamp))
    }

    pub(crate) async fn download(
        &self,
        epoch: u64,
        host: &str,
        req: RequestBuilder,
        old: &Stamp,
        ttl: i64,
        max: usize,
    ) -> Result<(Option<Value>, Stamp)> {
        let (buf, stamp) = self.download_bytes(epoch, host, req, old, ttl, max).await?;
        let data = match buf {
            Some(bytes) => {
                let value =
                    tokio::task::spawn_blocking(move || serde_json::from_slice::<Value>(&bytes))
                        .await
                        .map_err(|_| "解析数据失败")?
                        .map_err(|_| "接口未返回有效 JSON")?;
                Some(value)
            }
            None => None,
        };
        Ok((data, stamp))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "requires a loopback HTTP port; never contacts a provider"]
    async fn warehouse_live_conditional_http_and_rate_limit() {
        use std::io::{Read, Write};
        use std::sync::atomic::Ordering;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let listener = std::thread::spawn(move || {
            for status in [
                "304 Not Modified\r\nETag: \"v2\"",
                "429 Too Many Requests\r\nRetry-After: 120",
            ] {
                let (mut stream, _) = server.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut request = vec![];
                let mut buf = [0; 1024];
                while !request.ends_with(b"\r\n\r\n") {
                    let n = stream.read(&mut buf).unwrap();
                    assert!(n > 0);
                    request.extend(&buf[..n]);
                }
                let headers = String::from_utf8(request).unwrap().to_lowercase();
                assert!(headers.contains("if-none-match: \"v1\""));
                assert!(headers.contains("if-modified-since: wed, 21 oct 2015 07:28:00 gmt"));
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            }
        });
        let s = Sources::default();
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(4))
            .build()
            .unwrap();
        let old = Stamp {
            observed: "2015-10-21T07:28:00Z".into(),
            next_check: 0,
            etag: Some("\"v1\"".into()),
            modified: Some("Wed, 21 Oct 2015 07:28:00 GMT".into()),
        };
        let get = || s.download(0, "127.0.0.1", client.get(&address), &old, 60, 1024);
        let (body, stamp) = get().await.unwrap();
        assert!(body.is_none() && stamp.fresh());
        assert_eq!(stamp.observed, old.observed);
        assert_eq!(stamp.etag.as_deref(), Some("\"v2\""));
        assert!(get().await.unwrap_err().contains("429"));
        listener.join().unwrap();
        assert!(get().await.unwrap_err().contains("暂缓请求"));
        assert_eq!(s.warehouse.requests.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn sec_denials_report_the_observed_cause() {
        assert_eq!(
            sec_denial(b"<title>SEC.gov | Request Rate Threshold Exceeded</title>"),
            "sec.rateLimited"
        );
        assert_eq!(
            sec_denial(b"<h1>Your Request Originates from an Undeclared Automated Tool</h1>"),
            "sec.undeclared"
        );
        assert_eq!(sec_denial(b"Access denied"), "sec.forbidden");
    }

    #[tokio::test]
    async fn sec_rate_limit_pauses_both_hosts_and_honors_retry_after() {
        use std::io::{Read, Write};
        let Ok(listener) = std::net::TcpListener::bind("127.0.0.1:0") else {
            return;
        };
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            for response in [
                "403 Forbidden\r\nConnection: close\r\n\r\n<title>SEC.gov | Request Rate Threshold Exceeded</title>",
                "429 Too Many Requests\r\nRetry-After: 1200\r\nConnection: close\r\n\r\n",
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0;1024];
                assert!(stream.read(&mut buf).unwrap()>0);
                write!(stream, "HTTP/1.1 {response}").unwrap();
            }
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        for seconds in [600, 1200] {
            let s = Sources::default();
            let now = Utc::now().timestamp_millis();
            let error = s
                .download(
                    0,
                    "www.sec.gov",
                    client.get(&url),
                    &Stamp::default(),
                    60,
                    1024,
                )
                .await
                .unwrap_err();
            assert_eq!(error, "sec.rateLimited");
            let retry: i64 = s
                .warehouse
                .with(|db| {
                    db.query_row(
                        "SELECT retry_ms FROM _limits WHERE host='www.sec.gov'",
                        [],
                        |r| r.get(0),
                    )
                })
                .unwrap();
            assert!(retry >= now + seconds * 1000);
            assert_eq!(
                s.warehouse
                    .reserve("data.sec.gov", now + 1000, 200, None)
                    .unwrap_err(),
                "sec.cooldown"
            );
            assert_eq!(
                s.warehouse
                    .reserve("www.sec.gov", retry + 1, 1000, None)
                    .unwrap(),
                0
            );
            assert_eq!(
                s.warehouse
                    .reserve("other.example", now, 1000, None)
                    .unwrap(),
                0
            );
        }
        server.join().unwrap();
    }

    #[test]
    fn cooldown_and_daily_limits_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("datasets.sqlite");
        let w = Warehouse::open(&p).unwrap();
        let now = Utc::now().timestamp_millis();
        assert_eq!(w.reserve("a", now, 500, Some(3)).unwrap(), 0);
        assert_eq!(w.reserve("a", now + 10, 500, Some(3)).unwrap(), 490);
        assert_eq!(w.backoff("a", Some(120), 1).unwrap(), 120);
        w.reserve("b", now, 100, None).unwrap();
        w.reserve("www.sec.gov", now, 1000, None).unwrap();
        w.backoff("www.sec.gov", Some(600), 600).unwrap();
        drop(w);
        let w = Warehouse::open(&p).unwrap();
        assert!(w.reserve("a", now + 2000, 500, None).is_err());
        assert_eq!(
            w.reserve("data.sec.gov", now + 599_000, 200, None)
                .unwrap_err(),
            "sec.cooldown"
        );
        assert_eq!(
            w.reserve("data.sec.gov", now + 610_000, 200, None).unwrap(),
            0
        );
        assert!(w
            .reserve("b", now + 2000, 500, Some(1))
            .unwrap_err()
            .contains("配额"));
        assert_eq!(retry_seconds(Some("75"), 0), Some(75));
        assert_eq!(
            retry_seconds(Some("Wed, 21 Oct 2015 07:28:00 GMT"), 1445412470),
            Some(10)
        );
    }

    #[tokio::test]
    async fn concurrent_join_helpers_preserve_order_and_short_circuit_errors() {
        let futs: Vec<BoxFuture<'_, std::result::Result<usize, &'static str>>> = vec![
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(20)).await;
                Ok(1)
            }),
            Box::pin(async { Ok(2) }),
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
                Ok(3)
            }),
        ];
        assert_eq!(try_join_all(futs).await.unwrap(), vec![1, 2, 3]);

        let failing: Vec<BoxFuture<'_, std::result::Result<usize, &'static str>>> = vec![
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(50)).await;
                Ok(1)
            }),
            Box::pin(async { Err("boom") }),
        ];
        assert_eq!(try_join_all(failing).await, Err("boom"));

        let all: Vec<BoxFuture<'_, usize>> = vec![
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
                10
            }),
            Box::pin(async { 20 }),
        ];
        assert_eq!(join_all(all).await, vec![10, 20]);
    }
}
