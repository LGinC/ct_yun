# ct-yun

用 Rust 编写的天翼云电脑后台服务，支持账号登录、设备绑定、断线重连、查询积分、AI 对话和自动兑换。通过 Docker Compose 运行，无需图形桌面、Windows 或开放入站端口。程序只在交互登录时读取终端输入。

协议参考 [uvwt/CtyunHelper](https://github.com/uvwt/CtyunHelper/tree/0e102c4941b02d0914a1331844ef9f4b47611a4b)。这是非官方客户端，请只用于自己的账号，并遵守服务条款。

## GHCR 多架构镜像

[GitHub Actions](.github/workflows/docker.yml) 使用仓库自带的 `GITHUB_TOKEN` 发布镜像，无需配置个人令牌。推送到 `main` 时更新 `ghcr.io/lginc/ct_yun:latest`。推送 `v*` 标签时保留标签原名，例如 `ghcr.io/lginc/ct_yun:v1.0.0`。每次发布还会生成 `sha-<完整提交哈希>` 标签。也可以在 Actions 页面手动运行。

GitHub Actions 在 PR 和发布前使用 Rust 1.94.1 运行格式检查、Clippy 和全部测试。PR 仅执行检查，没有镜像写入权限。发布检查通过后，在 `ubuntu-24.04` 和 `ubuntu-24.04-arm` 原生 runner 上并行构建 `linux/amd64` 和 `linux/arm64`，两个架构分别使用独立的 BuildKit 缓存。两边成功后才合并镜像清单并发布标签，Docker 拉取时会自动选择匹配的平台。

程序使用 musl 编译，运行镜像基于 Alpine 3.23，只从构建阶段复制可执行文件。首次发布后请检查 GitHub Packages 中的包可见性。私有包需要先登录 GHCR，并具有读取该包的权限。

## 首次启动

在仓库根目录准备配置和两个挂载目录。以下命令适用于 Linux 上的 Docker Compose v2。

```sh
umask 077
mkdir -p data logs
cp config.example.yaml config.yaml
export CT_YUN_UID="$(id -u)" CT_YUN_GID="$(id -g)"
```

编辑 `config.yaml`，把 `account` 改为带引号的天翼账号。可以保留空密码，稍后在终端输入。Compose 默认以 `1000:1000` 运行。若当前用户的 UID 或 GID 不同，建议把上面两个变量的实际数值写入同目录的 `.env`，确保每次启动都有读写权限。

后台服务和登录容器默认共用 `ghcr.io/lginc/ct_yun:latest`。如需固定版本，可在 `.env` 中将 `CT_YUN_IMAGE` 设为带版本标签的完整镜像名。

拉取镜像后，检查配置并登录。

```sh
docker compose pull ct-yun
docker compose run --rm ct-yun check
docker compose run --rm login
```

`check` 会在数据目录、账号目录和日志目录分别创建临时文件，检查写入、文件锁和同目录原子替换，随后清理测试文件。如果检查失败，请先核对报错目录的挂载权限、UID/GID 和文件系统支持情况。

`login` 属于 `setup` 配置组。直接运行该服务会分配交互终端，普通的 `up -d` 不会启动它。**执行登录命令时保持终端连接，不要加 `-T` 或 `-d`。**

1. 按提示输入密码。如果需要图形验证，终端会显示验证码图片。看不清时，可在宿主机打开提示中的 `./data/captcha-*.png`、`.jpg` 或 `.gif` 文件。输入图片中的字符后按回车，临时图片会删除。
2. 首次绑定可能再显示一次图形验证码。验证通过后，天翼会向账号绑定的手机发送短信。在同一个终端输入短信验证码并按回车，输入过程不回显。
3. 看到设备已绑定的提示后，启用保活的账号还会保存独立的保活会话。登录容器退出后，数据卷会保留这两套会话。

```sh
docker compose up -d ct-yun
docker compose logs -f ct-yun
```

按 Ctrl+C 退出日志查看，后台继续运行。Docker 服务随主机启动时，`restart: unless-stopped` 会恢复未手动停止的容器。

## 优雅停止

执行 `docker compose stop ct-yun` 停止服务，或执行 `docker compose down` 停止并移除容器。两者都会保留宿主机上的数据和日志。

后台进程收到 `SIGTERM` 或 `SIGINT` 后会唤醒等待中的任务，停止轮询和重连，关闭保活连接。已开始提交的兑换会继续处理并保存结果。工作线程退出后，日志会写入“后台服务已停止”。

普通 HTTP 请求的总超时是 30 秒，AI 请求是 150 秒，均包含读取响应体的时间。Compose 预留 3 分钟用于收尾。空闲时会立即退出。直接使用 Docker 时可执行 `docker stop --timeout 180 <容器名>`。强制终止可能留下待核对的订单。

## 密码与重新登录

- 仅在终端输入的密码不会被保存。此时可以凭已有会话自动重连，会话失效后请再次执行 `docker compose run --rm login`。
- 需要自动续登时，可在 `config.yaml` 设置 `password`，或在 `.env` 设置 `CT_YUN_PASSWORD`。非空环境变量优先。环境变量对拥有 Docker 管理权限的人可见，配置文件中的密码也是明文。
- 保活和积分独立启动并重试。已有保活会话可在普通会话需要人工登录时继续使用。遇到设备未绑定、登录被拒或图形验证（`30060`、`51010`、`51030`–`51032`、`51040`）时，后台会提示交互登录。临时网络故障和其他未识别的业务错误保留重试机会。可在另一个终端运行 `docker compose run --rm login`，无需删除数据或先停止后台。后台会在下一轮重试时读取新会话。
- 交互登录失败时，终端会显示失败阶段、错误码和天翼返回的可用提示。程序会遮盖已知的账号、密码和验证码等字段，后台日志不记录服务端提示。遇到 `51010` 时请结合提示判断原因，避免连续重试。反馈问题时请勿发送密码、验证码或会话文件。
- 修改配置或环境变量后，运行 `docker compose up -d --force-recreate ct-yun`。修改账号后应先核对兑换配置，再登录新账号。

## 查看状态

| 操作 | 命令或文件 |
| --- | --- |
| 立即查询积分和任务 | `docker compose exec ct-yun ct-yun status` |
| 查看云电脑 ID、商品 ID、类型和积分单价 | `docker compose exec ct-yun ct-yun catalog` |
| 只读检查后台、保活和兑换状态 | `docker compose exec ct-yun ct-yun health` |
| 查看最近一次成功查询的结果和时间 | `./data/<账号摘要>/status.json` |
| 查看重连、任务和兑换记录 | `./logs/ct-yun.log` |
| 后台未启动时查询 | `docker compose run --rm ct-yun status` |

`status` 和 `catalog` 不发起 AI 对话或兑换。余额只统计通用积分。任务列表优先显示“登录AI云电脑”“使用1小时”“与AI对话1次”，并保留接口返回的其他任务。使用时长的原始单位为秒。只有服务端状态为 `2` 才显示已完成，缺失的任务显示未返回。进度缺失时 JSON 中的 `progress` 为 `null`，日志显示“时长未返回”，下次重新开始比较。真实的零秒仍会正常展示。

**升级提示**　积分快照已移到账号目录。旧的 `./data/status.json` 无法可靠判断归属，会保留原样且不再更新。请将读取该文件的脚本改到新路径。账号摘要是配置中 `account` 的 SHA-256 十六进制值，后台启动后可从 `./data/runtime.json` 的 `account_id` 查看。

### 本地健康检查

`health` 仅读取本地记录并检查后台进程锁，不登录或请求天翼。输出中的 `running` 表示后台是否持有运行锁，`last_points_success` 是积分快照时间。`runtime` 中的 `last_sync`、`sync_failures` 分别记录主同步成功时间及连续失败次数。`last_keepalive`、`keepalive_failures` 对应连接和心跳，正式会话约每分钟更新一次记录。`keepalive_mode` 可能为 `disabled`、`connecting`、`lightweight`、`timed` 或 `retrying`。

- `core_healthy` 表示后台进程、积分和已启用的保活是否正常。积分快照、上次主同步和上次保活的时间都不能晚于当前时间。积分查询和轻量保活按当前时段的间隔计算下次应执行时间，并各留 3 分钟宽限。正式计时会话须在最近 3 分钟内成功过。主同步或保活连续失败 3 次也会报告异常。
- `runtime.ai_status` 为 `disabled`（关闭）、`waiting`（等待任务）、`pending`（当天已尝试，等待确认）、`completed`（已确认完成）或 `failed`（失败）。`runtime.last_ai_error` 保留本次运行最近的失败原因。启用 AI 时会检查 `ai.json`，文件损坏或日期晚于今天会暂停发送。
- `redeem_pending` 表示是否有待确认订单，兑换记录损坏时为 `null`。`runtime.redeem_error` 记录最近一轮兑换检查的异常，下一轮检查通过后清除。
- `healthy` 是整体结果。主服务异常、已启用的 AI 或兑换任务失败、存在待确认订单或兑换记录损坏时，健康检查返回非零。若 `core_healthy` 为 `true` 而 `healthy` 为 `false`，可先查看 AI 和兑换状态。

Compose 每分钟检查一次，启动宽限期为 2 分钟，连续 3 次检查失败标记为 `unhealthy`。Docker 的重启策略不会仅凭此标记重启容器。

### 积分日志

每条 `[积分查询]` 日志对应一次后台查询，时间为北京时间。例如两次查询都返回 74 秒时，会看到以下记录。

```text
2026-01-01 12:00:00 [积分查询] 通用积分 1000 | 登录AI云电脑 已完成 | 使用1小时 进行中（天翼累计 1分14秒） | 与AI对话1次 已完成 | 轻量保活时段（计时窗口 04:00–07:00）
2026-01-01 14:00:01 [积分查询] 通用积分 1000 | 登录AI云电脑 已完成 | 使用1小时 进行中（天翼累计 1分14秒，较上次查询无变化） | 与AI对话1次 已完成 | 轻量保活时段（计时窗口 04:00–07:00）
```

“天翼累计”是当天任务接口返回的使用时长，两条记录不能相加。服务重启、跨日或任务未返回后，下一次查询会重新开始比较。已满 60 分钟但任务尚未完成时显示“待天翼确认”。行末时段由 `usage_window` 决定，实际连接和断线重试请看 `[保活]` 日志。轻量保活期间不发送计时心跳。

## YAML 设置

完整字段见 [config.example.yaml](config.example.yaml)。路径相对于 YAML 文件所在目录解析。所有时段都使用北京时间。

### 昼夜间隔

`night.window` 默认为 `["23:01", "08:02"]`，从 23:01 起使用夜间间隔，次日 08:02 起恢复非夜间间隔。时段可以跨午夜，起止时间不能相同。省略间隔或整个 `night` 段时使用下表的默认值。

| 任务 | 非夜间配置 | 夜间配置 | 允许范围 |
| --- | --- | --- | --- |
| 轻量保活 | `keepalive.light_interval_minutes` 默认 17 分钟 | `night.light_interval_minutes` 默认 28 分钟 | 1～55 分钟 |
| 积分查询 | `points_interval_minutes` 默认 120 分钟 | `night.points_interval_minutes` 默认 240 分钟 | 1～1440 分钟 |

昼夜切换时，已经等待的时间计入新间隔。例如 07:40 开始轻量保活，到 08:02 已经过了 22 分钟，达到非夜间的 17 分钟间隔，会立即开始下一轮。若旧配置中仍有 `points_interval_minutes: 5`，请删除该行或改为 `120`，以使用新的非夜间默认间隔。

### 连接和任务

- `keepalive.enabled` 控制连接。默认选第一台可连接且运行中的云电脑，指定 `desktop_id` 后只连接该设备。断线后重新获取路由，重试间隔从 5 秒逐步延长至 120 秒。不会主动开机。
- `keepalive.usage_window` 默认是 `["04:00", "07:00"]`。时段内建立正式后台会话，每 5 秒发送心跳，时段外执行轻量保活。窗口截止时间在连接前确定，握手耗时计入窗口。支持跨午夜，设为 `null` 可全天轻量保活。积分是否到账以任务接口为准。
- 轻量保活间隔从每轮开始计算。连接最多持续 60 秒，随后断开并等待下一轮。计时窗口开始时会提前结束等待。不同套餐的休眠策略可能不同，保活效果以实际运行结果为准。
- 保活找到符合条件的目标后立即停止扩大查询，连接前核对返回的设备 ID。商品目录和兑换校验仍按完整列表查询。未找到目标或需要完整列表时，程序会在列表填满后扩大 `getCnt`。服务端报告还有设备但列表不再增长时会报错。如果服务端限制返回条数且不提供总数，仍可能只看到部分设备。
- 后台启动时立即查询积分，每轮同步完成后开始计算下次查询时间。积分请求失败或会话失效时，等待 60 秒重试。AI 或兑换单独失败时保持正常查询间隔，连续相同的任务错误只在首次出现时记录告警。
- `ai.enabled` 默认开启。仅当“与AI对话1次”的状态为 0 或 1 时，向天翼 AI 发送 `ai.message`。默认内容为“你好”。未找到可用的文本或对话模型时等待下轮查询，不占用当天发送机会。每日最多尝试发送一次，发出后即使超时或积分延迟也不重复发送。
- `data_dir` 和 `log_dir` 必须分开。Compose 分别挂载 `./data:/app/data` 和 `./logs:/app/logs`，配置文件只读挂载到 `/app/config.yaml`。如需换宿主机路径，修改 [compose.yaml](compose.yaml) 中共享的卷映射即可。若改容器内路径，记得同步修改 YAML。

## 自动兑换

**默认关闭。兑换消耗积分，还可能导致绑定的云电脑重启。** 先运行 `catalog` 核对目标，再填写 `redeem.desktop_id`、`product_id`、`product_type`、`cost_points`，最后把 `redeem.enabled` 改为 `true` 并重建容器。首次运行命中日期且余额充足时会立即提交。

- `max_quantity` 是每次最多兑换的件数，实际数量受余额限制。每个账号每天最多提交一笔订单。
- `interval_days: 1` 表示每天。设为其他正整数时，按上一次成功兑换日期计算间隔。
- 非空的 `monthly_days` 优先于间隔设置。例如 `[1, 15, -1]` 表示每月 1 日、15 日和最后一天。
- 下单前会再次核对云电脑、商品、单价、状态及有效期。商品须同时返回生效和过期字段，明确返回 `null` 表示对应一端不限期。缺少字段、空字符串或无法解析的日期都会暂停兑换。发出请求前先把订单写入 `data/<账号摘要>/redeem.json`。如果结果不明确，重启后也会继续暂停兑换。
- 首次运行允许没有兑换记录。已有文件缺少字段、日期矛盾或待确认订单结构异常时，自动兑换与人工确认都会停止并保留原文件。请先到官方渠道核实实际结果，再从可信备份恢复，切勿用空文件覆盖记录。
- 跨午夜才收到成功响应时按较晚日期计算下一次兑换。人工确认当天也不会再次下单，确认成功时从确认日期计算间隔，确认失败时保留上次成功日期。

**在官方渠道核实订单后，仅执行与实际结果一致的一条命令。** 这两个命令只更新本地记录，不会退款、撤单或再次提交订单。

```sh
docker compose exec ct-yun ct-yun resolve-success
docker compose exec ct-yun ct-yun resolve-failed
```

## 存储与兼容性

文件日志 `ct-yun.log` 达到约 10 MiB 时轮转，保留最近两份备份 `.1` 和 `.2`。Compose 使用 `json-file` 日志驱动，每个容器最多保留 3 个 10 MB 日志文件。升级后请重建容器使健康检查和日志设置生效。

`data/device.json` 是设备标识。按账号分目录保存的 `native.json` 和 `clink.json` 含有敏感会话密钥，`ai.json` 和 `redeem.json` 用于防止重复操作。请限制目录权限，不要提交或公开这些文件。不要删除历史记录来重试兑换，也不要给同一账号配置多个独立数据目录同时运行。建议使用支持文件锁和原子重命名的本地文件系统。

登录请求中的 Windows 和浏览器标识由天翼接口协议决定，程序本身没有 Windows 运行时依赖。连接使用 TLS 证书验证，旧节点若只提供过期证书可能无法保活。服务端协议、任务名称或商品规则发生变化时需要相应更新程序。

## 本地开发

项目使用一个 Cargo 包，`src/main.rs` 负责命令行参数，`src/lib.rs` 加载配置并分派命令。各模块采用 Rust 的 `模块名.rs` 与同名子目录布局。

| 路径 | 职责 |
| --- | --- |
| `src/auth.rs`、`src/auth/` | 登录、设备绑定、会话恢复和终端验证码 |
| `src/ctyun.rs`、`src/ctyun/` | 请求签名、云电脑连接、Clink 和天翼 AI 协议 |
| `src/automation.rs`、`src/automation/` | 后台调度、保活重连、积分任务和自动兑换 |
| `src/model.rs`、`src/model/` | 认证、连接、配置、积分及兑换的数据模型和校验 |
| `src/config.rs`、`src/store.rs` | YAML 加载、状态持久化、文件锁和日志 |
| `src/health.rs` | 后台运行记录和本地健康检查 |
| `tests/unit/` | 按照 `src/` 下的模块路径组织单元测试 |
| `tests/integration/` | 在独立工作目录中测试命令行和配置路径 |

单元测试通过 `#[cfg(test)]` 和 `#[path]` 作为被测模块的子模块编译，可直接测试私有函数。`cargo test --locked` 运行全部测试，无需天翼账号。单独运行单元测试用 `cargo test --locked --lib`，只运行命令行集成测试用 `cargo test --locked --test integration`。

使用 Rust 1.94 或更新版本。所有命令均可通过 `--config /path/to/config.yaml` 指定配置文件。

```sh
cargo fmt --all -- --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo run --locked -- login
cargo run --locked -- run
```

### Cargo 缓存

本机开发沿用 Cargo 的默认缓存。下载的依赖保存在 `CARGO_HOME`，编译产物保存在 `target/`。已安装 `cargo-cache` 时可运行 `cargo cache` 查看全局缓存占用。依赖已下载后，可运行 `cargo test --locked --offline` 验证离线构建。

本地开发时可用 `docker build -t ct-yun:local .` 构建镜像，并在 `.env` 中设置 `CT_YUN_IMAGE=ct-yun:local`，跳过拉取步骤。BuildKit 缓存 Cargo 的 registry、Git 依赖和编译产物，编译缓存按项目和目标平台隔离。同一构建器上再次构建时可复用依赖。缓存留在构建器中，运行镜像和挂载的数据、日志目录都不包含这些文件。
