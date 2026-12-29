# Job Center Worker

The Worker is an MQ consumer and Executor supervisor. It does not embed CPython and does not connect to PostgreSQL. A stable `node_id`, tags, and named interpreter profiles define its scheduling capabilities.

Workers consume only `{prefix}.node.<node_id>.sync/async`. Commands and results use JSON-RPC 2.0. Executor IPC uses framed UDS on Unix and Named Pipes on NT. Started/final reports use persistent RabbitMQ queues with publisher confirms, so result reporting does not depend on Watchman or commander HTTP callbacks.

A hard execution timeout terminates the Unix process group or NT Job Object and recreates the Executor. stdout/stderr are diagnostic logs only.

## Interpreter profiles

`[interpreters.default]` is required. Each profile specifies a venv/uv-venv `home`, `pool_size`, and optional `executable`, `executor_binary`, and `requirements`. Worker sets `PYTHONEXECUTABLE`/`VIRTUAL_ENV` per child and clears `PYTHONHOME`; CPython discovers `pyvenv.cfg` during normal initialization.

One PyO3 binary supports the CPython ABI linked at build time. Use a separately built `executor_binary` for each distinct Python minor version.

```sh
uv venv .venv --python /usr/bin/python3
uv pip install --python .venv/bin/python -r script/requirements.lock
```

Python entry points are `run_task(params: dict) -> dict`. The shared importable libraries remain under `script/util/`.

## Runtime environment and startup script for venv profiles

On Linux, `jc-executor` embeds CPython and dynamically links `libpythonX.Y.so`. The ELF dynamic loader resolves that shared library before `main`, CPython initialization, and venv discovery. Configuring `[interpreters.<name>].home` or `VIRTUAL_ENV` alone does not tell the dynamic loader where to find `libpythonX.Y.so.1.0`. `LD_LIBRARY_PATH` must point to the **base interpreter's `lib` directory** (locate `libpythonX.Y.so.1.0` via `pyvenv.cfg`'s `home` or `find`), which is usually not `<venv>/lib`.

Whenever a venv profile is involved, inject environment variables through a startup script rather than running bare `./jc-worker` in an interactive shell. The script must export at least these three variables:

| Variable | Requirement and purpose |
|---|---|
| `LD_LIBRARY_PATH` | Prepends the directory containing `libpythonX.Y.so.1.0` while preserving any existing search paths. Verify with `LD_LIBRARY_PATH=<dir> ldd ./jc-executor` that there is no `not found`. |
| `OP_USERNAME` | Username used by business scripts to log in to Watchman / CMDB. `util.auth` prefers an existing `WATCHMAN_JWT`; when no token is available or a re-login is needed, both `OP_USERNAME` and `OP_PASSWD` must be non-empty. |
| `OP_PASSWD` | Password paired with `OP_USERNAME`. Inject it only through a protected runtime environment, never in TOML, business scripts, or version control. |

Example `/opt/clasp/start_jc_worker.sh`:

```bash
#!/usr/bin/env bash
set -euo pipefail

# Directory containing job_center_worker.toml; relative paths resolve from here.
cd /opt/clasp

# Base Python lib directory containing libpython3.13.so.1.0 (not the venv's lib).
# ${VAR:+...} avoids a trailing colon when the original value is unset/empty.
export LD_LIBRARY_PATH="/path/to/python3.13/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"

# Watchman address used by business scripts to obtain tokens (example: direct Watchman on port 18000).
export WATCHMAN_HOST="127.0.0.1"
export WATCHMAN_PORT="18000"
export WATCHMAN_SSL="disable"
export WATCHMAN_VERIFY="enable"
export WATCHMAN_API_ROOT=""
# Optional preset token; omit it to log in with OP_USERNAME / OP_PASSWD and refresh on 401.
# export WATCHMAN_JWT=""

export OP_USERNAME="replace-with-username"
export OP_PASSWD="replace-with-password"

exec ./jc-worker
```

Operational notes:

- Restrict ownership and permissions on the script, for example `chmod 700 /opt/clasp/start_jc_worker.sh`, and never commit a copy containing real passwords to Git. Environment variables can be read from `/proc/<pid>/environ` by root and same-uid processes, so the account should have least-privilege permissions.
- Executor child processes inherit the Worker's environment by default. Worker overrides `PYTHONEXECUTABLE`, `VIRTUAL_ENV`, `PYTHONNOUSERSITE`, and `PATH` and removes `PYTHONHOME`, but does not clear `LD_LIBRARY_PATH`, `OP_USERNAME`, or `OP_PASSWD`, so all three reach every current and future restarted Executor process.
- Export the variables **before starting Worker**; exporting them in another terminal after Worker has started has no effect. When invoking `build/start.sh`, export them before running it so its `nohup` children inherit them.
- `exec ./jc-worker` replaces the script shell with Worker so systemd/supervisor signals go directly to Worker. Changing to the config directory first keeps relative paths such as `script_dir` and `runtime_dir` independent of the caller's working directory. For a systemd unit, point `ExecStart` at the script:

  ```ini
  [Service]
  WorkingDirectory=/opt/clasp
  ExecStart=/opt/clasp/start_jc_worker.sh
  ```

### `WATCHMAN_*` environment variables

`job_center_worker.toml`'s `[master]` section and business-script environment variables are **two separate configurations**: `[master]` is used by Worker Rust code (such as management API authentication), while Python scripts such as `script/util/auth.py` read only environment variables. Changing `[master]` in TOML does not change where scripts log in.

`util/auth.py` builds the login URL as:

```text
{https if WATCHMAN_SSL == "enable" else http}://{WATCHMAN_HOST}:{WATCHMAN_PORT}{WATCHMAN_API_ROOT}/api/auth/login
```

| Variable | Code default | Meaning and pitfalls |
|---|---|---|
| `WATCHMAN_HOST` | `127.0.0.1` | Watchman or reverse-proxy host name / IP **without** scheme, port, or path (scheme and `:port` are added by the script). |
| `WATCHMAN_PORT` | `8000` | Watchman or reverse-proxy port as a string, e.g. `"18000"`. |
| `WATCHMAN_SSL` | `"disable"` | Set to `"enable"` (case-insensitive) for `https`; any other value uses `http`. |
| `WATCHMAN_API_ROOT` | `"/km/watchman"` | Path prefix **before** `/api/auth/login`. When connecting directly to Watchman (no reverse-proxy prefix), set it to empty string `""` — not `"/"`. Do **not** include a trailing `/` (or `/api` suffix, which the script appends itself), otherwise the login path becomes malformed such as `//api/auth/login` or `/api/api/auth/login`. |
| `WATCHMAN_VERIFY` | `"enable"` in `util/auth.py` | Controls TLS certificate verification for login requests: `"enable"` verifies certificates; `"disable"` disables verification (only for self-signed debugging). Explicitly export it in production scripts: legacy `util/cloud_api.py` also reads it but defaults to `"disable"`, so leaving it unset makes TLS verification inconsistent between the two modules. |
| `WATCHMAN_JWT` | Unset | Optional preset token (raw JWT or `Bearer ...` is accepted). When non-empty it takes precedence over `OP_USERNAME`/`OP_PASSWD`. Normally leave it unset and let scripts log in with `OP_USERNAME`/`OP_PASSWD` and re-login on 401; note that `util/auth.py` caches the token in the Executor process environment until a refresh. |

Common configurations:

| Scenario | Recommended values | Resulting `LOGIN_URL` |
|---|---|---|
| Direct local Watchman on port `18000` | `WATCHMAN_HOST="127.0.0.1"`, `WATCHMAN_PORT="18000"`, `WATCHMAN_SSL="disable"`, `WATCHMAN_API_ROOT=""` | `http://127.0.0.1:18000/api/auth/login` |
| Through reverse proxy prefix `/km/watchman` | `WATCHMAN_HOST="<proxy host>"`, `WATCHMAN_PORT="<proxy port>"`, `WATCHMAN_SSL="enable"` or `"disable"` matching the entry scheme, `WATCHMAN_API_ROOT="/km/watchman"` | `{scheme}://{host}:{port}/km/watchman/api/auth/login` |

`WATCHMAN_*` variables provide the **token** (and the URL used by legacy `util/cloud_api.py` proxy calls); they do not set the CMDB business endpoint. CMDB requests made by `util/cmdb.py` go to `CMDB_API_ROOT` (default `http://127.0.0.1:9006/api`), so verify `CMDB_*` settings separately when CMDB is not local.

## User business scripts

`script/business/` belongs to the node operator. It is not a submodule and does not require an external script repository. Git keeps only the empty directory through `.gitkeep`; all other files in it are ignored so repository updates do not track or replace user scripts. Shared libraries belong in `script/util/`, and public examples belong in `script/example/`.

To add a task, copy `script/template/business_script.py` to `script/business/my_task.py`, implement `main`, and submit the task with `script` set to `business.my_task`. The lock file covers shared dependencies only; operators install any additional dependencies into the appropriate interpreter profile.

Build and startup scripts copy the current `script/` tree to `dist/script/`, preserving the local `business/` directory in the deployment layout. Users remain responsible for their business files, versions, and extra dependencies.

## Direct CMDB client

`script/util/cmdb.py` calls `{CMDB_API_ROOT}/table/{query,new,update,delete}` directly with GET, POST, PATCH, and DELETE respectively; it no longer uses Watchman's legacy subsystem forwarding endpoint. Query filters are JSON-encoded into the `query` query parameter. The default API root is `http://127.0.0.1:9006/api`. Set `CMDB_API_ROOT` to the full API root when using a reverse proxy or another CMDB instance.

Authentication uses `WATCHMAN_JWT`, or `OP_USERNAME` plus `OP_PASSWD` injected by the service manager. There are no built-in account defaults or fixed user IDs. A 401 response triggers one login and retry only when credentials are available; the destination API remains responsible for validating every token. `WATCHMAN_API_ROOT` retains its path-prefix meaning, so set it to an empty string for direct local Watchman access. TLS verification is enabled by default; `CMDB_CA_BUNDLE` can select a private CA.

The existing `call(operation, table, param)` shape is preserved. Use `schema="cmdb_data"` for a discovered ordinary table, and `options={"limit":100,"offset":0,"order_by":"id","order":"asc"}` for query pagination. Managed dynamic models omit `schema`. Query responses return their record list directly in `data`; callers must check `code` before using it. Keep credentials out of scripts and source control.

## Runnable examples

`script/example/` includes these standard-library-only examples. They require no Watchman, CMDB, cloud account, or other external service and can run directly from the Web dispatch page:

| `script` | Example `params` | Purpose |
|---|---|---|
| `example.hello` | `{"name":"CLASP"}` | Parameter handling and structured results; `print` output goes to logs only |
| `example.environment_info` | `{}` | Inspect the node, CPython version, venv paths, and Executor PID |
| `example.number_stats` | `{"numbers":[1,2,3.5]}` | Array parameters, numeric calculations, and validation |
| `example.sleep` | `{"seconds":1}` | Async execution and `execution_timeout_ms` hard-timeout checks |

`example.number_stats` returns `code=400` for invalid parameters. `example.sleep` accepts 0–60 seconds; set the task's `execution_timeout_ms` below the sleep duration to verify timeout termination, with an expected failed task status.

Scripts use `/km/watchman` by default. `util.auth` normalizes authorization to `Bearer <token>`; see the direct CMDB client section for authentication and local direct-access settings.
