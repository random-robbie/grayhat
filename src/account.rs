use crate::client::{Ctx, ACCOUNT_BASE};
use crate::render;
use anyhow::Result;
use serde_json::Value;

pub async fn run(ctx: &Ctx) -> Result<()> {
    let url = format!("{ACCOUNT_BASE}/api/account");
    let v = ctx.client.get_json(&url).await?;
    if ctx.json {
        println!("{}", v.raw);
        return Ok(());
    }
    let addons = v
        .get("addons")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|x| x.as_str().unwrap_or("-").to_string())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_else(|| "-".to_string());
    let exp_ts = v
        .get("expirationTimestamp")
        .and_then(render::as_i64)
        .map(render::fmt_unix)
        .unwrap_or_else(|| "-".to_string());
    let rows = vec![
        vec!["accountType".into(), render::s(&v, "accountType")],
        vec!["expirationDate".into(), render::s(&v, "expirationDate")],
        vec!["expirationTimestamp".into(), exp_ts],
        vec!["addons".into(), addons],
    ];
    println!("{}", render::table(&["FIELD", "VALUE"], rows));
    Ok(())
}