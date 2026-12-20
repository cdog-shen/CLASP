# Configuration Structure and Master TLS Design

> Status: implemented (2026-12-20)
> Scope: watchman, cmdb-diesel-orm, cmdb-sqlx-dyn, file-agent, jc-commander, jc-worker, jc-executor, and yell.
> cloud-api retains its legacy configuration and origin-authentication path pending a full refactor.

## 1. Goals

Configuration is grouped by responsibility instead of mixing logging, listeners, remote endpoints, and infrastructure credentials in one table:

- `[log]`: process logging;
- `[service]`: the local service and subsystem identity;
- `[master]`: subsystem-to-watchman connection, TLS, and API prefix;
- `[db]` / `[mq]`: infrastructure connections;
- `[ldap]`: watchman-only LDAP authentication;
- `[worker]` / `[executor]`: Job Center process-specific runtime settings.

Internal Rust fields may retain names such as `listen_addr` and `db_str`; this design defines the external TOML contract. Parsing still goes through `share_lib::cfg_reader::read_config`, with runtime values held in each crate's `GLOBAL_CONFIG`.

## 2. Common Configuration

### Logging

```toml
[log]
path = "log/service.log"
level = "INFO"
clear_on_start = true
```

- `path`: log file path;
- `level`: `ERROR`, `WARN`, `INFO`, or `DEBUG`; other values retain the logger's Trace fallback;
- `clear_on_start`: truncate the existing log at process startup when true, or append when false. Logger initialization applies this option only once; hot reload does not clear the file again.

### Local Service

```toml
[service]
addr = "0.0.0.0"
port = 8000
workers = 2
allowed_origin_list = ["http://localhost:3000"]
allowed_methods = ["GET", "POST", "PATCH", "DELETE", "PUT", "OPTIONS"]
allowed_headers = ["Content-Type", "Authorization"]
```

HTTP subsystems also keep `uuid` and `register_name` in `[service]`. watchman adds `secret_key_path`; file-agent adds `root` and `file_size_limit`. `addr` and `port` always describe the local listener, never the watchman endpoint.

### Database and MQ

```toml
[db]
connect_string = "postgres://postgres:password@localhost:5432/watch_man"

[mq]
connect_string = "amqp://commander:commander@127.0.0.1/job_center"
queue_prefix = "job_center"
```

file-agent, jc-worker, and jc-executor have no `[db]`; only jc-commander and jc-worker have `[mq]`.

## 3. Master Connection and TLS

Subsystems in non-`individual` mode and jc-worker use a dedicated `[master]` table:

```toml
[master]
addr = "localhost"
port = 8000
ssl = true
trust_ca = true
base_path = "/api"
```

Field semantics:

- `addr`: host name or IP of watchman or its reverse proxy, without a scheme, port, or path; IPv6 is supported;
- `port`: remote port, greater than zero;
- `ssl`: HTTP when false, HTTPS when true;
- `trust_ca`: when true, ureq/rustls validates the certificate chain and host name with its built-in WebPKI public roots. When false, both certificate-chain and host-name verification are disabled; this mode is restricted to controlled testing. A private CA is not trusted automatically by this boolean;
- `base_path`: absolute watchman API path prefix, defaulting to `/api`; trailing slashes are removed, and `/` denotes the root path.

The shared `share_lib::config::master::MasterConfig` builds:

```text
{http|https}://{addr}:{port}{base_path}
```

Origin authentication calls `{base}/auth/verify`. Registration refresh calls `{base}/subsystem_control/all_subsystem` and `{base}/subsystem_control/update_subsystem`. Both paths use the same TLS policy instead of separately hard-coding `http://.../api`.

Templates show `ssl = true` as a production example. watchman's own `[service]` currently exposes an HTTP listener; HTTPS origin calls therefore require an HTTPS reverse proxy in front of watchman to terminate TLS. For a direct local HTTP watchman, use:

```toml
[master]
addr = "127.0.0.1"
port = 8000
ssl = false
trust_ca = true
base_path = "/api"
```

`individual` mode does not read `[master]`, and its Bearer origin-authentication branch is still removed at compile time.

## 4. Role-Specific Configuration

- **watchman**: `[log]`, `[service]`, `[ldap]`, and `[db]`; as the master, it has neither `[master]` nor `[mq]`.
- **Regular subsystems**: `[log]`, `[service]`, `[master]`, plus `[db]` or `[mq]` as needed.
- **jc-worker**: `[service]` contains only the management endpoint's `addr`, `port`, `url`, and `register_name`; node identity, tags, Executor supervision, and timeouts live in `[worker]`; interpreter profiles remain in `[interpreters.*]`.
- **jc-executor**: no network service or master, so it uses `[log]` and `[executor]`; `script_dir` and `max_frame_bytes` live in `[executor]`. Its template defaults to `clear_on_start = false` so multiple Executor processes do not truncate each other's logs at startup.
- **cloud-api (temporary exception)**: retains `[server_config]`, `[db_config]`, `master_addr`, `master_port`, and HTTP origin calls. The legacy shared `UserAuth::new` and registration function remain available until its full refactor.

Use each crate's `*.template.toml` as the complete copyable configuration.

## 5. Lifecycle and Migration

The authentication middleware receives a `MasterConfig` when the service is constructed. Restart the process after changing `[master]` to update the middleware's endpoint or TLS policy. `clear_on_start` likewise applies only at startup.

Legacy-to-current mapping:

| Legacy | Current |
|---|---|
| `[server_config].log_path` | `[log].path` |
| `[server_config].log_level` | `[log].level` |
| `[server_config].clear_log` | `[log].clear_on_start` (boolean) |
| `[server_config].listen_addr` / `listen_port` | `[service].addr` / `port` |
| `[server_config].master_addr` / `master_port` | `[master].addr` / `port` |
| `[db_config].db_str` | `[db].connect_string` |
| `[mq_config].mq_str` | `[mq].connect_string` |
| jc-worker `management_listen_addr` / `management_port` / `management_url` | `[service].addr` / `port` / `url` |
| Other jc-worker runtime fields | `[worker]` |
| jc-executor `[server_config]` | `[log]` + `[executor]` |

Legacy keys are not accepted automatically and no configuration migration is executed. Update deployed TOML files from the new templates before startup, except for cloud-api.
