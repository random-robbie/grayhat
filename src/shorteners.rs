use crate::client::{enc, fetch_all, Ctx, Query, SHORTENERS_BASE};
use crate::render;
use anyhow::{bail, Result};
use clap::{Args, Subcommand};
use serde_json::Value;

#[derive(Subcommand)]
pub enum Cmd {
    /// Search shortened urls
    Urls(Urls),
    /// Search subdomains
    Subdomains(Subdomains),
    /// Search the urls of one or more subdomains
    #[command(name = "subdomain-urls")]
    SubdomainUrls(SubdomainUrls),
    /// Index statistics
    Stats,
}

pub async fn run(cmd: Cmd, ctx: &Ctx) -> Result<()> {
    match cmd {
        Cmd::Urls(a) => urls(&a, ctx).await,
        Cmd::Subdomains(a) => subdomains(&a, ctx).await,
        Cmd::SubdomainUrls(a) => subdomain_urls(&a, ctx).await,
        Cmd::Stats => stats(ctx).await,
    }
}

#[derive(Args)]
pub struct Urls {
    /// Result-set offset (path segment)
    #[arg(long, default_value_t = 0, value_name = "N")]
    start: u64,
    /// Results per page, 1-1000 (path segment; default 100, or 1000 with --all)
    #[arg(long, value_name = "N")]
    limit: Option<u32>,
    /// Search query
    #[arg(long, value_name = "QUERY")]
    keywords: Option<String>,
    /// Subdomains or subdomain ids, comma-separated
    #[arg(long, value_name = "LIST")]
    domains: Option<String>,
    /// Extensions, comma-separated
    #[arg(long, value_name = "LIST")]
    ext: Option<String>,
    /// Treat --keywords as a regular expression (1/true)
    #[arg(long, value_name = "BOOL")]
    regexp: Option<String>,
    /// Do not autocorrect the regex (1/true)
    #[arg(long, value_name = "BOOL")]
    noautocorrect: Option<String>,
    /// Sort by: size | timestamp
    #[arg(long, value_name = "PROP")]
    order: Option<String>,
    /// Sort direction: asc | desc
    #[arg(long, value_name = "DIR")]
    direction: Option<String>,
    /// Paging mode: offset | scrolling (scrolling needs an enterprise plan)
    #[arg(long = "paging-mode", value_name = "MODE")]
    paging_mode: Option<String>,
    /// Scroll id from a previous scrolling response
    #[arg(long = "scroll-id", value_name = "ID")]
    scroll_id: Option<String>,
    /// Follow scrolling pages until every result is fetched
    #[arg(long)]
    all: bool,
}

fn urls_scroll_url(scroll_id: &str) -> String {
    let mut q = Query::new();
    q.push("paging-mode", "scrolling");
    q.push("scroll-id", scroll_id);
    format!("{SHORTENERS_BASE}/api/v1/files{}", q.build())
}

fn urls_url(a: &Urls, page: Option<(u64, u32)>) -> String {
    let scrolling =
        page.is_none() && (a.all || a.paging_mode.as_deref() == Some("scrolling"));
    let mut q = Query::new();
    if scrolling {
        // Scrolling requests carry no path segments (per the docs example).
        q.push_opt("keywords", &a.keywords);
        q.push_opt("domains", &a.domains);
        q.push_opt("ext", &a.ext);
        q.push_opt("regexp", &a.regexp);
        q.push_opt("noautocorrect", &a.noautocorrect);
        q.push_opt("order", &a.order);
        q.push_opt("direction", &a.direction);
        q.push("paging-mode", "scrolling");
        if !a.all {
            q.push_opt("scroll-id", &a.scroll_id);
        }
        return format!("{SHORTENERS_BASE}/api/v1/files{}", q.build());
    }
    q.push_opt("keywords", &a.keywords);
    q.push_opt("domains", &a.domains);
    q.push_opt("ext", &a.ext);
    q.push_opt("regexp", &a.regexp);
    q.push_opt("noautocorrect", &a.noautocorrect);
    q.push_opt("order", &a.order);
    q.push_opt("direction", &a.direction);
    if let Some((s, l)) = page {
        return format!("{SHORTENERS_BASE}/api/v1/files/{s}/{l}{}", q.build());
    }
    q.push_opt("paging-mode", &a.paging_mode);
    q.push_opt("scroll-id", &a.scroll_id);
    format!(
        "{SHORTENERS_BASE}/api/v1/files/{}/{}{}",
        a.start,
        a.limit.unwrap_or(100),
        q.build()
    )
}

const URL_HEADERS: &[&str] = &["SHORT URL", "URL", "EXT", "SIZE", "DISCOVERED"];

fn url_row(u: &Value) -> Vec<String> {
    let size = u.get("size").and_then(render::as_i64).unwrap_or(-1);
    let discovered = u
        .get("discoveredTimestamp")
        .and_then(render::as_i64)
        .map(render::fmt_unix)
        .unwrap_or_else(|| "-".to_string());
    vec![
        render::s(u, "shortUrl"),
        render::s(u, "url"),
        render::s(u, "ext"),
        render::human_size(size),
        discovered,
    ]
}

fn print_urls(ctx: &Ctx, v: &Value) -> Result<()> {
    let count = v.get("urlsCount").and_then(render::as_i64);
    if let Some(c) = count {
        eprintln!("{c} urls matched");
    }
    let urls = v
        .get("urls")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let rows: Vec<Vec<String>> = urls.iter().map(url_row).collect();
    render::emit_list(ctx, "urls", &urls, None, URL_HEADERS, rows)
}

async fn urls(a: &Urls, ctx: &Ctx) -> Result<()> {
    if a.all {
        if a.paging_mode.as_deref() == Some("offset") {
            bail!("--all implies scrolling paging; remove --paging-mode offset");
        }
        let out = fetch_all(
            ctx,
            urls_url(a, None),
            urls_scroll_url,
            |s, l| urls_url(a, Some((s, l))),
            "urls",
            a.limit.unwrap_or(1000),
        )
        .await?;
        let rows: Vec<Vec<String>> = out.items.iter().map(url_row).collect();
        render::emit_list(ctx, "urls", &out.items, out.total, URL_HEADERS, rows)
    } else {
        let v = ctx.client.get_json(&urls_url(a, None)).await?;
        if ctx.json {
            println!("{}", v.raw);
            return Ok(());
        }
        print_urls(ctx, &v)
    }
}

#[derive(Args)]
pub struct Subdomains {
    /// Result-set offset (path segment)
    #[arg(long, default_value_t = 0, value_name = "N")]
    start: u64,
    /// Results per page, 1-1000 (path segment)
    #[arg(long, default_value_t = 100, value_name = "N")]
    limit: u32,
    /// Search query
    #[arg(long, value_name = "QUERY")]
    keywords: Option<String>,
    /// Sort by: count
    #[arg(long, value_name = "PROP")]
    order: Option<String>,
    /// Sort direction: asc | desc
    #[arg(long, value_name = "DIR")]
    direction: Option<String>,
}

fn subdomains_url(a: &Subdomains) -> String {
    let mut q = Query::new();
    q.push_opt("keywords", &a.keywords);
    q.push_opt("order", &a.order);
    q.push_opt("direction", &a.direction);
    format!(
        "{SHORTENERS_BASE}/api/v1/subdomains/{}/{}{}",
        a.start,
        a.limit,
        q.build()
    )
}

async fn subdomains(a: &Subdomains, ctx: &Ctx) -> Result<()> {
    let v = ctx.client.get_json(&subdomains_url(a)).await?;
    if ctx.json {
        println!("{}", v.raw);
        return Ok(());
    }
    let count = v.get("domainsCount").and_then(render::as_i64);
    if let Some(c) = count {
        eprintln!("{c} subdomains matched");
    }
    let subs = v
        .get("subDomains")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let rows: Vec<Vec<String>> = subs
        .iter()
        .map(|s| {
            vec![
                render::fmt_i64(s.get("id").unwrap_or(&Value::Null)),
                render::s(s, "subDomain"),
                render::s(s, "regDomain"),
                render::fmt_i64(s.get("urlsCount").unwrap_or(&Value::Null)),
            ]
        })
        .collect();
    render::emit_list(
        ctx,
        "subDomains",
        &subs,
        None,
        &["ID", "SUBDOMAIN", "DOMAIN", "URLS"],
        rows,
    )
}

#[derive(Args)]
pub struct SubdomainUrls {
    /// Subdomain (name or id); several may be comma-separated
    #[arg(value_name = "SUBDOMAIN")]
    subdomain: String,
    /// Result-set offset (path segment)
    #[arg(long, default_value_t = 0, value_name = "N")]
    start: u64,
    /// Results per page, 1-1000 (path segment)
    #[arg(long, default_value_t = 100, value_name = "N")]
    limit: u32,
    /// Search query
    #[arg(long, value_name = "QUERY")]
    keywords: Option<String>,
    /// Extensions, comma-separated
    #[arg(long, value_name = "LIST")]
    ext: Option<String>,
    /// Sort by: size | timestamp
    #[arg(long, value_name = "PROP")]
    order: Option<String>,
    /// Sort direction: asc | desc
    #[arg(long, value_name = "DIR")]
    direction: Option<String>,
}

fn subdomain_urls_url(a: &SubdomainUrls) -> String {
    let mut q = Query::new();
    q.push_opt("keywords", &a.keywords);
    q.push_opt("ext", &a.ext);
    q.push_opt("order", &a.order);
    q.push_opt("direction", &a.direction);
    format!(
        "{SHORTENERS_BASE}/api/v1/subdomain/{}/files/{}/{}{}",
        enc(&a.subdomain),
        a.start,
        a.limit,
        q.build()
    )
}

async fn subdomain_urls(a: &SubdomainUrls, ctx: &Ctx) -> Result<()> {
    let v = ctx.client.get_json(&subdomain_urls_url(a)).await?;
    if ctx.json {
        println!("{}", v.raw);
        return Ok(());
    }
    print_urls(ctx, &v)
}

async fn stats(ctx: &Ctx) -> Result<()> {
    let url = format!("{SHORTENERS_BASE}/api/v1/stats");
    let v = ctx.client.get_json(&url).await?;
    if ctx.json {
        println!("{}", v.raw);
        return Ok(());
    }
    let mut rows: Vec<Vec<String>> = Vec::new();
    if let Some(map) = v.get("stats").and_then(Value::as_object) {
        for (k, val) in map {
            rows.push(vec![k.clone(), render::fmt_i64(val)]);
        }
    }
    if let Some(ts) = v.get("lastUpdated").and_then(render::as_i64) {
        rows.push(vec!["lastUpdated".into(), render::fmt_unix(ts)]);
    }
    if let Some(n) = v.get("notice").and_then(Value::as_str) {
        eprintln!("notice: {n}");
    }
    if v.get("restrictedStats").is_some() {
        eprintln!("note: your package restricts the stats view (restrictedStats in --json output)");
    }
    println!("{}", render::table(&["FIELD", "VALUE"], rows));
    Ok(())
}