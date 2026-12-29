# Job Center Worker

Worker 是稳定节点上的 MQ 消费者和 Executor 监督器，不直接加载 Python，也不直接连接 PostgreSQL。每个节点使用固定 `node_id`、标签和一组命名解释器参与 commander 调度。

## 执行链路

1. 通过 `node.register` / `node.heartbeat` 向 commander 上报平台、标签、解释器版本和容量。
2. 只消费 `{prefix}.node.<node_id>.sync/async` 队列。
3. 按请求的 interpreter 选择常驻 `jc-executor` 进程池。
4. Unix 使用 UDS，NT 使用 Named Pipe；消息为长度分帧的 JSON-RPC 2.0。
5. started/final 通过持久化 report exchange 返回 commander，publisher confirm 成功后才 ack 任务，不经过 Watchman 或 commander HTTP 回写。
6. 执行硬超时时，Unix 终止进程组，NT 终止 Job Object，并重建 Executor。

脚本保留在 `script/`，入口为 `run_task(params: dict) -> dict`。stdout/stderr 只用于日志，结构化结果通过 IPC 返回。既支持下划线历史名（`test_print`），也支持点号模块路径（`example.business_LightHouseCheck` → `script/example/business_LightHouseCheck.py`）。

## 用户业务脚本

`script/business/` 是用户自有业务脚本目录，不是 submodule，也不需要关联外部脚本仓库。Git 只通过 `.gitkeep` 保留空目录，目录中的其他文件均由 `.gitignore` 排除，仓库不会跟踪或更新用户的业务脚本。公共代码放在 `script/util/`，公共示例放在 `script/example/`，不要写入该目录。

新增任务时，将 `script/template/business_script.py` 复制为 `script/business/my_task.py`，实现其中的 `main`，并把任务 `script` 设置为 `business.my_task`。`script/requirements.lock` 只锁定公共依赖，用户脚本增加的第三方依赖由节点运维人员安装到对应解释器环境。

构建和启动脚本会按 `script/` 的当前内容复制到 `dist/script/`，因此本地 `business/` 会随部署目录保留；业务文件及其版本管理由用户自行负责。

## CMDB 直连客户端

`script/util/cmdb.py` 直连 `{CMDB_API_ROOT}/table/{query,new,update,delete}`，分别使用 GET、POST、PATCH、DELETE，不再使用 Watchman 的旧中枢转发接口。查询的过滤对象经 JSON 编码后放入 `query` 查询参数。默认 API 根为 `http://127.0.0.1:9006/api`；使用反向代理或其他 CMDB 实例时，将 `CMDB_API_ROOT` 配置为完整 API 根。

鉴权优先读取 `WATCHMAN_JWT`，否则使用服务管理器注入的 `OP_USERNAME` 和 `OP_PASSWD` 登录，不再提供内置账号默认值或固定用户 ID。收到 401 时，仅在配置了账号凭据的情况下重新登录并重试一次；目标 API 仍负责逐请求验证 token。`WATCHMAN_API_ROOT` 保持路径前缀语义，直连本机 Watchman 时设为空字符串。TLS 验证默认启用，可通过 `CMDB_CA_BUNDLE` 指定私有 CA。

保留 `call(operation, table, param)` 调用形式。访问发现的普通表时传入 `schema="cmdb_data"`；查询分页使用 `options={"limit":100,"offset":0,"order_by":"id","order":"asc"}`。受管动态模型不需要 `schema`。查询响应的记录数组直接位于 `data`，调用方必须先检查 `code`。账号密码不得写入脚本或提交到版本库。

## 可运行示例

`script/example/` 提供以下仅使用 Python 标准库的示例，不依赖 Watchman、CMDB、云账号或其他外部服务，可直接在 Web 的“任务分发”页执行：

| `script` | 示例 `params` | 用途 |
|---|---|---|
| `example.hello` | `{"name":"CLASP"}` | 参数读取和结构化返回；`print` 内容只进入日志 |
| `example.environment_info` | `{}` | 查看节点、CPython 版本、venv 路径和 Executor PID |
| `example.number_stats` | `{"numbers":[1,2,3.5]}` | 数组参数、数值计算及参数校验 |
| `example.sleep` | `{"seconds":1}` | 异步执行和 `execution_timeout_ms` 硬超时验证 |

`example.number_stats` 在参数无效时返回 `code=400`。`example.sleep` 接受 0–60 秒；将任务的 `execution_timeout_ms` 设置为小于睡眠时间的值可验证超时终止，但预期任务状态为失败。

## 配置

```toml
[log]
path = "log/worker.log"
level = "INFO"
clear_on_start = true

[service]
addr = "127.0.0.1"
port = 9007
url = "http://127.0.0.1:9007"
register_name = "jc-worker"

[master]
addr = "localhost"
port = 8000
ssl = true
trust_ca = true
base_path = "/api"

[worker]
node_id = "7f0d6c7a-0000-4000-8000-000000000001"
tags = ["unix", "lighthouse"]
script_dir = "script"
executor_path = "./jc-executor"
runtime_dir = "runtime/jc"
heartbeat_interval_ms = 5000

[mq]
connect_string = "amqp://commander:commander@127.0.0.1/job_center"
queue_prefix = "job_center"

[interpreters.default]
home = ".venv"
pool_size = 2
requirements = "script/requirements.lock"
```

`[interpreters.default]` 必须存在。`home` 支持标准 venv 和 uv venv；Unix 默认使用 `bin/python`，NT 默认使用 `Scripts/python.exe`，可用 `executable` 覆盖。

Worker 为每个 Executor 子进程设置 `PYTHONEXECUTABLE` 和 `VIRTUAL_ENV`，清除 `PYTHONHOME`。CPython 根据可执行文件路径自动发现 `pyvenv.cfg` 和 site-packages；不启动 venv 的 python 进程，也不手工拼接 prefix。

### 使用 venv 时的运行环境变量与启动脚本

内嵌 CPython 的 `jc-executor` 在 Linux 上动态链接 `libpythonX.Y.so`，系统在加载二进制时就会解析该共享库，早于 `main`、CPython 初始化和 venv 发现。因此仅配置 `[interpreters.<name>].home` 或 `VIRTUAL_ENV` 不能让动态链接器找到 `libpythonX.Y.so.1.0`；`LD_LIBRARY_PATH` 必须指向**基础解释器的 `lib` 目录**（可用 `pyvenv.cfg` 的 `home` 或 `find` 定位 `libpythonX.Y.so.1.0`），通常不是 `<venv>/lib`。

只要涉及 venv 环境，推荐通过一个启动脚本注入环境变量后再启动 Worker，而不是直接在交互终端裸跑 `./jc-worker`。脚本至少要 `export` 以下三个变量：

| 变量 | 要求与作用 |
|---|---|
| `LD_LIBRARY_PATH` | 在原值前 prepend `libpythonX.Y.so.1.0` 所在目录，保留系统原有的搜索路径；可用 `LD_LIBRARY_PATH=<目录> ldd ./jc-executor` 确认没有 `not found`。 |
| `OP_USERNAME` | 业务脚本访问 Watchman / CMDB 时的登录用户名。`util.auth` 优先使用已有的 `WATCHMAN_JWT`；没有 token 或需要重新登录时使用 `OP_USERNAME` + `OP_PASSWD`，两个都必须非空。 |
| `OP_PASSWD` | 与 `OP_USERNAME` 配对的密码。只通过受保护的运行环境注入，不写入 TOML、业务脚本或版本库。 |

示例 `/opt/clasp/start_jc_worker.sh`：

```bash
#!/usr/bin/env bash
set -euo pipefail

# job_center_worker.toml 所在目录，相对路径配置以此为基准
cd /opt/clasp

# 指向包含 libpython3.13.so.1.0 的基础 Python lib 目录（不是 venv 的 lib）。
# ${VAR:+...} 在原变量为空时不追加多余的冒号（空路径段会被当作当前目录）。
export LD_LIBRARY_PATH="/path/to/python3.13/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"

# 业务脚本获取 token 用的 Watchman 地址（示例：端口 18000 的直连 Watchman）。
export WATCHMAN_HOST="127.0.0.1"
export WATCHMAN_PORT="18000"
export WATCHMAN_SSL="disable"
export WATCHMAN_VERIFY="enable"
export WATCHMAN_API_ROOT=""
# 可选的预设 token；不设置则使用 OP_USERNAME / OP_PASSWD 登录并在 401 时重新登录。
# export WATCHMAN_JWT=""

export OP_USERNAME="replace-with-username"
export OP_PASSWD="replace-with-password"

exec ./jc-worker
```

使用时注意：

- 给脚本最小权限并限制属主，例如 `chmod 700 /opt/clasp/start_jc_worker.sh`，不要把填入真实密码的脚本提交到 Git。环境变量对 root 及同 uid 进程可通过 `/proc/<pid>/environ` 读取，凭据账号应遵循最小权限原则。
- Worker 拉起的 Executor 子进程默认继承 Worker 的环境变量；Worker 只会覆盖 `PYTHONEXECUTABLE`、`VIRTUAL_ENV`、`PYTHONNOUSERSITE` 和 `PATH`、清除 `PYTHONHOME`，不会清除 `LD_LIBRARY_PATH`、`OP_USERNAME` 或 `OP_PASSWD`。因此上述变量会传递到所有当前及后续重建的 Executor 进程。
- 必须在**启动 Worker 之前**设置变量；Worker 已在运行时再在别的终端 `export` 不会影响它。若调用 `build/start.sh`，也要先 `export` 再执行脚本，其中的 `nohup` 会继承调用者环境。
- `exec ./jc-worker` 用 Worker 进程替换脚本 shell，使 systemd/supervisor 的信号直接发给 Worker；同时先 `cd` 到配置所在目录，避免 `script_dir`、`runtime_dir` 等相对路径随启动位置漂移。若由 systemd 托管，将 unit 指向该脚本即可：

  ```ini
  [Service]
  WorkingDirectory=/opt/clasp
  ExecStart=/opt/clasp/start_jc_worker.sh
  ```

### `WATCHMAN_*` 环境变量配置

`job_center_worker.toml` 里的 `[master]` 和业务脚本的环境变量是**两套独立配置**：`[master]` 供 Worker Rust 代码使用（如管理接口鉴权），而 `script/util/auth.py` 等 Python 脚本只读环境变量，改 TOML 的 `[master]` 不会改变脚本登录 Watchman 的地址。

`util/auth.py` 按下面的公式拼接登录地址：

```text
{当 WATCHMAN_SSL == "enable" 时为 https，否则为 http}://{WATCHMAN_HOST}:{WATCHMAN_PORT}{WATCHMAN_API_ROOT}/api/auth/login
```

| 变量 | 代码默认值 | 含义与易错点 |
|---|---|---|
| `WATCHMAN_HOST` | `127.0.0.1` | Watchman 或反代的域名 / IP，**不要带** `http://`、端口或路径（协议和 `:端口` 由脚本拼接）。 |
| `WATCHMAN_PORT` | `8000` | Watchman 或反代端口，字符串形式，如 `"18000"`。 |
| `WATCHMAN_SSL` | `"disable"` | 设为 `"enable"`（不区分大小写）时使用 `https`；其他值一律使用 `http`。 |
| `WATCHMAN_API_ROOT` | `"/km/watchman"` | `/api/auth/login` **前面**的路径前缀。直连 Watchman（无反代前缀）时设为空字符串 `""`，**不要**设成 `"/"`；末尾**不要带 `/`**，也不要多写 `/api`（脚本自己会拼 `/api/auth/login`），否则会出现 `//api/auth/login` 或 `/api/api/auth/login` 这类错误路径。 |
| `WATCHMAN_VERIFY` | `util/auth.py` 中为 `"enable"` | 控制登录请求的 TLS 证书校验：`"enable"` 校验证书，`"disable"` 关闭校验（仅限自签名调试场景）。建议启动脚本里显式写出：旧版 `util/cloud_api.py` 也读取该变量但默认值是 `"disable"`，不统一设置会导致两个模块的证书校验行为不一致。 |
| `WATCHMAN_JWT` | 未设置 | 可选的预设 token（裸 JWT 或 `Bearer ...` 格式均可）。非空时优先于 `OP_USERNAME`/`OP_PASSWD`。通常建议留空，让脚本用账号密码自动登录并在 401 时重登；注意 `util/auth.py` 会把登录后的 token 缓存在 Executor 进程环境内，直到刷新才清除。 |

两种常见配法：

| 场景 | 推荐值 | 最终 `LOGIN_URL` |
|---|---|---|
| 直连本机端口 `18000` 的 Watchman | `WATCHMAN_HOST="127.0.0.1"`、`WATCHMAN_PORT="18000"`、`WATCHMAN_SSL="disable"`、`WATCHMAN_API_ROOT=""` | `http://127.0.0.1:18000/api/auth/login` |
| 走 `/km/watchman` 反代前缀 | `WATCHMAN_HOST="<反代主机>"`、`WATCHMAN_PORT="<反代端口>"`、`WATCHMAN_SSL` 按入口协议设 `"enable"` 或 `"disable"`、`WATCHMAN_API_ROOT="/km/watchman"` | `{scheme}://{host}:{port}/km/watchman/api/auth/login` |

`WATCHMAN_*` 变量负责提供**登录 token**（以及旧版 `util/cloud_api.py` 代理调用使用的 URL），并不决定 CMDB 业务接口地址：`util/cmdb.py` 的请求发往 `CMDB_API_ROOT`（默认 `http://127.0.0.1:9006/api`）。如果 CMDB 不在本机默认端口，还需单独核对 `CMDB_*` 配置。

同一 PyO3 二进制只能使用其构建时链接的 CPython ABI。不同 minor version 必须分别构建，并通过 `executor_binary` 指定，例如：

```toml
[interpreters.py314]
home = 'C:\pyenv\py314'
pool_size = 1
executor_binary = './jc-executor-py314.exe'
```

## 环境准备

```sh
uv venv .venv --python /usr/bin/python3
uv pip install --python .venv/bin/python -r script/requirements.lock
```

不同解释器环境分别安装兼容依赖。运行时不自动执行 pip/uv，也不自动执行数据库迁移。

脚本默认通过 `/km/watchman` 访问 Watchman，`util.auth` 统一使用 `Bearer <token>`；直连本机 Watchman 和 CMDB 的配置见上文“CMDB 直连客户端”。

## 检查

```sh
cargo check -p jc-worker
cargo test -p jc-worker --test interpreter_config
```

真实进程树终止、MQ 持久化和多节点路由仍需在对应 Unix/NT 环境做集成验收。
