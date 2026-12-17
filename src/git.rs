use crate::client::{fetch_all, Ctx, Query, GIT_BASE};
use crate::render;
use anyhow::{bail, Result};
use clap::{Args, Subcommand};
use serde_json::Value;

#[derive(Subcommand)]
pub enum Cmd {
    /// Search git files (secrets, configs, keys)
    Files(Files),
    /// Search repositories
    Repos(Repos),
    /// Search git users
    Users(Users),
    /// Search committer email domains
    EmailDomains(EmailDomains),
    /// Index statistics
    Stats,
}

pub async fn run(cmd: Cmd, ctx: &Ctx) -> Result<()> {
    match cmd {
        Cmd::Files(a) => files(&a, ctx).await,
        Cmd::Repos(a) => repos(&a, ctx).await,
        Cmd::Users(a) => users(&a, ctx).await,
        Cmd::EmailDomains(a) => email_domains(&a, ctx).await,
        Cmd::Stats => stats(ctx).await,
    }
}

fn scroll_url(endpoint: &str, scroll_id: &str) -> String {
    let mut q = Query::new();
    q.push("paging-mode", "scrolling");
    q.push("scroll-id", scroll_id);
    format!("{GIT_BASE}/api/v1/{endpoint}{}", q.build())
}

#[derive(Args)]
pub struct Files {
    /// Search query
    #[arg(long, value_name = "QUERY")]
    keywords: Option<String>,
    /// Only files of this repository id
    #[arg(long, value_name = "ID")]
    repository: Option<String>,
    /// Match keywords against the full path (1/true)
    #[arg(long, value_name = "BOOL")]
    fullpath: Option<String>,
    /// Treat --keywords as a regular expression (1/true)
    #[arg(long, value_name = "BOOL")]
    regexp: Option<String>,
    /// Do not autocorrect the regex (1/true)
    #[arg(long, value_name = "BOOL")]
    noautocorrect: Option<String>,
    /// Filter by file content
    #[arg(long, value_name = "TEXT")]
    content: Option<String>,
    /// Only these extensions, comma-separated (no-extension allowed)
    #[arg(long, value_name = "LIST")]
    extensions: Option<String>,
    /// Exclude these extensions, comma-separated
    #[arg(long = "stop-extensions", value_name = "LIST")]
    stop_extensions: Option<String>,
    /// Only files with these tags, comma-separated
    #[arg(long, value_name = "LIST")]
    tags: Option<String>,
    /// Exclude files with these tags, comma-separated
    #[arg(long = "tags-excluded", value_name = "LIST")]
    tags_excluded: Option<String>,
    /// Combine --tags with AND or OR
    #[arg(long = "tags-operator", value_name = "OP")]
    tags_operator: Option<String>,
    /// Exclude files matching only common/generic tags (1/true)
    #[arg(long = "exclude-common-tags", value_name = "BOOL")]
    exclude_common_tags: Option<String>,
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
    /// Git host: github | gitlab | bitbucket
    #[arg(long, value_name = "SRC")]
    source: Option<String>,
    /// Result-set offset
    #[arg(long, default_value_t = 0, value_name = "N")]
    start: u64,
    /// Results per page (1-1000; default 100, or 1000 with --all)
    #[arg(long, value_name = "N")]
    limit: Option<u32>,
    /// Sort by: size | lastModified | created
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

fn files_url(a: &Files, page: Option<(u64, u32)>) -> String {
    let scrolling =
        page.is_none() && (a.all || a.paging_mode.as_deref() == Some("scrolling"));
    let mut q = Query::new();
    q.push_opt("keywords", &a.keywords);
    q.push_opt("repository", &a.repository);
    q.push_opt("fullpath", &a.fullpath);
    q.push_opt("regexp", &a.regexp);
    q.push_opt("noautocorrect", &a.noautocorrect);
    q.push_opt("content", &a.content);
    q.push_opt("extensions", &a.extensions);
    q.push_opt("stop-extensions", &a.stop_extensions);
    q.push_opt("tags", &a.tags);
    q.push_opt("tags-excluded", &a.tags_excluded);
    q.push_opt("tags-operator", &a.tags_operator);
    q.push_opt("exclude-common-tags", &a.exclude_common_tags);
    q.push_opt("last-modified-from", &a.last_modified_from);
    q.push_opt("last-modified-to", &a.last_modified_to);
    q.push_opt("size-from", &a.size_from);
    q.push_opt("size-to", &a.size_to);
    q.push_opt("source", &a.source);
    let limit = match page {
        Some((_, l)) => l,
        None => a.limit.unwrap_or(if scrolling { 1000 } else { 100 }),
    };
    q.push("limit", limit);
    q.push_opt("order", &a.order);
    q.push_opt("direction", &a.direction);
    if scrolling {
        q.push("paging-mode", "scrolling");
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
    format!("{GIT_BASE}/api/v1/files{}", q.build())
}

const FILES_HEADERS: &[&str] =
    &["ID", "REPO", "FILE", "SIZE", "MODIFIED", "TAGS", "LINK"];

fn file_row(f: &Value) -> Vec<String> {
    let size = f.get("size").and_then(render::as_i64).unwrap_or(-1);
    let modified = f
        .get("lastModified")
        .and_then(render::as_i64)
        .map(render::fmt_unix)
        .unwrap_or_else(|| "-".to_string());
    let tags = f
        .get("tags")
        .and_then(Value::as_array)
        .map(|t| {
            t.iter()
                .map(|x| x.as_str().unwrap_or("-").to_string())
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();
    vec![
        render::fmt_i64(f.get("id").unwrap_or(&Value::Null)),
        render::s(f, "repository"),
        render::s(f, "file"),
        render::human_size(size),
        modified,
        tags,
        render::s(f, "link"),
    ]
}

async fn files(a: &Files, ctx: &Ctx) -> Result<()> {
    if a.all {
        if a.paging_mode.as_deref() == Some("offset") {
            bail!("--all implies scrolling paging; remove --paging-mode offset");
        }
        let out = fetch_all(
            ctx,
            files_url(a, None),
            |sid| scroll_url("files", sid),
            |s, l| files_url(a, Some((s, l))),
            "files",
            a.limit.unwrap_or(1000),
        )
        .await?;
        let rows: Vec<Vec<String>> = out.items.iter().map(file_row).collect();
        render::emit_list(ctx, "files", &out.items, out.total, FILES_HEADERS, rows)
    } else {
        let v = ctx.client.get_json(&files_url(a, None)).await?;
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
        let items = v
            .get("files")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let total = v.pointer("/meta/results").and_then(render::as_i64);
        let rows: Vec<Vec<String>> = items.iter().map(file_row).collect();
        render::emit_list(ctx, "files", &items, total, FILES_HEADERS, rows)
    }
}

#[derive(Args)]
pub struct Repos {
    /// Filter repositories by name/url fragment
    #[arg(long, value_name = "QUERY")]
    filter: Option<String>,
    /// Source platform: github | gitlab | bitbucket
    #[arg(long, value_name = "SRC")]
    source: Option<String>,
    /// User id, username or email
    #[arg(long, value_name = "USER")]
    user: Option<String>,
    /// Email domain id or domain
    #[arg(long = "email-domain", value_name = "DOMAIN")]
    email_domain: Option<String>,
    /// Include repositories with no files (1/true)
    #[arg(long = "show-empty", value_name = "BOOL")]
    show_empty: Option<String>,
    /// Result-set offset
    #[arg(long, default_value_t = 0, value_name = "N")]
    start: u64,
    /// Results per page (1-1000; default 100, or 1000 with --all)
    #[arg(long, value_name = "N")]
    limit: Option<u32>,
    /// Sort by: totalFiles
    #[arg(long, value_name = "PROP")]
    order: Option<String>,
    /// Sort direction: asc | desc
    #[arg(long, value_name = "DIR")]
    direction: Option<String>,
    /// Paging mode: offset | scrolling
    #[arg(long = "paging-mode", value_name = "MODE")]
    paging_mode: Option<String>,
    /// Scroll id from a previous scrolling response
    #[arg(long = "scroll-id", value_name = "ID")]
    scroll_id: Option<String>,
    /// Follow scrolling pages until every result is fetched
    #[arg(long)]
    all: bool,
}

fn repos_url(a: &Repos, page: Option<(u64, u32)>) -> String {
    let scrolling =
        page.is_none() && (a.all || a.paging_mode.as_deref() == Some("scrolling"));
    let mut q = Query::new();
    q.push_opt("filter", &a.filter);
    q.push_opt("source", &a.source);
    q.push_opt("user", &a.user);
    q.push_opt("email-domain", &a.email_domain);
    q.push_opt("show-empty", &a.show_empty);
    let limit = match page {
        Some((_, l)) => l,
        None => a.limit.unwrap_or(if scrolling { 1000 } else { 100 }),
    };
    q.push("limit", limit);
    q.push_opt("order", &a.order);
    q.push_opt("direction", &a.direction);
    if scrolling {
        q.push("paging-mode", "scrolling");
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
    format!("{GIT_BASE}/api/v1/repositories{}", q.build())
}

async fn repos(a: &Repos, ctx: &Ctx) -> Result<()> {
    if a.all {
        if a.paging_mode.as_deref() == Some("offset") {
            bail!("--all implies scrolling paging; remove --paging-mode offset");
        }
        let out = fetch_all(
            ctx,
            repos_url(a, None),
            |sid| scroll_url("repositories", sid),
            |s, l| repos_url(a, Some((s, l))),
            "repositories",
            a.limit.unwrap_or(1000),
        )
        .await?;
        let rows: Vec<Vec<String>> = out
            .items
            .iter()
            .map(|r| {
                vec![
                    render::fmt_i64(r.get("id").unwrap_or(&Value::Null)),
                    render::s(r, "url"),
                    render::fmt_i64(r.get("totalFiles").unwrap_or(&Value::Null)),
                    render::fmt_i64(r.get("totalUsers").unwrap_or(&Value::Null)),
                ]
            })
            .collect();
        render::emit_list(
            ctx,
            "repositories",
            &out.items,
            out.total,
            &["ID", "URL", "FILES", "USERS"],
            rows,
        )
    } else {
        let v = ctx.client.get_json(&repos_url(a, None)).await?;
        if ctx.json {
            println!("{}", v.raw);
            return Ok(());
        }
        if let Some(n) = v.pointer("/meta/notice").and_then(Value::as_str) {
            eprintln!("notice: {n}");
        }
        let items = v
            .get("repositories")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let total = v.pointer("/meta/results").and_then(render::as_i64);
        let rows: Vec<Vec<String>> = items
            .iter()
            .map(|r| {
                vec![
                    render::fmt_i64(r.get("id").unwrap_or(&Value::Null)),
                    render::s(r, "url"),
                    render::fmt_i64(r.get("totalFiles").unwrap_or(&Value::Null)),
                    render::fmt_i64(r.get("totalUsers").unwrap_or(&Value::Null)),
                ]
            })
            .collect();
        render::emit_list(
            ctx,
            "repositories",
            &items,
            total,
            &["ID", "URL", "FILES", "USERS"],
            rows,
        )
    }
}

#[derive(Args)]
pub struct Users {
    /// Filter by name or email fragment
    #[arg(long, value_name = "QUERY")]
    filter: Option<String>,
    /// Repository id or url
    #[arg(long, value_name = "REPO")]
    repository: Option<String>,
    /// Email domain id or domain
    #[arg(long = "email-domain", value_name = "DOMAIN")]
    email_domain: Option<String>,
    /// Result-set offset
    #[arg(long, default_value_t = 0, value_name = "N")]
    start: u64,
    /// Results per page (1-1000; default 100, or 1000 with --all)
    #[arg(long, value_name = "N")]
    limit: Option<u32>,
    /// Paging mode: offset | scrolling
    #[arg(long = "paging-mode", value_name = "MODE")]
    paging_mode: Option<String>,
    /// Scroll id from a previous scrolling response
    #[arg(long = "scroll-id", value_name = "ID")]
    scroll_id: Option<String>,
    /// Follow scrolling pages until every result is fetched
    #[arg(long)]
    all: bool,
}

fn users_url(a: &Users, page: Option<(u64, u32)>) -> String {
    let scrolling =
        page.is_none() && (a.all || a.paging_mode.as_deref() == Some("scrolling"));
    let mut q = Query::new();
    q.push_opt("filter", &a.filter);
    q.push_opt("repository", &a.repository);
    q.push_opt("email-domain", &a.email_domain);
    let limit = match page {
        Some((_, l)) => l,
        None => a.limit.unwrap_or(if scrolling { 1000 } else { 100 }),
    };
    q.push("limit", limit);
    if scrolling {
        q.push("paging-mode", "scrolling");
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
    format!("{GIT_BASE}/api/v1/users{}", q.build())
}

async fn users(a: &Users, ctx: &Ctx) -> Result<()> {
    if a.all {
        if a.paging_mode.as_deref() == Some("offset") {
            bail!("--all implies scrolling paging; remove --paging-mode offset");
        }
        let out = fetch_all(
            ctx,
            users_url(a, None),
            |sid| scroll_url("users", sid),
            |s, l| users_url(a, Some((s, l))),
            "users",
            a.limit.unwrap_or(1000),
        )
        .await?;
        let rows: Vec<Vec<String>> = out.items.iter().map(user_row).collect();
        render::emit_list(
            ctx,
            "users",
            &out.items,
            out.total,
            &["ID", "NAME", "USERNAME", "EMAIL", "REPOS", "DOMAIN ID"],
            rows,
        )
    } else {
        let v = ctx.client.get_json(&users_url(a, None)).await?;
        if ctx.json {
            println!("{}", v.raw);
            return Ok(());
        }
        if let Some(n) = v.pointer("/meta/notice").and_then(Value::as_str) {
            eprintln!("notice: {n}");
        }
        let items = v
            .get("users")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let total = v.pointer("/meta/results").and_then(render::as_i64);
        let rows: Vec<Vec<String>> = items.iter().map(user_row).collect();
        render::emit_list(
            ctx,
            "users",
            &items,
            total,
            &["ID", "NAME", "USERNAME", "EMAIL", "REPOS", "DOMAIN ID"],
            rows,
        )
    }
}

fn user_row(u: &Value) -> Vec<String> {
    vec![
        render::fmt_i64(u.get("id").unwrap_or(&Value::Null)),
        render::s(u, "name"),
        render::s(u, "username"),
        render::s(u, "email"),
        render::fmt_i64(u.get("totalRepositories").unwrap_or(&Value::Null)),
        render::fmt_i64(u.get("emailDomainId").unwrap_or(&Value::Null)),
    ]
}

#[derive(Args)]
pub struct EmailDomains {
    /// Filter by domain fragment
    #[arg(long, value_name = "QUERY")]
    filter: Option<String>,
    /// Result-set offset
    #[arg(long, default_value_t = 0, value_name = "N")]
    start: u64,
    /// Results per page (1-1000; default 100, or 1000 with --all)
    #[arg(long, value_name = "N")]
    limit: Option<u32>,
    /// Sort by: totalRepositories | totalUsers
    #[arg(long, value_name = "PROP")]
    order: Option<String>,
    /// Sort direction: asc | desc
    #[arg(long, value_name = "DIR")]
    direction: Option<String>,
    /// Paging mode: offset | scrolling
    #[arg(long = "paging-mode", value_name = "MODE")]
    paging_mode: Option<String>,
    /// Scroll id from a previous scrolling response
    #[arg(long = "scroll-id", value_name = "ID")]
    scroll_id: Option<String>,
    /// Follow scrolling pages until every result is fetched
    #[arg(long)]
    all: bool,
}

fn email_domains_url(a: &EmailDomains, page: Option<(u64, u32)>) -> String {
    let scrolling =
        page.is_none() && (a.all || a.paging_mode.as_deref() == Some("scrolling"));
    let mut q = Query::new();
    q.push_opt("filter", &a.filter);
    let limit = match page {
        Some((_, l)) => l,
        None => a.limit.unwrap_or(if scrolling { 1000 } else { 100 }),
    };
    q.push("limit", limit);
    q.push_opt("order", &a.order);
    q.push_opt("direction", &a.direction);
    if scrolling {
        q.push("paging-mode", "scrolling");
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
    format!("{GIT_BASE}/api/v1/email_domains{}", q.build())
}

async fn email_domains(a: &EmailDomains, ctx: &Ctx) -> Result<()> {
    if a.all {
        if a.paging_mode.as_deref() == Some("offset") {
            bail!("--all implies scrolling paging; remove --paging-mode offset");
        }
        let out = fetch_all(
            ctx,
            email_domains_url(a, None),
            |sid| scroll_url("email_domains", sid),
            |s, l| email_domains_url(a, Some((s, l))),
            "emailDomains",
            a.limit.unwrap_or(1000),
        )
        .await?;
        let rows: Vec<Vec<String>> = out.items.iter().map(domain_row).collect();
        render::emit_list(
            ctx,
            "emailDomains",
            &out.items,
            out.total,
            &["ID", "DOMAIN", "USERS", "REPOS"],
            rows,
        )
    } else {
        let v = ctx.client.get_json(&email_domains_url(a, None)).await?;
        if ctx.json {
            println!("{}", v.raw);
            return Ok(());
        }
        if let Some(n) = v.pointer("/meta/notice").and_then(Value::as_str) {
            eprintln!("notice: {n}");
        }
        let items = v
            .get("emailDomains")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let total = v.pointer("/meta/results").and_then(render::as_i64);
        let rows: Vec<Vec<String>> = items.iter().map(domain_row).collect();
        render::emit_list(
            ctx,
            "emailDomains",
            &items,
            total,
            &["ID", "DOMAIN", "USERS", "REPOS"],
            rows,
        )
    }
}

fn domain_row(d: &Value) -> Vec<String> {
    vec![
        render::fmt_i64(d.get("id").unwrap_or(&Value::Null)),
        render::s(d, "domain"),
        render::fmt_i64(d.get("totalUsers").unwrap_or(&Value::Null)),
        render::fmt_i64(d.get("totalRepositories").unwrap_or(&Value::Null)),
    ]
}

async fn stats(ctx: &Ctx) -> Result<()> {
    let url = format!("{GIT_BASE}/api/v1/stats");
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
    if let Some(n) = v.get("notice").and_then(Value::as_str) {
        eprintln!("notice: {n}");
    }
    println!("{}", render::table(&["FIELD", "VALUE"], rows));
    Ok(())
}