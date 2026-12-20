# 配置结构与 Master TLS 设计

> 状态：已实施（2026-12-20）
> 范围：watchman、cmdb-diesel-orm、cmdb-sqlx-dyn、file-agent、jc-commander、jc-worker、jc-executor、yell。
> cloud-api 等待完整重构，本次保留旧配置与旧回源链路。

## 1. 设计目标

配置文件按职责分组，避免日志、监听地址、对端地址和基础设施连接串混在同一表内：

- `[log]`：进程日志；
- `[service]`：本进程对外提供的服务及 subsystem 身份；
- `[master]`：subsystem 到 watchman 的连接、TLS 和 API 前缀；
- `[db]` / `[mq]`：基础设施连接；
- `[ldap]`：watchman 专用 LDAP 认证；
- `[worker]` / `[executor]`：Job Center 进程专用运行参数。

内部 Rust 字段可以继续使用 `listen_addr`、`db_str` 等既有名称；本设计约束的是 TOML 对外契约。配置仍通过 `share_lib::cfg_reader::read_config` 读取，并保存在各 crate 的 `GLOBAL_CONFIG` 中。

## 2. 通用配置

### 日志

```toml
[log]
path = "log/service.log"
level = "INFO"
clear_on_start = true
```

- `path`：日志文件路径；
- `level`：`ERROR`、`WARN`、`INFO`、`DEBUG`，其他值沿用 logger 的 Trace 行为；
- `clear_on_start`：进程启动时是否截断旧日志，`false` 表示追加。该选项只在 logger 初始化时执行，热重载不会再次清空日志。

### 本机服务

```toml
[service]
addr = "0.0.0.0"
port = 8000
workers = 2
allowed_origin_list = ["http://localhost:3000"]
allowed_methods = ["GET", "POST", "PATCH", "DELETE", "PUT", "OPTIONS"]
allowed_headers = ["Content-Type", "Authorization"]
```

HTTP subsystem 还在 `[service]` 中保存 `uuid` 与 `register_name`；watchman 额外保存 `secret_key_path`，file-agent 额外保存 `root` 与 `file_size_limit`。`addr`/`port` 始终表示本机监听地址，不表示 watchman 地址。

### 数据库与 MQ

```toml
[db]
connect_string = "postgres://postgres:password@localhost:5432/watch_man"

[mq]
connect_string = "amqp://commander:commander@127.0.0.1/job_center"
queue_prefix = "job_center"
```

无数据库的 file-agent、jc-worker、jc-executor 不配置 `[db]`；只有 jc-commander 和 jc-worker 配置 `[mq]`。

## 3. Master 连接与 TLS

非 `individual` 模式的 subsystem 和 jc-worker 使用独立 `[master]`：

```toml
[master]
addr = "localhost"
port = 8000
ssl = true
trust_ca = true
base_path = "/api"
```

字段语义：

- `addr`：watchman 或其反向代理的主机名/IP，不带 `http://`、`https://`、端口或路径；支持 IPv6；
- `port`：对端端口，必须大于 0；
- `ssl`：`false` 使用 HTTP，`true` 使用 HTTPS；
- `trust_ca`：`true` 使用 ureq/rustls 内置 WebPKI 公共根证书校验证书链和主机名；`false` 同时关闭证书链与主机名校验，只允许用于受控测试。私有 CA 不会因为该布尔值被自动信任；
- `base_path`：watchman API 的绝对路径前缀，默认 `/api`，末尾 `/` 会被去除；`/` 表示根路径。

共享类型为 `share_lib::config::master::MasterConfig`，统一生成：

```text
{http|https}://{addr}:{port}{base_path}
```

回源鉴权调用 `{base}/auth/verify`，注册刷新调用 `{base}/subsystem_control/all_subsystem` 和 `{base}/subsystem_control/update_subsystem`。两条链路共用同一 TLS 策略，不再分别写死 `http://.../api`。

模板中的 `ssl = true` 是生产配置示例。watchman 自身的 `[service]` 当前只提供 HTTP 监听；使用 HTTPS 回源时，由 watchman 前的 HTTPS 反向代理终止 TLS。直接连接本机 HTTP watchman 时使用：

```toml
[master]
addr = "127.0.0.1"
port = 8000
ssl = false
trust_ca = true
base_path = "/api"
```

`individual` 模式不读取 `[master]`，Bearer 回源分支仍在编译期裁掉。

## 4. 各角色配置差异

- **watchman**：使用 `[log]`、`[service]`、`[ldap]`、`[db]`；它是 master，不配置 `[master]` 或 `[mq]`。
- **普通 subsystem**：使用 `[log]`、`[service]`、`[master]`，按需要增加 `[db]` 或 `[mq]`。
- **jc-worker**：`[service]` 只包含管理接口的 `addr`、`port`、`url` 和 `register_name`；节点 ID、标签、Executor 监督与超时参数位于 `[worker]`；解释器仍使用 `[interpreters.*]`。
- **jc-executor**：无网络服务和 master，使用 `[log]` 与 `[executor]`；`script_dir`、`max_frame_bytes` 位于 `[executor]`。模板默认 `clear_on_start = false`，避免多个 Executor 进程启动时互相截断日志。
- **cloud-api（临时例外）**：继续使用 `[server_config]`、`[db_config]`、`master_addr`、`master_port` 和 HTTP 回源。共享 `UserAuth::new` 与旧注册函数为其保留，待完整重构时迁移。

完整可复制配置以各 crate 根目录的 `*.template.toml` 为准。

## 5. 生命周期与迁移

服务启动时构造鉴权中间件并注入 `MasterConfig`。修改 `[master]` 后需要重启进程，才能改变已运行中间件的回源地址和 TLS 策略；`clear_on_start` 同样只在启动时生效。

旧键迁移关系：

| 旧配置 | 新配置 |
|---|---|
| `[server_config].log_path` | `[log].path` |
| `[server_config].log_level` | `[log].level` |
| `[server_config].clear_log` | `[log].clear_on_start`（布尔值） |
| `[server_config].listen_addr` / `listen_port` | `[service].addr` / `port` |
| `[server_config].master_addr` / `master_port` | `[master].addr` / `port` |
| `[db_config].db_str` | `[db].connect_string` |
| `[mq_config].mq_str` | `[mq].connect_string` |
| jc-worker 的 `management_listen_addr` / `management_port` / `management_url` | `[service].addr` / `port` / `url` |
| jc-worker 其他运行参数 | `[worker]` |
| jc-executor 的 `[server_config]` | `[log]` + `[executor]` |

本次不自动兼容旧键，也不执行配置迁移；部署前应按模板更新实际 TOML。cloud-api 除外。
