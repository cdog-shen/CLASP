# File Agent

Provides the whole system with file-interaction capabilities.  
Supports upload / download / ls, etc.

This subsystem is protected by the shared auth middleware (`share-lib` `UserAuth`): requests authenticate either via `Authorization: Bearer <user JWT>` (verified against watchman) or via the subsystem UUID (legacy watchman-forwarded path).

`POST /api/hey`, `POST /api/manage/refresh_master` (non-individual builds), and `GET /api/version` are public routes. The version endpoint returns `MailManOk` with `{version, type, mode}` in `data` and type `file-agent`; its compile-time version comes from this crate's `package.version`.

## Database Structure
The executor does **not** connect to the database directly.

## Deployment

- Dependencies
    - File-system permissions

### Configuration File

Configuration file name: `file_agent.toml`

```toml
[log]
path = "log/fileagent.log"
level = "DEBUG"
clear_on_start = true

[service]
addr = "0.0.0.0"
port = 9004
workers = 8
register_name = "file-agent"
allowed_origin_list = ["http://localhost:3000", "http://127.0.0.1:3000"]
root = "./"
file_size_limit = 0

[master]
addr = "localhost"
port = 8000
ssl = true
trust_ca = true
base_path = "/api"
```