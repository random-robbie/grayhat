# grayhat

CLI for the [GrayhatWarfare](https://grayhatwarfare.com) APIs — search the index of
publicly exposed cloud-storage buckets, link-shortener URLs and public git
repositories.

## Build & install

```sh
cargo build --release
# binary: target/release/grayhat
```

## API key

Every endpoint requires an API key ([register free](https://grayhatwarfare.com/register)).
Pass it with `--token`/`-t` or export it once:

```sh
export GRAYHAT_API_TOKEN=...
```

The key is sent as an `Authorization: Bearer` header.

## Usage

```sh
grayhat account                                           # package, expiry, addons
grayhat buckets files --keywords password --limit 50      # search bucket files (v2)
grayhat buckets files --keywords "id_rsa" --regexp 1      # regex search
grayhat buckets files --keywords backup --all             # follow scrolling pages to the end
grayhat buckets list --type aws --order fileCount         # list/filter buckets (v2)
grayhat buckets bucket-files 1234 --limit 100             # contents of one bucket (v1)
grayhat buckets stream --status public                    # newly discovered buckets
grayhat shorteners urls --keywords doe --ext pdf          # shortened URLs
grayhat shorteners subdomain-urls bit.ly --limit 100      # URLs of one shortener domain
grayhat git files --keywords id_rsa --tags trufflehog_PrivateKey
grayhat git repos --filter .git --order totalFiles
grayhat --json buckets stats                              # raw JSON
grayhat --print-url buckets list --keywords photos        # show the request URL only
```

Tables go to stdout; counts, notices and scroll progress go to stderr, so
`grayhat ... | grep` and `grayhat ... --json | jq` stay clean.

### Global flags

| Flag | Meaning |
| --- | --- |
| `-t, --token` | API key (env `GRAYHAT_API_TOKEN`) |
| `--json` | print the raw API response instead of a table |
| `--print-url` | print the request URL and exit (no request made) |
| `--retries N` | retries for 429/5xx/transport errors (default 3; the docs suggest up to 5 for regex search) |
| `--timeout SECS` | per-request timeout (default 60) |

## Endpoints

| Command | Endpoint | Docs |
| --- | --- | --- |
| `account` | `GET grayhatwarfare.com/api/account` | [account v1](https://grayhatwarfare.com/docs/api/account/v1) |
| `buckets files` | `GET buckets.grayhatwarfare.com/api/v2/files` | [buckets v2](https://buckets.grayhatwarfare.com/docs/api/v2) |
| `buckets list` | `GET buckets.grayhatwarfare.com/api/v2/buckets` | " |
| `buckets stats` | `GET buckets.grayhatwarfare.com/api/v2/stats` | " |
| `buckets bucket-files` | `GET buckets.grayhatwarfare.com/api/v1/bucket/{id}/files/{start}/{limit}` | [buckets v1](https://buckets.grayhatwarfare.com/docs/api/v1) |
| `buckets stream` | `GET buckets.grayhatwarfare.com/api/v1/buckets-stream` | [stream add-on](https://buckets.grayhatwarfare.com/buckets-stream/docs/api/v1) |
| `buckets files-v1` | `GET buckets.grayhatwarfare.com/api/v1/files` (deprecated) | buckets v1 |
| `buckets list-v1` | `GET buckets.grayhatwarfare.com/api/v1/buckets` (deprecated) | buckets v1 |
| `shorteners urls` | `GET shorteners.grayhatwarfare.com/api/v1/files/{start}/{limit}` | [shorteners v1](https://shorteners.grayhatwarfare.com/docs/api/v1) |
| `shorteners subdomains` | `GET shorteners.grayhatwarfare.com/api/v1/subdomains/{start}/{limit}` | " |
| `shorteners subdomain-urls` | `GET shorteners.grayhatwarfare.com/api/v1/subdomain/{sub}/files/{start}/{limit}` | " |
| `shorteners stats` | `GET shorteners.grayhatwarfare.com/api/v1/stats` | " |
| `git files` | `GET git.grayhatwarfare.com/api/v1/files` | [git v1](https://git.grayhatwarfare.com/docs) |
| `git repos` | `GET git.grayhatwarfare.com/api/v1/repositories` | " |
| `git users` | `GET git.grayhatwarfare.com/api/v1/users` | " |
| `git email-domains` | `GET git.grayhatwarfare.com/api/v1/email_domains` | " |
| `git stats` | `GET git.grayhatwarfare.com/api/v1/stats` | " |

Scrolling ([docs](https://buckets.grayhatwarfare.com/docs/api/v2/scrolling-api)) is
supported wherever the API offers `paging-mode=scrolling`: `buckets files`,
`shorteners urls`, `git files/repos/users/email-domains`. `--all` pages through
the whole result set automatically; `--scroll-id` resumes a scroll manually.
Scrolling itself is Enterprise-gated, so on other plans `--all` detects the
vendor's 401 and transparently falls back to offset paging (`start`/`limit`
walk) — same results, no extra flags needed.

## Plan notes

- Free accounts: limited results per query (see [packages](https://grayhatwarfare.com/packages)).
- Premium: up to 1000 results per page, no result-set cap.
- Enterprise: regex search and scrolling.
- The v1 buckets API is deprecated by the vendor; prefer `buckets files`/`list` (v2).
- Bucket and file ids change whenever the vendor updates their index — resolve
  names first (`buckets list --keywords ...`), then ids.

## Development

```sh
cargo test
```

`--base-url <URL>` (hidden) rewrites the API host — used to run the CLI against
a mock server offline.