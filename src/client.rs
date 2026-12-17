use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::time::Duration;

pub const ACCOUNT_BASE: &str = "https://grayhatwarfare.com";
pub const BUCKETS_BASE: &str = "https://buckets.grayhatwarfare.com";
pub const SHORTENERS_BASE: &str = "https://shorteners.grayhatwarfare.com";
pub const GIT_BASE: &str = "https://git.grayhatwarfare.com";

pub struct Client {
    http: reqwest::Client,
    token: String,
    print_url: bool,
    retries: u32,
    base_override: Option<String>,
}

pub struct Ctx {
    pub client: Client,
    pub json: bool,
}

/// Parsed JSON plus the exact response body (for `--json` passthrough).
pub struct Resp {
    pub value: Value,
    pub raw: String,
}

impl std::ops::Deref for Resp {
    type Target = Value;
    fn deref(&self) -> &Value {
        &self.value
    }
}

impl Client {
    pub fn new(
        token: String,
        print_url: bool,
        retries: u32,
        timeout: Duration,
        base_override: Option<String>,
    ) -> Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(timeout)
                .user_agent(format!(
                    "grayhat/{} (GrayhatWarfare API CLI)",
                    env!("CARGO_PKG_VERSION")
                ))
                .build()?,
            token,
            print_url,
            retries,
            base_override,
        })
    }

    /// GET `url` with the bearer token and return the parsed JSON body.
    ///
    /// Retries 429/5xx and transport errors with exponential backoff.
    /// In `--print-url` mode prints the final request URL and exits.
    pub async fn get_json(&self, url: &str) -> Result<Resp> {
        let url = self.apply_base_override(url);
        if self.print_url {
            println!("{url}");
            std::process::exit(0);
        }
        let mut attempt = 0u32;
        loop {
            match self.http.get(&url).bearer_auth(&self.token).send().await {
                Ok(resp) => {
                    let status = resp.status();
                    let body = resp.text().await.unwrap_or_default();
                    if status.is_success() {
                        let value = serde_json::from_str(&body).with_context(|| {
                            format!(
                                "API returned a non-JSON body (HTTP {status}): {}",
                                clip(&body, 300)
                            )
                        })?;
                        return Ok(Resp { value, raw: body });
                    }
                    let detail = error_detail(&body).unwrap_or_else(|| format!("HTTP {status}"));
                    let retryable = status.as_u16() == 429 || status.is_server_error();
                    if !retryable || attempt >= self.retries {
                        if attempt > 0 {
                            bail!("{detail} (HTTP {status}, after {attempt} retries)");
                        }
                        bail!("{detail} (HTTP {status})");
                    }
                }
                Err(e) => {
                    if attempt >= self.retries {
                        bail!("request failed: {e} (after {attempt} retries)");
                    }
                }
            }
            attempt += 1;
            let delay = Duration::from_millis(500 * 2u64.pow(attempt - 1));
            eprintln!("retrying in {delay:?} (attempt {attempt}/{})", self.retries);
            tokio::time::sleep(delay).await;
        }
    }

    fn apply_base_override(&self, url: &str) -> String {
        let Some(base) = &self.base_override else {
            return url.to_string();
        };
        for prefix in [ACCOUNT_BASE, BUCKETS_BASE, SHORTENERS_BASE, GIT_BASE] {
            if let Some(rest) = url.strip_prefix(prefix) {
                return format!("{base}{rest}");
            }
        }
        url.to_string()
    }
}

fn error_detail(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    v.get("error")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| Some(body.to_string()))
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let cut: String = s.chars().take(n).collect();
        format!("{cut}…")
    }
}

const HEX: [u8; 16] = *b"0123456789ABCDEF";

/// Percent-encode a value for a query string or path segment.
///
/// Keeps the RFC 3986 unreserved set plus the comma the API's own examples
/// use for list values; everything else (space → %20, `/`, `+`, …) is
/// encoded, per the docs' "all GET parameters should be url encoded".
pub fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b',' => {
                out.push(b as char)
            }
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 15) as usize] as char);
            }
        }
    }
    out
}

/// Insertion-ordered query-string builder; `None` values are skipped.
pub struct Query(Vec<(String, String)>);

impl Query {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn push<S: std::fmt::Display>(&mut self, key: &str, value: S) {
        self.0.push((key.to_string(), value.to_string()));
    }

    pub fn push_opt<S: std::fmt::Display>(&mut self, key: &str, value: &Option<S>) {
        if let Some(v) = value {
            self.push(key, v);
        }
    }

    pub fn build(&self) -> String {
        if self.0.is_empty() {
            return String::new();
        }
        let mut s = String::from("?");
        for (i, (k, v)) in self.0.iter().enumerate() {
            if i > 0 {
                s.push('&');
            }
            s.push_str(&enc(k));
            s.push('=');
            s.push_str(&enc(v));
        }
        s
    }
}

pub struct ScrollOutcome {
    pub items: Vec<Value>,
    pub total: Option<i64>,
    pub notices: Vec<String>,
    pub pages: u64,
}

/// Follow the scrolling API until `meta.nextScrollId` is gone.
///
/// The first request uses `first_url`; every follow-up carries only
/// `paging-mode=scrolling` and `scroll-id` (per the scrolling docs).
pub async fn fetch_all(
    ctx: &Ctx,
    first_url: String,
    scroll_url: impl Fn(&str) -> String,
    items_key: &str,
) -> Result<ScrollOutcome> {
    let mut out = ScrollOutcome {
        items: Vec::new(),
        total: None,
        notices: Vec::new(),
        pages: 0,
    };
    let mut next: Option<String> = None;
    loop {
        let url = match &next {
            None => first_url.clone(),
            Some(id) => scroll_url(id),
        };
        let v = ctx.client.get_json(&url).await?;
        out.pages += 1;
        if out.total.is_none() {
            out.total = v
                .pointer("/meta/results")
                .and_then(crate::render::as_i64);
        }
        if let Some(n) = v.pointer("/meta/notice").and_then(Value::as_str) {
            if !out.notices.iter().any(|x| x == n) {
                out.notices.push(n.to_string());
            }
        }
        let batch = v
            .get(items_key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let count = batch.len();
        out.items.extend(batch);
        eprint!(
            "\rpage {}: {count} items ({} collected)",
            out.pages,
            out.items.len()
        );
        next = v
            .pointer("/meta/nextScrollId")
            .and_then(Value::as_str)
            .map(str::to_string);
        if next.is_none() || count == 0 {
            break;
        }
    }
    eprintln!();
    for n in &out.notices {
        eprintln!("notice: {n}");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_query_values() {
        assert_eq!(enc("mp3 -jazz"), "mp3%20-jazz");
        // commas stay raw, as in the API's own examples (extensions=mp3,flac)
        assert_eq!(enc("docx,xlsx"), "docx,xlsx");
        assert_eq!(enc("2011 -07"), "2011%20-07");
        assert_eq!(enc("a+b"), "a%2Bb");
        assert_eq!(enc("a/b"), "a%2Fb");
        // matches the documented v1 example path segment
        assert_eq!(enc("mp3 -jass -ntalaras"), "mp3%20-jass%20-ntalaras");
    }

    #[test]
    fn query_skips_none_and_keeps_order() {
        let mut q = Query::new();
        q.push_opt("keywords", &Some("a b".to_string()));
        q.push_opt("limit", &None::<i64>);
        q.push("start", 0u64);
        assert_eq!(q.build(), "?keywords=a%20b&start=0");
    }

    #[test]
    fn empty_query_is_empty_string() {
        assert_eq!(Query::new().build(), "");
    }
}