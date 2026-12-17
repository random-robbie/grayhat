use crate::client::{fetch_all, Ctx, Query, BUCKETS_BASE};
use crate::render;
use anyhow::{bail, Result};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use clap::{Args, Subcommand};
use serde_json::Value;

#[derive(Subcommand)]
pub enum Cmd {
    /// Search bucket files (API v2 — recommended)
    Files(FilesV2),
    /// List / filter buckets (API v2)
    List(ListV2),
    /// Index statistics (API v2)
    Stats,
    /// List the indexed files of one bucket (API v1)
    BucketFiles(BucketFilesV1),
    /// Search newly discovered buckets (stream add-on)
    Stream(Stream),
    /// Search bucket files (API v1 — deprecated)
    #[command(name = "files-v1")]
    FilesV1(FilesV1),
    /// List buckets (API v1 — deprecated)
    #[command(name = "list-v1")]
    ListV1(ListV1),
}

pub async fn run(cmd: Cmd, ctx: &Ctx) -> Result<()> {
    match cmd {
        Cmd::Files(a) => files_v2(&a, ctx).await,
        Cmd::List(a) => list_v2(&a, ctx).await,
        Cmd::Stats => stats(ctx).await,
        Cmd::BucketFiles(a) => bucket_files_v1(&a, ctx).await,
        Cmd::Stream(a) => stream(&a, ctx).await,
        Cmd::FilesV1(a) => files_v1(&a, ctx).await,
        Cmd::ListV1(a) => list_v1(&a, ctx).await,
    }
}

// ---------------------------------------------------------------- API v2 --

#[derive(Args)]
pub struct FilesV2 {
    /// Search query (supports `-stopword` exclusions)
    #[arg(long, value_name = "QUERY")]
    keywords: Option<String>,
    /// Bucket id(s)/url(s) the files must belong to, comma-separated
    #[arg(long, value_name = "IDS")]
    buckets: Option<String>,
    /// Alias for --buckets (buckets wins when both are given)
    #[arg(long, value_name = "ID")]
    bucket: Option<String>,
    /// Sort by: size | last_modified
    #[arg(long, value_name = "PROP")]
    order: Option<String>,
    /// Sort direction: asc | desc
    #[arg(long, value_name = "DIR")]
    direction: Option<String>,
    /// Match keywords against the full path instead of the filename (1/true)
    #[arg(long = "full-path", value_name = "BOOL")]
    full_path: Option<String>,
    /// Only these file extensions, comma-separated (no-extension allowed)
    #[arg(long, value_name = "LIST")]
    extensions: Option<String>,
    /// Exclude these file extensions, comma-separated
    #[arg(long, value_name = "LIST")]
    stopextensions: Option<String>,
    /// Exclude these buckets (ids or urls), comma-separated
    #[arg(long = "excluded-buckets", value_name = "LIST")]
    excluded_buckets: Option<String>,
    /// Bucket types to include: aws,azure,dos,gcp,ali (comma-separated)
    #[arg(long, value_name = "LIST")]
    types: Option<String>,
    /// Treat --keywords as a regular expression (1/true)
    #[arg(long, value_name = "BOOL")]
    regexp: Option<String>,
    /// Do not autocorrect the regex (1/true)
    #[arg(long, value_name = "BOOL")]
    noautocorrect: Option<String>,
    /// Unix timestamp: files last modified at/after this
    #[arg(long = "last-modified-from", value_name = "TS")]
    last_modified_from: Option<i64>,
    /// Unix timestamp: files last modified at/before this
    #[arg(long = "last-modified-to", value_name = "TS")]
    last_modified_to: Option<i64>,
    /// Minimum file size in bytes
    #[arg(long = "size-from", value_name = "BYTES")]
    size_from: Option<i64>,
    /// Maximum file size in bytes
    #[arg(long = "size-to", value_name = "BYTES")]
    size_to: Option<i64>,
    /// Results per page (1-1000; default 100, or 1000 with --all)
    #[arg(long, value_name = "N")]
    limit: Option<u32>,
    /// Paging mode: offset | scrolling (scrolling needs an enterprise plan)
    #[arg(long = "paging-mode", value_name = "MODE")]
    paging_mode: Option<String>,
    /// Result-set offset to start from (offset mode only)
    #[arg(long, default_value_t = 0, value_name = "N")]
    start: u64,
    /// Scroll id from a previous scrolling response
    #[arg(long = "scroll-id", value_name = "ID")]
    scroll_id: Option<String>,
    /// Follow scrolling pages until every result is fetched
    #[arg(long)]
    all: bool,
}

fn files_v2_url(
    a: &FilesV2,
    scroll_id: Option<&str>,
    page: Option<(u64, u32)>,
) -> String {
    let mut q = Query::new();
    if let Some(sid) = scroll_id {
        // Scrolling follow-ups carry only these two params (scrolling docs).
        q.push("paging-mode", "scrolling");
        q.push("scroll-id", sid);
        return format!("{BUCKETS_BASE}/api/v2/files{}", q.build());
    }
    q.push_opt("keywords", &a.keywords);
    q.push_opt("buckets", &a.buckets);
    q.push_opt("bucket", &a.bucket);
    q.push_opt("order", &a.order);
    q.push_opt("direction", &a.direction);
    q.push_opt("full-path", &a.full_path);
    q.push_opt("extensions", &a.extensions);
    q.push_opt("stopextensions", &a.stopextensions);
    q.push_opt("excluded-buckets", &a.excluded_buckets);
    q.push_opt("types", &a.types);
    q.push_opt("regexp", &a.regexp);
    q.push_opt("noautocorrect", &a.noautocorrect);
    q.push_opt("last-modified-from", &a.last_modified_from);
    q.push_opt("last-modified-to", &a.last_modified_to);
    q.push_opt("size-from", &a.size_from);
    q.push_opt("size-to", &a.size_to);
    let scrolling =
        page.is_none() && (a.all || a.paging_mode.as_deref() == Some("scrolling"));
    let limit = match page {
        Some((_, l)) => l,
        None => a.limit.unwrap_or(if scrolling { 1000 } else { 100 }),
    };
    q.push("limit", limit);
    if scrolling {
        q.push("paging-mode", "scrolling");
        // --all always starts from the beginning; ignore a stale --scroll-id
        if !a.all {
            q.push_opt("scroll-id", &a.scroll_id);
        }
    } else {
        q.push_opt("paging-mode", &a.paging_mode);
        match page {
            Some((s, _)) => q.push("start", s),
            None => q.push("start", a.start),
        }
    }
    format!("{BUCKETS_BASE}/api/v2/files{}", q.build())
}

fn files_v2_scroll_url(scroll_id: &str) -> String {
    let mut q = Query::new();
    q.push("paging-mode", "scrolling");
    q.push("scroll-id", scroll_id);
    format!("{BUCKETS_BASE}/api/v2/files{}", q.build())
}

const FILES_V2_HEADERS: &[&str] = &["ID", "BUCKET", "FILENAME", "SIZE", "MODIFIED", "URL"];

fn file_v2_row(f: &Value) -> Vec<String> {
    let size = f.get("size").and_then(render::as_i64).unwrap_or(-1);
    let modified = f
        .get("lastModified")
        .and_then(render::as_i64)
        .map(render::fmt_unix)
        .unwrap_or_else(|| "-".to_string());
    vec![
        render::fmt_i64(f.get("id").unwrap_or(&Value::Null)),
        render::s(f, "bucket"),
        render::s(f, "filename"),
        render::human_size(size),
        modified,
        render::s(f, "url"),
    ]
}

async fn files_v2(a: &FilesV2, ctx: &Ctx) -> Result<()> {
    if a.all {
        if a.paging_mode.as_deref() == Some("offset") {
            bail!("--all implies scrolling paging; remove --paging-mode offset");
        }
        let out = fetch_all(
            ctx,
            files_v2_url(a, None, None),
            files_v2_scroll_url,
            |s, l| files_v2_url(a, None, Some((s, l))),
            "files",
            a.limit.unwrap_or(1000),
        )
        .await?;
        let rows: Vec<Vec<String>> = out.items.iter().map(file_v2_row).collect();
        render::emit_list(ctx, "files", &out.items, out.total, FILES_V2_HEADERS, rows)
    } else {
        let v = ctx.client.get_json(&files_v2_url(a, None, None)).await?;
        if ctx.json {
            println!("{}", v.raw);
            return Ok(());
        }
        if let Some(n) = v.pointer("/meta/notice").and_then(Value::as_str) {
            eprintln!("notice: {n}");
        }
        if let Some(n) = v.pointer("/meta/regexNotice").and_then(Value::as_str) {
            eprintln!("regex notice: {n}");
        }
        let files = v
            .get("files")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let total = v.pointer("/meta/results").and_then(render::as_i64);
        let rows: Vec<Vec<String>> = files.iter().map(file_v2_row).collect();
        render::emit_list(ctx, "files", &files, total, FILES_V2_HEADERS, rows)
    }
}

#[derive(Args)]
pub struct ListV2 {
    /// Search buckets by name
    #[arg(long, value_name = "QUERY")]
    keywords: Option<String>,
    /// Bucket type: aws | azure | dos | gcp | ali
    #[arg(long = "type", value_name = "TYPE")]
    r#type: Option<String>,
    /// Result-set offset
    #[arg(long, default_value_t = 0, value_name = "N")]
    start: u64,
    /// Results per page (1-1000)
    #[arg(long, default_value_t = 100, value_name = "N")]
    limit: u32,
    /// Sort by: fileCount | bucketName
    #[arg(long, value_name = "PROP")]
    order: Option<String>,
    /// Sort direction: asc | desc
    #[arg(long, value_name = "DIR")]
    direction: Option<String>,
}

fn list_v2_url(a: &ListV2) -> String {
    let mut q = Query::new();
    q.push_opt("keywords", &a.keywords);
    q.push_opt("type", &a.r#type);
    q.push("start", a.start);
    q.push("limit", a.limit);
    q.push_opt("order", &a.order);
    q.push_opt("direction", &a.direction);
    format!("{BUCKETS_BASE}/api/v2/buckets{}", q.build())
}

async fn list_v2(a: &ListV2, ctx: &Ctx) -> Result<()> {
    let v = ctx.client.get_json(&list_v2_url(a)).await?;
    if ctx.json {
        println!("{}", v.raw);
        return Ok(());
    }
    if let Some(n) = v.pointer("/meta/notice").and_then(Value::as_str) {
        eprintln!("notice: {n}");
    }
    let buckets = v
        .get("buckets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let total = v.pointer("/meta/results").and_then(render::as_i64);
    let rows: Vec<Vec<String>> = buckets
        .iter()
        .map(|b| {
            vec![
                render::fmt_i64(b.get("id").unwrap_or(&Value::Null)),
                render::s(b, "bucket"),
                render::fmt_i64(b.get("fileCount").unwrap_or(&Value::Null)),
                render::s(b, "type"),
            ]
        })
        .collect();
    render::emit_list(
        ctx,
        "buckets",
        &buckets,
        total,
        &["ID", "BUCKET", "FILES", "TYPE"],
        rows,
    )
}

async fn stats(ctx: &Ctx) -> Result<()> {
    let url = format!("{BUCKETS_BASE}/api/v2/stats");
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

// ---------------------------------------------------------------- API v1 --

#[derive(Args)]
pub struct BucketFilesV1 {
    /// Bucket id to list (ids change between index updates)
    #[arg(value_name = "BUCKET")]
    bucket: String,
    /// Result-set offset
    #[arg(long, default_value_t = 0, value_name = "N")]
    start: u64,
    /// Results per page (max 1000)
    #[arg(long, default_value_t = 100, value_name = "N")]
    limit: u32,
    /// Search query within the bucket
    #[arg(long, value_name = "QUERY")]
    keywords: Option<String>,
    /// Match keywords against the full path (1/true)
    #[arg(long = "full-path", value_name = "BOOL")]
    full_path: Option<String>,
}

fn bucket_files_v1_url(a: &BucketFilesV1) -> String {
    let mut q = Query::new();
    q.push_opt("keywords", &a.keywords);
    q.push_opt("full-path", &a.full_path);
    let query = q.build();
    format!(
        "{BUCKETS_BASE}/api/v1/bucket/{}/files/{}/{}{}",
        crate::client::enc(&a.bucket),
        a.start,
        a.limit,
        query
    )
}

async fn bucket_files_v1(a: &BucketFilesV1, ctx: &Ctx) -> Result<()> {
    emit_v1_files(ctx, &bucket_files_v1_url(a)).await
}

#[derive(Args)]
pub struct FilesV1 {
    /// Search query (path segment; `-word` excludes a keyword)
    #[arg(value_name = "KEYWORDS")]
    keywords: Option<String>,
    /// Regex pattern — base64-encoded automatically for the v1 API
    #[arg(long, value_name = "PATTERN")]
    regex: Option<String>,
    /// Result-set offset (requires KEYWORDS)
    #[arg(long, value_name = "N")]
    start: Option<u64>,
    /// Results per page, max 1000 (requires KEYWORDS)
    #[arg(long, value_name = "N")]
    limit: Option<u32>,
    /// Sort by: size | last_modified
    #[arg(long, value_name = "PROP")]
    order: Option<String>,
    /// Sort direction: asc | desc
    #[arg(long, value_name = "DIR")]
    direction: Option<String>,
    /// Only these file extensions, comma-separated
    #[arg(long, value_name = "LIST")]
    extensions: Option<String>,
    /// Exclude these file extensions, comma-separated
    #[arg(long, value_name = "LIST")]
    stopextensions: Option<String>,
    /// Exclude these bucket ids, comma-separated
    #[arg(long = "excluded-buckets", value_name = "LIST")]
    excluded_buckets: Option<String>,
    /// Unix timestamp: last modified at/after this
    #[arg(long = "last-modified-from", value_name = "TS")]
    last_modified_from: Option<i64>,
    /// Unix timestamp: last modified at/before this
    #[arg(long = "last-modified-to", value_name = "TS")]
    last_modified_to: Option<i64>,
    /// Minimum file size in bytes
    #[arg(long = "size-from", value_name = "BYTES")]
    size_from: Option<i64>,
    /// Maximum file size in bytes
    #[arg(long = "size-to", value_name = "BYTES")]
    size_to: Option<i64>,
    /// Match keywords against the full path (1/true)
    #[arg(long = "full-path", value_name = "BOOL")]
    full_path: Option<String>,
    /// The v1 API expects a base64-encoded regex in KEYWORDS (1/true)
    #[arg(long, value_name = "BOOL")]
    regexp: Option<String>,
    /// Do not autocorrect the regex (1/true)
    #[arg(long, value_name = "BOOL")]
    noautocorrect: Option<String>,
}

fn files_v1_url(a: &FilesV1) -> Result<String> {
    if a.regex.is_some() && a.keywords.is_some() {
        bail!("--regex and KEYWORDS are mutually exclusive");
    }
    if a.start.is_some() || a.limit.is_some() {
        if a.keywords.is_none() && a.regex.is_none() {
            bail!("v1 files pages by path: --start/--limit require a search term");
        }
    }
    let mut q = Query::new();
    q.push_opt("order", &a.order);
    q.push_opt("direction", &a.direction);
    q.push_opt("extensions", &a.extensions);
    q.push_opt("stopextensions", &a.stopextensions);
    q.push_opt("excluded-buckets", &a.excluded_buckets);
    q.push_opt("last-modified-from", &a.last_modified_from);
    q.push_opt("last-modified-to", &a.last_modified_to);
    q.push_opt("size-from", &a.size_from);
    q.push_opt("size-to", &a.size_to);
    q.push_opt("full-path", &a.full_path);
    if a.regex.is_some() {
        q.push("regexp", "1");
    } else {
        q.push_opt("regexp", &a.regexp);
        q.push_opt("noautocorrect", &a.noautocorrect);
    }
    let mut path = format!("{BUCKETS_BASE}/api/v1/files");
    let keywords = match (&a.regex, &a.keywords) {
        (Some(p), _) => Some(STANDARD.encode(p.as_bytes())),
        (_, Some(k)) => Some(k.clone()),
        _ => None,
    };
    if let Some(kw) = keywords {
        path.push('/');
        path.push_str(&crate::client::enc(&kw));
        if let Some(start) = a.start {
            path.push('/');
            path.push_str(&start.to_string());
            if let Some(limit) = a.limit {
                path.push('/');
                path.push_str(&limit.to_string());
            }
        } else if a.limit.is_some() {
            bail!("v1 files: --limit requires --start (positional path segments)");
        }
    }
    Ok(format!("{path}{}", q.build()))
}

async fn files_v1(a: &FilesV1, ctx: &Ctx) -> Result<()> {
    emit_v1_files(ctx, &files_v1_url(a)?).await
}

#[derive(Args)]
pub struct ListV1 {
    /// Result-set offset
    #[arg(long, default_value_t = 0, value_name = "N")]
    start: u64,
    /// Results per page (max 1000)
    #[arg(long, default_value_t = 100, value_name = "N")]
    limit: u32,
    /// Search buckets by name
    #[arg(long, value_name = "QUERY")]
    keywords: Option<String>,
    /// Bucket type: aws | azure | dos | gcp
    #[arg(long = "type", value_name = "TYPE")]
    r#type: Option<String>,
}

fn list_v1_url(a: &ListV1) -> String {
    let mut q = Query::new();
    q.push_opt("keywords", &a.keywords);
    q.push_opt("type", &a.r#type);
    format!(
        "{BUCKETS_BASE}/api/v1/buckets/{}/{}{}",
        a.start,
        a.limit,
        q.build()
    )
}

async fn list_v1(a: &ListV1, ctx: &Ctx) -> Result<()> {
    let v = ctx.client.get_json(&list_v1_url(a)).await?;
    if ctx.json {
        println!("{}", v.raw);
        return Ok(());
    }
    let count = v.get("buckets_count").and_then(render::as_i64);
    if let Some(c) = count {
        eprintln!("{c} buckets in the index");
    }
    let buckets = v
        .get("buckets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let rows: Vec<Vec<String>> = buckets
        .iter()
        .map(|b| {
            vec![
                render::fmt_i64(b.get("id").unwrap_or(&Value::Null)),
                render::s(b, "bucket"),
            ]
        })
        .collect();
    render::emit_list(
        ctx,
        "buckets",
        &buckets,
        None,
        &["ID", "BUCKET"],
        rows,
    )
}

async fn emit_v1_files(ctx: &Ctx, url: &str) -> Result<()> {
    let v = ctx.client.get_json(url).await?;
    if ctx.json {
        println!("{}", v.raw);
        return Ok(());
    }
    let total = v.get("results").and_then(render::as_i64);
    let files = v
        .get("files")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let rows: Vec<Vec<String>> = files
        .iter()
        .map(|f| {
            let size = f.get("size").and_then(render::as_i64).unwrap_or(-1);
            vec![
                render::fmt_i64(f.get("id").unwrap_or(&Value::Null)),
                render::s(f, "bucket"),
                render::s(f, "filename"),
                render::human_size(size),
                render::s(f, "url"),
            ]
        })
        .collect();
    render::emit_list(ctx, "files", &files, total, &["ID", "BUCKET", "FILENAME", "SIZE", "URL"], rows)
}

// ------------------------------------------------------------- stream ----

#[derive(Args)]
pub struct Stream {
    /// Search buckets by name
    #[arg(long, value_name = "QUERY")]
    keywords: Option<String>,
    /// Bucket type: container | bucket | google | digitalocean | alibaba
    #[arg(long = "type", value_name = "TYPE")]
    r#type: Option<String>,
    /// Status filter: all | public | private
    #[arg(long, value_name = "STATUS")]
    status: Option<String>,
    /// Only buckets not in the public listing (1/true)
    #[arg(long = "unlisted_only", value_name = "BOOL")]
    unlisted_only: Option<String>,
    /// Azure only: exclude urls without a container (1/true)
    #[arg(long = "exclude_no_container", value_name = "BOOL")]
    exclude_no_container: Option<String>,
    /// Result-set offset
    #[arg(long, default_value_t = 0, value_name = "N")]
    start: u64,
    /// Results per page (1-1000)
    #[arg(long, default_value_t = 100, value_name = "N")]
    limit: u32,
    /// Sort by: first_discovered
    #[arg(long, value_name = "PROP")]
    order: Option<String>,
    /// Sort direction: asc | desc
    #[arg(long, value_name = "DIR")]
    direction: Option<String>,
}

fn stream_url(a: &Stream) -> String {
    let mut q = Query::new();
    q.push_opt("keywords", &a.keywords);
    q.push_opt("type", &a.r#type);
    q.push_opt("status", &a.status);
    q.push_opt("unlisted_only", &a.unlisted_only);
    q.push_opt("exclude_no_container", &a.exclude_no_container);
    q.push("start", a.start);
    q.push("limit", a.limit);
    q.push_opt("order", &a.order);
    q.push_opt("direction", &a.direction);
    format!("{BUCKETS_BASE}/api/v1/buckets-stream{}", q.build())
}

async fn stream(a: &Stream, ctx: &Ctx) -> Result<()> {
    let v = ctx.client.get_json(&stream_url(a)).await?;
    if ctx.json {
        println!("{}", v.raw);
        return Ok(());
    }
    let count = v.get("buckets_count").and_then(render::as_i64);
    if let Some(c) = count {
        eprintln!("{c} buckets in the stream");
    }
    let buckets = v
        .get("buckets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let rows: Vec<Vec<String>> = buckets
        .iter()
        .map(|b| {
            let discovered = b
                .get("first_discovered")
                .and_then(render::as_i64)
                .map(render::fmt_unix)
                .unwrap_or_else(|| "-".to_string());
            vec![
                render::s(b, "url"),
                render::s(b, "status"),
                render::s(b, "type"),
                discovered,
                render::s(b, "unlisted"),
            ]
        })
        .collect();
    render::emit_list(
        ctx,
        "buckets",
        &buckets,
        None,
        &["URL", "STATUS", "TYPE", "FIRST DISCOVERED", "UNLISTED"],
        rows,
    )
}