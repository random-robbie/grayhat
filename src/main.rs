mod account;
mod buckets;
mod client;
mod git;
mod render;
mod shorteners;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use client::Ctx;
use std::time::Duration;

#[derive(Parser)]
#[command(
    name = "grayhat",
    version = env!("CARGO_PKG_VERSION"),
    about = "CLI for the GrayhatWarfare APIs (buckets, shorteners and git indexes)",
    after_help = "Get an API key at https://grayhatwarfare.com/register, then:\n  \
        export GRAYHAT_API_TOKEN=...\n  \
        grayhat buckets files --keywords password --limit 50\n  \
        grayhat buckets files --keywords password --all         # scrolling mode\n  \
        grayhat git files --keywords id_rsa --tags trufflehog_PrivateKey\n  \
        grayhat --json buckets stats                            # raw JSON\n  \
        grayhat --print-url buckets list --keywords photos      # show the request URL"
)]
struct Cli {
    /// API access token (env: GRAYHAT_API_TOKEN)
    #[arg(short = 't', long, global = true, env = "GRAYHAT_API_TOKEN", value_name = "TOKEN")]
    token: Option<String>,

    /// Print raw JSON responses instead of tables
    #[arg(long, global = true)]
    json: bool,

    /// Print the request URL that would be sent, then exit
    #[arg(long, global = true)]
    print_url: bool,

    /// Retries for 429/5xx/transport errors (the docs suggest up to 5 for regex search)
    #[arg(long, global = true, default_value_t = 3, value_name = "N")]
    retries: u32,

    /// Per-request timeout in seconds
    #[arg(long, global = true, default_value_t = 60, value_name = "SECS")]
    timeout: u64,

    /// Test hook: rewrite the API host (for pointing at a mock server)
    #[arg(long, global = true, hide = true, value_name = "URL")]
    base_url: Option<String>,

    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Account & subscription info (GET https://grayhatwarfare.com/api/account)
    Account,

    /// Bucket index (buckets.grayhatwarfare.com)
    Buckets {
        #[command(subcommand)]
        cmd: buckets::Cmd,
    },

    /// Link-shortener index (shorteners.grayhatwarfare.com)
    Shorteners {
        #[command(subcommand)]
        cmd: shorteners::Cmd,
    },

    /// Public git index (git.grayhatwarfare.com)
    Git {
        #[command(subcommand)]
        cmd: git::Cmd,
    },
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli).await {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> Result<()> {
    if !cli.print_url && cli.token.is_none() {
        bail!(
            "an API token is required: pass --token or set GRAYHAT_API_TOKEN \
             (register at https://grayhatwarfare.com/register)"
        );
    }
    let client = client::Client::new(
        cli.token.clone().unwrap_or_default(),
        cli.print_url,
        cli.retries,
        Duration::from_secs(cli.timeout),
        cli.base_url.clone(),
    )?;
    let ctx = Ctx {
        client,
        json: cli.json,
    };
    match cli.cmd {
        Cmd::Account => account::run(&ctx).await,
        Cmd::Buckets { cmd } => buckets::run(cmd, &ctx).await,
        Cmd::Shorteners { cmd } => shorteners::run(cmd, &ctx).await,
        Cmd::Git { cmd } => git::run(cmd, &ctx).await,
    }
}